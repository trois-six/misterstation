//! CORE UPDATES: what changed in the cores (Degauss's Core Updates and
//! What's New, re-implemented from its README; its code is not used).
//!
//! Three small text files under the SD card's `misterstation/`:
//!
//! * [`INSTALLED_FILE`]: the cores START UPDATE installed or replaced,
//!   newest first ([`record_installed`], at most [`MAX_INSTALLED`]). Read
//!   without a network.
//! * [`LIST_FILE`]: the cores the databases of `downloader.ini` listed at
//!   the last complete check ([`refresh`]), after their filters.
//! * [`SEEN_FILE`]: the same, for the last complete check the user saw
//!   ([`mark_seen`]): WHAT'S NEW compares the two ([`load`]).
//!
//! A database that is new in `downloader.ini`, or whose address, filter or
//! place in the order changed since, is not compared: its cores would all
//! read as new. A core is a `.rbf` file in a `_` folder, told apart by its
//! folder and its name without the date; the menu core is not one.
//!
//! The installed builds are read from the card at each opening. A dated
//! core is older by its date; an undated one by the MD5 the Downloader
//! store recorded for it (its own MD5 when the store has none).
//!
//! Network: only [`refresh`], which only the user starts. Cost: nothing
//! until the screen opens; then three small files, one listing per core
//! folder, and the Downloader store when an undated core is installed. A
//! refresh reads the databases as a check for updates does. An update
//! that installed a core writes one file of a few KB more.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use super::config::Config;
use super::filter::{Filter, TermUsage};
use super::importer::{self, Env, OpenedDb};
use super::json::{Json, Map};
use super::store::{LocalStore, StorePaths};
use super::{db, fetch};
use crate::app::mister::core_browser;
use crate::app::mister::cores::split_core_name;
use crate::app::mister::system::{Roots, atomic};

/// The cores the updates installed (relative to the SD card).
pub const INSTALLED_FILE: &str = "misterstation/core-updates-installed.txt";
/// The last complete check's cores.
pub const LIST_FILE: &str = "misterstation/core-updates-list.txt";
/// The last complete check the user saw.
pub const SEEN_FILE: &str = "misterstation/core-updates-seen.txt";

/// Most installed cores remembered.
pub const MAX_INSTALLED: usize = 200;

/// [`refresh`]'s error for a database on the network without one.
pub const NO_NETWORK: &str = "no network address";
/// [`refresh`]'s error once cancelled.
pub const CANCELLED: &str = "cancelled";

/// The first line of the lists; another one is a damaged file.
const LIST_HEADER: &str = "# MiSTerStation core list 1";

/// A core an update put in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledCore {
    /// When (`None`: the clock was not set).
    pub at: Option<i64>,
    pub db: String,
    /// Relative to the storage: `_Console/NES_20261203.rbf`.
    pub path: String,
    /// The file it replaced (`None`: the core is new here).
    pub previous: Option<String>,
}

/// A database as a check read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    /// What selects its cores in `downloader.ini`: its address, its filter
    /// and those of the databases before it (an MD5).
    signature: String,
}

/// A core a database lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedCore {
    /// Index in [`CoreList::sources`].
    pub source: usize,
    pub path: String,
    pub hash: String,
}

/// The cores the databases list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoreList {
    /// When (`None`: the clock was not set).
    pub checked: Option<i64>,
    pub sources: Vec<Source>,
    pub cores: Vec<ListedCore>,
}

/// A [`refresh`]'s result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub list: CoreList,
    /// The databases that could not be read, and why; the list is not
    /// saved then.
    pub skipped: Vec<(String, String)>,
}

/// Whether `path` names a core: a `.rbf` in a `_` folder, not the menu.
#[must_use]
pub fn is_core(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    core_browser::lists_folder(path)
        && path.contains('/')
        && name.len() > 4
        && name
            .get(name.len() - 4..)
            .is_some_and(|e| e.eq_ignore_ascii_case(".rbf"))
        && core_browser::lists_file(name)
        && !path.contains(char::is_control)
}

/// What makes two files builds of one core: the folder and the name
/// without its date, without case.
#[must_use]
pub fn core_key(path: &str) -> String {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    format!("{folder}/{}", split_core_name(name).0).to_lowercase()
}

