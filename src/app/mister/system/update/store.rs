//! Downloader's local store, read and written in Downloader's format.
//!
//! The store is what lets Downloader (and this updater) know which files
//! each database installed, so it can update and remove them later. The
//! native updater must keep it exactly as Downloader would, otherwise the
//! next Downloader run trusts a wrong store and deletes or re-downloads
//! files (decisions, "Updates"). Format, as found on MiSTer cards and as
//! Downloader 2.4 writes it (`Scripts/.config/downloader/`, all paths
//! relative to `base_system_path`, `/media/fat`):
//!
//! * `downloader.json` (older versions: `downloader.json.zip`, read and
//!   removed once the JSON is written): `{"dbs": {db_id: store},
//!   "db_fingerprints": {db_id: fingerprint}, "migration_version": 13,
//!   "internal": true}`, Python `json.dumps` text.
//! * A database's store: `zips` (archive descriptions), `folders`,
//!   `files` (path to the database's description, without `tags` unless
//!   the entry comes from an archive), `base_path`, and optionally
//!   `filtered_zip_data` (archive entries a filter excluded).
//! * A fingerprint: the `hash` and `size` of the transferred `db.json.zip`,
//!   the database `timestamp`, the effective `filter`, the sorted
//!   fingerprints of its external stores (`external_store_fingerprints`),
//!   and `not_overwritten` (full paths kept because of `overwrite:
//!   false`). Also written alone to `downloader_fingerprints.json`, which
//!   Downloader reads first to skip unchanged databases without loading
//!   the store.
//! * Entries installed on an external drive live in that drive's
//!   `.downloader_db.json` (`{"dbs": ..., "migration_version": 13,
//!   "internal": false}`), with `.downloader_db_fingerprints.json` (db id
//!   to MD5 of the compact sorted JSON of its fragment). In memory they
//!   are each database's `external[drive]`.
//! * Older stores are migrated through Downloader's 13 store migrations;
//!   a store from a newer Downloader (`migration_version` above 13) is
//!   refused, since its format is unknown.
//!
//! Unknown fields are kept: the store is held as JSON, not as structs.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use super::json::{self, Json, Map};
use super::paths::PathPkg;
use crate::core::utils::zip;

/// The store migrations Downloader 2.4 knows.
pub const LATEST_MIGRATION: i64 = 13;

pub const STORE_ZIP: &str = "Scripts/.config/downloader/downloader.json.zip";
pub const STORE_JSON: &str = "Scripts/.config/downloader/downloader.json";
pub const STORE_SIGS: &str = "Scripts/.config/downloader/downloader_sigs.json";
pub const STORE_FINGERPRINTS: &str = "Scripts/.config/downloader/downloader_fingerprints.json";
pub const PREVIOUS_FREE_SPACE: &str = "Scripts/.config/downloader/previous_free_space.json";
pub const STORE_BACKUP_PEXT: &str = "Scripts/.config/downloader/downloader_backup_pext.json";
pub const EXTERNAL_STORE: &str = ".downloader_db.json";
pub const EXTERNAL_STORE_FINGERPRINTS: &str = ".downloader_db_fingerprints.json";
/// `<config stem>.last_successful_run`.
pub fn last_successful_run(stem: &str) -> String {
    format!("Scripts/.config/downloader/{stem}.last_successful_run")
}

/// The fingerprint fields' "nothing yet" values.
pub const NO_HASH: &str = "non_initialized_hash";
pub const NO_SIZE: i64 = -123;
/// The hash Downloader's stored archive summaries get when the store does
/// not know the summary file.
pub const NO_HASH_IN_STORE: &str = "file_does_not_exist_so_cant_get_hash";
pub const NOT_OVERWRITTEN: &str = "not_overwritten";
pub const EXTERNAL_FINGERPRINTS_KEY: &str = "external_store_fingerprints";

/// Why the store cannot be used.
#[derive(Debug)]
pub enum StoreError {
    /// Written by a newer Downloader (`migration_version`).
    Newer(i64),
    Io(io::Error),
}

impl std::fmt::Display for StoreError {
    #[inline(never)]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Newer(v) => write!(
                f,
                "Downloader's store was written by a newer Downloader (migration {v}, this updater knows {LATEST_MIGRATION})"
            ),
            StoreError::Io(e) => write!(f, "Downloader's store could not be written: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Parses the single JSON member of a `*.json.zip` (Downloader refuses a
/// zipped JSON with more than one member) while it is inflated: its text
/// is never held whole.
///
/// Downloader bug fixed: the member was inflated whatever its size (a
/// few KB can inflate to gigabytes); one larger than
/// [`fetch::MAX_IN_MEMORY`] is refused.
///
/// # Errors
///
/// The archive's or the member's, else the document's.
pub fn parse_single_member<R: io::Read + io::Seek>(
    reader: R,
    keep: json::Keep,
) -> Result<Json, json::ReadError> {
    let mut archive =
        zip::Archive::open(reader, zip::Options::PYTHON).map_err(json::ReadError::Io)?;
    if archive.entries.len() != 1 {
        return Err(json::ReadError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "zip: Could not load zipped json, because it has {} elements!",
                archive.entries.len()
            ),
        )));
    }
    let mut member = archive
        .open_entry_max(0, super::fetch::MAX_IN_MEMORY)
        .map_err(json::ReadError::Io)?;
    json::parse_reader(&mut member, keep)
}

/// Reads a JSON file, or the single JSON member of a `.zip`.
pub fn load_json_file(path: &Path) -> io::Result<Json> {
    load_json_file_max(path, u64::MAX)
}

/// [`load_json_file`] of a file at most `max` bytes long (an external
/// drive's store: any USB stick can carry one). The text is parsed as it
/// is read, never held whole.
pub fn load_json_file_max(path: &Path, max: u64) -> io::Result<Json> {
    load_json_file_keeping(path, max, json::Keep::All)
}

/// [`load_json_file_max`] keeping `keep` of the document.
fn load_json_file_keeping(path: &Path, max: u64, keep: json::Keep) -> io::Result<Json> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        Ok(parse_single_member(std::fs::File::open(path)?, keep)?)
    } else if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        let mut file = io::Read::take(std::fs::File::open(path)?, max.saturating_add(1));
        // read to its end (or to `max + 1` bytes), also past an error in
        // the document: a read error, then the size, win over it
        let parsed = json::parse_reader(&mut file, keep);
        if let Err(json::ReadError::Io(e)) = parsed {
            return Err(e);
        }
        if file.limit() == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("\"{}\" is too large", path.display()),
            ));
        }
        Ok(parsed?)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("File type \"{}\" not supported", path.display()),
        ))
    }
}

/// `{"files": {}, "folders": {}}`-like map with the given keys, in order.
fn map_of(keys: &[&str]) -> Json {
    let mut m = Map::new();
    for k in keys {
        m.insert(*k, Json::obj());
    }
    Json::Obj(m)
}

/// An empty database store, without `base_path`.
pub fn empty_db_store() -> Json {
    map_of(&["zips", "folders", "files"])
}

/// An empty fingerprint.
pub fn empty_fingerprint() -> Json {
    let mut m = Map::new();
    m.insert("hash", Json::from(NO_HASH));
    m.insert("size", Json::Int(NO_SIZE));
    m.insert("timestamp", Json::Int(0));
    m.insert("filter", Json::from(""));
    Json::Obj(m)
}

/// A new local store.
pub fn new_local_store(internal: bool) -> Map {
    let mut m = Map::new();
    m.insert("dbs", Json::obj());
    m.insert("db_fingerprints", Json::obj());
    m.insert("migration_version", Json::Int(LATEST_MIGRATION));
    m.insert("internal", Json::Bool(internal));
    m
}

// ---------------------------------------------------------------------
// Migrations (Downloader's store versions 1 to 13)
// ---------------------------------------------------------------------

/// Brings `store` to [`LATEST_MIGRATION`]. `base_path` is written by v7;
/// `remove_old_mister` is v5's cleanup of an old backup location.
pub fn migrate(
    store: &mut Map,
    base_path: &str,
    remove_old_mister: &dyn Fn(),
) -> Result<(), StoreError> {
    let current = store
        .get("migration_version")
        .and_then(Json::as_i64)
        .unwrap_or(0);
    if current > LATEST_MIGRATION {
        return Err(StoreError::Newer(current));
    }
    if current == LATEST_MIGRATION {
        return Ok(());
    }
    for version in current + 1..=LATEST_MIGRATION {
        match version {
            1 => {
                let keys: Vec<String> = store.keys().map(str::to_owned).collect();
                let mut dbs = Map::new();
                for k in keys {
                    let mut v = store.remove(&k).expect("listed");
                    if let Some(m) = v.as_obj_mut() {
                        m.insert("zips", Json::obj());
                    }
                    dbs.insert(k, v);
                }
                store.insert("dbs", Json::Obj(dbs));
            }
            2 => for_each_db(store, |db| {
                if let Some(Json::Arr(list)) = db.get("folders") {
                    let m: Map = list
                        .iter()
                        .filter_map(|f| f.as_str().map(|s| (s.to_owned(), Json::obj())))
                        .collect();
                    db.insert("folders", Json::Obj(m));
                }
                if let Some(Json::Obj(zips)) = db.get_mut("zips") {
                    for (_, z) in zips.iter_mut() {
                        let Some(z) = z.as_obj_mut() else { continue };
                        let folders = match z.get("folders") {
                            Some(Json::Arr(list)) => list
                                .iter()
                                .filter_map(|f| f.as_str().map(|s| (s.to_owned(), Json::obj())))
                                .collect(),
                            Some(Json::Obj(m)) => m.clone(),
                            _ => Map::new(),
                        };
                        z.insert("folders", Json::Obj(folders));
                    }
                }
            }),
            3 => for_each_db(store, |db| {
                let mut moved: Vec<(String, Json)> = Vec::new();
                if let Some(Json::Obj(zips)) = db.get_mut("zips") {
                    for (zip_id, z) in zips.iter_mut() {
                        let Some(z) = z.as_obj_mut() else { continue };
                        if let Some(Json::Obj(folders)) = z.remove("folders") {
                            for (path, mut desc) in folders.into_entries() {
                                if let Some(d) = desc.as_obj_mut() {
                                    d.insert("zip_id", Json::from(zip_id));
                                }
                                moved.push((path, desc));
                            }
                        }
                    }
                }
                if let Some(Json::Obj(folders)) = db.get_mut("folders") {
                    for (p, d) in moved {
                        folders.insert(p, d);
                    }
                }
            }),
            4 => {
                if let Some(Json::Obj(dbs)) = store.get_mut("dbs") {
                    let wrong: Vec<String> = dbs
                        .keys()
                        .filter(|k| k.to_lowercase() != *k)
                        .map(str::to_owned)
                        .collect();
                    for k in wrong {
                        let v = dbs.remove(&k).expect("listed");
                        dbs.insert(k.to_lowercase(), v);
                    }
                }
            }
            5 => remove_old_mister(),
            6 => {}
            7 => for_each_db(store, |db| {
                db.insert("base_path", Json::from(base_path));
            }),
            8 => for_each_db(store, |db| {
                if let Some(Json::Str(p)) = db.get("base_path")
                    && p.len() > 1
                    && p.ends_with('/')
                {
                    let p = p[..p.len() - 1].to_owned();
                    db.insert("base_path", Json::Str(p));
                }
            }),
            9 => {
                store.insert("internal", Json::Bool(true));
            }
            10 => {
                store.insert("db_sigs", Json::obj());
            }
            11 => migrate_v11(store),
            12 => {
                if let Some(sigs) = store.remove("db_sigs")
                    && !matches!(sigs, Json::Null)
                {
                    store.insert("db_fingerprints", sigs);
                }
            }
            13 => for_each_db(store, normalize_fragment),
            _ => unreachable!(),
        }
    }
    store.insert("migration_version", Json::Int(LATEST_MIGRATION));
    Ok(())
}

