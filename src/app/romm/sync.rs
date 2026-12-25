//! Reading the server's library into the snapshots (Batocera's
//! `RommSync::run`), on a worker thread.
//!
//! # What is asked for
//!
//! The platforms, the server's bindings, then the games: every game of the
//! platforms this installation has a system for the first time (and when
//! the mapping, the server or the snapshots' format changed), then only
//! what changed since the last answer and the list of the games that still
//! exist. The collections follow and, on Batocera, the list of BIOS files.
//!
//! # Memory
//!
//! A page is [`PAGE`] games (about 1 MB of JSON); each record goes to its
//! system's file as soon as it is read. What is kept for the whole
//! library is 12 bytes a game (identifier and digest, to count the
//! changes). An update of more than [`MAX_CHANGES`] games is read as a
//! full one, so the changes held are bounded too.
//!
//! # Failures
//!
//! A page is asked for again twice, smaller, when the server is slow or
//! busy. A platform that still fails keeps its previous games and the next
//! synchronization is a full one. A cancelled or failed synchronization
//! leaves the snapshots as they were: each is replaced once complete.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::client::{Client, Error, Json};
use super::collections::{self, Collection};
use super::config::{self, Config};
use super::mapping::{self, Installation, Stored};
use super::names;
use super::platforms::{self, System};
use super::snapshot::{self, Kind, Part, Record, SnapshotWriter};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::json;
use crate::core::http_req::HttpReq;
use crate::core::utils::file_system_util;

/// The games asked for at once.
const PAGE: usize = 100;
/// The smallest page tried after a failure.
const MIN_PAGE: usize = 25;
/// The most changes an update holds.
const MAX_CHANGES: usize = 2000;
/// An update asks for a little more than what is new (Batocera's overlap):
/// a game changed while the last answer was made.
const OVERLAP: i64 = 120;
/// The media lists that may fail before they are no longer asked for.
const MAX_MEDIA_FAILURES: u32 = 3;
/// The largest playlist read.
const MAX_PLAYLIST: usize = 64 * 1024;

/// What the synchronization tells about its progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Games received, of how many (0: unknown).
    Games(usize, usize),
}

/// What a synchronization did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub full: bool,
    /// The games this installation shows.
    pub games: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub collections_changed: bool,
    /// The platforms that could not be read, and why.
    pub failed: Vec<String>,
    pub error: Option<Error>,
}

/// `state.json`: what the snapshots were made from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The mapping of the platforms and the snapshots' format.
    pub mapping: String,
    /// The newest change seen, in the server's own time; 0: the next
    /// synchronization is a full one.
    pub watermark: i64,
    pub games: usize,
    /// When, local time; empty when the clock was not set.
    pub last_sync: String,
}

fn state_path(url: &str) -> String {
    format!("{}/library.json", config::server_cache_dir(url))
}

/// The state of the last synchronization with `url`.
pub fn read_state(url: &str) -> State {
    let doc = Document::parse(&std::fs::read(state_path(url)).unwrap_or_default());
    let root = doc.root();
    State {
        mapping: root.text("mapping"),
        watermark: root.integer("watermark", 0),
        games: usize::try_from(root.count("games")).unwrap_or(0),
        last_sync: root.text("last_sync"),
    }
}

fn write_state(url: &str, state: &State) -> std::io::Result<()> {
    let mut out = String::new();
    let mut o = json::Object::begin(&mut out);
    o.string("mapping", &state.mapping)
        .int("watermark", state.watermark)
        .int("games", i64::try_from(state.games).unwrap_or(0))
        .string("last_sync", &state.last_sync);
    o.end();
    file_system_util::write_file_atomic(&state_path(url), out.as_bytes())
}

/// The folder of the snapshots of `url`.
pub fn library_dir(url: &str) -> PathBuf {
    PathBuf::from(format!("{}/library", config::server_cache_dir(url)))
}

/// The snapshot of a system.
pub fn library_file(url: &str, system: &str) -> PathBuf {
    library_dir(url).join(format!("{system}.lib"))
}

/// The systems with a snapshot.
pub fn library_systems(url: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(library_dir(url))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_suffix(".lib").map(str::to_owned)
        })
        .collect();
    names.sort();
    names
}

/// A platform of the server with a system here.
struct Platform {
    id: u32,
    name: String,
    candidates: Vec<usize>,
    games: usize,
}