/// The core's name: its file's without date and extension.
#[must_use]
pub fn core_name(path: &str) -> &str {
    split_core_name(path.rsplit('/').next().unwrap_or(path)).0
}

/// The build date of a dated core's file (`2026-12-03`).
#[must_use]
pub fn build_date(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let date = split_core_name(name).1?.get(..6)?;
    date.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| format!("20{}-{}-{}", &date[..2], &date[2..4], &date[4..6]))
}

/// The core's folder in Main's menu: `Console` for `_Console/...`.
#[must_use]
pub fn core_kind(path: &str) -> &str {
    core_browser::folder_name(path.split('/').next().unwrap_or(""))
}

// ---------------------------------------------------------------------
// The files

fn time_text(at: Option<i64>) -> String {
    at.map_or_else(|| "?".to_owned(), |t| t.to_string())
}

/// [`time_text`]'s time; an error when it is neither.
fn parse_time(text: &str) -> Result<Option<i64>, std::num::ParseIntError> {
    if text == "?" {
        Ok(None)
    } else {
        text.parse().map(Some)
    }
}

impl CoreList {
    fn to_text(&self) -> String {
        let mut out = format!("{LIST_HEADER}\nchecked={}\n", time_text(self.checked));
        for s in &self.sources {
            let _ = writeln!(out, "source={}\t{}", s.signature, s.id);
        }
        for c in &self.cores {
            let _ = writeln!(out, "core={}\t{}\t{}", c.source, c.hash, c.path);
        }
        // a list cut by a full card does not read as a shorter one
        out.push_str("end\n");
        out
    }

    /// `None`: not a whole list.
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != LIST_HEADER {
            return None;
        }
        let mut list = Self {
            checked: parse_time(lines.next()?.strip_prefix("checked=")?).ok()?,
            ..Self::default()
        };
        for line in lines {
            if line == "end" {
                return Some(list);
            } else if let Some(rest) = line.strip_prefix("source=") {
                let (signature, id) = rest.split_once('\t')?;
                list.sources.push(Source {
                    id: id.to_owned(),
                    signature: signature.to_owned(),
                });
            } else {
                let mut parts = line.strip_prefix("core=")?.splitn(3, '\t');
                let source: usize = parts.next()?.parse().ok()?;
                let (hash, path) = (parts.next()?, parts.next()?);
                if source >= list.sources.len() {
                    return None;
                }
                list.cores.push(ListedCore {
                    source,
                    path: path.to_owned(),
                    hash: hash.to_owned(),
                });
            }
        }
        None
    }
}

/// A list's file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Saved {
    Missing,
    Damaged,
    List(CoreList),
}

fn read_list(path: &Path) -> Saved {
    match std::fs::read(path) {
        Ok(bytes) => std::str::from_utf8(&bytes)
            .ok()
            .and_then(CoreList::parse)
            .map_or_else(
                || {
                    log::warn!("MiSTer: {} is damaged", path.display());
                    Saved::Damaged
                },
                Saved::List,
            ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::Missing,
        Err(e) => {
            log::warn!("MiSTer: {}: {e}", path.display());
            Saved::Damaged
        }
    }
}

fn write_text(path: &Path, text: &str) {
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| atomic::write_atomic(path, text.as_bytes(), None));
    if let Err(e) = written {
        log::warn!("MiSTer: {} not written: {e}", path.display());
    }
}

fn read_installed(roots: &Roots) -> Vec<InstalledCore> {
    let text = std::fs::read_to_string(roots.media_fat.join(INSTALLED_FILE)).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let at = parse_time(parts.next()?).ok()?;
            let (db, path) = (parts.next()?.to_owned(), parts.next()?.to_owned());
            let previous = parts.next()?;
            Some(InstalledCore {
                at,
                db,
                path,
                previous: (!previous.is_empty()).then(|| previous.to_owned()),
            })
        })
        .collect()
}