fn for_each_db(store: &mut Map, mut f: impl FnMut(&mut Map)) {
    if let Some(Json::Obj(dbs)) = store.get_mut("dbs") {
        for (_, db) in dbs.iter_mut() {
            if let Some(db) = db.as_obj_mut() {
                f(db);
            }
        }
    }
}

fn set_pext(d: &mut Json, on: bool) {
    if let Some(m) = d.as_obj_mut() {
        if on {
            m.insert("path", Json::from("pext"));
        } else if m.get("path").and_then(Json::as_str) == Some("pext") {
            m.remove("path");
        }
    }
}

/// `|path` keys become `path` with `"path": "pext"`, moved to the end.
fn fix_old_pext(entries: &mut Map) {
    let old: Vec<String> = entries
        .keys()
        .filter(|k| k.starts_with('|'))
        .map(str::to_owned)
        .collect();
    for k in old {
        let mut d = entries.remove(&k).expect("listed");
        set_pext(&mut d, true);
        entries.insert(k[1..].to_owned(), d);
    }
}

fn fix_old_pext_of(fragment: &mut Map) {
    for field in ["files", "folders"] {
        if let Some(Json::Obj(m)) = fragment.get_mut(field) {
            fix_old_pext(m);
        }
    }
}

fn bulk_pext(fragment: &mut Map, on: bool) {
    for field in ["files", "folders"] {
        let m = fragment.entry_or_insert_with(field, Json::obj);
        if let Some(m) = m.as_obj_mut() {
            for (_, d) in m.iter_mut() {
                set_pext(d, on);
            }
        }
    }
}

fn migrate_v11(store: &mut Map) {
    for_each_db(store, |db| {
        let mut pext_zips = HashSet::new();
        let mut extract_all = HashSet::new();
        if let Some(Json::Obj(zips)) = db.get_mut("zips") {
            for (zip_id, z) in zips.iter_mut() {
                let Some(z) = z.as_obj_mut() else { continue };
                let is_all = z.get("kind").and_then(Json::as_str) == Some("extract_all_contents");
                if is_all {
                    extract_all.insert(zip_id.to_owned());
                }
                let mut is_pext = false;
                if let Some(Json::Str(t)) = z.get("target_folder_path")
                    && let Some(rest) = t.strip_prefix('|')
                {
                    let rest = rest.to_owned();
                    z.insert("target_folder_path", Json::Str(rest));
                    z.insert("path", Json::from("pext"));
                    is_pext = true;
                    pext_zips.insert(zip_id.to_owned());
                }
                if let Some(Json::Obj(summary)) = z.get_mut("internal_summary") {
                    fix_old_pext_of(summary);
                    if is_all {
                        bulk_pext(summary, is_pext);
                    }
                }
            }
        }
        fix_old_pext_of(db);
        for field in ["files", "folders"] {
            if let Some(Json::Obj(m)) = db.get_mut(field) {
                for (_, d) in m.iter_mut() {
                    if let Some(zip_id) = d.str_of("zip_id").map(str::to_owned) {
                        set_pext(d, pext_zips.contains(&zip_id));
                    }
                }
            }
        }
        if let Some(Json::Obj(filtered)) = db.get_mut("filtered_zip_data") {
            for (zip_id, data) in filtered.iter_mut() {
                let Some(data) = data.as_obj_mut() else {
                    continue;
                };
                fix_old_pext_of(data);
                if extract_all.contains(zip_id) {
                    bulk_pext(data, pext_zips.contains(zip_id));
                }
            }
        }
    });
}

fn normalize_fragment(fragment: &mut Map) {
    if let Some(Json::Str(t)) = fragment.get("target_folder_path")
        && let Some(rest) = t.strip_prefix('|')
    {
        let rest = rest.to_owned();
        fragment.insert("target_folder_path", Json::Str(rest));
        fragment.insert("path", Json::from("pext"));
    }
    for field in ["files", "folders"] {
        if let Some(Json::Obj(entries)) = fragment.get_mut(field) {
            let old: Vec<String> = entries
                .keys()
                .filter(|k| k.starts_with('|'))
                .map(str::to_owned)
                .collect();
            for k in old {
                let mut d = entries.remove(&k).expect("listed");
                let path = &k[1..];
                if path.is_empty() || entries.contains_key(path) {
                    continue;
                }
                if let Some(m) = d.as_obj_mut() {
                    m.insert("path", Json::from("pext"));
                }
                entries.insert(path.to_owned(), d);
            }
        }
    }
    for field in ["zips", "filtered_zip_data", "external"] {
        if let Some(Json::Obj(children)) = fragment.get_mut(field) {
            for (_, c) in children.iter_mut() {
                if let Some(c) = c.as_obj_mut() {
                    normalize_fragment(c);
                }
            }
        }
    }
    for field in ["internal_summary", "summary_inline"] {
        if let Some(Json::Obj(s)) = fragment.get_mut(field) {
            normalize_fragment(s);
        }
    }
}

/// Replaces members of `m` that should be objects and are not by `{}`;
/// true when one was replaced.
fn objects_at(m: &mut Map, keys: &[&str]) -> bool {
    let mut changed = false;
    for k in keys {
        if m.get(k).is_some_and(|v| !v.is_obj()) {
            m.insert(*k, Json::obj());
            changed = true;
        }
    }
    changed
}

/// An external fragment with `files` and `folders` objects (when
/// present).
fn normalize_fragment_shape(fragment: &mut Json) -> bool {
    fragment
        .as_obj_mut()
        .is_some_and(|m| objects_at(m, &["files", "folders"]))
}

/// A database's store with the shape the update relies on: an object,
/// whose `files`, `folders`, `zips`, `filtered_zip_data` and `external`
/// (when present) are objects, each external fragment an object too.
/// True when something was repaired.
///
/// Downloader bug fixed: valid JSON of the wrong shape (`"files": []`,
/// `"external": 5`, a `null` database) made the update fail after
/// installing files and before recording them (Python's `AttributeError`;
/// here it aborted the frontend). Such members start empty instead, as an
/// unreadable store does.
fn normalize_db_store(db: &mut Json) -> bool {
    let Some(m) = db.as_obj_mut() else {
        *db = empty_db_store();
        return true;
    };
    let mut changed = objects_at(
        m,
        &["files", "folders", "zips", "filtered_zip_data", "external"],
    );
    if let Some(Json::Obj(ext)) = m.get_mut("external") {
        let before = ext.len();
        ext.retain(|_, f| f.is_obj());
        changed |= ext.len() != before;
        for (_, f) in ext.iter_mut() {
            changed |= normalize_fragment_shape(f);
        }
    }
    changed
}

// ---------------------------------------------------------------------
// The store in memory
// ---------------------------------------------------------------------

/// Entries recorded on external drives but not on the SD card, by path:
/// the drives that have them (computed when a database's store is first
/// written in a run, as Downloader's store wrapper does).
#[derive(Debug, Default, Clone)]
struct Additions {
    files: HashMap<String, Vec<String>>,
    folders: HashMap<String, Vec<String>>,
}

/// The local store being updated.
pub struct LocalStore {
    pub root: Map,
    dirty: bool,
    additions: HashMap<String, Additions>,
    /// `store_replica` copies to write, by database.
    pub replicas: Vec<(String, String)>,
    /// Notes worth logging (a store that could not be read...).
    pub warnings: Vec<String>,
    /// Loaded by [`Self::load_hashes`]: its files' descriptions hold their
    /// hash alone, it must not be saved.
    hashes_only: bool,
}

/// Where the store files are.
#[derive(Debug, Clone)]
pub struct StorePaths {
    /// `base_system_path` (`/media/fat`).
    pub system: PathBuf,
    /// The configuration's stem (`downloader`).
    pub stem: String,
}

impl StorePaths {
    #[inline(never)]
    pub fn path(&self, rel: &str) -> PathBuf {
        self.system.join(rel)
    }

    /// `downloader.json.zip` when it exists, else `downloader.json`.
    #[inline(never)]
    pub fn load_path(&self) -> PathBuf {
        let zip = self.path(STORE_ZIP);
        if zip.is_file() {
            zip
        } else {
            self.path(STORE_JSON)
        }
    }
}

/// Loads `downloader_fingerprints.json` (or the older
/// `downloader_sigs.json`); `None` when there is none or it is unreadable.
pub fn load_fingerprints(paths: &StorePaths) -> Option<Map> {
    for rel in [STORE_FINGERPRINTS, STORE_SIGS] {
        let p = paths.path(rel);
        if p.is_file() {
            return load_json_file(&p).ok().and_then(|j| match j {
                Json::Obj(m) => Some(m),
                _ => None,
            });
        }
    }
    None
}