/// A synchronization in progress.
pub struct Sync<'a> {
    pub config: &'a Config,
    pub systems: &'a [System],
    pub mister: bool,
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(Progress) + std::marker::Sync),
    /// Called before each request: waits while a game runs or the user
    /// paused.
    pub wait: &'a (dyn Fn() + std::marker::Sync),
    pub client: Client,
}

/// The records of a library being written, by system.
type Writers = BTreeMap<usize, SnapshotWriter>;

/// What the server has on its disk, by game; `None` for a game whose files
/// it does not list.
type StoredByGame = HashMap<u32, Option<Stored>>;

/// Whether `/api/roms/media` is asked for, decided once for a whole
/// synchronization: RomM 5.5.2 and older do not have it.
#[derive(Debug, Default)]
struct MediaList {
    missing: bool,
    failures: u32,
}

impl MediaList {
    fn is_asked(&self) -> bool {
        !self.missing && self.failures < MAX_MEDIA_FAILURES
    }

    fn failed(&mut self, e: &Error) {
        if *e == Error::Cancelled {
            return;
        }
        // (an older RomM takes `media` for the number of a game: 422)
        self.missing = e.is_missing_route();
        self.failures += 1;
        if self.missing {
            log::info!("RomM: server without a media list: media taken as recorded");
        } else {
            log::warn!("RomM: media list: {}", e.message());
        }
    }
}

/// A page of games: a record, or nothing for a game not shown here.
type Page = Vec<(u32, Option<(usize, Record)>)>;