/// Remembers the cores an update installed at `now` (`None`: the clock is
/// not set), before those of the updates before it. Nothing is written
/// without one.
pub fn record_installed(roots: &Roots, now: Option<i64>, cores: &[InstalledCore]) {
    if cores.is_empty() {
        return;
    }
    let mut text = String::new();
    let before = read_installed(roots);
    let new = cores.iter().map(|c| (now, c));
    for (at, c) in new
        .chain(before.iter().map(|c| (c.at, c)))
        .take(MAX_INSTALLED)
    {
        let previous = c.previous.as_deref().unwrap_or("");
        let _ = writeln!(text, "{}\t{}\t{}\t{previous}", time_text(at), c.db, c.path);
    }
    write_text(&roots.media_fat.join(INSTALLED_FILE), &text);
}

// ---------------------------------------------------------------------
// The databases

/// The core files of `opened` its filter keeps, its archives' too.
fn cores_of(env: &Env, opened: &OpenedDb) -> Result<Vec<(String, String)>, String> {
    let db = &opened.db;
    let mut out = Vec::new();
    let mut add = |files: &Map, folders: &Map| -> Result<(), String> {
        let compiled = Filter::compile(
            &opened.filter,
            &db.tag_dictionary,
            files,
            folders,
            &mut TermUsage::default(),
        )
        .map_err(|e| e.to_string())?;
        for (path, desc) in files.iter() {
            if is_core(path)
                && !compiled.is_filtered(desc)
                && db::validate_path(&db.db_id, path).is_ok()
            {
                let hash = desc.str_of("hash").unwrap_or("").to_lowercase();
                out.push((path.to_owned(), hash));
            }
        }
        Ok(())
    };
    add(&db.files, &db.folders)?;
    let none = Map::new();
    for (id, desc) in db.zips.iter() {
        // an archive unpacked in one folder holds cores only in a `_` one
        if desc
            .str_of("target_folder_path")
            .is_some_and(|t| !core_browser::lists_folder(t))
        {
            continue;
        }
        let fetched;
        let summary = if let Some(file) = desc.get("summary_file") {
            fetched = archive_summary(env, &db.db_id, id, file)?;
            Some(&fetched)
        } else {
            desc.get("internal_summary").and_then(Json::as_obj)
        };
        let Some(summary) = summary else { continue };
        let member = |name| summary.get(name).and_then(Json::as_obj).unwrap_or(&none);
        add(member("files"), member("folders"))?;
    }
    Ok(out)
}

/// An archive's summary, downloaded and checked.
fn archive_summary(env: &Env, db_id: &str, zip_id: &str, file: &Json) -> Result<Map, String> {
    let url = file.str_of("url").unwrap_or("");
    let (data, transfer) =
        fetch::fetch_to_memory(env.fetcher, url, env.cancel).map_err(|e| e.to_string())?;
    if file.str_of("hash").is_some_and(|h| h != transfer.md5) {
        return Err(format!("the summary of its archive {zip_id} is damaged"));
    }
    match importer::load_transfer(url, data)? {
        Json::Obj(mut summary) => {
            db::check_zip_summary(&mut summary, db_id, zip_id).map_err(|e| e.0)?;
            Ok(summary)
        }
        _ => Err(format!("the summary of its archive {zip_id} is invalid")),
    }
}

/// Reads the databases and lists their cores (network, only when the user
/// asks). `online`: whether MiSTer has a network address; without one the
/// databases on the network are skipped at once. A list of every database
/// is saved for [`load`], a partial one is not.
///
/// # Errors
///
/// No database could be read (why the first failed); nothing is written.
pub fn refresh(
    env: &Env,
    roots: &Roots,
    now: Option<i64>,
    online: bool,
) -> Result<Refreshed, String> {
    let mut out = Refreshed::default();
    out.list.checked = now;
    // the first database that lists a path owns it
    let mut owned = BTreeSet::new();
    let mut before = String::new();
    for section in env.config.sorted_databases() {
        env.progress.step(&section.id);
        let read = if online || !section.db_url.starts_with("http") {
            importer::open_db(env, section)
                .map_err(|e| e.message)
                .and_then(|o| cores_of(env, &o))
        } else {
            Err(NO_NETWORK.to_owned())
        };
        if env.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(CANCELLED.to_owned());
        }
        let filter = section.filter.as_deref().unwrap_or(&env.config.filter);
        let _ = writeln!(before, "{}\n{}\n{filter}", section.id, section.db_url);
        match read {
            Ok(cores) => {
                let source = out.list.sources.len();
                out.list.sources.push(Source {
                    id: section.id.clone(),
                    signature: format!("{:x}", md5::compute(&before)),
                });
                for (path, hash) in cores {
                    if owned.insert(path.to_lowercase()) {
                        out.list.cores.push(ListedCore { source, path, hash });
                    }
                }
            }
            Err(e) => {
                log::warn!("MiSTer: core list: {}: {e}", section.id);
                out.skipped.push((section.id.clone(), e));
            }
        }
    }
    if out.list.sources.is_empty() {
        return Err(out
            .skipped
            .into_iter()
            .next()
            .map_or_else(|| "no database".to_owned(), |(id, e)| format!("{id}: {e}")));
    }
    if out.skipped.is_empty() {
        write_text(&roots.media_fat.join(LIST_FILE), &out.list.to_text());
    }
    Ok(out)
}