/// The external store fingerprints found on `drives`, by database.
pub fn load_external_fingerprints(drives: &[String]) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for drive in drives {
        let p = Path::new(drive).join(EXTERNAL_STORE_FINGERPRINTS);
        if !p.is_file() {
            continue;
        }
        let Ok(Json::Obj(manifest)) = load_json_file_max(&p, super::fetch::MAX_IN_MEMORY) else {
            continue;
        };
        // older manifests: {"db_fragments": {...}}
        let fragments = match manifest.get("db_fragments") {
            Some(Json::Obj(m)) => m.clone(),
            _ => manifest,
        };
        for (db_id, fp) in fragments.iter() {
            if let Some(fp) = fp.as_str() {
                out.entry(db_id.to_owned()).or_default().push(fp.to_owned());
            }
        }
    }
    out
}

/// The fingerprint of an external store fragment: MD5 of its canonical
/// JSON.
pub fn fragment_fingerprint(fragment: &Json) -> String {
    format!(
        "{:x}",
        md5::compute(json::to_canonical_string(fragment).as_bytes())
    )
}

/// Whether `available` holds every fingerprint of `expected`, as many
/// times (mirror drives repeat a fingerprint).
pub fn fingerprints_covered(expected: &[String], available: &[String]) -> bool {
    let mut counts: HashMap<&str, isize> = HashMap::new();
    for a in available {
        *counts.entry(a).or_default() += 1;
    }
    for e in expected {
        let c = counts.entry(e).or_default();
        *c -= 1;
        if *c < 0 {
            return false;
        }
    }
    true
}

impl LocalStore {
    /// An empty store.
    #[inline(never)]
    pub fn new() -> Self {
        Self {
            root: new_local_store(true),
            dirty: false,
            additions: HashMap::new(),
            replicas: Vec::new(),
            warnings: Vec::new(),
            hashes_only: false,
        }
    }

    /// Loads the store and the external drives' stores. `configured`: the
    /// databases of the INI. A store that cannot be read is replaced by an
    /// empty one (Downloader does the same, then rebuilds it by checking
    /// the files); one from a newer Downloader is an error.
    #[inline(never)]
    pub fn load(
        paths: &StorePaths,
        base_path: &str,
        drives: &[String],
        configured: &[String],
    ) -> Result<Self, StoreError> {
        Self::load_keeping(paths, base_path, drives, configured, json::Keep::All)
    }

    /// [`Self::load`] for a check for updates, which reads the store and
    /// never writes it: the SD card's store keeps only its files' hashes
    /// ([`json::Keep::StoreFileHashes`]; the drives' stores are whole,
    /// their fingerprints hash them). The same databases, files, folders,
    /// hashes, fingerprints and errors as [`Self::load`] (the migrations
    /// change files' names and their `path` member, never a hash), in a
    /// fraction of the memory: an installed Distribution's store took
    /// 38 MB parsed on x86-64. Such a store cannot be saved.
    ///
    /// # Errors
    ///
    /// As [`Self::load`]: a store from a newer Downloader.
    #[inline(never)]
    pub fn load_hashes(
        paths: &StorePaths,
        base_path: &str,
        drives: &[String],
        configured: &[String],
    ) -> Result<Self, StoreError> {
        let mut store = Self::load_keeping(
            paths,
            base_path,
            drives,
            configured,
            json::Keep::StoreFileHashes,
        )?;
        store.hashes_only = true;
        Ok(store)
    }

    fn load_keeping(
        paths: &StorePaths,
        base_path: &str,
        drives: &[String],
        configured: &[String],
        keep: json::Keep,
    ) -> Result<Self, StoreError> {
        let mut store = Self::new();
        let load_path = paths.load_path();
        let has_main = load_path.is_file();
        let old_mister = paths.path("Scripts/.config/downloader/MiSTer.old");
        let remove_old = || {
            if old_mister.is_file() {
                let _ = std::fs::remove_file(&old_mister);
            }
        };
        if has_main {
            match load_json_file_keeping(&load_path, u64::MAX, keep) {
                Ok(Json::Obj(mut m)) => {
                    migrate(&mut m, base_path, &remove_old)?;
                    if matches!(m.get("dbs"), Some(Json::Obj(_)))
                        && matches!(m.get("db_fingerprints"), Some(Json::Obj(_)))
                    {
                        if let Some(Json::Obj(dbs)) = m.get_mut("dbs") {
                            for (db_id, db) in dbs.iter_mut() {
                                if normalize_db_store(db) {
                                    store
                                        .warnings
                                        .push(format!("Store of database {db_id} repaired"));
                                }
                            }
                        }
                        store.root = m;
                    } else {
                        store
                            .warnings
                            .push("ERROR: Could not load store".to_owned());
                    }
                }
                Ok(_) | Err(_) => store
                    .warnings
                    .push("ERROR: Could not load store".to_owned()),
            }
        }
        let main_ids: HashSet<String> = store.dbs().keys().map(str::to_owned).collect();
        for drive in drives {
            let p = Path::new(drive).join(EXTERNAL_STORE);
            if !p.is_file() {
                continue;
            }
            let mut ext = match load_json_file_max(&p, super::fetch::MAX_IN_MEMORY) {
                Ok(Json::Obj(mut m)) => match migrate(&mut m, base_path, &|| {}) {
                    Ok(()) => m,
                    Err(e) => return Err(e),
                },
                _ => {
                    store.warnings.push(format!(
                        "Could not load external store for drive \"{drive}\""
                    ));
                    continue;
                }
            };
            // (taken, not copied: a drive's store can be large)
            let Some(Json::Obj(ext_dbs)) = ext.remove("dbs") else {
                continue;
            };
            for (db_id, mut external) in ext_dbs.into_entries() {
                let db_id = db_id.as_str();
                if has_main && !main_ids.contains(db_id) && !configured.iter().any(|c| c == db_id) {
                    continue;
                }
                if !external.is_obj() {
                    store.warnings.push(format!(
                        "Could not load external store of database {db_id} for drive \"{drive}\""
                    ));
                    continue;
                }
                normalize_fragment_shape(&mut external);
                let dbs = store.dbs_mut();
                let needs_new = dbs
                    .get(db_id)
                    .and_then(Json::as_obj)
                    .is_none_or(Map::is_empty);
                if needs_new {
                    dbs.insert(db_id, empty_db_store());
                }
                dbs.obj_entry(db_id)
                    .obj_entry("external")
                    .insert(drive.as_str(), external);
            }
        }
        Ok(store)
    }

    #[inline(never)]
    pub fn needs_save(&self) -> bool {
        self.dirty
    }

    #[inline(never)]
    pub fn mark_force_save(&mut self) {
        self.dirty = true;
    }

    #[inline(never)]
    pub fn dbs(&self) -> &Map {
        self.root
            .get("dbs")
            .and_then(Json::as_obj)
            .expect("validated store")
    }

    #[inline(never)]
    fn dbs_mut(&mut self) -> &mut Map {
        self.root
            .get_mut("dbs")
            .and_then(Json::as_obj_mut)
            .expect("validated store")
    }

    #[inline(never)]
    fn fingerprints_mut(&mut self) -> &mut Map {
        self.root
            .get_mut("db_fingerprints")
            .and_then(Json::as_obj_mut)
            .expect("validated store")
    }

    #[inline(never)]
    pub fn fingerprints(&self) -> &Map {
        self.root
            .get("db_fingerprints")
            .and_then(Json::as_obj)
            .expect("validated store")
    }

    #[inline(never)]
    pub fn db_ids(&self) -> Vec<String> {
        self.dbs().keys().map(str::to_owned).collect()
    }

    /// Downloader's `store_by_id`: creates the database's empty store and
    /// fingerprint when missing (not a change by itself).
    #[inline(never)]
    pub fn ensure_db(&mut self, db_id: &str) {
        let dbs = self.dbs_mut();
        if !matches!(dbs.get(db_id), Some(Json::Obj(_))) {
            dbs.insert(db_id, empty_db_store());
        }
        let fps = self.fingerprints_mut();
        if !matches!(fps.get(db_id), Some(Json::Obj(_))) {
            fps.insert(db_id, empty_fingerprint());
        }
    }

    /// A database's store (after [`Self::ensure_db`]).
    #[inline(never)]
    pub fn db(&self, db_id: &str) -> &Map {
        self.dbs()
            .get(db_id)
            .and_then(Json::as_obj)
            .expect("ensured db")
    }

    #[inline(never)]
    fn db_mut(&mut self, db_id: &str) -> &mut Map {
        self.dbs_mut()
            .get_mut(db_id)
            .and_then(Json::as_obj_mut)
            .expect("ensured db")
    }

    #[inline(never)]
    pub fn fingerprint(&self, db_id: &str) -> Option<&Map> {
        self.fingerprints().get(db_id).and_then(Json::as_obj)
    }

    #[inline(never)]
    fn fingerprint_mut(&mut self, db_id: &str) -> &mut Map {
        self.fingerprints_mut()
            .get_mut(db_id)
            .and_then(Json::as_obj_mut)
            .expect("ensured db")
    }

