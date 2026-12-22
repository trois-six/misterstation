//! Installing Downloader's databases: what is new, changed or removed,
//! the transfers, and the store kept in Downloader's format.
//!
//! The behavior is Downloader 2.4's, re-implemented from its documentation
//! and from what it does to a card and to its store (validated by the
//! differential tests of `tests.rs`):
//!
//! 1. Each database (Distribution first, then the INI's order) is fetched
//!    and its transfer's MD5 and size compared with its fingerprint: with
//!    `file_checking = fastest` (what `balanced` becomes when the free
//!    space did not grow), an unchanged database with the same filter is
//!    skipped without reading the store.
//! 2. Otherwise each archive's summary (stored, inline or downloaded) and
//!    then the database's own files are compared with the store and the
//!    card: a file missing on the card is fetched; a file whose stored
//!    hash differs is hashed, kept when it already matches, kept with a
//!    note when it has `overwrite: false`, else fetched; recorded entries
//!    the database (after the filter) no longer has are removed. The first
//!    database to claim a path owns it; later ones skip it.
//! 3. Space is reserved before any transfer; folders are created; files
//!    are downloaded to a temporary name, checked (MD5 and size) and
//!    renamed into place (`backup`/`tmp` honored, as for `MiSTer`), or
//!    extracted from their archive when that is cheaper (all at once when
//!    most of it is needed).
//! 4. Then the store is updated as Downloader does: fingerprints, removed
//!    files and folders (never one another store still claims, never one
//!    entangled with a file that failed), ownership moved from skipped or
//!    unconfigured databases, installed entries, archive summaries, and the
//!    store, its fingerprints and the external drives' stores are written.
//!
//! Everything runs on the caller's thread (the update worker), blocking.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::config::{AllowDelete, Config, DbSection, FileChecking};
use super::core_news;
use super::db::{self, Db};
use super::fetch::{self, FetchError, Fetcher};
use super::filter::{self, Filter, TermUsage};
use super::json::{self, Json, Map};
use super::paths::{Op, PathPkg, PextKind, RealLocations, TargetPaths};
use super::space::{Reservation, SpaceProbe};
use super::store::{self, Fragment, LocalStore, Sel, StorePaths, View};
use crate::core::utils::{redact, zip};

/// Progress of a run, for the progress card.
pub trait Progress: Send + Sync {
    /// A new step: "distribution_mister", "Unpacking Palettes at ...".
    fn step(&self, title: &str);
    /// The file being processed and the overall percentage (0 to 100).
    fn item(&self, text: &str, percent: i32);
    /// A file that needs a restart (`reboot: true`: `MiSTer`, `menu.rbf`)
    /// is about to be put in place: from now on Main_MiSTer must not load
    /// a core (see `update::reboot_pending`).
    fn reboot_needed(&self) {}
}

/// No progress reporting.
pub struct NoProgress;

impl Progress for NoProgress {
    fn step(&self, _: &str) {}
    fn item(&self, _: &str, _: i32) {}
}

/// What a run needs from its environment.
pub struct Env<'a> {
    pub config: &'a Config,
    pub fetcher: &'a dyn Fetcher,
    pub space: &'a dyn SpaceProbe,
    /// Connected external drives (Downloader's `/media/usbN`,
    /// `/media/fat/cifs`), already mapped to where they are.
    pub drives: Vec<String>,
    /// `/proc/mounts` text (free space snapshot).
    pub mounts: String,
    /// Maps a real storage path (`/media/fat`) to where it is (identity on
    /// the device).
    pub map: &'a dyn Fn(&str) -> String,
    /// Where archives are downloaded before extraction (`/tmp`).
    pub tmp_dir: PathBuf,
    pub cancel: &'a AtomicBool,
    pub progress: &'a dyn Progress,
    /// Downloader's `SKIP_FREE_SPACE_CHECKS` (its PC launcher sets it).
    pub skip_free_space_checks: bool,
}

/// A database whose files were processed this run.
#[derive(Debug, Clone)]
pub struct InstalledDb {
    pub db_id: String,
    pub linux: Option<Json>,
}

/// The result of a run.
#[derive(Debug, Default, Clone)]
pub struct Report {
    /// Files downloaded or extracted and validated, or found valid.
    pub installed_files: Vec<String>,
    pub removed_files: Vec<String>,
    /// The cores among the files downloaded or extracted, undated.
    pub installed_cores: Vec<core_news::InstalledCore>,
    pub failed_files: Vec<String>,
    pub failed_dbs: Vec<String>,
    pub skipped_dbs: Vec<String>,
    /// Databases that installed something new.
    pub updated_dbs: Vec<String>,
    /// `(db, path)` not replaced because of `overwrite: false`.
    pub not_overwritten: Vec<(String, String)>,
    /// Partitions that would get full, with the bytes asked.
    pub full_partitions: Vec<(String, u64)>,
    pub unused_filter_terms: Vec<String>,
    /// A file with `reboot: true` (`MiSTer`, `menu.rbf`) was installed.
    pub needs_reboot: bool,
    pub store_saved: bool,
    pub installed_dbs: Vec<InstalledDb>,
    pub warnings: Vec<String>,
    pub cancelled: bool,
}