impl Sync<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn get(&self, path: &str) -> Result<Value, Error> {
        (self.wait)();
        if self.cancelled() {
            return Err(Error::Cancelled);
        }
        self.client.get(path, self.cancel)
    }

    /// Waits before asking again; stops when cancelled.
    fn pause(&self, seconds: u32) {
        let step = if cfg!(test) { 1 } else { 100 };
        for _ in 0..seconds * 10 {
            if self.cancelled() {
                return;
            }
            std::thread::sleep(Duration::from_millis(step));
        }
    }

    fn platforms(&self) -> Result<Vec<Platform>, Error> {
        let answer = self.get("/api/platforms")?;
        if !answer.is_array() {
            return Err(Error::Invalid);
        }
        // optional: a server that does not say has no binding
        let server = match self.get("/api/config") {
            Ok(v) => v,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(_) => Value::Null,
        };
        let bindings = server.get("PLATFORMS_BINDING");
        Ok(answer
            .items()
            .iter()
            .filter_map(|p| {
                let (slug, folder) = (p.text("slug"), p.text("fs_slug"));
                let candidates =
                    platforms::candidates(&slug, &folder, &bindings.text(&folder), self.systems);
                let games = usize::try_from(p.count("rom_count")).unwrap_or(0);
                if candidates.is_empty() && games > 0 {
                    log::info!("RomM: platform {slug} has no system here");
                }
                (p.id("id") > 0 && !candidates.is_empty()).then(|| Platform {
                    id: p.id("id"),
                    name: p.text("name"),
                    candidates,
                    games,
                })
            })
            .collect())
    }

    /// What decides which games are shown where.
    fn mapping(&self, platforms: &[Platform]) -> String {
        let mut text = format!("{:?}{}", snapshot::MAGIC, self.mister);
        for s in self.systems {
            let _ = write!(text, "{}|{}|{:?};", s.name, s.path, s.extensions);
        }
        for p in platforms {
            let _ = write!(text, "{}={:?};", p.id, p.candidates);
        }
        format!("{:016x}", config::fnv1a(text.as_bytes()))
    }

    /// The files the server has on its disk for a page of games, by game;
    /// `None` when it does not say: the media are then taken as recorded.
    fn stored(&self, roms: &[Value], list: &mut MediaList) -> Option<StoredByGame> {
        let ids: Vec<u32> = roms.iter().map(|r| r.id("id")).filter(|i| *i > 0).collect();
        if !list.is_asked() || ids.is_empty() {
            return None;
        }
        let mut query = format!("/api/roms/media?include_shadowed=true&limit={}", ids.len());
        for id in &ids {
            let _ = write!(query, "&rom_ids={id}");
        }
        let answer = match self.get(&query) {
            Ok(v) => v,
            Err(e) => {
                list.failed(&e);
                return None;
            }
        };
        let found: StoredByGame = answer
            .get("items")
            .items()
            .iter()
            .map(|game| (game.id("rom_id"), Stored::parse(game.get("media"))))
            .filter(|(id, _)| ids.contains(id))
            .collect();
        // (a game without media is listed too)
        if found.is_empty() {
            list.failed(&Error::Invalid);
            return None;
        }
        Some(found)
    }

    /// Reads the games `filter` selects, page by page; the newest change.
    fn pages(
        &self,
        filter: &str,
        platforms: &HashMap<u32, &Platform>,
        media_list: &mut MediaList,
        each: &mut dyn FnMut(Page) -> Result<bool, Error>,
    ) -> Result<i64, Error> {
        let here = Installation {
            systems: self.systems,
            mister: self.mister,
        };
        let (mut offset, mut size, mut newest) = (0usize, PAGE, 0i64);
        loop {
            let mut attempt = 0;
            let answer = loop {
                attempt += 1;
                let query = format!(
                    "/api/roms?{filter}&order_by=id&order_dir=asc&limit={size}&offset={offset}\
                     &with_files=true&with_char_index=false&with_filter_values=false\
                     &with_rom_id_index=false"
                );
                match self.get(&query) {
                    Ok(answer) => break answer,
                    Err(e) if e.is_transient() && attempt < 3 => {
                        size = (size / 2).max(MIN_PAGE);
                        self.pause(attempt * 2);
                    }
                    Err(e) => return Err(e),
                }
            };
            let items = answer.get("items");
            if !items.is_array() {
                return Err(Error::Invalid);
            }
            let roms = items.items();
            let stored = self.stored(roms, media_list);
            let nothing = Stored::default();
            let mut page = Page::with_capacity(roms.len());
            for rom in roms {
                let id = rom.id("id");
                newest = newest.max(mapping::epoch(&rom.text("updated_at")).unwrap_or(0));
                let media = stored
                    .as_ref()
                    .and_then(|s| s.get(&id).map_or(Some(&nothing), Option::as_ref));
                let record = platforms
                    .get(&rom.id("platform_id"))
                    .and_then(|p| mapping::record(rom, &p.candidates, &here, media));
                page.push((id, record));
            }
            let count = roms.len();
            let total = answer.integer("total", -1);
            drop(answer);
            if !each(page)? {
                return Ok(newest);
            }
            offset += count;
            let done = usize::try_from(total).map_or(count < size, |total| offset >= total);
            if count == 0 || done {
                return Ok(newest);
            }
        }
    }

    fn writer<'w>(
        &self,
        writers: &'w mut Writers,
        system: usize,
    ) -> Result<&'w mut SnapshotWriter, Error> {
        use std::collections::btree_map::Entry;
        match writers.entry(system) {
            Entry::Occupied(e) => Ok(e.into_mut()),
            Entry::Vacant(e) => {
                let path = library_file(&self.config.url, &self.systems[system].name);
                Ok(e.insert(SnapshotWriter::create(&path).map_err(|e| storage(&e))?))
            }
        }
    }

    /// Whether `record` is a playlist of the server's folder, resolved once
    /// the other games of its system are known.
    fn is_playlist(&self, system: usize, record: &Record) -> bool {
        record.kind == Kind::Loose
            || (record.kind == Kind::Single
                && names::extension(&record.file) == ".m3u"
                && self.systems[system].lists(".m3u"))
    }

    /// The lines of a playlist of the server.
    fn playlist_lines(&self, record: &Record) -> Result<Vec<String>, Error> {
        if !record.discs.is_empty() {
            return Ok(record.discs.clone());
        }
        (self.wait)();
        let url = mapping::content_url(record.rom_id, record.file_id, &record.file);
        let text = self
            .client
            .get_small_file(&url, MAX_PLAYLIST, self.cancel)?;
        Ok(String::from_utf8_lossy(&text)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_owned)
            .collect())
    }

    /// The playlists of `system`, whose other games are in its snapshot:
    /// each becomes one game with its discs, which are no longer shown on
    /// their own. One naming a file the server does not have is left out.
    fn resolve_playlists(&self, system: usize, playlists: Vec<Record>) -> Result<(), Error> {
        let path = library_file(&self.config.url, &self.systems[system].name);
        let mut lines = Vec::new();
        for p in playlists {
            match self.playlist_lines(&p) {
                Ok(l) if !l.is_empty() => lines.push((p, l)),
                Ok(_) => {}
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(e) => log::warn!("RomM: playlist {}: {}", p.file, e.message()),
            }
        }
        let named: HashSet<String> = lines
            .iter()
            .flat_map(|(_, l)| l.iter().map(|n| n.to_lowercase()))
            .collect();
        let mut discs: HashMap<String, Part> = HashMap::new();
        if path.exists() {
            snapshot::read(&path, |r| {
                let name = r.file.to_lowercase();
                if r.kind == Kind::Single && named.contains(&name) {
                    discs.insert(
                        name,
                        Part {
                            id: r.file_id,
                            rom_id: r.rom_id,
                            size: r.size,
                            path: r.file,
                            md5: r.md5,
                        },
                    );
                }
            })
            .map_err(|e| storage(&e))?;
        }
        let mut listed = HashSet::new();
        let mut games = Vec::new();
        for (record, lines) in lines {
            let parts: Option<Vec<Part>> = lines
                .iter()
                .map(|l| discs.get(&l.to_lowercase()).cloned())
                .collect();
            let Some(parts) = parts else {
                log::warn!(
                    "RomM: playlist {} names files RomM does not have",
                    record.file
                );
                continue;
            };
            listed.extend(parts.iter().map(|p| p.rom_id));
            games.push(Record {
                kind: Kind::Loose,
                size: parts.iter().map(|p| p.size).sum(),
                discs: lines,
                parts,
                ..record
            });
        }
        let mut out = SnapshotWriter::create(&path).map_err(|e| storage(&e))?;
        let mut failed = None;
        if path.exists() {
            snapshot::read(&path, |mut r| {
                r.in_playlist = listed.contains(&r.rom_id);
                failed = failed.take().or(out.push(&r).err());
            })
            .map_err(|e| storage(&e))?;
        }
        for game in &games {
            failed = failed.take().or(out.push(game).err());
        }
        failed.map_or(Ok(()), |e| Err(storage(&e)))?;
        out.finish().map_err(|e| storage(&e))?;
        Ok(())
    }

    /// Every game of every platform.
    fn full(
        &self,
        platforms: &[Platform],
        media_list: &mut MediaList,
        summary: &mut Summary,
    ) -> Result<i64, Error> {
        let by_id: HashMap<u32, &Platform> = platforms.iter().map(|p| (p.id, p)).collect();
        let expected = platforms.iter().map(|p| p.games).sum();
        let mut writers = Writers::new();
        let mut playlists: BTreeMap<usize, Vec<Record>> = BTreeMap::new();
        let mut failed_ids: Vec<(u32, HashSet<u32>)> = Vec::new();
        let (mut newest, mut received, mut read) = (0, 0, 0);
        for p in platforms.iter().filter(|p| p.games > 0) {
            let mut written = HashSet::new();
            let result = self.pages(
                &format!("platform_ids={}", p.id),
                &by_id,
                media_list,
                &mut |page| {
                    received += page.len();
                    for (id, record) in page {
                        let Some((system, record)) = record else {
                            continue;
                        };
                        written.insert(id);
                        if self.is_playlist(system, &record) {
                            playlists.entry(system).or_default().push(record);
                        } else {
                            self.writer(&mut writers, system)?
                                .push(&record)
                                .map_err(|e| storage(&e))?;
                        }
                    }
                    (self.progress)(Progress::Games(received, expected));
                    Ok(true)
                },
            );
            match result {
                Ok(n) => {
                    newest = newest.max(n);
                    read += 1;
                }
                Err(e @ (Error::Cancelled | Error::Storage(_))) => return Err(e),
                Err(e) if e.is_unauthorized() => return Err(e),
                Err(e) => {
                    log::warn!("RomM: platform {}: {}", p.name, e.message());
                    summary.failed.push(p.name.clone());
                    summary.error = Some(e.clone());
                    failed_ids.push((p.id, written));
                    // a server that answers nothing: not a timeout for each
                    // of its platforms
                    if read == 0 && summary.failed.len() >= 3 {
                        return Err(e);
                    }
                }
            }
        }
        if read == 0
            && let Some(e) = summary.error.clone()
        {
            return Err(e);
        }

        // what could not be read stays as it was
        if !failed_ids.is_empty() {
            for (i, s) in self.systems.iter().enumerate() {
                let path = library_file(&self.config.url, &s.name);
                let mut kept = Vec::new();
                let _ = snapshot::read(&path, |r| {
                    if failed_ids
                        .iter()
                        .any(|(p, written)| r.platform_id == *p && !written.contains(&r.rom_id))
                    {
                        kept.push(r);
                    }
                });
                for r in kept {
                    if self.is_playlist(i, &r) {
                        playlists.entry(i).or_default().push(r);
                    } else {
                        self.writer(&mut writers, i)?
                            .push(&r)
                            .map_err(|e| storage(&e))?;
                    }
                }
            }
        }
        if self.cancelled() {
            return Err(Error::Cancelled);
        }

        // everything is here: the snapshots are replaced
        let mut shown = HashSet::new();
        for (system, writer) in writers {
            writer.finish().map_err(|e| storage(&e))?;
            shown.insert(self.systems[system].name.clone());
        }
        for (system, playlists) in playlists {
            if !shown.contains(&self.systems[system].name) {
                continue; // playlists without a disc
            }
            self.resolve_playlists(system, playlists)?;
        }
        for name in library_systems(&self.config.url) {
            if !shown.contains(&name) {
                let _ = std::fs::remove_file(library_file(&self.config.url, &name));
            }
        }
        Ok(newest)
    }

    /// The games changed since the last synchronization, and the ones that
    /// are gone; `None` when there are too many: read everything instead.
    fn update(
        &self,
        platforms: &[Platform],
        media_list: &mut MediaList,
        since: i64,
    ) -> Result<Option<i64>, Error> {
        let by_id: HashMap<u32, &Platform> = platforms.iter().map(|p| (p.id, p)).collect();
        let since = chrono::DateTime::from_timestamp(since - OVERLAP, 0)
            .map(|d| d.format("%Y-%m-%dT%H:%M:%S+00:00").to_string())
            .unwrap_or_default();
        let mut changes: HashMap<u32, Option<(usize, Record)>> = HashMap::new();
        let newest = self.pages(
            &format!("updated_after={}", HttpReq::url_encode(&since)),
            &by_id,
            media_list,
            &mut |page| {
                changes.extend(page);
                (self.progress)(Progress::Games(changes.len(), 0));
                Ok(changes.len() <= MAX_CHANGES)
            },
        )?;
        if changes.len() > MAX_CHANGES {
            return Ok(None);
        }

        // a server that does not say: no game is taken for deleted
        let alive: Option<HashSet<u32>> = match self.get("/api/roms/identifiers") {
            Ok(v) if v.is_array() => Some(
                v.items()
                    .iter()
                    .filter_map(|v| u32::try_from(v.get_int()).ok())
                    .collect(),
            ),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            _ => None,
        };

        let mut new: BTreeMap<usize, Vec<Record>> = BTreeMap::new();
        let updated: HashSet<u32> = changes.keys().copied().collect();
        for (system, record) in changes.into_values().flatten() {
            new.entry(system).or_default().push(record);
        }
        for (i, s) in self.systems.iter().enumerate() {
            let path = library_file(&self.config.url, &s.name);
            let mut added = new.remove(&i).unwrap_or_default();
            let stays =
                |id: u32| !updated.contains(&id) && alive.as_ref().is_none_or(|a| a.contains(&id));
            let old = snapshot::digests(&path);
            if added.is_empty() && old.iter().all(|(id, _)| stays(*id)) {
                continue;
            }
            added.sort_by_key(|r| r.rom_id);
            let mut out = SnapshotWriter::create(&path).map_err(|e| storage(&e))?;
            let mut playlists = Vec::new();
            let mut failed = None;
            let mut keep = |mut r: Record| {
                if self.is_playlist(i, &r) {
                    playlists.push(r);
                } else {
                    r.in_playlist = false;
                    failed = failed.take().or(out.push(&r).err());
                }
            };
            if path.exists() {
                snapshot::read(&path, |r| {
                    if stays(r.rom_id) {
                        keep(r);
                    }
                })
                .map_err(|e| storage(&e))?;
            }
            added.into_iter().for_each(&mut keep);
            failed.map_or(Ok(()), |e| Err(storage(&e)))?;
            let games = out.finish().map_err(|e| storage(&e))?;
            if games == 0 {
                let _ = std::fs::remove_file(&path);
            } else if !playlists.is_empty() {
                self.resolve_playlists(i, playlists)?;
            }
        }
        Ok(Some(newest))
    }

    /// The identifier and digest of every game shown.
    fn digests(&self) -> HashMap<u32, u64> {
        library_systems(&self.config.url)
            .iter()
            .flat_map(|s| snapshot::digests(&library_file(&self.config.url, s)))
            .collect()
    }

    /// Reads the library, the collections and the BIOS list.
    pub fn run(&self, full: bool) -> Result<Summary, Error> {
        let url = &self.config.url;
        let platforms = self.platforms()?;
        let mapping = self.mapping(&platforms);
        let state = read_state(url);
        let before = self.digests();
        let mut summary = Summary {
            full: full || state.mapping != mapping || state.watermark <= 0 || before.is_empty(),
            ..Summary::default()
        };
        let mut watermark = state.watermark;
        let mut media_list = MediaList::default();
        if !summary.full {
            match self.update(&platforms, &mut media_list, state.watermark)? {
                Some(newest) => watermark = watermark.max(newest),
                None => summary.full = true,
            }
        }
        if summary.full {
            watermark = self.full(&platforms, &mut media_list, &mut summary)?;
        }

        let after = self.digests();
        summary.games = after.len();
        for (id, digest) in &after {
            match before.get(id) {
                None => summary.added += 1,
                Some(old) if old != digest => summary.updated += 1,
                Some(_) => {}
            }
        }
        summary.removed = before.keys().filter(|id| !after.contains_key(id)).count();

        let state = State {
            mapping,
            watermark: if summary.failed.is_empty() {
                watermark
            } else {
                0
            },
            games: summary.games,
            last_sync: local_time(),
        };
        write_state(url, &state).map_err(|e| storage(&e))?;
        log::info!(
            "RomM: {} games (+{} ~{} -{})",
            summary.games,
            summary.added,
            summary.updated,
            summary.removed
        );

        match self.collections() {
            Ok(changed) => summary.collections_changed = changed,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => log::warn!("RomM: collections: {}", e.message()),
        }
        if crate::core::installation::is_batocera() {
            match self.get("/api/firmware") {
                Ok(answer) => super::bios::write_list(url, &answer),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(e) => log::warn!("RomM: BIOS files: {}", e.message()),
            }
        }
        Ok(summary)
    }

    /// Reads the collections; whether they changed.
    fn collections(&self) -> Result<bool, Error> {
        let me = match self.get("/api/users/me") {
            Ok(v) => v.id("id"),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(_) => 0,
        };
        let mut found: Vec<(Collection, Vec<u32>)> = Vec::new();
        for (path, smart) in [
            ("/api/collections", false),
            ("/api/collections/smart", true),
        ] {
            let answer = match self.get(path) {
                Ok(v) => v,
                Err(e) if smart && e.is_missing_route() => continue,
                Err(e) => return Err(e),
            };
            if !answer.is_array() {
                return Err(Error::Invalid);
            }
            for c in answer.items().iter().filter(|c| c.id("id") > 0) {
                let owner = c.id("user_id");
                let ids = c.get("rom_ids").items().iter();
                found.push((
                    Collection {
                        key: format!("{}{}", if smart { 's' } else { 'c' }, c.id("id")),
                        smart,
                        favorite: !smart
                            && me > 0
                            && owner == me
                            && c.boolean("is_favorite", false),
                        // the account is unknown: no collection is called
                        // somebody else's
                        mine: me == 0 || owner == 0 || owner == me,
                        owner: c.text("owner_username"),
                        name: c.text("name"),
                        games: Vec::new(),
                    },
                    ids.filter_map(|v| u32::try_from(v.get_int()).ok())
                        .collect(),
                ));
            }
        }
        // the files of the games named, and of them only
        let named: HashSet<u32> = found.iter().flat_map(|(_, ids)| ids).copied().collect();
        let mut files: HashMap<u32, (String, String)> = HashMap::new();
        if !named.is_empty() {
            for system in library_systems(&self.config.url) {
                let _ = snapshot::read(&library_file(&self.config.url, &system), |r| {
                    if named.contains(&r.rom_id) {
                        files.insert(r.rom_id, (system.clone(), r.file));
                    }
                });
            }
        }
        let all: Vec<Collection> = found
            .into_iter()
            .map(|(mut c, ids)| {
                c.games = ids.iter().filter_map(|id| files.get(id).cloned()).collect();
                c.games.sort();
                c
            })
            .collect();
        collections::write(&self.config.url, &all).map_err(|e| storage(&e))
    }
}

fn storage(e: &std::io::Error) -> Error {
    Error::Storage(format!(
        "{} ({e})",
        crate::core::locale::tr("UNABLE TO WRITE THE LIBRARY CACHE")
    ))
}

/// The date and time, `""` when the clock is not set.
fn local_time() -> String {
    use chrono::Datelike as _;
    let now = chrono::Local::now();
    if now.year() < 2026 {
        String::new()
    } else {
        now.format("%Y-%m-%d %H:%M").to_string()
    }
}

#[cfg(test)]
mod tests;