    /// A read-only view of a database's whole store.
    #[inline(never)]
    pub fn view(&self, db_id: &str) -> View<'_> {
        View {
            store: self.db(db_id),
            sel: Sel::All,
        }
    }

    #[inline(never)]
    fn additions(&mut self, db_id: &str) -> &mut Additions {
        if !self.additions.contains_key(db_id) {
            let mut a = Additions::default();
            let db = self.db(db_id);
            if let Some(Json::Obj(ext)) = db.get("external") {
                let files = db.get("files").and_then(Json::as_obj);
                let folders = db.get("folders").and_then(Json::as_obj);
                for (drive, e) in ext.iter() {
                    if let Some(Json::Obj(f)) = e.get("files") {
                        for p in f.keys() {
                            if !files.is_some_and(|m| m.contains_key(p)) {
                                a.files
                                    .entry(p.to_owned())
                                    .or_default()
                                    .push(drive.to_owned());
                            }
                        }
                    }
                    if let Some(Json::Obj(f)) = e.get("folders") {
                        for p in f.keys() {
                            if !folders.is_some_and(|m| m.contains_key(p)) {
                                a.folders
                                    .entry(p.to_owned())
                                    .or_default()
                                    .push(drive.to_owned());
                            }
                        }
                    }
                }
            }
            self.additions.insert(db_id.to_owned(), a);
        }
        self.additions.get_mut(db_id).expect("inserted")
    }

    // ----- writes (Downloader's write-only store adapter) -----

    #[inline(never)]
    pub fn set_base_path(&mut self, db_id: &str, base_path: &str) {
        let db = self.db_mut(db_id);
        if db.get("base_path").and_then(Json::as_str) == Some(base_path) {
            return;
        }
        let had = db.contains_key("base_path");
        db.insert("base_path", Json::from(base_path));
        if had {
            self.dirty = true;
        }
    }

    #[inline(never)]
    pub fn set_fingerprint(
        &mut self,
        db_id: &str,
        hash: &str,
        size: i64,
        timestamp: i64,
        filter: &str,
    ) {
        let fp = self.fingerprint_mut(db_id);
        let mut changed = false;
        for (k, v) in [
            ("hash", Json::from(hash)),
            ("size", Json::Int(size)),
            ("timestamp", Json::Int(timestamp)),
            ("filter", Json::from(filter)),
        ] {
            if fp.get(k) != Some(&v) {
                fp.insert(k, v);
                changed = true;
            }
        }
        if changed {
            self.dirty = true;
        }
    }

    #[inline(never)]
    pub fn invalidate_fingerprint(&mut self, db_id: &str) {
        self.set_fingerprint(db_id, NO_HASH, NO_SIZE, 0, "");
    }

    #[inline(never)]
    pub fn set_not_overwritten(&mut self, db_id: &str, full_paths: &[String]) {
        let mut current: Vec<String> = full_paths.to_vec();
        current.sort();
        let current =
            (!current.is_empty()).then(|| Json::Arr(current.into_iter().map(Json::Str).collect()));
        let fp = self.fingerprint_mut(db_id);
        if fp.get(NOT_OVERWRITTEN) == current.as_ref() {
            return;
        }
        match current {
            Some(c) => {
                fp.insert(NOT_OVERWRITTEN, c);
            }
            None => {
                fp.remove(NOT_OVERWRITTEN);
            }
        }
        self.dirty = true;
    }

    #[inline(never)]
    pub fn remove_zip_ids(&mut self, db_id: &str, zip_ids: &[String]) {
        if zip_ids.is_empty() {
            return;
        }
        let db = self.db_mut(db_id);
        if let Some(Json::Obj(zips)) = db.get_mut("zips") {
            for z in zip_ids {
                zips.remove(z);
            }
        }
        for field in ["files", "folders"] {
            if let Some(Json::Obj(m)) = db.get_mut(field) {
                for (_, d) in m.iter_mut() {
                    let Some(d) = d.as_obj_mut() else { continue };
                    if d.get("zip_id")
                        .and_then(Json::as_str)
                        .is_some_and(|z| zip_ids.iter().any(|r| r == z))
                    {
                        d.remove("zip_id");
                        d.remove("tags");
                    }
                }
            }
        }
        if let Some(Json::Obj(fzd)) = db.get_mut("filtered_zip_data") {
            for z in zip_ids {
                fzd.remove(z);
            }
            if fzd.is_empty() {
                db.remove("filtered_zip_data");
            }
        }
        self.dirty = true;
    }

    #[inline(never)]
    fn clean_external_additions(&mut self, db_id: &str, kind: &str, path: &str) {
        let a = self.additions(db_id);
        if kind == "files" {
            a.files.remove(path);
        } else {
            a.folders.remove(path);
        }
        let db = self.db_mut(db_id);
        let mut changed = false;
        if let Some(Json::Obj(ext)) = db.get_mut("external") {
            for (_, summary) in ext.iter_mut() {
                if let Some(Json::Obj(m)) = summary.get_mut(kind)
                    && m.remove(path).is_some()
                {
                    changed = true;
                }
            }
        }
        if changed {
            self.dirty = true;
        }
    }

    #[inline(never)]
    fn add_entry(&mut self, db_id: &str, kind: &str, path: &str, mut desc: Json) {
        self.clean_external_additions(db_id, kind, path);
        strip_tags(&mut desc);
        let entries = self.db_mut(db_id).obj_entry(kind);
        if let Some(stored) = entries.get(path)
            && equal_descriptions(stored, &desc, kind == "folders")
        {
            return;
        }
        entries.insert(path, desc);
        self.dirty = true;
    }

    #[inline(never)]
    pub fn add_file(&mut self, db_id: &str, path: &str, desc: Json) {
        let drives = self.additions(db_id).files.get(path).cloned();
        for d in drives.into_iter().flatten() {
            self.remove_external(db_id, "files", &d, path);
        }
        self.add_entry(db_id, "files", path, desc);
    }

    #[inline(never)]
    pub fn add_folder(&mut self, db_id: &str, path: &str, desc: Json) {
        self.add_entry(db_id, "folders", path, desc);
    }

    #[inline(never)]
    fn external_by_drive(&mut self, db_id: &str, drive: &str) -> &mut Map {
        let ext = self.db_mut(db_id).obj_entry("external");
        if !ext.contains_key(drive) {
            ext.insert(drive, map_of(&["files", "folders"]));
        }
        ext.obj_entry(drive)
    }

    #[inline(never)]
    fn add_external_entry(
        &mut self,
        db_id: &str,
        kind: &str,
        drive: &str,
        path: &str,
        mut desc: Json,
    ) {
        strip_tags(&mut desc);
        let entries = self.external_by_drive(db_id, drive).obj_entry(kind);
        if let Some(stored) = entries.get(path)
            && equal_descriptions(stored, &desc, kind == "folders")
        {
            return;
        }
        entries.insert(path, desc);
        self.dirty = true;
    }

    #[inline(never)]
    pub fn add_external_file(
        &mut self,
        db_id: &str,
        drive: &str,
        path: &str,
        desc: Json,
        repeated: bool,
    ) {
        let in_base = self
            .db(db_id)
            .get("files")
            .and_then(Json::as_obj)
            .is_some_and(|m| m.contains_key(path));
        if in_base && !repeated {
            self.remove_local(db_id, "files", path);
        }
        if !repeated {
            let drives = self.additions(db_id).files.get(path).cloned();
            for d in drives.into_iter().flatten() {
                if d != drive {
                    self.remove_external(db_id, "files", &d, path);
                }
            }
        }
        self.add_external_entry(db_id, "files", drive, path, desc);
    }

    #[inline(never)]
    pub fn add_external_folder(&mut self, db_id: &str, drive: &str, path: &str, desc: Json) {
        self.add_external_entry(db_id, "folders", drive, path, desc);
    }

    #[inline(never)]
    fn remove_external(&mut self, db_id: &str, kind: &str, drive: &str, path: &str) {
        let db = self.db_mut(db_id);
        let removed = db
            .get_mut("external")
            .and_then(|e| e.get_mut(drive))
            .and_then(|d| d.get_mut(kind))
            .and_then(Json::as_obj_mut)
            .is_some_and(|m| m.remove(path).is_some());
        if removed {
            self.dirty = true;
        }
    }

    #[inline(never)]
    fn remove_local(&mut self, db_id: &str, kind: &str, path: &str) {
        let db = self.db_mut(db_id);
        if db
            .get_mut(kind)
            .and_then(Json::as_obj_mut)
            .is_some_and(|m| m.remove(path).is_some())
        {
            self.dirty = true;
        }
    }

    #[inline(never)]
    pub fn remove_file(&mut self, db_id: &str, path: &str) {
        self.remove_local(db_id, "files", path);
    }

    #[inline(never)]
    pub fn remove_local_folder(&mut self, db_id: &str, path: &str) {
        self.remove_local(db_id, "folders", path);
    }

    #[inline(never)]
    pub fn remove_external_file(&mut self, db_id: &str, drive: &str, path: &str) {
        self.remove_external(db_id, "files", drive, path);
    }

    #[inline(never)]
    pub fn remove_external_folder(&mut self, db_id: &str, drive: &str, path: &str) {
        self.remove_external(db_id, "folders", drive, path);
    }

    #[inline(never)]
    fn remove_from_zips(&mut self, db_id: &str, kind: &str, path: &str) {
        let db = self.db_mut(db_id);
        let mut changed = false;
        if let Some(Json::Obj(zips)) = db.get_mut("zips") {
            for (_, z) in zips.iter_mut() {
                if let Some(Json::Obj(m)) = z.get_mut(kind)
                    && m.remove(path).is_some()
                {
                    changed = true;
                }
            }
        }
        if changed {
            self.dirty = true;
        }
    }

    #[inline(never)]
    pub fn remove_file_from_zips(&mut self, db_id: &str, path: &str) {
        if !self.db(db_id).contains_key("zips") {
            return;
        }
        self.clean_external_additions(db_id, "files", path);
        self.remove_from_zips(db_id, "files", path);
    }

    #[inline(never)]
    pub fn remove_local_folder_from_zips(&mut self, db_id: &str, path: &str) {
        if !self.db(db_id).contains_key("zips") {
            return;
        }
        self.remove_from_zips(db_id, "folders", path);
    }

    #[inline(never)]
    pub fn remove_external_folder_from_zips(&mut self, db_id: &str, drive: &str, path: &str) {
        if !self.db(db_id).contains_key("zips") {
            return;
        }
        self.additions(db_id).folders.remove(path);
        self.remove_external(db_id, "folders", drive, path);
        self.remove_from_zips(db_id, "folders", path);
    }

    /// Records an installed file, on its drive's store when it went to an
    /// external drive.
    #[inline(never)]
    pub fn add_file_pkg(&mut self, db_id: &str, pkg: &PathPkg, repeated: bool) {
        if pkg.is_pext_external() {
            let drive = pkg.pext.as_ref().expect("pext").drive.clone();
            self.add_external_file(db_id, &drive, &pkg.rel_path, pkg.desc.clone(), repeated);
        } else {
            self.add_file(db_id, &pkg.rel_path, pkg.desc.clone());
        }
    }

    #[inline(never)]
    pub fn remove_file_pkg(&mut self, db_id: &str, pkg: &PathPkg) {
        if pkg.is_pext_external() {
            let drive = pkg.drive.clone().unwrap_or_default();
            self.remove_external_file(db_id, &drive, &pkg.rel_path);
        } else {
            self.remove_file(db_id, &pkg.rel_path);
        }
    }

    #[inline(never)]
    pub fn add_folder_pkg(&mut self, db_id: &str, pkg: &PathPkg) {
        if pkg.is_pext_external() {
            let drive = pkg.pext.as_ref().expect("pext").drive.clone();
            self.add_external_folder(db_id, &drive, &pkg.rel_path, pkg.desc.clone());
        } else {
            self.add_folder(db_id, &pkg.rel_path, pkg.desc.clone());
        }
    }

    #[inline(never)]
    pub fn remove_folder_pkg(&mut self, db_id: &str, pkg: &PathPkg) {
        if pkg.is_pext_external() {
            let drive = pkg.drive.clone().unwrap_or_default();
            self.remove_external_folder(db_id, &drive, &pkg.rel_path);
        } else {
            self.remove_local_folder(db_id, &pkg.rel_path);
        }
    }

    /// `filtered_zip_data`: archive entries the filter excluded.
    #[inline(never)]
    pub fn save_filtered_zip_data(&mut self, db_id: &str, mut data: Map) {
        data.retain(|_, d| {
            let empty = |k: &str| d.get(k).and_then(Json::as_obj).is_none_or(Map::is_empty);
            !(empty("files") && empty("folders"))
        });
        let db = self.db_mut(db_id);
        if !data.is_empty() {
            if db.get("filtered_zip_data") == Some(&Json::Obj(data.clone())) {
                return;
            }
            db.insert("filtered_zip_data", Json::Obj(data));
            self.dirty = true;
        } else if db.remove("filtered_zip_data").is_some() {
            self.dirty = true;
        }
    }

    /// Records an archive's description and summary entries.
    #[inline(never)]
    pub fn add_zip_summary(
        &mut self,
        db_id: &str,
        zip_id: &str,
        fragment: &Fragment,
        description: &Json,
    ) {
        let zips = self.db_mut(db_id).obj_entry("zips");
        let same = zips
            .get(zip_id)
            .is_some_and(|z| zip_descriptions_equal(z, description));
        if !same {
            zips.insert(zip_id, description.clone());
            self.dirty = true;
        }
        for (p, d) in fragment.base_files.iter() {
            self.add_file(db_id, p, d.clone());
        }
        for (p, d) in fragment.base_folders.iter() {
            self.add_folder(db_id, p, d.clone());
        }
        for (drive, files, folders) in &fragment.external {
            for (p, d) in files.iter() {
                self.add_external_file(db_id, drive, p, d.clone(), false);
            }
            for (p, d) in folders.iter() {
                self.add_external_folder(db_id, drive, p, d.clone());
            }
        }
    }

    /// Drops empty external fragments (Downloader's `cleanup_externals`).
    #[inline(never)]
    pub fn cleanup_externals(&mut self, db_id: &str) {
        if !self.db(db_id).contains_key("external") {
            return;
        }
        let drives: Vec<String> = self
            .db(db_id)
            .get("external")
            .and_then(Json::as_obj)
            .map(|m| m.keys().map(str::to_owned).collect())
            .unwrap_or_default();
        for drive in drives {
            let mut changed = false;
            let ext = self.external_by_drive(db_id, &drive);
            let has_files = ext.contains_key("files");
            let has_folders = ext.contains_key("folders");
            if has_files && !has_folders {
                ext.insert("folders", Json::obj());
                changed = true;
            } else if !has_files && has_folders {
                ext.insert("files", Json::obj());
                changed = true;
            }
            let empty = |k: &str| ext.get(k).and_then(Json::as_obj).is_some_and(Map::is_empty);
            if empty("files") && empty("folders") {
                ext.remove("files");
                ext.remove("folders");
                changed = true;
            }
            let now_empty = ext.is_empty();
            if now_empty {
                if let Some(Json::Obj(e)) = self.db_mut(db_id).get_mut("external") {
                    e.remove(&drive);
                }
                changed = true;
            }
            if changed {
                self.dirty = true;
            }
        }
        // entries recorded both on the SD card and on a drive: the drive
        // wins
        let additions = self.additions(db_id).clone();
        let db = self.db_mut(db_id);
        let mut changed = false;
        let ext_has = |db: &Map, drive: &str, kind: &str, path: &str| {
            db.get("external")
                .and_then(|e| e.get(drive))
                .and_then(|d| d.get(kind))
                .and_then(Json::as_obj)
                .is_some_and(|m| m.contains_key(path))
        };
        for (path, drives) in &additions.files {
            let removed = db
                .get_mut("files")
                .and_then(Json::as_obj_mut)
                .is_some_and(|m| m.remove(path).is_some());
            if removed && drives.iter().any(|d| !ext_has(db, d, "files", path)) {
                changed = true;
            }
        }
        // Downloader looks the folders' drives up in the files' table here
        // (never found), so removing a folder alone is not a change.
        for path in additions.folders.keys() {
            db.get_mut("folders")
                .and_then(Json::as_obj_mut)
                .map(|m| m.remove(path));
        }
        if db
            .get("external")
            .and_then(Json::as_obj)
            .is_some_and(Map::is_empty)
        {
            db.remove("external");
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
    }

    /// Downloader's `_clean_store`, run on every processed database's
    /// store before it is saved.
    #[inline(never)]
    pub fn clean_db(&mut self, db_id: &str) {
        let db = self.db_mut(db_id);
        for field in ["files", "folders"] {
            if let Some(Json::Obj(m)) = db.get_mut(field) {
                for (_, d) in m.iter_mut() {
                    strip_tags(d);
                }
            }
        }
        if let Some(Json::Obj(zips)) = db.get_mut("zips") {
            for (_, z) in zips.iter_mut() {
                let Some(z) = z.as_obj_mut() else { continue };
                if let Some(Json::Obj(c)) = z.get_mut("contents_file") {
                    c.remove("zipped_files");
                }
                if let Some(Json::Obj(s)) = z.get_mut("summary_file") {
                    s.remove("unzipped_json");
                }
                z.remove("internal_summary");
            }
        }
    }

    /// Sets `store_replica` for a database.
    #[inline(never)]
    pub fn set_replica(&mut self, db_id: &str, path: &str) {
        if self.dbs().contains_key(db_id) && path.starts_with('/') {
            self.replicas.retain(|(d, _)| d != db_id);
            self.replicas.push((db_id.to_owned(), path.to_owned()));
        }
    }

    /// Writes the store as Downloader does (when something changed):
    /// replicas, the main JSON, the fingerprints, the external drives'
    /// stores and manifests, then `<stem>.last_successful_run`.
    /// `connected`: the store drives (connected drives except the base
    /// paths). Every file is written atomically.
    #[inline(never)]
    pub fn save(mut self, paths: &StorePaths, connected: &[String]) -> Result<bool, StoreError> {
        assert!(
            !self.hashes_only,
            "a store loaded for a check (its files' hashes alone) is never saved"
        );
        if !self.dirty {
            return Ok(false);
        }
        for (db_id, file) in &self.replicas {
            if let Some(Json::Obj(db)) = self.dbs().get(db_id) {
                write_json(Path::new(file), db).map_err(StoreError::Io)?;
            }
        }
        // split the external fragments out
        let mut external_stores: Vec<(String, Map)> = Vec::new();
        for (db_id, db) in self.dbs_mut().iter_mut() {
            let Some(db) = db.as_obj_mut() else { continue };
            let Some(Json::Obj(ext)) = db.remove("external") else {
                continue;
            };
            for (drive, fragment) in ext.into_entries() {
                let i = match external_stores.iter().position(|(d, _)| *d == drive) {
                    Some(i) => i,
                    None => {
                        external_stores.push((drive.clone(), new_local_store(false)));
                        external_stores.len() - 1
                    }
                };
                external_stores[i]
                    .1
                    .get_mut("dbs")
                    .and_then(Json::as_obj_mut)
                    .expect("dbs")
                    .insert(db_id, fragment);
            }
        }
        let fp_ids: HashSet<String> = self.fingerprints().keys().map(str::to_owned).collect();
        let mut manifests: Vec<(String, Map)> = Vec::new();
        let mut expected: HashMap<String, Vec<String>> = HashMap::new();
        for (drive, store) in &external_stores {
            let mut manifest = Map::new();
            if let Some(Json::Obj(dbs)) = store.get("dbs") {
                for (db_id, fragment) in dbs.iter() {
                    if fp_ids.contains(db_id) {
                        let fp = fragment_fingerprint(fragment);
                        expected
                            .entry(db_id.to_owned())
                            .or_default()
                            .push(fp.clone());
                        manifest.insert(db_id, Json::Str(fp));
                    }
                }
            }
            manifests.push((drive.clone(), manifest));
        }
        let db_ids: HashSet<String> = self.dbs().keys().map(str::to_owned).collect();
        for (db_id, fp) in self.fingerprints_mut().iter_mut() {
            if !db_ids.contains(db_id) {
                continue;
            }
            let mut list = expected.get(db_id).cloned().unwrap_or_default();
            list.sort();
            if let Some(m) = fp.as_obj_mut() {
                m.insert(
                    EXTERNAL_FINGERPRINTS_KEY,
                    Json::Arr(list.into_iter().map(Json::Str).collect()),
                );
            }
        }
        let main = paths.path(STORE_JSON);
        write_json(&main, &self.root).map_err(StoreError::Io)?;
        write_json(&paths.path(STORE_FINGERPRINTS), self.fingerprints()).map_err(StoreError::Io)?;
        let old = paths.path(STORE_ZIP);
        if old.is_file() && main.is_file() {
            let _ = std::fs::remove_file(&old);
        }
        let mut remaining: Vec<&String> = connected.iter().collect();
        for (drive, store) in &external_stores {
            let store_path = Path::new(drive).join(EXTERNAL_STORE);
            let manifest_path = Path::new(drive).join(EXTERNAL_STORE_FINGERPRINTS);
            let manifest = manifests.iter().find(|(d, _)| d == drive).map(|(_, m)| m);
            let result = write_json(&store_path, store).and_then(|()| match manifest {
                Some(m) if !m.is_empty() => write_json(&manifest_path, m),
                _ => remove_if_file(&manifest_path),
            });
            if let Err(e) = result {
                self.warnings.push(format!(
                    "ERROR: Could not save \"{}\" ({e}). Is your drive \"{drive}\" connected and writable?",
                    store_path.display()
                ));
                let _ = remove_if_file(&manifest_path);
            }
            remaining.retain(|d| *d != drive);
        }
        for drive in remaining {
            let _ = remove_if_file(&Path::new(drive).join(EXTERNAL_STORE));
            let _ = remove_if_file(&Path::new(drive).join(EXTERNAL_STORE_FINGERPRINTS));
        }
        let run = paths.path(&last_successful_run(&paths.stem));
        touch(&run).map_err(StoreError::Io)?;
        Ok(true)
    }
}