// ---------------------------------------------------------------------
// What the screen shows

/// How a listing differs from the last one seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    New,
    Changed,
}

/// The build on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnCard {
    No,
    /// The file of the newest build, relative to the storage.
    Current(String),
    /// Older than the listed build.
    Older(String),
}

/// A core: listed by a database, or only on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreRow {
    /// The database (`None`: no configured one lists it).
    pub source: Option<String>,
    pub path: String,
    pub on_card: OnCard,
    pub change: Option<Change>,
}

/// The comparison WHAT'S NEW shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum History {
    /// No complete check was seen before.
    #[default]
    None,
    /// Its file was damaged: a new comparison starts.
    Damaged,
    Compared,
}

/// Everything CORE UPDATES shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoreNews {
    pub installed: Vec<InstalledCore>,
    /// The check the rows come from; `None` without one.
    pub list: Option<CoreList>,
    /// The databases the check could not read: not to be marked seen.
    pub skipped: Vec<(String, String)>,
    pub history: History,
    /// Whether [`Self::list`] is another one than the last seen.
    pub unseen: bool,
    /// The listed cores, then those only on the card.
    pub rows: Vec<CoreRow>,
}

/// The cores of `now` that are new or changed since `seen`, by index.
fn changes(seen: &CoreList, now: &CoreList) -> HashMap<usize, Change> {
    // every build seen of each core
    let mut builds: HashMap<String, Vec<&ListedCore>> = HashMap::new();
    for c in &seen.cores {
        builds.entry(core_key(&c.path)).or_default().push(c);
    }
    let compared: Vec<bool> = now
        .sources
        .iter()
        .map(|s| seen.sources.contains(s))
        .collect();
    now.cores
        .iter()
        .enumerate()
        .filter(|(_, c)| compared[c.source])
        .filter_map(|(i, c)| match builds.get(&core_key(&c.path)) {
            None => Some((i, Change::New)),
            Some(old) if old.iter().any(|o| o.path == c.path && o.hash == c.hash) => None,
            Some(_) => Some((i, Change::Changed)),
        })
        .collect()
}

/// The cores on the card, by [`core_key`]: the files of the `_` folders
/// at `base` and of `_Arcade/cores`, and of the other folders of `list`.
fn cores_on_card(base: &Path, list: Option<&CoreList>) -> HashMap<String, Vec<String>> {
    let mut folders = BTreeSet::from(["_Arcade/cores".to_owned()]);
    for entry in std::fs::read_dir(base).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if core_browser::lists_folder(&name) {
            folders.insert(name);
        }
    }
    for core in list.map_or(&[][..], |l| &l.cores) {
        if let Some((folder, _)) = core.path.rsplit_once('/')
            && !folders.contains(folder)
        {
            folders.insert(folder.to_owned());
        }
    }
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for folder in folders {
        for entry in std::fs::read_dir(base.join(&folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if is_core(&path) {
                out.entry(core_key(&path)).or_default().push(path);
            }
        }
    }
    for builds in out.values_mut() {
        // the newest build last; undated ones first
        builds.sort_by_cached_key(|p| (build_date(p), p.clone()));
    }
    out
}

/// The MD5 of the undated cores on the card, from the Downloader store.
struct CardHashes<'a> {
    base: &'a Path,
    paths: &'a StorePaths,
    configured: Vec<String>,
    /// Read when the first undated core needs it.
    store: Option<HashMap<String, String>>,
}