/// Why a run stopped before installing anything.
#[derive(Debug)]
pub enum RunError {
    /// No database could be fetched.
    Network(String),
    Store(store::StoreError),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Network(s) => write!(f, "Couldn't connect to the servers: {s}"),
            RunError::Store(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RunError {}

/// A fetched, validated database with its transfer fingerprint.
pub struct OpenedDb {
    pub db: Db,
    pub hash: String,
    pub size: i64,
    pub filter: String,
}

/// The suffix Downloader decides a transfer's format with
/// (`Path(source).suffix`).
fn suffix(source: &str) -> String {
    let name = source.rsplit('/').next().unwrap_or(source);
    match name.rfind('.') {
        Some(i) if i > 0 => name[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// Parses a transfer as JSON or zipped JSON according to its source's
/// suffix (a zipped one parsed while it is inflated).
pub fn load_transfer(source: &str, data: Vec<u8>) -> Result<Json, String> {
    match suffix(source).as_str() {
        ".json" => json::parse(&data).map_err(|e| e.to_string()),
        ".zip" => store::parse_single_member(io::Cursor::new(data), json::Keep::All)
            .map_err(|e| e.to_string()),
        s => Err(format!("File type \"{s}\" not supported: {source}")),
    }
}

/// Why a database could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenError {
    pub message: String,
    /// The transfer itself failed (network, missing file).
    pub transfer_failed: bool,
}

/// Fetches and validates the database of `section`.
pub fn open_db(env: &Env, section: &DbSection) -> Result<OpenedDb, OpenError> {
    let (data, t) =
        fetch::fetch_to_memory(env.fetcher, &section.db_url, env.cancel).map_err(|e| {
            OpenError {
                message: e.to_string(),
                transfer_failed: true,
            }
        })?;
    let invalid = |message: String| OpenError {
        message,
        transfer_failed: false,
    };
    let props = load_transfer(&section.db_url, data).map_err(invalid)?;
    let db = Db::from_json(props, &section.id).map_err(|e| invalid(e.0))?;
    let filter = super::config::effective_filter(env.config, section, db.default_filter.as_deref());
    Ok(OpenedDb {
        db,
        hash: t.md5,
        size: t.size as i64,
        filter,
    })
}

/// `can_skip_db`: only with `fastest` checking, the same transfer and
/// the same filter.
pub fn can_skip(checking: FileChecking, fp: &Map, hash: &str, size: i64, filter: &str) -> bool {
    checking == FileChecking::Fastest
        && fp
            .get("hash")
            .and_then(Json::as_str)
            .is_some_and(|h| h == hash && h != store::NO_HASH)
        && fp
            .get("size")
            .and_then(Json::as_i64)
            .is_some_and(|s| s == size && s != store::NO_SIZE)
        && fp.get("filter").and_then(Json::as_str) == Some(filter)
}

fn expected_external(fp: &Map) -> Option<Vec<String>> {
    fp.get(store::EXTERNAL_FINGERPRINTS_KEY)?.as_arr().map(|a| {
        a.iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    })
}

/// `can_skip` and the external drives still hold what the fingerprint
/// expects.
pub fn can_skip_with_externals(
    checking: FileChecking,
    fp: &Map,
    hash: &str,
    size: i64,
    filter: &str,
    available: &[String],
) -> bool {
    can_skip(checking, fp, hash, size, filter)
        && expected_external(fp).is_some_and(|e| store::fingerprints_covered(&e, available))
}

/// The files kept because of `overwrite: false` are still there.
pub fn not_overwritten_present(fp: &Map) -> bool {
    match fp.get(store::NOT_OVERWRITTEN).and_then(Json::as_arr) {
        Some(list) if !list.is_empty() => list
            .iter()
            .all(|p| p.as_str().is_some_and(|p| Path::new(p).is_file())),
        _ => true,
    }
}

/// Downloader's skip decision once the store is loaded.
pub fn can_skip_after_store_load(
    env: &Env,
    checking: FileChecking,
    fp: &Map,
    view: &View,
    opened: &OpenedDb,
    metadata_required: bool,
) -> bool {
    if !not_overwritten_present(fp) {
        return false;
    }
    if expected_external(fp).is_some() {
        return can_skip_with_externals(
            checking,
            fp,
            &opened.hash,
            opened.size,
            &opened.filter,
            &view.external_fragment_fingerprints(),
        );
    }
    if metadata_required || !can_skip(checking, fp, &opened.hash, opened.size, &opened.filter) {
        return false;
    }
    // a store that references a disconnected drive cannot be trusted
    view.externals()
        .iter()
        .all(|(d, _)| env.drives.iter().any(|c| c == d))
}

/// An ordered `path -> (package, databases)` queue of removals.
#[derive(Default)]
struct Removals {
    order: Vec<(PathPkg, Vec<String>)>,
    index: HashMap<String, usize>,
}

impl Removals {
    fn queue(&mut self, pkg: PathPkg, db_id: &str) {
        match self.index.get(&pkg.rel_path) {
            Some(&i) => {
                if !self.order[i].1.iter().any(|d| d == db_id) {
                    self.order[i].1.push(db_id.to_owned());
                }
            }
            None => {
                self.index.insert(pkg.rel_path.clone(), self.order.len());
                self.order.push((pkg, vec![db_id.to_owned()]));
            }
        }
    }
}

/// What the processing phase found and did, applied to the store at the
/// end (Downloader's installation box).
#[derive(Default)]
struct Outcome {
    installed_dbs: Vec<(String, i64, String, String, i64)>,
    linux: Vec<InstalledDb>,
    replicas: Vec<(String, String)>,
    failed_dbs: Vec<String>,
    skipped_dbs: Vec<String>,
    skipped_after_store_load: bool,
    removed_zips: Vec<(String, String)>,
    file_removals: Removals,
    dir_removals: Removals,
    /// Paths claimed this run (first claim wins).
    processed_files: HashSet<String>,
    /// Lowercased paths each database processed without a duplicate.
    non_duplicated: Vec<(String, String)>,
    duplicated: Vec<(String, String)>,
    /// Folders handled this run, by path and database.
    processed_folders: HashMap<String, Vec<String>>,
    installed: Vec<(String, PathPkg)>,
    downloaded: Vec<String>,
    /// The cores downloaded over an older file of the same name.
    replaced_cores: HashSet<String>,
    installed_folders: Vec<(String, PathPkg)>,
    installed_folders_set: HashSet<String>,
    removed_folders: Vec<(String, PathPkg)>,
    repeated: HashMap<String, HashSet<String>>,
    not_overwritten: HashMap<String, Vec<String>>,
    skipped_updated: Vec<(String, String)>,
    zip_summaries: Vec<(String, String, Fragment, Json)>,
    filtered_zip_data: Vec<(String, String, Map)>,
    failed_files: Vec<String>,
    failed_tangles: HashSet<String>,
    full_partitions: Vec<(String, u64)>,
    needs_reboot: bool,
    warnings: Vec<String>,
    cancelled: bool,
    /// For the percentage: files to transfer and done.
    planned: usize,
    done: usize,
}

impl Outcome {
    fn fail_db(&mut self, db_id: &str) {
        if !self.failed_dbs.iter().any(|d| d == db_id) {
            self.failed_dbs.push(db_id.to_owned());
        }
    }
}

/// The result of comparing one index (a database's or an archive's) with
/// the store and the card.
struct IndexResult {
    non_existing: Vec<PathPkg>,
    need_update: Vec<PathPkg>,
    created_folders: HashSet<String>,
    zip_data: filter::FilteredZipData,
    /// The index's files after the filter (for archive decisions).
    filtered_files: Map,
    filtered_folders: Map,
}

/// Why an index could not be processed.
enum IndexError {
    /// A partition would get full.
    Full(String),
    Other(String),
}

impl IndexError {
    fn message(self) -> String {
        match self {
            IndexError::Full(m) | IndexError::Other(m) => m,
        }
    }
}

/// One run.
struct Run<'e, 'a> {
    env: &'e Env<'a>,
    checking: FileChecking,
    out: Outcome,
    usage: TermUsage,
    reservation: Reservation<'a>,
    /// Where writes and removals really land (folder links).
    real: RealLocations,
}

fn is_file(p: &str) -> bool {
    Path::new(p).is_file()
}

fn is_dir(p: &str) -> bool {
    Path::new(p).is_dir()
}

fn folder_has_items(p: &str) -> bool {
    std::fs::read_dir(p)
        .map(|mut d| d.next().is_some())
        .unwrap_or(false)
}

impl<'e, 'a> Run<'e, 'a> {
    fn progress_item(&mut self, text: &str) {
        let pct = (self.out.done * 100)
            .checked_div(self.out.planned)
            .map_or(0, |p| p.min(100) as i32);
        self.env.progress.item(text, pct);
    }

    /// Queues the removal of a recorded file or folder the database no
    /// longer lists.
    ///
    /// Downloader bug fixed: recorded paths were removed unchecked, those
    /// of the external drives' stores too (any USB stick or share can
    /// carry one), so a store entry `linux/zImage_dtb` or
    /// `/media/fat/linux/linux.img` had the kernel or the Linux image
    /// deleted. A path the database could not install (absolute, `..`,
    /// `linux/`, another database's `MiSTer`...) is now never removed.
    fn queue_removal(&mut self, pkg: PathPkg, db_id: &str) {
        if pkg.drive.is_none() || db::validate_path(db_id, &pkg.rel_path).is_err() {
            self.out.warnings.push(format!(
                "Not removing \"{}\" of database {db_id}: invalid path.",
                pkg.rel_path
            ));
            return;
        }
        if pkg.is_folder {
            self.out.dir_removals.queue(pkg, db_id);
        } else {
            self.out.file_removals.queue(pkg, db_id);
        }
    }

    fn cancelled(&self) -> bool {
        self.env.cancel.load(Ordering::Relaxed)
    }

    /// Compares an index with the store and the card, reserves space and
    /// creates folders (Downloader's index processing).
    #[allow(clippy::too_many_arguments)]
    fn process_index(
        &mut self,
        db: &Db,
        filter_text: &str,
        files: Map,
        folders: Map,
        view: &View,
    ) -> Result<IndexResult, IndexError> {
        let config = self.env.config;
        let db_id = db.db_id.clone();
        let mut files = files;
        let mut folders = folders;
        let compiled = Filter::compile(
            filter_text,
            &db.tag_dictionary,
            &files,
            &folders,
            &mut self.usage,
        )
        .map_err(|e| {
            IndexError::Other(format!(
                "Wrong custom download filter on database {db_id}. Part '{}' is invalid.",
                e.0
            ))
        })?;
        let zip_data = filter::apply(&compiled, &mut files, &mut folders);

        let env = self.env;
        let is_dir_fn = |p: &str| is_dir(p);
        let mut tp = TargetPaths::new(config, &env.drives, &is_dir_fn);
        let mut present_files = Vec::with_capacity(files.len());
        for (p, d) in files.iter() {
            let (pkg, err) = tp.package(p, d.clone(), false);
            if let Some(e) = err {
                self.out.warnings.push(e.0);
            }
            present_files.push(pkg);
        }
        let present_set: HashSet<&str> =
            present_files.iter().map(|p| p.rel_path.as_str()).collect();
        let mut removed = Vec::new();
        for (p, d) in view.all("files") {
            if !present_set.contains(p) {
                removed.push(tp.package(p, d.clone(), false).0);
            }
        }
        drop(present_set);
        for pkg in removed {
            self.queue_removal(pkg, &db_id);
        }
        // Downloader bug fixed: a file already on the card with the right
        // hash was recorded without its path being validated, so a later
        // version of the database could have it removed (see
        // `queue_removal`)
        present_files.retain(|pkg| match db::validate_path(&db_id, &pkg.rel_path) {
            Ok(_) => true,
            Err(e) => {
                self.out.warnings.push(e.0);
                false
            }
        });
        let mut present_folders = Vec::with_capacity(folders.len());
        for (p, d) in folders.iter() {
            let (pkg, err) = tp.package(p, d.clone(), true);
            if let Some(e) = err {
                self.out.warnings.push(e.0);
            }
            present_folders.push(pkg);
        }
        let folder_set: HashSet<&str> = present_folders
            .iter()
            .map(|p| p.rel_path.as_str())
            .collect();
        let mut removed = Vec::new();
        for (p, d) in view.all("folders") {
            if !folder_set.contains(p) {
                removed.push(tp.package(p, d.clone(), true).0);
            }
        }
        drop(folder_set);
        for pkg in removed {
            self.queue_removal(pkg, &db_id);
        }

        // the first database to claim a path owns it
        let mut non_dup = Vec::with_capacity(present_files.len());
        for pkg in present_files {
            if self.out.processed_files.insert(pkg.rel_path.clone()) {
                self.out
                    .non_duplicated
                    .push((db_id.clone(), pkg.rel_path.to_lowercase()));
                non_dup.push(pkg);
            } else {
                self.out
                    .duplicated
                    .push((db_id.clone(), pkg.rel_path.clone()));
            }
        }

        let mut non_existing = Vec::new();
        let mut need_update = Vec::new();
        let mut present_validated = Vec::new();
        let mut already = Vec::new();
        for pkg in non_dup {
            if !is_file(&pkg.full_path()) {
                non_existing.push(pkg);
            } else if view.invalid_hash(&pkg) {
                // hashed only when the store does not vouch for it
                let fs_hash = fetch::md5_file(Path::new(&pkg.full_path()));
                if fs_hash.as_deref() == Some(pkg.hash()) {
                    present_validated.push(pkg);
                } else if pkg.desc.get("overwrite") == Some(&Json::Bool(false)) {
                    self.out
                        .not_overwritten
                        .entry(db_id.clone())
                        .or_default()
                        .push(pkg.full_path());
                    self.out
                        .skipped_updated
                        .push((db_id.clone(), pkg.rel_path.clone()));
                } else {
                    need_update.push(pkg);
                }
            } else {
                already.push(pkg);
            }
        }
        if self.checking == FileChecking::VerifyIntegrity {
            for pkg in already {
                if fetch::md5_file(Path::new(&pkg.full_path())).as_deref() != Some(pkg.hash()) {
                    need_update.push(pkg);
                }
            }
        }

        if !non_existing.is_empty() || !need_update.is_empty() {
            let all: Vec<&PathPkg> = non_existing.iter().chain(need_update.iter()).collect();
            if let Err(full) = self.reservation.reserve(&all) {
                for (p, s) in &full {
                    self.out
                        .warnings
                        .push(format!("Partition {p} would get full!"));
                    self.out.full_partitions.push((p.clone(), *s));
                }
                self.out
                    .failed_files
                    .extend(all.iter().map(|p| p.rel_path.clone()));
                return Err(IndexError::Full(format!(
                    "Could not allocate space for {} files.",
                    all.len()
                )));
            }
        }

        // a file on several external drives keeps its other copies
        let repeated = self.out.repeated.entry(db_id.clone()).or_default();
        for pkg in non_existing
            .iter()
            .chain(need_update.iter())
            .chain(present_validated.iter())
        {
            if !pkg.is_pext_external() {
                continue;
            }
            for (_, drive) in view.other_drives_for_file(&pkg.rel_path, pkg.drive.as_deref()) {
                if is_file(&format!("{drive}/{}", pkg.rel_path)) {
                    repeated.insert(pkg.rel_path.clone());
                }
            }
        }
        for pkg in present_validated {
            self.out.installed.push((db_id.clone(), pkg));
        }

        let created_folders = self
            .create_folders(&db_id, present_folders, &folders, view)
            .map_err(IndexError::Other)?;
        Ok(IndexResult {
            non_existing,
            need_update,
            created_folders,
            zip_data,
            filtered_files: files,
            filtered_folders: folders,
        })
    }

    /// Creates the index's folders (pext parents on each drive used below
    /// them) and notes recorded copies on other drives to remove.
    fn create_folders(
        &mut self,
        db_id: &str,
        pkgs: Vec<PathPkg>,
        db_folders: &Map,
        view: &View,
    ) -> Result<HashSet<String>, String> {
        let mut created = HashSet::new();
        if pkgs.is_empty() {
            return Ok(created);
        }
        // Downloader bug fixed: an invalid folder was reported, then created
        // and recorded anyway (and later removed when empty)
        let mut sorted: Vec<PathPkg> = pkgs
            .into_iter()
            .filter(|p| match db::validate_path(db_id, &p.rel_path) {
                Ok(_) => true,
                Err(e) => {
                    self.out.warnings.push(e.0);
                    false
                }
            })
            .collect();
        sorted.sort_by_key(|p| p.rel_path.len());
        let mut processing: Vec<PathPkg> = Vec::new();
        let mut parents: HashMap<String, PathPkg> = HashMap::new();
        let mut parent_drives: HashMap<String, HashSet<String>> = HashMap::new();
        for pkg in sorted {
            if pkg.is_pext_parent() {
                parents.insert(pkg.rel_path.clone(), pkg);
                continue;
            }
            let pext = pkg.pext.clone();
            processing.push(pkg);
            let Some(pext) = pext else { continue };
            let drive = processing.last().and_then(|p| p.drive.clone());
            // Downloader tests the drive against the set's keys (parent
            // paths), so the same parent is added once per drive
            if !parents.contains_key(&pext.parent)
                || drive
                    .as_ref()
                    .is_some_and(|d| parent_drives.contains_key(d))
            {
                continue;
            }
            parent_drives
                .entry(pext.parent.clone())
                .or_default()
                .insert(drive.clone().unwrap_or_else(|| pext.parent.clone()));
            let mut parent = parents[&pext.parent].clone();
            parent.drive = drive;
            if let Some(pp) = parent.pext.as_mut() {
                pp.kind = pext.kind;
                pp.drive = pext.drive.clone();
                pp.parent = String::new();
            }
            processing.push(parent);
        }
        for pkg in &processing {
            for (is_external, other) in
                view.other_drives_for_folder(&pkg.rel_path, pkg.drive.as_deref())
            {
                if is_dir(&format!("{other}/{}", pkg.rel_path)) {
                    continue;
                }
                let mut removed = pkg.clone();
                removed.drive = Some(other.clone());
                if is_external {
                    if removed.pext.is_none() {
                        if let Some(m) = removed.desc.as_obj_mut() {
                            m.insert("path", Json::from("pext"));
                        }
                        removed.kind = super::paths::Kind::Pext;
                        removed.pext = Some(super::paths::Pext {
                            kind: PextKind::Standard,
                            parent: String::new(),
                            drive: other.clone(),
                            other_drives: Vec::new(),
                            is_subfolder: false,
                        });
                    }
                    if let Some(p) = removed.pext.as_mut() {
                        p.drive = other.clone();
                        p.kind = PextKind::External;
                    }
                } else if let Some(p) = removed.pext.as_mut() {
                    p.kind = PextKind::Standard;
                    p.drive = other.clone();
                }
                self.out.removed_folders.push((db_id.to_owned(), removed));
            }
        }
        // folders not handled yet by any database are created
        let mut new_folders = Vec::new();
        for pkg in &processing {
            match self.out.processed_folders.get_mut(&pkg.rel_path) {
                Some(dbs) => {
                    if !dbs.iter().any(|d| d == db_id) {
                        dbs.push(db_id.to_owned());
                    } else if let Some((_, first)) = self
                        .out
                        .installed_folders
                        .iter_mut()
                        .find(|(d, p)| d == db_id && p.rel_path == pkg.rel_path)
                        && let (Some(f), Some(n)) = (first.desc.as_obj_mut(), pkg.desc.as_obj())
                    {
                        // the same database lists the folder again (an
                        // archive and its own index): Downloader merges
                        // the descriptions into the first one
                        for (k, v) in n.iter() {
                            f.insert(k, v.clone());
                        }
                    }
                }
                None => {
                    self.out
                        .processed_folders
                        .insert(pkg.rel_path.clone(), vec![db_id.to_owned()]);
                    new_folders.push(pkg.full_path());
                }
            }
        }
        new_folders.sort_by_key(String::len);
        let mut errors = Vec::new();
        // neither created nor recorded: a folder whose real location
        // leaves what a database may install (see `RealLocations`)
        let mut refused: HashSet<String> = HashSet::new();
        for f in new_folders {
            if !self.real.allows(&f, Op::Write) {
                refused.insert(f);
                continue;
            }
            match std::fs::create_dir_all(&f) {
                Ok(()) => {
                    created.insert(f);
                }
                Err(_) => errors.push(f),
            }
        }
        for pkg in processing {
            if db_folders.contains_key(&pkg.rel_path)
                && (refused.is_empty() || !refused.contains(&pkg.full_path()))
            {
                self.out.installed_folders_set.insert(pkg.rel_path.clone());
                self.out.installed_folders.push((db_id.to_owned(), pkg));
            }
        }
        if !errors.is_empty() {
            return Err(format!("Could not create {} folders.", errors.len()));
        }
        Ok(created)
    }

    /// Downloads one file to its temporary name, checks it and moves it
    /// into place; retried `downloader_retries` times.
    fn fetch_file(
        &mut self,
        db_id: &str,
        pkg: PathPkg,
        exists: bool,
        base_files_url: &str,
        created: &HashSet<String>,
    ) {
        let url = match pkg.desc.str_of("url") {
            Some(u) => Some(u.to_owned()),
            None => db::calculate_url(base_files_url, &pkg.rel_path),
        };
        if let Err(e) = db::check_file(&pkg.rel_path, &pkg.desc, db_id, url.as_deref()) {
            self.out.warnings.push(e.0);
            self.out.done += 1;
            return;
        }
        let url = url.expect("checked");
        // the temporary and backup files are next to it: one check
        if !self.real.allows(&pkg.full_path(), Op::Write) {
            self.out.done += 1;
            return;
        }
        if !pkg.parent().is_empty()
            && let Some(d) = &pkg.drive
        {
            let parent = format!("{d}/{}", pkg.parent());
            if !created.contains(&parent) {
                let _ = std::fs::create_dir_all(&parent);
            }
        }
        self.progress_item(&pkg.rel_path);
        let target = pkg.full_path();
        let temp = pkg.temp_path();
        let size = pkg
            .desc
            .get("size")
            .and_then(Json::as_i64)
            .map(|s| s as u64);
        let mut tries = self.env.config.downloader_retries.max(1);
        let result = loop {
            if self.cancelled() {
                self.out.cancelled = true;
                break Err(FetchError::Cancelled);
            }
            let r = fetch::download_to(
                self.env.fetcher,
                &url,
                Path::new(&temp),
                Some(pkg.hash()),
                size,
                self.env.cancel,
                &mut |_| {},
            )
            .and_then(|_| {
                if pkg.desc.is_true("reboot") {
                    // before Main's executable is replaced, not once the
                    // whole update ended: nothing may load a core from now
                    self.env.progress.reboot_needed();
                }
                finalize_install(&temp, &target, pkg.backup_path().as_deref())
                    .map_err(FetchError::Io)
            });
            tries -= 1;
            match r {
                Ok(()) => break Ok(()),
                Err(FetchError::Cancelled) => break Err(FetchError::Cancelled),
                Err(e) if tries <= 0 => break Err(e),
                Err(_) => continue,
            }
        };
        self.out.done += 1;
        match result {
            Ok(()) => {
                self.out.downloaded.push(pkg.rel_path.clone());
                if exists && core_news::is_core(&pkg.rel_path) {
                    self.out.replaced_cores.insert(pkg.rel_path.clone());
                }
                self.out.installed.push((db_id.to_owned(), pkg));
            }
            Err(e) => {
                self.out.warnings.push(format!("{}: {e}", pkg.rel_path));
                self.fail_file(&pkg, exists);
            }
        }
    }

    fn fail_file(&mut self, pkg: &PathPkg, exists: bool) {
        self.out.failed_files.push(pkg.rel_path.clone());
        if let Some(t) = pkg.desc.get("tangle").and_then(Json::as_arr) {
            for t in t.iter().filter_map(Json::as_str) {
                self.out.failed_tangles.insert(t.to_lowercase());
            }
        }
        recover_from_backup_or_tmp(pkg, exists);
    }

    /// Processes one database (archives, then its own index).
    fn process_db(&mut self, store: &LocalStore, opened: &OpenedDb) {
        let db = &opened.db;
        let db_id = db.db_id.clone();
        let view = store.view(&db_id);
        let stored_zips: Vec<String> = view
            .store
            .get("zips")
            .and_then(Json::as_obj)
            .map(|z| z.keys().map(str::to_owned).collect())
            .unwrap_or_default();
        for z in stored_zips {
            if !db.zips.contains_key(&z) {
                self.out.removed_zips.push((db_id.clone(), z));
            }
        }
        self.out.installed_dbs.push((
            db_id.clone(),
            db.timestamp,
            opened.filter.clone(),
            opened.hash.clone(),
            opened.size,
        ));
        self.out.linux.push(InstalledDb {
            db_id: db_id.clone(),
            linux: db.linux.clone(),
        });
        if let Some(r) = &db.store_replica {
            if replica_allowed(&db_id, &self.env.config.base_path, r) {
                if self.real.allows(r, Op::Write) {
                    self.out.replicas.push((db_id.clone(), r.clone()));
                }
            } else {
                self.out.warnings.push(format!(
                    "Ignoring store_replica \"{r}\" of database {db_id}: invalid path."
                ));
            }
        }

        let mut zip_files: HashSet<String> = HashSet::new();
        let mut zip_folders: HashSet<String> = HashSet::new();
        if !db.zips.is_empty() {
            let summaries = view.zip_summaries();
            for (zip_id, desc) in db.zips.iter() {
                if self.cancelled() {
                    self.out.cancelled = true;
                    break;
                }
                let mut desc = desc.clone();
                if let Err(e) = db::check_zip_description(&mut desc, &db_id, zip_id) {
                    self.out.warnings.push(e.0);
                    continue;
                }
                match self.process_zip(store, opened, zip_id, desc, summaries.get(zip_id)) {
                    ZipEnd::Done(f, d) => {
                        zip_files.extend(f);
                        zip_folders.extend(d);
                    }
                    ZipEnd::Failed => {}
                    ZipEnd::Full => return,
                }
            }
        }
        if self.cancelled() {
            self.out.cancelled = true;
        }
        let view = if db.zips.is_empty() {
            view
        } else {
            view.with(Sel::Except(&zip_files, &zip_folders))
        };
        self.env.progress.step(&db_id);
        match self.process_index(
            db,
            &opened.filter,
            db.files.clone(),
            db.folders.clone(),
            &view,
        ) {
            Ok(r) => {
                self.out.planned += r.non_existing.len() + r.need_update.len();
                for pkg in r.non_existing {
                    self.fetch_file(&db_id, pkg, false, &db.base_files_url, &r.created_folders);
                }
                for pkg in r.need_update {
                    self.fetch_file(&db_id, pkg, true, &db.base_files_url, &r.created_folders);
                }
            }
            Err(e) => {
                self.out.warnings.push(e.message());
                self.out.fail_db(&db_id);
            }
        }
    }

    /// Processes one archive: its summary, its entries, then fetches or
    /// extracts what is missing.
    fn process_zip(
        &mut self,
        store: &LocalStore,
        opened: &OpenedDb,
        zip_id: &str,
        desc: Json,
        stored: Option<&(Map, Map, String)>,
    ) -> ZipEnd {
        let db = &opened.db;
        let db_id = db.db_id.as_str();
        let mut base_files_url = desc
            .str_of("base_files_url")
            .unwrap_or(&db.base_files_url)
            .to_owned();
        let (files, folders, has_new) = if let Some(sf) = desc.get("summary_file") {
            let wanted_hash = sf.str_of("hash").unwrap_or("");
            match stored {
                Some((f, d, h)) if h == wanted_hash && h != store::NO_HASH_IN_STORE => {
                    (f.clone(), d.clone(), false)
                }
                _ => {
                    let url = sf.str_of("url").unwrap_or("").to_owned();
                    match self.fetch_summary(&url, sf, db_id, zip_id) {
                        Ok((f, d, url_base)) => {
                            if let Some(b) = url_base {
                                base_files_url = b;
                            }
                            (f, d, true)
                        }
                        Err(e) => {
                            self.out.warnings.push(e);
                            self.out.failed_files.push(url);
                            match stored {
                                Some((f, d, _)) => (f.clone(), d.clone(), false),
                                None => return ZipEnd::Failed,
                            }
                        }
                    }
                }
            }
        } else {
            let summary = desc
                .get("internal_summary")
                .and_then(Json::as_obj)
                .expect("checked");
            if let Some(b) = summary.get("base_files_url").and_then(Json::as_str) {
                base_files_url = b.to_owned();
            }
            let f = summary
                .get("files")
                .and_then(Json::as_obj)
                .cloned()
                .unwrap_or_default();
            let d = summary
                .get("folders")
                .and_then(Json::as_obj)
                .cloned()
                .unwrap_or_default();
            (f, d, true)
        };
        let (mut files, mut folders) = (files, folders);
        fix_zip_entries(&desc, &mut files, &mut folders);
        let unfiltered_files: HashSet<String> = files.keys().map(str::to_owned).collect();
        let unfiltered_folders: HashSet<String> = folders.keys().map(str::to_owned).collect();
        let base_view = store.view(db_id);
        let view = base_view.with(Sel::Only(&unfiltered_files, &unfiltered_folders));
        let r = match self.process_index(db, &opened.filter, files, folders, &view) {
            Ok(r) => r,
            Err(IndexError::Full(e)) => {
                self.out.warnings.push(e);
                return ZipEnd::Full;
            }
            Err(IndexError::Other(e)) => {
                self.out.warnings.push(e);
                return ZipEnd::Failed;
            }
        };
        // filtered entries of this archive
        let mut fzd = Map::new();
        let (zf, zd) = r
            .zip_data
            .iter()
            .find(|(id, _, _)| id == zip_id)
            .map(|(_, f, d)| (f.clone(), d.clone()))
            .unwrap_or_default();
        fzd.insert("files", Json::Obj(zf.clone()));
        fzd.insert("folders", Json::Obj(zd));
        self.out
            .filtered_zip_data
            .push((db_id.to_owned(), zip_id.to_owned(), fzd));

        let to_install: usize = r.non_existing.len() + r.need_update.len();
        self.out.planned += to_install;
        let total_size: i64 = r
            .non_existing
            .iter()
            .chain(r.need_update.iter())
            .map(PathPkg::size)
            .sum();
        let single = desc.str_of("kind") == Some("extract_single_files");
        let few_files = r.filtered_files.len() < self.env.config.zip_file_count_threshold;
        let small =
            (total_size as u64) < 1000 * 1000 * self.env.config.zip_accumulated_mb_threshold;
        if !single && few_files && small {
            for pkg in r.non_existing.clone() {
                self.fetch_file(db_id, pkg, false, &base_files_url, &r.created_folders);
            }
            for pkg in r.need_update.clone() {
                self.fetch_file(db_id, pkg, true, &base_files_url, &r.created_folders);
            }
        } else if to_install > 0 {
            self.extract_archive(db_id, zip_id, &desc, &r, &zf, &base_files_url);
        }

        let fragment = self.fragment_of(&desc, &r);
        if has_new {
            self.out.zip_summaries.push((
                db_id.to_owned(),
                zip_id.to_owned(),
                fragment,
                desc.clone(),
            ));
        }
        ZipEnd::Done(
            r.filtered_files.keys().map(str::to_owned).collect(),
            r.filtered_folders.keys().map(str::to_owned).collect(),
        )
    }

    /// Downloads an archive summary; returns its files, folders and own
    /// `base_files_url`.
    fn fetch_summary(
        &mut self,
        url: &str,
        info: &Json,
        db_id: &str,
        zip_id: &str,
    ) -> Result<(Map, Map, Option<String>), String> {
        let (data, t) = fetch::fetch_public_to_memory(self.env.fetcher, url, self.env.cancel)
            .map_err(|e| e.to_string())?;
        if info
            .str_of("hash")
            .is_some_and(|h| !h.eq_ignore_ascii_case(&t.md5))
        {
            return Err(format!(
                "Bad hash on {url} ({} != {})",
                info.str_of("hash").unwrap_or(""),
                t.md5
            ));
        }
        if info
            .get("size")
            .and_then(Json::as_i64)
            .is_some_and(|s| s != t.size as i64)
        {
            return Err(format!("Bad size on {url}"));
        }
        let mut summary = match load_transfer(url, data)? {
            Json::Obj(m) => m,
            _ => {
                return Err(format!(
                    "Invalid zip summary \"{zip_id}\" for database: {db_id}."
                ));
            }
        };
        db::check_zip_summary(&mut summary, db_id, zip_id).map_err(|e| e.0)?;
        let version = summary.get("v").and_then(Json::as_i64).unwrap_or(0);
        let mut files = summary
            .get("files")
            .and_then(Json::as_obj)
            .cloned()
            .unwrap_or_default();
        let mut folders = summary
            .get("folders")
            .and_then(Json::as_obj)
            .cloned()
            .unwrap_or_default();
        if version == 0 {
            for m in [&mut files, &mut folders] {
                let old: Vec<String> = m
                    .keys()
                    .filter(|k| k.starts_with('|'))
                    .map(str::to_owned)
                    .collect();
                for k in old {
                    let mut d = m.remove(&k).expect("listed");
                    if let Some(o) = d.as_obj_mut() {
                        o.insert("path", Json::from("pext"));
                    }
                    m.insert(k[1..].to_owned(), d);
                }
            }
        } else if version != db::LATEST_SUPPORTED_VERSION {
            return Err(format!(
                "Database \"{db_id}\" version {version} requires a newer Downloader (current one supports up to v{}).",
                db::LATEST_SUPPORTED_VERSION
            ));
        }
        let base = summary
            .get("base_files_url")
            .and_then(Json::as_str)
            .map(str::to_owned);
        Ok((files, folders, base))
    }

    /// Where an archive's entries are recorded (SD card or a drive).
    fn fragment_of(&self, desc: &Json, r: &IndexResult) -> Fragment {
        let mut fragment = Fragment::default();
        let (path, pdesc) = if let Some(t) = desc.str_of("target_folder_path") {
            (Some(t.to_owned()), desc.clone())
        } else if let Some(p) = desc.str_of("path") {
            (Some(p.to_owned()), desc.clone())
        } else if let Some(s) = desc.get("internal_summary").and_then(Json::as_obj) {
            let first = s
                .get("files")
                .and_then(Json::as_obj)
                .filter(|m| !m.is_empty())
                .or_else(|| s.get("folders").and_then(Json::as_obj))
                .and_then(|m| m.iter().next().map(|(k, v)| (k.to_owned(), v.clone())));
            match first {
                Some((k, v)) => (Some(k), v),
                None => (None, Json::Null),
            }
        } else {
            let source = if r.filtered_files.is_empty() {
                &r.filtered_folders
            } else {
                &r.filtered_files
            };
            match source.iter().next() {
                Some((k, v)) => (Some(k.to_owned()), v.clone()),
                None => (None, Json::Null),
            }
        };
        let Some(path) = path else { return fragment };
        let is_dir_fn = |p: &str| is_dir(p);
        let mut tp = TargetPaths::new(self.env.config, &self.env.drives, &is_dir_fn);
        let (pkg, _) = tp.package(&path, pdesc, true);
        if pkg.is_pext_external() {
            let drive = pkg.pext.as_ref().expect("pext").drive.clone();
            fragment
                .external
                .push((drive, r.filtered_files.clone(), r.filtered_folders.clone()));
        } else {
            fragment.base_files = r.filtered_files.clone();
            fragment.base_folders = r.filtered_folders.clone();
        }
        fragment
    }

    /// Extracts what is missing from an archive; files the archive does
    /// not give right are fetched one by one when they have a URL.
    fn extract_archive(
        &mut self,
        db_id: &str,
        zip_id: &str,
        desc: &Json,
        r: &IndexResult,
        filtered_files: &Map,
        base_files_url: &str,
    ) {
        let pkgs: Vec<PathPkg> = r
            .non_existing
            .iter()
            .chain(r.need_update.iter())
            .cloned()
            .collect();
        for p in &pkgs {
            if let Err(e) = db::check_file_no_url(&p.rel_path, &p.desc, db_id) {
                self.out.warnings.push(e.0);
                return;
            }
        }
        // the temporary and backup files are next to each file
        let mut pkgs = pkgs;
        let before = pkgs.len();
        pkgs.retain(|p| self.real.allows(&p.full_path(), Op::Write));
        self.out.done += before - pkgs.len();
        let action = desc.str_of("description").unwrap_or(zip_id).to_owned();
        self.env.progress.step(&action);
        let all_kind = desc.str_of("kind") == Some("extract_all_contents");
        let target = if all_kind {
            let Some(t) = desc.str_of("target_folder_path") else {
                self.out.warnings.push(
                    "extract_all_contents zip requires string \"target_folder_path\".".to_owned(),
                );
                return;
            };
            let is_dir_fn = |p: &str| is_dir(p);
            let mut tp = TargetPaths::new(self.env.config, &self.env.drives, &is_dir_fn);
            Some(tp.package(t, desc.clone(), true).0)
        } else {
            None
        };
        let contents = desc.get("contents_file").cloned().unwrap_or(Json::Null);
        let url = contents.str_of("url").unwrap_or("").to_owned();
        let archive_path = self.env.tmp_dir.join(format!(
            "misterstation-{}-{}.zip",
            std::process::id(),
            sanitize_name(zip_id)
        ));
        let transfer = fetch::download_to(
            self.env.fetcher,
            &url,
            &archive_path,
            contents.str_of("hash"),
            contents
                .get("size")
                .and_then(Json::as_i64)
                .map(|s| s as u64),
            self.env.cancel,
            &mut |_| {},
        );
        if let Err(e) = transfer {
            if matches!(e, FetchError::Cancelled) {
                self.out.cancelled = true;
            }
            self.out
                .warnings
                .push(format!("{}: {e}", redact::url(&url)));
            self.out.failed_files.push(url);
            for p in &pkgs {
                self.out.failed_files.push(p.rel_path.clone());
            }
            self.out.done += pkgs.len();
            return;
        }
        let total = r.filtered_files.len();
        let extract_all = all_kind && pkgs.len() as f64 > 0.7 * total as f64;
        let target_rel = target
            .as_ref()
            .map(|t| format!("{}/", t.rel_path.trim_end_matches('/')));
        // Downloader bug fixed: every member of an `extract_all_contents`
        // archive was extracted, also those its summary does not list, so
        // the archive could write files its database may not install
        // (`Scripts/update.sh` from a third-party archive into `Scripts`).
        // Only the summary's valid files come out now; for a well-formed
        // archive that is all of them.
        let mut listed: HashSet<&str> = HashSet::new();
        for (p, d) in r.filtered_files.iter().chain(filtered_files.iter()) {
            if db::validate_path(db_id, p).is_ok() {
                listed.insert(p);
                // a member named by its entry, relative to the target
                if let Some(at) = d.str_of("zip_path") {
                    listed.insert(at);
                }
            }
        }
        let mut members: HashMap<String, usize> = HashMap::new();
        let mut install: Vec<(usize, String, Option<String>)> = Vec::new();
        let result = (|| -> io::Result<Vec<bool>> {
            let mut archive =
                zip::Archive::open(std::fs::File::open(&archive_path)?, zip::Options::PYTHON)?;
            for (i, e) in archive.entries.iter().enumerate() {
                members.entry(e.name.clone()).or_insert(i);
            }
            let mut extracted = vec![false; pkgs.len()];
            if extract_all {
                let root = target.as_ref().expect("all kind").full_path();
                let prefix = desc
                    .str_of("target_folder_path")
                    .and_then(|t| db::check_target_folder(db_id, t))
                    .filter(|f| !f.is_empty())
                    .map(|f| format!("{f}/"))
                    .unwrap_or_default();
                for i in 0..archive.entries.len() {
                    let e = archive.entries[i].clone();
                    let Some(rel) = zip::sanitize_member_path(&e.name) else {
                        continue;
                    };
                    let dest = format!("{root}/{rel}");
                    if e.is_dir() {
                        if self.real.allows(&dest, Op::Write) {
                            std::fs::create_dir_all(&dest)?;
                        }
                        continue;
                    }
                    let full = format!("{prefix}{rel}");
                    if !(listed.contains(full.as_str()) || listed.contains(rel.as_str()))
                        || db::validate_path(db_id, &full).is_err()
                        || !self.real.allows(&dest, Op::Write)
                    {
                        continue;
                    }
                    write_member(&mut archive, i, Path::new(&dest), self.env.cancel)?;
                }
                for (k, p) in pkgs.iter().enumerate() {
                    extracted[k] = is_file(&p.full_path());
                    install.push((k, p.full_path(), p.backup_path()));
                }
            } else {
                for (k, p) in pkgs.iter().enumerate() {
                    let member = match (p.desc.str_of("zip_path"), &target_rel) {
                        (Some(zp), _) => zp.to_owned(),
                        (None, Some(t)) if all_kind => p
                            .rel_path
                            .strip_prefix(t.as_str())
                            .unwrap_or(&p.rel_path)
                            .to_owned(),
                        _ => p.rel_path.clone(),
                    };
                    let dest = p.temp_path();
                    install.push((k, dest.clone(), p.backup_path()));
                    if let Some(&i) = members.get(&member) {
                        if self.env.cancel.load(Ordering::Relaxed) {
                            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
                        }
                        write_member(&mut archive, i, Path::new(&dest), self.env.cancel)?;
                        extracted[k] = is_file(&dest);
                    }
                }
            }
            Ok(extracted)
        })();
        let _ = std::fs::remove_file(&archive_path);
        let extracted = match result {
            Ok(x) => x,
            Err(e) => {
                if e.kind() == io::ErrorKind::Interrupted {
                    self.out.cancelled = true;
                }
                self.out.warnings.push(format!("Cannot unzip '{url}': {e}"));
                self.out
                    .failed_files
                    .extend(pkgs.iter().map(|p| p.rel_path.clone()));
                self.out.done += pkgs.len();
                return;
            }
        };
        if extract_all {
            // what the filter excluded came out too: removed again
            for (p, d) in filtered_files.iter() {
                let pkg = PathPkg {
                    rel_path: p.to_owned(),
                    drive: Some(self.env.config.base_path.clone()),
                    desc: d.clone(),
                    is_folder: false,
                    kind: super::paths::Kind::Standard,
                    pext: None,
                };
                self.queue_removal(pkg, db_id);
            }
            if let Some((_, _, d)) = r.zip_data.iter().find(|(id, _, _)| id == zip_id) {
                for (p, desc) in d.iter() {
                    let pkg = PathPkg {
                        rel_path: p.to_owned(),
                        drive: Some(self.env.config.base_path.clone()),
                        desc: desc.clone(),
                        is_folder: true,
                        kind: super::paths::Kind::Standard,
                        pext: None,
                    };
                    self.queue_removal(pkg, db_id);
                }
            }
        }
        let mut invalid: Vec<PathPkg> = Vec::new();
        for (k, pkg) in pkgs.into_iter().enumerate() {
            self.out.done += 1;
            let (_, path, backup) = &install[k];
            self.out.downloaded.push(pkg.rel_path.clone());
            if !extracted[k] {
                invalid.push(pkg);
                continue;
            }
            if fetch::md5_file(Path::new(path)).as_deref() == Some(pkg.hash()) {
                let target = pkg.full_path();
                if pkg.desc.is_true("reboot") {
                    // see `fetch_file`
                    self.env.progress.reboot_needed();
                }
                if *path == target || finalize_install(path, &target, backup.as_deref()).is_ok() {
                    self.out.installed.push((db_id.to_owned(), pkg));
                    continue;
                }
            } else if *path != pkg.full_path() {
                let _ = std::fs::remove_file(path);
            }
            invalid.push(pkg);
        }
        let base = base_files_url.trim();
        for pkg in invalid {
            if !base.is_empty() || pkg.desc.get("url").is_some() {
                self.out.planned += 1;
                self.fetch_file(db_id, pkg, false, base, &r.created_folders);
            } else {
                self.out.failed_files.push(pkg.rel_path.clone());
            }
        }
    }
}

/// How an archive's processing ended.
enum ZipEnd {
    /// Its (filtered) file and folder paths.
    Done(Vec<String>, Vec<String>),
    Failed,
    /// A partition would get full: the database stops.
    Full,
}

/// Archive entries: an `extract_all_contents` archive's entries are pext
/// exactly when the archive is.
fn fix_zip_entries(desc: &Json, files: &mut Map, folders: &mut Map) {
    if desc.str_of("kind") != Some("extract_all_contents") {
        return;
    }
    let pext = desc.str_of("path") == Some("pext");
    for m in [files, folders] {
        for (_, d) in m.iter_mut() {
            let Some(o) = d.as_obj_mut() else { continue };
            if pext {
                if o.get("path").and_then(Json::as_str) != Some("pext") {
                    o.insert("path", Json::from("pext"));
                }
            } else if o.get("path").and_then(Json::as_str) == Some("pext") {
                o.remove("path");
            }
        }
    }
}

/// Whether a database's `store_replica` (an absolute path, lowercased) may
/// be written: a path on the SD card (`base_path`) the database could
/// install a file at.
///
/// Downloader bug fixed: a copy of the store was written to any absolute
/// path the database named, so it could overwrite any file with JSON
/// (`/media/fat/linux/zimage_dtb` on the case-insensitive card: the
/// kernel).
fn replica_allowed(db_id: &str, base_path: &str, replica: &str) -> bool {
    let base = base_path.to_lowercase();
    replica
        .strip_prefix(base.as_str())
        .and_then(|p| p.strip_prefix('/'))
        .is_some_and(|rel| db::validate_path(db_id, rel).is_ok())
}

fn sanitize_name(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Extracts member `i` to `dest` (parents created; synced; a link planted
/// at `dest` replaced, never followed; a cancelled or failed member's
/// partial file removed and `dest` left as it was).
fn write_member(
    archive: &mut zip::Archive<std::fs::File>,
    i: usize,
    dest: &Path,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut buf = vec![0u8; fetch::CHUNK];
    archive.extract_to(i, dest, &mut buf, Some(cancel), true)
}

/// Moves a verified download into place, copying the replaced file to
/// `backup` first.
///
/// Downloader bug fixed: the replaced file was read through a link at its
/// path, so on a drive with links (ext4, NTFS, CIFS) a link planted there
/// had the file it points to copied to `backup`. Only a regular file is
/// backed up; a link is replaced like any file.
fn finalize_install(temp: &str, target: &str, backup: Option<&str>) -> io::Result<()> {
    if temp == target {
        return Ok(());
    }
    if let Some(b) = backup
        && std::fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_file())
    {
        copy_synced(target, b)?;
    }
    if let Some(parent) = Path::new(target).parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(temp, target)
}

/// Copies the regular file `from` (never through a link: one put there
/// since it was checked fails the copy) to `to`, created anew.
fn copy_synced(from: &str, to: &str) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut src = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(from)?;
    let mut dst = fetch::create_new_file(Path::new(to))?;
    io::copy(&mut src, &mut dst)?;
    dst.sync_all()
}

/// After a failed transfer of a file that existed: put back its backup
/// or its verified temporary copy if the file is gone.
fn recover_from_backup_or_tmp(pkg: &PathPkg, exists: bool) {
    if !exists || (pkg.desc.get("backup").is_none() && pkg.desc.get("tmp").is_none()) {
        return;
    }
    let full = pkg.full_path();
    if is_file(&full) {
        return;
    }
    if let Some(b) = pkg.backup_path()
        && is_file(&b)
    {
        let _ = std::fs::rename(&b, &full);
        return;
    }
    let tmp = pkg.temp_path();
    if is_file(&tmp) && fetch::md5_file(Path::new(&tmp)).as_deref() == Some(pkg.hash()) {
        let _ = std::fs::rename(&tmp, &full);
    }
}

/// Downloader's fingerprints and the external drives' ones.
type Fingerprints = (Option<Map>, HashMap<String, Vec<String>>);

/// Runs Downloader's update for every database of `env.config`.
pub fn run(env: &Env, paths: &StorePaths) -> Result<Report, RunError> {
    let config = env.config;
    let mut reservation = Reservation::new(
        env.space,
        &config.base_path,
        &config.base_system_path,
        config.minimum_system_free_space_mb,
        config.minimum_external_free_space_mb,
    );
    reservation.skip = env.skip_free_space_checks;
    let checking = resolve_file_checking(env, paths);
    let mut run = Run {
        env,
        checking,
        out: Outcome::default(),
        usage: TermUsage::default(),
        reservation,
        real: RealLocations::for_run(config, &env.drives, env.map),
    };
    let store_drives: Vec<String> = env
        .drives
        .iter()
        .filter(|d| **d != config.base_path && **d != config.base_system_path)
        .cloned()
        .collect();
    let configured: Vec<String> = config.databases.iter().map(|d| d.id.clone()).collect();
    let sections = config.sorted_databases();

    let mut fingerprints: Option<Fingerprints> = None;
    let mut local: Option<LocalStore> = None;
    let mut fetched_ok = 0usize;
    let mut fetch_errors = 0usize;
    let mut network_detail = String::new();

    for section in &sections {
        if env.cancel.load(Ordering::Relaxed) {
            run.out.cancelled = true;
            run.out.fail_db(&section.id);
            continue;
        }
        env.progress.step(&section.id);
        // Downloader's network diagnosis counts HTTP transfers only
        let http = section.db_url.starts_with("http");
        let opened = match open_db(env, section) {
            Ok(o) => {
                fetched_ok += usize::from(http);
                o
            }
            Err(e) => {
                if http && e.transfer_failed {
                    fetch_errors += 1;
                    network_detail = e.message.clone();
                } else if http {
                    fetched_ok += 1;
                }
                run.out.warnings.push(e.message);
                run.out.fail_db(&section.id);
                continue;
            }
        };
        let fps = fingerprints.get_or_insert_with(|| {
            (
                store::load_fingerprints(paths),
                store::load_external_fingerprints(&store_drives),
            )
        });
        let mut metadata_required = false;
        if let Some(fp) = fps
            .0
            .as_ref()
            .and_then(|m| m.get(&section.id))
            .and_then(Json::as_obj)
        {
            let available = fps.1.get(&section.id).cloned().unwrap_or_default();
            if can_skip_with_externals(
                checking,
                fp,
                &opened.hash,
                opened.size,
                &opened.filter,
                &available,
            ) && not_overwritten_present(fp)
            {
                run.out.skipped_dbs.push(section.id.clone());
                continue;
            }
            metadata_required = can_skip(checking, fp, &opened.hash, opened.size, &opened.filter);
        }
        if local.is_none() {
            local = Some(
                LocalStore::load(paths, &config.base_path, &store_drives, &configured)
                    .map_err(RunError::Store)?,
            );
        }
        let store = local.as_mut().expect("loaded");
        let db_id = opened.db.db_id.clone();
        store.ensure_db(&db_id);
        if store.view(&db_id).base_path().is_none() {
            store.set_base_path(&db_id, &config.base_path);
        }
        let fp = store.fingerprint(&db_id).cloned().unwrap_or_default();
        let view = store.view(&db_id);
        if can_skip_after_store_load(env, checking, &fp, &view, &opened, metadata_required) {
            if metadata_required && expected_external(&fp).is_some_and(|e| !e.is_empty()) {
                store.mark_force_save();
            }
            run.out.skipped_dbs.push(db_id.clone());
            run.out.skipped_after_store_load = true;
            continue;
        }
        if metadata_required && expected_external(&fp).is_none() {
            store.mark_force_save();
        }
        let store = local.as_ref().expect("loaded");
        run.process_db(store, &opened);
    }

    if fetched_ok == 0 && fetch_errors > 0 {
        return Err(RunError::Network(network_detail));
    }

    let mut out = run.out;
    let mut real = run.real;
    let mut report = Report {
        unused_filter_terms: if out.skipped_dbs.is_empty() {
            run.usage
                .unused_terms()
                .into_iter()
                .filter(|t| t != "misterexampleini")
                .collect()
        } else {
            Vec::new()
        },
        failed_files: out.failed_files.clone(),
        failed_dbs: out.failed_dbs.clone(),
        skipped_dbs: out.skipped_dbs.clone(),
        full_partitions: out.full_partitions.clone(),
        cancelled: out.cancelled,
        not_overwritten: out.skipped_updated.clone(),
        installed_dbs: out.linux.clone(),
        ..Report::default()
    };

    // the store to save, if any
    let to_save = if out.skipped_dbs.len() == sections.len() {
        // every database was skipped: only a forced save remains
        match local {
            Some(store) if out.skipped_after_store_load && store.needs_save() => Some(store),
            _ => None,
        }
    } else if let Some(mut store) = local {
        apply(env, &mut store, &mut out, &sections, &mut report, &mut real);
        for (db_id, path) in &out.replicas {
            store.set_replica(db_id, path);
        }
        report.needs_reboot = out.needs_reboot;
        Some(store)
    } else {
        None
    };
    report.warnings.append(&mut out.warnings);
    report.warnings.append(&mut real.warnings);
    if let Some(mut store) = to_save {
        if store.needs_save() {
            remove_store_fingerprints(paths);
        }
        report.warnings.append(&mut store.warnings);
        report.store_saved = store.save(paths, &store_drives).map_err(RunError::Store)?;
    }

    // the free space snapshot `balanced` compares next time
    if config.file_checking == FileChecking::Balanced && !report.failed_files.is_empty() {
        let _ = std::fs::remove_file(paths.path(store::PREVIOUS_FREE_SPACE));
    } else if config.file_checking != FileChecking::Fastest {
        let free = super::space::free_spaces(&env.mounts, env.space, env.map);
        if !free.is_empty() {
            let m: Map = free
                .into_iter()
                .map(|(k, v)| (k, Json::Int(v as i64)))
                .collect();
            let _ = store::write_json(&paths.path(store::PREVIOUS_FREE_SPACE), &m);
        }
    }
    Ok(report)
}

/// `file_checking` for this run: `balanced` becomes `fastest` unless the
/// card's free space says files may have been removed by hand.
fn resolve_file_checking(env: &Env, paths: &StorePaths) -> FileChecking {
    let config = env.config;
    let has_store = paths.load_path().is_file();
    if has_store
        && !paths
            .path(&store::last_successful_run(&paths.stem))
            .is_file()
    {
        return FileChecking::VerifyIntegrity;
    }
    if config.file_checking != FileChecking::Balanced {
        return config.file_checking;
    }
    if paths.path(store::STORE_BACKUP_PEXT).is_file() {
        return FileChecking::Exhaustive;
    }
    let previous: BTreeMap<String, i64> =
        store::load_json_file(&paths.path(store::PREVIOUS_FREE_SPACE))
            .ok()
            .and_then(|j| match j {
                Json::Obj(m) => Some(
                    m.iter()
                        .filter_map(|(k, v)| v.as_i64().map(|v| (k.to_owned(), v)))
                        .collect(),
                ),
                _ => None,
            })
            .unwrap_or_default();
    let current = super::space::free_spaces(&env.mounts, env.space, env.map);
    if super::space::balanced_needs_exhaustive(&previous, &current) {
        FileChecking::Exhaustive
    } else {
        FileChecking::Fastest
    }
}

fn remove_store_fingerprints(paths: &StorePaths) {
    for rel in [store::STORE_FINGERPRINTS, store::STORE_SIGS] {
        let p = paths.path(rel);
        if p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Applies the outcome to the card (removals, where `real` allows them)
/// and the store.
fn apply(
    env: &Env,
    store: &mut LocalStore,
    out: &mut Outcome,
    sections: &[&DbSection],
    report: &mut Report,
    real: &mut RealLocations,
) {
    let config = env.config;
    for s in sections {
        store.ensure_db(&s.id);
    }
    let current: HashSet<&str> = sections.iter().map(|s| s.id.as_str()).collect();
    let non_current: Vec<String> = store
        .db_ids()
        .into_iter()
        .filter(|d| !current.contains(d.as_str()))
        .collect();

    for (db_id, timestamp, filter, hash, size) in &out.installed_dbs {
        store.set_fingerprint(db_id, hash, *size, *timestamp, filter);
        let kept = out.not_overwritten.get(db_id).cloned().unwrap_or_default();
        store.set_not_overwritten(db_id, &kept);
    }
    let mut by_db: Vec<(String, Vec<String>)> = Vec::new();
    for (db_id, zip_id) in &out.removed_zips {
        match by_db.iter_mut().find(|(d, _)| d == db_id) {
            Some((_, v)) => v.push(zip_id.clone()),
            None => by_db.push((db_id.clone(), vec![zip_id.clone()])),
        }
    }
    for (db_id, zips) in by_db {
        store.remove_zip_ids(&db_id, &zips);
    }

    // ---- files to remove ----
    let mut removals = std::mem::take(&mut out.file_removals.order);
    removals.sort_by(|a, b| a.0.rel_path.cmp(&b.0.rel_path));
    let mut removed_pkgs: Vec<(PathPkg, Vec<String>)> = Vec::new();
    if !removals.is_empty() {
        let mut processed: HashSet<String> =
            out.non_duplicated.iter().map(|(_, p)| p.clone()).collect();
        let mut consumers: HashMap<String, HashSet<String>> = HashMap::new();
        for (pkg, dbs) in &removals {
            consumers
                .entry(pkg.rel_path.to_lowercase())
                .or_default()
                .extend(dbs.iter().cloned());
        }
        let lowered: HashSet<String> = consumers.keys().cloned().collect();
        for db_id in store.db_ids() {
            for claim in store.view(&db_id).matching_paths_ci("files", &lowered) {
                if !consumers[&claim].contains(&db_id) {
                    processed.insert(claim);
                }
            }
        }
        let mut unlink: Vec<String> = Vec::new();
        for (pkg, dbs) in removals {
            let entangled = pkg
                .desc
                .get("tangle")
                .and_then(Json::as_arr)
                .is_some_and(|t| {
                    t.iter()
                        .filter_map(Json::as_str)
                        .any(|t| out.failed_tangles.contains(&t.to_lowercase()))
                });
            if entangled {
                continue;
            }
            let lower = pkg.rel_path.to_lowercase();
            if !processed.contains(&lower) {
                for db_id in &dbs {
                    for (_, drive) in store
                        .view(db_id)
                        .other_drives_for_file(&pkg.rel_path, pkg.drive.as_deref())
                    {
                        unlink.push(format!("{drive}/{}", pkg.rel_path));
                    }
                }
            }
            for db_id in &dbs {
                store.remove_file(db_id, &pkg.rel_path);
                store.remove_file_from_zips(db_id, &pkg.rel_path);
            }
            if processed.contains(&lower) {
                continue;
            }
            if pkg.is_pext_external() {
                unlink.push(format!("{}/{}", config.base_path, pkg.rel_path));
            }
            unlink.push(pkg.full_path());
            processed.insert(lower);
            removed_pkgs.push((pkg, dbs));
        }
        match config.allow_delete {
            AllowDelete::All => {}
            AllowDelete::OldRbf => unlink.retain(|f| f.to_lowercase().ends_with(".rbf")),
            AllowDelete::None => unlink.clear(),
        }
        for f in unlink {
            if is_file(&f) && real.allows(&f, Op::Remove) && std::fs::remove_file(&f).is_ok() {
                report.removed_files.push(f);
            }
        }
    }

    // ---- folders to remove ----
    let mut dirs = std::mem::take(&mut out.dir_removals.order);
    dirs.sort_by_key(|(p, _)| p.rel_path.len());
    if !dirs.is_empty() {
        let mut consumers: HashMap<String, HashSet<String>> = HashMap::new();
        for (pkg, dbs) in &dirs {
            consumers
                .entry(pkg.rel_path.to_lowercase())
                .or_default()
                .extend(dbs.iter().cloned());
        }
        let lowered: HashSet<String> = consumers.keys().cloned().collect();
        let mut protected: HashSet<String> = HashSet::new();
        for db_id in store.db_ids() {
            for claim in store.view(&db_id).matching_paths_ci("folders", &lowered) {
                if !consumers[&claim].contains(&db_id) {
                    protected.insert(claim);
                }
            }
        }
        dirs.sort_by_key(|(p, _)| std::cmp::Reverse(p.full_path().len()));
        for (pkg, dbs) in dirs {
            if out.installed_folders_set.contains(&pkg.rel_path)
                || protected.contains(&pkg.rel_path.to_lowercase())
            {
                for db_id in &dbs {
                    store.remove_local_folder(db_id, &pkg.rel_path);
                    store.remove_local_folder_from_zips(db_id, &pkg.rel_path);
                }
                continue;
            }
            if folder_has_items(&pkg.full_path()) {
                continue;
            }
            let mut removing: Vec<String> = Vec::new();
            for db_id in &dbs {
                for (is_external, drive) in store
                    .view(db_id)
                    .other_drives_for_folder(&pkg.rel_path, pkg.drive.as_deref())
                {
                    let full = format!("{drive}/{}", pkg.rel_path);
                    if is_external {
                        if pkg.rel_path.matches('/').count() >= 2 && !folder_has_items(&full) {
                            store.remove_external_folder(db_id, &drive, &pkg.rel_path);
                            store.remove_external_folder_from_zips(db_id, &drive, &pkg.rel_path);
                            removing.push(full);
                        }
                    } else if !folder_has_items(&full) {
                        removing.push(full);
                        store.remove_local_folder(db_id, &pkg.rel_path);
                        store.remove_local_folder_from_zips(db_id, &pkg.rel_path);
                    }
                }
            }
            let last = dbs.last().cloned().unwrap_or_default();
            if pkg.is_pext_external() && pkg.drive.is_some() {
                if !pkg.is_pext_external_subfolder() && !pkg.is_pext_parent() {
                    removing.push(pkg.full_path());
                    let drive = pkg.drive.clone().unwrap_or_default();
                    store.remove_external_folder(&last, &drive, &pkg.rel_path);
                    store.remove_external_folder_from_zips(&last, &drive, &pkg.rel_path);
                }
                removing.push(format!("{}/{}", config.base_path, pkg.rel_path));
            } else {
                removing.push(pkg.full_path());
                store.remove_local_folder(&last, &pkg.rel_path);
                store.remove_local_folder_from_zips(&last, &pkg.rel_path);
            }
            if config.allow_delete == AllowDelete::All {
                for d in removing {
                    if is_dir(&d) && !folder_has_items(&d) && real.allows(&d, Op::Remove) {
                        let _ = std::fs::remove_dir(&d);
                    }
                }
            }
        }
    }

    // ---- ownership moved from skipped and unconfigured databases ----
    let installed_names: HashSet<String> = out
        .installed
        .iter()
        .map(|(_, p)| p.rel_path.clone())
        .collect();
    if !installed_names.is_empty() && (!out.skipped_dbs.is_empty() || !non_current.is_empty()) {
        let lowered: HashSet<String> = installed_names.iter().map(|n| n.to_lowercase()).collect();
        let downloaded: HashSet<String> = out.downloaded.iter().map(|n| n.to_lowercase()).collect();
        let displace = |store: &mut LocalStore, db_id: &str| {
            let names = store.view(db_id).matching_files(&installed_names, &lowered);
            if names.is_empty() {
                return false;
            }
            for n in &names {
                store.remove_file(db_id, n);
                store.remove_file_from_zips(db_id, n);
            }
            if names.iter().any(|n| downloaded.contains(&n.to_lowercase())) {
                store.invalidate_fingerprint(db_id);
            }
            true
        };
        for db_id in out.skipped_dbs.clone() {
            displace(store, &db_id);
        }
        for db_id in &non_current {
            if displace(store, db_id) {
                store.clean_db(db_id);
            }
        }
    }

    // ---- installed entries ----
    let mut updated: Vec<String> = Vec::new();
    for (db_id, pkg) in &out.installed {
        if pkg.desc.is_true("reboot") {
            out.needs_reboot = true;
        }
        let repeated = out
            .repeated
            .get(db_id)
            .is_some_and(|s| s.contains(&pkg.rel_path));
        store.add_file_pkg(db_id, pkg, repeated);
        report.installed_files.push(pkg.rel_path.clone());
        if out.downloaded.contains(&pkg.rel_path) && !updated.contains(db_id) {
            updated.push(db_id.clone());
        }
        let path = &pkg.rel_path;
        if core_news::is_core(path) && out.downloaded.contains(path) {
            let previous = if out.replaced_cores.contains(path) {
                Some(path.clone())
            } else {
                // a dated build replaces the one the database dropped
                let key = core_news::core_key(path);
                removed_pkgs
                    .iter()
                    .map(|(p, _)| &p.rel_path)
                    .find(|p| core_news::is_core(p) && core_news::core_key(p) == key)
                    .cloned()
            };
            report.installed_cores.push(core_news::InstalledCore {
                at: None,
                db: db_id.clone(),
                path: path.clone(),
                previous,
            });
        }
    }
    report.updated_dbs = updated;
    for (db_id, pkg) in &out.installed_folders {
        store.add_folder_pkg(db_id, pkg);
    }
    for (pkg, dbs) in &removed_pkgs {
        for db_id in dbs {
            store.remove_file_pkg(db_id, pkg);
        }
    }
    for (db_id, pkg) in &out.removed_folders {
        store.remove_folder_pkg(db_id, pkg);
    }
    for (db_id, zip_id, fragment, desc) in &out.zip_summaries {
        store.add_zip_summary(db_id, zip_id, fragment, desc);
    }
    let mut fzd: Vec<(String, Map)> = Vec::new();
    for (db_id, zip_id, data) in std::mem::take(&mut out.filtered_zip_data) {
        match fzd.iter_mut().find(|(d, _)| *d == db_id) {
            Some((_, m)) => {
                m.insert(zip_id, Json::Obj(data));
            }
            None => {
                let mut m = Map::new();
                m.insert(zip_id, Json::Obj(data));
                fzd.push((db_id, m));
            }
        }
    }
    for (db_id, data) in fzd {
        store.save_filtered_zip_data(&db_id, data);
    }
    for s in sections {
        store.cleanup_externals(&s.id);
    }
    for s in sections {
        store.clean_db(&s.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes_like_python_pathlib() {
        assert_eq!(suffix("https://x/db.json.zip"), ".zip");
        assert_eq!(suffix("/media/fat/db.JSON"), ".json");
        assert_eq!(suffix("https://x/db"), "");
        assert_eq!(suffix("https://x/.json"), "");
        assert!(load_transfer("https://x/db.txt", b"{}".to_vec()).is_err());
        assert_eq!(
            load_transfer("a.json", b"{}".to_vec()).unwrap(),
            Json::obj()
        );
    }

    #[test]
    fn archive_members_replace_a_planted_link() {
        let dir = tempfile::tempdir().unwrap();
        let kernel = dir.path().join("zImage_dtb");
        std::fs::write(&kernel, b"kernel").unwrap();
        let zip_path = dir.path().join("a.zip");
        std::fs::write(&zip_path, zip::test_zip::entries(&[("m", b"rom", true)])).unwrap();
        let dest = dir.path().join("games/NES/game.nes");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&kernel, &dest).unwrap();
        let mut archive = zip::Archive::open(
            std::fs::File::open(&zip_path).unwrap(),
            zip::Options::PYTHON,
        )
        .unwrap();
        write_member(&mut archive, 0, &dest, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&kernel).unwrap(), b"kernel");
        assert_eq!(std::fs::read(&dest).unwrap(), b"rom");
        assert!(!std::fs::symlink_metadata(&dest).unwrap().is_symlink());
    }

    #[test]
    fn store_replicas_stay_where_the_database_may_write() {
        let ok = "/media/fat/scripts/.config/my_db/store.json";
        assert!(replica_allowed("my_db", "/media/fat", ok));
        for bad in [
            "/media/fat/linux/zimage_dtb",
            "/media/fat/mister.ini",
            "/media/fat/../etc/shadow",
            "/etc/shadow",
            "/media/fatter/x.json",
            "/media/fat/",
        ] {
            assert!(!replica_allowed("my_db", "/media/fat", bad), "{bad}");
        }
    }

    #[test]
    fn skip_rules() {
        let fp =
            json::parse(br#"{"hash": "h", "size": 10, "timestamp": 1, "filter": ""}"#).unwrap();
        let fp = fp.as_obj().unwrap();
        assert!(can_skip(FileChecking::Fastest, fp, "h", 10, ""));
        assert!(!can_skip(FileChecking::Exhaustive, fp, "h", 10, ""));
        assert!(!can_skip(FileChecking::Fastest, fp, "h", 11, ""));
        assert!(!can_skip(FileChecking::Fastest, fp, "h", 10, "arcade"));
        // no external fingerprint list: the store must be read
        assert!(!can_skip_with_externals(
            FileChecking::Fastest,
            fp,
            "h",
            10,
            "",
            &[]
        ));
        let fp2 = json::parse(
            br#"{"hash": "h", "size": 10, "filter": "", "external_store_fingerprints": []}"#,
        )
        .unwrap();
        assert!(can_skip_with_externals(
            FileChecking::Fastest,
            fp2.as_obj().unwrap(),
            "h",
            10,
            "",
            &[]
        ));
        let empty = json::parse(br#"{"hash": "non_initialized_hash", "size": -123, "filter": ""}"#)
            .unwrap();
        assert!(!can_skip(
            FileChecking::Fastest,
            empty.as_obj().unwrap(),
            "non_initialized_hash",
            -123,
            ""
        ));
    }

    #[test]
    fn a_link_at_the_target_is_replaced_not_backed_up() {
        let t = tempfile::tempdir().unwrap();
        let p = |n: &str| t.path().join(n).to_string_lossy().into_owned();
        std::fs::write(p("secret"), b"secret").unwrap();
        std::fs::write(p("a.bin.new"), b"new").unwrap();
        std::os::unix::fs::symlink(p("secret"), p("a.bin")).unwrap();
        finalize_install(&p("a.bin.new"), &p("a.bin"), Some(&p(".a.bin.old"))).unwrap();
        assert!(!Path::new(&p(".a.bin.old")).exists());
        assert!(!std::fs::symlink_metadata(p("a.bin")).unwrap().is_symlink());
        assert_eq!(std::fs::read(p("a.bin")).unwrap(), b"new");
        assert_eq!(std::fs::read(p("secret")).unwrap(), b"secret");
        // a regular file is backed up
        std::fs::write(p("a.bin.new"), b"newer").unwrap();
        finalize_install(&p("a.bin.new"), &p("a.bin"), Some(&p(".a.bin.old"))).unwrap();
        assert_eq!(std::fs::read(p(".a.bin.old")).unwrap(), b"new");
        assert_eq!(std::fs::read(p("a.bin")).unwrap(), b"newer");
        // never read through a link
        assert!(copy_synced(&p("link"), &p("x")).is_err());
        std::os::unix::fs::symlink(p("secret"), p("link")).unwrap();
        assert!(copy_synced(&p("link"), &p("x")).is_err());
    }
}