impl Default for LocalStore {
    #[inline(never)]
    fn default() -> Self {
        Self::new()
    }
}

fn remove_if_file(p: &Path) -> io::Result<()> {
    if p.is_file() {
        std::fs::remove_file(p)
    } else {
        Ok(())
    }
}

/// `Path.touch()`: creates the file or updates its times.
pub fn touch(p: &Path) -> io::Result<()> {
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)?;
    f.set_modified(std::time::SystemTime::now())
}

/// Writes `value` as Python's `json.dumps` text, atomically, creating the
/// parent folders.
pub fn write_json(path: &Path, value: &Map) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = json::to_python_string(&Json::Obj(value.clone()));
    // Downloader bug fixed: a store file was written through a symlink, so
    // a USB stick whose `.downloader_db.json` links to `linux/zImage_dtb`
    // had the kernel overwritten with JSON. The link itself is replaced.
    crate::app::mister::system::atomic::replace_atomic(path, text.as_bytes(), None)
}

/// Descriptions without `zip_id` do not keep their `tags` in the store.
fn strip_tags(desc: &mut Json) {
    if let Some(m) = desc.as_obj_mut()
        && !m.contains_key("zip_id")
    {
        m.remove("tags");
    }
}

/// Files must be equal; a stored folder may have more fields than the
/// new description, but the common ones must be equal.
fn equal_descriptions(stored: &Json, new: &Json, is_folder: bool) -> bool {
    if !is_folder {
        return stored == new;
    }
    let (Some(s), Some(n)) = (stored.as_obj(), new.as_obj()) else {
        return stored == new;
    };
    if n.len() > s.len() {
        return false;
    }
    s.iter().all(|(k, v)| n.get(k).is_none_or(|nv| nv == v))
}