impl CardHashes<'_> {
    fn of(&mut self, path: &str) -> Option<String> {
        let store = self.store.get_or_insert_with(|| {
            let mut hashes = HashMap::new();
            let base = self.base.to_string_lossy();
            match LocalStore::load_hashes(self.paths, &base, &[], &self.configured) {
                Ok(store) => {
                    for id in store.db_ids() {
                        for (p, desc) in store.view(&id).all("files") {
                            if is_core(p)
                                && let Some(h) = desc.str_of("hash")
                            {
                                hashes.insert(p.to_lowercase(), h.to_lowercase());
                            }
                        }
                    }
                }
                Err(e) => log::warn!("MiSTer: core list: {e}"),
            }
            hashes
        });
        store
            .get(&path.to_lowercase())
            .cloned()
            .or_else(|| fetch::md5_file(&self.base.join(path)))
    }
}

/// The state on the card of the listed `core`, `builds` being its files.
fn on_card(core: &ListedCore, builds: Option<&Vec<String>>, hashes: &mut CardHashes) -> OnCard {
    let Some(newest) = builds.and_then(|b| b.last()) else {
        return OnCard::No;
    };
    let current = match (build_date(&core.path), build_date(newest)) {
        (Some(listed), Some(installed)) => installed >= listed,
        // a dated listing replaces an undated file, and the other way round
        (Some(_), None) => false,
        (None, _) => {
            let same_name = builds
                .into_iter()
                .flatten()
                .find(|p| p.eq_ignore_ascii_case(&core.path));
            same_name.is_some_and(|p| hashes.of(p).is_some_and(|h| h == core.hash))
        }
    };
    if current {
        OnCard::Current(newest.clone())
    } else {
        OnCard::Older(newest.clone())
    }
}

/// What CORE UPDATES shows, from the files and the card (no network):
/// `fresh`, a check just made, instead of the saved one.
pub fn load(
    roots: &Roots,
    config: &Config,
    paths: &StorePaths,
    fresh: Option<Refreshed>,
) -> CoreNews {
    let (list, skipped) = match fresh {
        Some(r) => (Some(r.list), r.skipped),
        None => match read_list(&roots.media_fat.join(LIST_FILE)) {
            Saved::List(l) => (Some(l), Vec::new()),
            Saved::Missing | Saved::Damaged => (None, Vec::new()),
        },
    };
    let (history, changed, unseen) = match (read_list(&roots.media_fat.join(SEEN_FILE)), &list) {
        (Saved::List(seen), Some(list)) => (History::Compared, changes(&seen, list), seen != *list),
        (Saved::Damaged, _) => (History::Damaged, HashMap::new(), true),
        _ => (History::None, HashMap::new(), true),
    };
    let base = std::path::PathBuf::from(&config.base_path);
    let mut card = cores_on_card(&base, list.as_ref());
    let mut hashes = CardHashes {
        base: &base,
        paths,
        configured: config.databases.iter().map(|d| d.id.clone()).collect(),
        store: None,
    };
    let mut rows = Vec::new();
    if let Some(list) = &list {
        for (i, core) in list.cores.iter().enumerate() {
            rows.push(CoreRow {
                source: Some(list.sources[core.source].id.clone()),
                path: core.path.clone(),
                on_card: on_card(core, card.get(&core_key(&core.path)), &mut hashes),
                change: changed.get(&i).copied(),
            });
        }
        for core in &list.cores {
            card.remove(&core_key(&core.path));
        }
    }
    let mut unlisted: Vec<String> = card
        .into_values()
        .filter_map(|mut builds| builds.pop())
        .collect();
    unlisted.sort_unstable();
    rows.extend(unlisted.into_iter().map(|path| CoreRow {
        source: None,
        path: path.clone(),
        on_card: OnCard::Current(path),
        change: None,
    }));
    CoreNews {
        installed: read_installed(roots),
        list,
        skipped,
        history,
        unseen,
        rows,
    }
}

/// The user leaves the screen after seeing `list`, a complete check: the
/// next comparison starts from it.
pub fn mark_seen(roots: &Roots, list: &CoreList) {
    write_text(&roots.media_fat.join(SEEN_FILE), &list.to_text());
}

#[cfg(test)]
mod tests;