fn zip_descriptions_equal(a: &Json, b: &Json) -> bool {
    let (Some(a), Some(b)) = (a.as_obj(), b.as_obj()) else {
        return false;
    };
    let keys = |m: &Map| -> HashSet<String> {
        m.keys()
            .filter(|k| *k != "internal_summary")
            .map(str::to_owned)
            .collect()
    };
    if keys(a) != keys(b) {
        return false;
    }
    for (k, v) in a.iter() {
        if k == "internal_summary" {
            continue;
        }
        if k == "summary_file" || k == "contents_file" {
            let w = b.get(k);
            if ["hash", "size", "url"]
                .iter()
                .any(|f| v.get(f) != w.and_then(|w| w.get(f)))
            {
                return false;
            }
        } else if b.get(k) != Some(v) {
            return false;
        }
    }
    true
}

/// An archive's entries, split by where they were installed.
#[derive(Debug, Default, Clone)]
pub struct Fragment {
    pub base_files: Map,
    pub base_folders: Map,
    /// `(drive, files, folders)`.
    pub external: Vec<(String, Map, Map)>,
}

// ---------------------------------------------------------------------
// Read-only views
// ---------------------------------------------------------------------

/// Which entries of a database store a view sees.
#[derive(Debug, Clone, Copy)]
pub enum Sel<'a> {
    All,
    /// Only the paths of one archive summary (`files`, `folders`).
    Only(&'a HashSet<String>, &'a HashSet<String>),
    /// Everything but the paths of the processed archives.
    Except(&'a HashSet<String>, &'a HashSet<String>),
}

/// A read-only view of a database's store.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub store: &'a Map,
    pub sel: Sel<'a>,
}

impl<'a> View<'a> {
    #[inline(never)]
    pub fn with(self, sel: Sel<'a>) -> Self {
        Self {
            store: self.store,
            sel,
        }
    }

    #[inline(never)]
    fn sees(&self, kind: &str, path: &str) -> bool {
        match self.sel {
            Sel::All => true,
            Sel::Only(f, d) => {
                if kind == "files" {
                    f.contains(path)
                } else {
                    d.contains(path)
                }
            }
            Sel::Except(f, d) => {
                if kind == "files" {
                    !f.contains(path)
                } else {
                    !d.contains(path)
                }
            }
        }
    }

    #[inline(never)]
    fn base(&self, kind: &str) -> Option<&'a Map> {
        self.store.get(kind).and_then(Json::as_obj)
    }

    /// The external fragments, `(drive, fragment)`.
    #[inline(never)]
    pub fn externals(&self) -> Vec<(&'a str, &'a Map)> {
        match self.store.get("external").and_then(Json::as_obj) {
            Some(m) => m
                .iter()
                .filter_map(|(d, f)| f.as_obj().map(|f| (d, f)))
                .collect(),
            None => Vec::new(),
        }
    }

    #[inline(never)]
    pub fn has_externals(&self) -> bool {
        self.store.contains_key("external")
    }

    #[inline(never)]
    pub fn base_path(&self) -> Option<&'a str> {
        self.store.get("base_path").and_then(Json::as_str)
    }

    /// A base entry (on the SD card).
    #[inline(never)]
    pub fn get(&self, kind: &str, path: &str) -> Option<&'a Json> {
        if !self.sees(kind, path) {
            return None;
        }
        self.base(kind)?.get(path)
    }

    /// An entry on an external drive.
    #[inline(never)]
    pub fn get_external(&self, kind: &str, drive: &str, path: &str) -> Option<&'a Json> {
        if !self.sees(kind, path) {
            return None;
        }
        self.store
            .get("external")?
            .get(drive)?
            .get(kind)?
            .as_obj()?
            .get(path)
    }

    /// All entries of `kind`, the SD card's first, then each drive's
    /// (a path appears once, with its first description).
    #[inline(never)]
    pub fn all(&self, kind: &str) -> Vec<(&'a str, &'a Json)> {
        let mut seen: HashSet<&'a str> = HashSet::new();
        let mut out = Vec::new();
        let mut maps: Vec<&'a Map> = Vec::new();
        if let Some(m) = self.base(kind) {
            maps.push(m);
        }
        for (_, f) in self.externals() {
            if let Some(m) = f.get(kind).and_then(Json::as_obj) {
                maps.push(m);
            }
        }
        for m in maps {
            for (p, d) in m.iter() {
                if self.sees(kind, p) && seen.insert(p) {
                    out.push((p, d));
                }
            }
        }
        out
    }

    /// Whether the stored hash of `pkg` differs from its database hash (or
    /// is not recorded where the file is).
    #[inline(never)]
    pub fn invalid_hash(&self, pkg: &PathPkg) -> bool {
        let stored = if pkg.is_pext_external() {
            self.get_external("files", pkg.drive.as_deref().unwrap_or(""), &pkg.rel_path)
        } else {
            self.get("files", &pkg.rel_path)
        };
        match stored {
            Some(d) => d.get("hash") != pkg.desc.get("hash"),
            None => true,
        }
    }

    /// The other places `path` is recorded: `(is_external, drive)`.
    #[inline(never)]
    pub fn other_drives_for_file(&self, path: &str, drive: Option<&str>) -> Vec<(bool, String)> {
        let base = self.base_path().unwrap_or("");
        let drive = drive.unwrap_or(base);
        let mut out: Vec<(bool, String)> = self
            .externals()
            .into_iter()
            .filter(|(d, f)| {
                *d != drive
                    && f.get("files")
                        .and_then(Json::as_obj)
                        .is_some_and(|m| m.contains_key(path))
            })
            .map(|(d, _)| (true, d.to_owned()))
            .collect();
        if drive != base && self.base("files").is_some_and(|m| m.contains_key(path)) {
            out.push((false, base.to_owned()));
        }
        out
    }

    /// The other places a folder is recorded: `(is_external, drive)`.
    #[inline(never)]
    pub fn other_drives_for_folder(&self, path: &str, drive: Option<&str>) -> Vec<(bool, String)> {
        let base = self.base_path().unwrap_or("");
        let mut out: Vec<(bool, String)> = self
            .externals()
            .into_iter()
            .filter(|(d, f)| {
                Some(*d) != drive
                    && f.get("folders")
                        .and_then(Json::as_obj)
                        .is_some_and(|m| m.contains_key(path))
            })
            .map(|(d, _)| (true, d.to_owned()))
            .collect();
        if drive != Some(base) && self.base("folders").is_some_and(|m| m.contains_key(path)) {
            out.push((false, base.to_owned()));
        }
        out
    }

    /// The stored archive summaries rebuilt from the entries carrying a
    /// `zip_id` (and the filtered ones), with the summary file's hash.
    #[inline(never)]
    pub fn zip_summaries(&self) -> HashMap<String, (Map, Map, String)> {
        let mut grouped: HashMap<String, (Map, Map, String)> = HashMap::new();
        let mut add = |zip_id: &str, kind: &str, p: &str, d: &Json| {
            let g = grouped
                .entry(zip_id.to_owned())
                .or_insert_with(|| (Map::new(), Map::new(), String::new()));
            if kind == "files" {
                g.0.insert(p, d.clone());
            } else {
                g.1.insert(p, d.clone());
            }
        };
        for kind in ["files", "folders"] {
            if let Some(m) = self.base(kind) {
                for (p, d) in m.iter() {
                    if let Some(z) = d.str_of("zip_id") {
                        add(z, kind, p, d);
                    }
                }
            }
        }
        for kind in ["files", "folders"] {
            for (_, f) in self.externals() {
                if let Some(m) = f.get(kind).and_then(Json::as_obj) {
                    for (p, d) in m.iter() {
                        if let Some(z) = d.str_of("zip_id") {
                            add(z, kind, p, d);
                        }
                    }
                }
            }
        }
        if let Some(Json::Obj(fzd)) = self.store.get("filtered_zip_data") {
            for (zip_id, data) in fzd.iter() {
                for kind in ["files", "folders"] {
                    if let Some(m) = data.get(kind).and_then(Json::as_obj) {
                        for (p, d) in m.iter() {
                            add(zip_id, kind, p, d);
                        }
                    }
                }
            }
        }
        let zips = self.store.get("zips").and_then(Json::as_obj);
        for (zip_id, g) in grouped.iter_mut() {
            let z = zips.and_then(|z| z.get(zip_id));
            g.2 = z
                .and_then(|z| z.get("summary_file"))
                .and_then(|s| s.str_of("hash"))
                .unwrap_or(NO_HASH_IN_STORE)
                .to_owned();
            let is_pext = z.is_some_and(|z| {
                z.get("target_folder_path").is_some() && z.str_of("path") == Some("pext")
            });
            if is_pext {
                for m in [&mut g.0, &mut g.1] {
                    for (_, d) in m.iter_mut() {
                        if let Some(d) = d.as_obj_mut() {
                            d.insert("path", Json::from("pext"));
                        }
                    }
                }
            }
        }
        grouped
    }

    /// Paths recorded with the same name: case-insensitively on the SD
    /// card, exactly on external drives.
    #[inline(never)]
    pub fn matching_files(
        &self,
        names: &HashSet<String>,
        lowered: &HashSet<String>,
    ) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(m) = self.base("files") {
            out.extend(
                m.keys()
                    .filter(|k| lowered.contains(&k.to_lowercase()))
                    .map(str::to_owned),
            );
        }
        for (_, f) in self.externals() {
            if let Some(m) = f.get("files").and_then(Json::as_obj) {
                for k in m.keys() {
                    if names.contains(k) && !out.iter().any(|o| o == k) {
                        out.push(k.to_owned());
                    }
                }
            }
        }
        out
    }

    /// The lowercased paths of `kind` that match `lowered` case-insensitively,
    /// on the SD card and on external drives.
    #[inline(never)]
    pub fn matching_paths_ci(&self, kind: &str, lowered: &HashSet<String>) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut scan = |m: &Map| {
            for k in m.keys() {
                let l = k.to_lowercase();
                if lowered.contains(&l) {
                    out.insert(l);
                }
            }
        };
        if let Some(m) = self.base(kind) {
            scan(m);
        }
        for (_, f) in self.externals() {
            if let Some(m) = f.get(kind).and_then(Json::as_obj) {
                scan(m);
            }
        }
        out
    }

    /// The fingerprints of the external fragments (one per drive).
    #[inline(never)]
    pub fn external_fragment_fingerprints(&self) -> Vec<String> {
        self.externals()
            .into_iter()
            .map(|(_, f)| fragment_fingerprint(&Json::Obj(f.clone())))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::json::parse;
    use super::*;

    fn obj(text: &str) -> Map {
        parse(text.as_bytes()).unwrap().as_obj().unwrap().clone()
    }

    #[test]
    fn single_member_json() {
        use crate::core::utils::zip::test_zip::entries;
        let z = entries(&[("db.json", br#"{"a": 1}"#, true)]);
        assert_eq!(
            parse_single_member(io::Cursor::new(z), json::Keep::All).unwrap(),
            parse(br#"{"a": 1}"#).unwrap()
        );
        let z = entries(&[("a", b"", false), ("b", b"", false)]);
        let e = parse_single_member(io::Cursor::new(z), json::Keep::All).unwrap_err();
        assert_eq!(
            e.to_string(),
            "zip: Could not load zipped json, because it has 2 elements!"
        );
        // the member's CRC, checked at its end, wins over the document
        let z = crate::core::utils::zip::test_zip::build(&[
            crate::core::utils::zip::test_zip::Member::file("db.json", br#"{"a": "#).crc(1),
        ]);
        assert_eq!(
            parse_single_member(io::Cursor::new(z), json::Keep::All)
                .unwrap_err()
                .to_string(),
            "zip: CRC-32 mismatch"
        );
    }

    #[test]
    fn json_files_past_their_limit_are_too_large() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("s.json");
        std::fs::write(&p, b"{}      ").unwrap();
        assert!(load_json_file_max(&p, 8).is_ok());
        let e = load_json_file_max(&p, 7).unwrap_err();
        assert!(e.to_string().ends_with("is too large"), "{e}");
        std::fs::write(&p, b"{\"a\" 1}").unwrap();
        let e = load_json_file_max(&p, 3).unwrap_err();
        assert!(e.to_string().ends_with("is too large"), "{e}");
        let e = load_json_file_max(&p, 100).unwrap_err();
        assert_eq!(
            e.to_string(),
            "invalid JSON at byte 5: expecting ':' delimiter"
        );
    }

    #[test]
    fn migrates_an_old_store_to_13() {
        // a version 0 store: databases at the top level, folders as lists
        let mut s = obj(
            r#"{"Distribution_MiSTer": {"files": {"|games/NES/a.pal": {"hash": "h", "size": 1}, "b": {"hash": "x", "size": 2}}, "folders": ["games", "|games/NES"], "zips": {}}}"#,
        );
        migrate(&mut s, "/media/fat/", &|| {}).unwrap();
        assert_eq!(s.get("migration_version"), Some(&Json::Int(13)));
        assert_eq!(s.get("internal"), Some(&Json::Bool(true)));
        assert!(s.contains_key("db_fingerprints"));
        assert!(!s.contains_key("db_sigs"));
        let db = s.get("dbs").unwrap().get("distribution_mister").unwrap();
        assert_eq!(db.str_of("base_path"), Some("/media/fat"));
        let files = db.get("files").unwrap().as_obj().unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["b", "games/NES/a.pal"]);
        assert_eq!(
            files.get("games/NES/a.pal").unwrap().str_of("path"),
            Some("pext")
        );
        let folders = db.get("folders").unwrap().as_obj().unwrap();
        assert!(folders.contains_key("games/NES"));
    }

    #[test]
    fn newer_stores_are_refused() {
        let mut s = obj(r#"{"dbs": {}, "db_fingerprints": {}, "migration_version": 14}"#);
        assert!(matches!(
            migrate(&mut s, "/media/fat", &|| {}),
            Err(StoreError::Newer(14))
        ));
    }

    #[test]
    fn fingerprints_of_external_fragments() {
        let f = parse(br#"{"folders": {}, "files": {"a": {"size": 1, "hash": "h"}}}"#).unwrap();
        // md5 of {"files":{"a":{"hash":"h","size":1}},"folders":{}}
        assert_eq!(
            fragment_fingerprint(&f),
            format!(
                "{:x}",
                md5::compute(br#"{"files":{"a":{"hash":"h","size":1}},"folders":{}}"#)
            )
        );
        assert!(fingerprints_covered(
            &["a".into()],
            &["a".into(), "b".into()]
        ));
        assert!(!fingerprints_covered(
            &["a".into(), "a".into()],
            &["a".into()]
        ));
    }

    #[test]
    fn write_ops_track_changes() {
        let mut s = LocalStore::new();
        s.ensure_db("db");
        assert!(!s.needs_save());
        s.set_base_path("db", "/media/fat");
        assert!(!s.needs_save(), "first base_path is not a change");
        s.add_file(
            "db",
            "a",
            parse(br#"{"hash": "h", "size": 1, "tags": [1]}"#).unwrap(),
        );
        assert!(s.needs_save());
        assert_eq!(
            s.db("db")
                .get("files")
                .unwrap()
                .get("a")
                .unwrap()
                .get("tags"),
            None
        );
        s.dirty = false;
        s.add_file("db", "a", parse(br#"{"hash": "h", "size": 1}"#).unwrap());
        assert!(!s.needs_save());
        s.add_folder("db", "f", parse(br#"{"path": "pext", "x": 1}"#).unwrap());
        s.dirty = false;
        // a stored folder with more fields is equal
        s.add_folder("db", "f", parse(br#"{"path": "pext"}"#).unwrap());
        assert!(!s.needs_save());
        s.set_fingerprint("db", "h", 3, 4, "");
        assert!(s.needs_save());
        s.dirty = false;
        s.set_not_overwritten("db", &[]);
        assert!(!s.needs_save());
        s.set_not_overwritten("db", &["/media/fat/b".into(), "/media/fat/a".into()]);
        assert_eq!(
            s.fingerprint("db").unwrap().get(NOT_OVERWRITTEN),
            Some(&parse(br#"["/media/fat/a", "/media/fat/b"]"#).unwrap())
        );
    }

    #[test]
    fn external_entries_move_between_drives() {
        let mut s = LocalStore::new();
        s.ensure_db("db");
        s.add_external_file(
            "db",
            "/media/usb0",
            "games/NES/a",
            parse(br#"{"hash": "h", "size": 1, "path": "pext"}"#).unwrap(),
            false,
        );
        s.add_external_folder(
            "db",
            "/media/usb0",
            "games/NES",
            parse(br#"{"path": "pext"}"#).unwrap(),
        );
        let v = s.view("db");
        assert!(
            v.get_external("files", "/media/usb0", "games/NES/a")
                .is_some()
        );
        assert_eq!(
            v.other_drives_for_file("games/NES/a", Some("/media/fat")),
            [(true, "/media/usb0".to_owned())]
        );
        // now installed on the SD card: the drive's entry goes
        s.additions.clear();
        s.add_file(
            "db",
            "games/NES/a",
            parse(br#"{"hash": "h", "size": 1, "path": "pext"}"#).unwrap(),
        );
        assert!(
            s.view("db")
                .get_external("files", "/media/usb0", "games/NES/a")
                .is_none()
        );
        s.remove_external_folder("db", "/media/usb0", "games/NES");
        s.cleanup_externals("db");
        assert!(!s.db("db").contains_key("external"));
    }

    #[test]
    fn saves_like_downloader_and_reloads() {
        let t = tempfile::tempdir().unwrap();
        let usb = t.path().join("usb0");
        std::fs::create_dir_all(&usb).unwrap();
        let usb = usb.to_string_lossy().into_owned();
        let paths = StorePaths {
            system: t.path().join("fat"),
            stem: "downloader".into(),
        };
        let mut s = LocalStore::new();
        s.ensure_db("db");
        s.set_base_path("db", "/media/fat");
        s.add_file("db", "a", parse(br#"{"hash": "h", "size": 1}"#).unwrap());
        s.add_external_file(
            "db",
            &usb,
            "games/NES/x",
            parse(br#"{"hash": "y", "size": 2, "path": "pext"}"#).unwrap(),
            false,
        );
        s.set_fingerprint("db", "dbhash", 10, 20, "");
        assert!(s.save(&paths, std::slice::from_ref(&usb)).unwrap());
        let main = std::fs::read_to_string(paths.path(STORE_JSON)).unwrap();
        assert!(main.starts_with(r#"{"dbs": {"db": {"zips": {}, "folders": {}, "files": {"a": {"hash": "h", "size": 1}}, "base_path": "/media/fat"}}, "db_fingerprints": {"db": {"hash": "dbhash", "size": 10, "timestamp": 20, "filter": "", "external_store_fingerprints": [""#), "{main}");
        assert!(paths.path(STORE_FINGERPRINTS).is_file());
        assert!(paths.path(&last_successful_run("downloader")).is_file());
        let ext = std::fs::read_to_string(Path::new(&usb).join(EXTERNAL_STORE)).unwrap();
        assert!(ext.contains(r#""internal": false"#));
        let manifest = load_external_fingerprints(std::slice::from_ref(&usb));
        let fps = load_fingerprints(&paths).unwrap();
        let expected = fps
            .get("db")
            .unwrap()
            .get(EXTERNAL_FINGERPRINTS_KEY)
            .unwrap()
            .as_arr()
            .unwrap()[0]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(manifest.get("db").unwrap(), &vec![expected]);
        let back = LocalStore::load(
            &paths,
            "/media/fat",
            std::slice::from_ref(&usb),
            &["db".into()],
        )
        .unwrap();
        assert!(
            back.view("db")
                .get_external("files", &usb, "games/NES/x")
                .is_some()
        );
        assert!(back.view("db").get("files", "a").is_some());
    }

    #[test]
    fn unreadable_store_is_replaced_by_an_empty_one() {
        let t = tempfile::tempdir().unwrap();
        let paths = StorePaths {
            system: t.path().to_path_buf(),
            stem: "downloader".into(),
        };
        std::fs::create_dir_all(paths.path("Scripts/.config/downloader")).unwrap();
        std::fs::write(paths.path(STORE_JSON), b"{broken").unwrap();
        let s = LocalStore::load(&paths, "/media/fat", &[], &[]).unwrap();
        assert!(s.dbs().is_empty());
        assert_eq!(s.warnings.len(), 1);
    }

    /// `root` with the SD card store's files' descriptions cut to their
    /// hash.
    fn hashes_of(root: &Map) -> Map {
        let mut root = root.clone();
        if let Some(Json::Obj(dbs)) = root.get_mut("dbs") {
            for db in dbs.values_mut() {
                if let Some(Json::Obj(files)) = db.get_mut("files") {
                    for d in files.values_mut() {
                        if let Some(d) = d.as_obj_mut() {
                            d.retain(|k, _| k == "hash");
                        }
                    }
                }
            }
        }
        root
    }

    #[test]
    fn a_check_loads_the_same_hashes() {
        let t = tempfile::tempdir().unwrap();
        let paths = StorePaths {
            system: t.path().to_path_buf(),
            stem: "downloader".into(),
        };
        std::fs::create_dir_all(paths.path("Scripts/.config/downloader")).unwrap();
        let usb = t.path().join("usb0").to_string_lossy().into_owned();
        std::fs::create_dir_all(&usb).unwrap();
        std::fs::write(
            Path::new(&usb).join(EXTERNAL_STORE),
            format!(
                r#"{{"dbs": {{"a": {{"files": {{"games/x": {{"hash": "e", "size": 3, "tags": [1]}}}}, "folders": {{}}}}}}, "migration_version": {LATEST_MIGRATION}}}"#
            ),
        )
        .unwrap();
        let ids = ["a".to_owned(), "distribution_mister".to_owned()];
        for store in [
            // current, with what migrations and repairs touch
            format!(
                r#"{{"dbs": {{"a": {{"files": {{"|games/NES/a.pal": {{"hash": "h", "size": 1, "zip_id": "z"}}, "b": {{"hash": "x", "size": 2, "tags": [1, 2]}}, "c": "odd", "d": {{"size": 9}}}}, "folders": {{"f": {{"zip_id": "z"}}}}, "zips": {{"z": {{"target_folder_path": "|games/NES/", "kind": "extract_all_contents"}}}}}}, "b": null}}, "db_fingerprints": {{"a": {{"hash": "h", "size": 1, "filter": ""}}}}, "migration_version": {LATEST_MIGRATION}}}"#
            ),
            // version 10: migrations 11 to 13 run
            r#"{"dbs": {"a": {"files": {"|games/NES/a.pal": {"hash": "h", "size": 1, "zip_id": "z"}, "games/NES/a.pal": {"hash": "y", "size": 1}, "b": {"hash": "x", "size": 2, "zip_id": "z"}}, "folders": {"|games/NES": {}}, "zips": {"z": {"target_folder_path": "|games/NES/", "kind": "extract_all_contents", "internal_summary": {"files": {"|q": {"hash": "q"}}}}}, "filtered_zip_data": {"z": {"files": {"|r": {"hash": "r", "zip_id": "z"}}}}}}, "db_sigs": {"a": {"hash": "h"}}, "migration_version": 10}"#.to_owned(),
            // version 0: databases at the top level
            r#"{"Distribution_MiSTer": {"files": {"|games/NES/a.pal": {"hash": "h", "size": 1}, "b": {"hash": "x", "size": 2}}, "folders": ["games", "|games/NES"], "zips": {}}}"#.to_owned(),
        ] {
            std::fs::write(paths.path(STORE_JSON), &store).unwrap();
            let whole =
                LocalStore::load(&paths, "/media/fat", std::slice::from_ref(&usb), &ids).unwrap();
            let hashes =
                LocalStore::load_hashes(&paths, "/media/fat", std::slice::from_ref(&usb), &ids)
                    .unwrap();
            assert_eq!(hashes_of(&hashes.root), hashes_of(&whole.root), "{store}");
            assert_eq!(hashes.warnings, whole.warnings);
            // the drive's store is whole: its fingerprint hashes it
            assert_eq!(
                hashes.view("a").externals(),
                whole.view("a").externals(),
                "{store}"
            );
        }
        // the current store's descriptions hold their hash alone
        std::fs::write(
            paths.path(STORE_JSON),
            format!(
                r#"{{"dbs": {{"a": {{"files": {{"b": {{"hash": "x", "size": 2}}}}}}}}, "db_fingerprints": {{}}, "migration_version": {LATEST_MIGRATION}}}"#
            ),
        )
        .unwrap();
        let hashes = LocalStore::load_hashes(&paths, "/media/fat", &[], &ids).unwrap();
        assert_eq!(
            hashes.view("a").get("files", "b"),
            Some(&Json::Obj(obj(r#"{"hash": "x"}"#)))
        );
    }

    #[test]
    #[should_panic(expected = "never saved")]
    fn a_check_store_is_never_saved() {
        let t = tempfile::tempdir().unwrap();
        let paths = StorePaths {
            system: t.path().to_path_buf(),
            stem: "downloader".into(),
        };
        let s = LocalStore::load_hashes(&paths, "/media/fat", &[], &[]).unwrap();
        let _ = s.save(&paths, &[]);
    }

    #[test]
    fn stores_of_the_wrong_shape_are_repaired() {
        let t = tempfile::tempdir().unwrap();
        let paths = StorePaths {
            system: t.path().to_path_buf(),
            stem: "downloader".into(),
        };
        std::fs::create_dir_all(paths.path("Scripts/.config/downloader")).unwrap();
        std::fs::write(
            paths.path(STORE_JSON),
            format!(
                r#"{{"dbs": {{"a": null, "b": {{"files": [], "folders": 1, "zips": "x", "external": 5}}, "c": {{"external": {{"/media/usb1": null, "/media/usb2": {{"files": []}}}}}}}}, "db_fingerprints": {{"a": null}}, "migration_version": {LATEST_MIGRATION}}}"#
            ),
        )
        .unwrap();
        let usb = t.path().join("usb0").to_string_lossy().into_owned();
        std::fs::create_dir_all(&usb).unwrap();
        std::fs::write(
            Path::new(&usb).join(EXTERNAL_STORE),
            format!(
                r#"{{"dbs": {{"a": null, "b": {{"files": [], "folders": {{}}}}, "c": 3}}, "migration_version": {LATEST_MIGRATION}}}"#
            ),
        )
        .unwrap();
        let ids = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let mut s =
            LocalStore::load(&paths, "/media/fat", std::slice::from_ref(&usb), &ids).unwrap();
        // everything an update does to a store works on each of them
        for id in &ids {
            s.ensure_db(id);
            let _ = s.view(id).all("files");
            s.add_file(id, "x", obj(r#"{"hash": "h", "size": 1}"#).into());
            s.add_external_file(
                id,
                &usb,
                "games/NES/y",
                obj(r#"{"hash": "h"}"#).into(),
                false,
            );
            s.add_external_folder(id, &usb, "games/NES", Json::obj());
            s.remove_external_file(id, "/media/usb2", "z");
            s.cleanup_externals(id);
            s.clean_db(id);
            assert!(s.view(id).get("files", "x").is_some());
        }
        assert!(!s.warnings.is_empty());
    }

    #[test]
    fn zip_summaries_group_entries() {
        let s = obj(
            r#"{"zips": {"z": {"summary_file": {"hash": "sh"}, "target_folder_path": "games/NES/", "path": "pext"}}, "files": {"a": {"zip_id": "z", "hash": "1"}, "b": {}}, "folders": {"f": {"zip_id": "z"}}, "filtered_zip_data": {"z": {"files": {"c": {"zip_id": "z"}}, "folders": {}}, "y": {"files": {"d": {}}}}}"#,
        );
        let v = View {
            store: &s,
            sel: Sel::All,
        };
        let g = v.zip_summaries();
        let z = g.get("z").unwrap();
        assert_eq!(z.0.keys().collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(z.2, "sh");
        assert_eq!(z.0.get("a").unwrap().str_of("path"), Some("pext"));
        assert_eq!(g.get("y").unwrap().2, NO_HASH_IN_STORE);
    }
}
