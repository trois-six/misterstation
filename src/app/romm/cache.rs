//! The media of the games of the server (Batocera's `RommMediaCache`):
//! which ones are kept, within MEDIA CACHE SIZE.
//!
//! One ranking decides what is fetched and what makes room for it, so two
//! synchronizations never undo each other: the user's favorites and
//! chosen collections first, then the image shown and the covers before
//! logos, other pictures, documents and videos. (Batocera also ranks by
//! the last time a game was selected in a list: nothing is written here
//! while the user browses, so the oldest server games go first.)
//!
//! Memory: 16 bytes for each media the library may keep, for the time of
//! the synchronization; 10,000 games with two kinds are 320 KB.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::client::{Client, Error};
use super::config::{self, Config};
use super::media;
use super::platforms::System;
use super::snapshot::{self, Record};
use super::{collections, download, sync};

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;
/// Fetching stops after this many failures in a row.
const MAX_FAILURES: usize = 20;

/// Total and free bytes of the storage holding `path`.
fn disk_space(path: &str) -> Option<(u64, u64)> {
    let st = rustix::fs::statvfs(path).ok()?;
    Some((st.f_blocks * st.f_frsize, st.f_bavail * st.f_frsize))
}

/// The size `setting` allows on a storage of `total` bytes with `free`
/// left, `usage` being in the cache: AUTOMATIC is a tenth of the storage,
/// 10 GB at most; and whatever the setting, 5 GB or a tenth of the storage
/// stay free for the games.
fn limit_for(setting: &str, usage: u64, space: Option<(u64, u64)>) -> u64 {
    let limit = match (setting, setting.parse::<u64>()) {
        ("unlimited", _) => u64::MAX,
        (_, Ok(mb)) if mb > 0 => mb.saturating_mul(MB),
        _ => space.map_or(2 * GB, |(total, _)| (total / 10).min(10 * GB)),
    };
    let Some((total, free)) = space else {
        return limit;
    };
    let keep = (5 * GB).min(total / 10);
    limit.min(usage + free.saturating_sub(keep))
}

/// What the cache may hold.
pub fn limit(config: &Config, usage: u64) -> u64 {
    let root = config::cache_root();
    let _ = std::fs::create_dir_all(&root);
    limit_for(&config.cache_size, usage, disk_space(&root))
}

/// The files of the cache: kind, game, size and path.
fn files(url: &str) -> Vec<(usize, u32, u64, PathBuf)> {
    let mut found = Vec::new();
    for (kind, m) in media::ALL.iter().enumerate() {
        let dir = format!("{}/{}", config::server_cache_dir(url), m.folder);
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let id = e
                .file_name()
                .to_str()
                .and_then(|n| n.split('.').next()?.parse().ok())
                .unwrap_or(0);
            let size = e.metadata().map_or(0, |m| m.len());
            found.push((kind, id, size, e.path()));
        }
    }
    found
}

/// The bytes in the cache of the server.
pub fn usage(url: &str) -> u64 {
    files(url).iter().map(|f| f.2).sum()
}

/// The rank of a kind of media, the highest kept first.
fn tier(kind: usize, config: &Config) -> u8 {
    if config.image == Some(kind) {
        return 6;
    }
    match media::ALL[kind].key {
        "cover" => 6,
        "marquee" | "wheel" | "box" => 5,
        "boxback" | "boxside" | "box3d" | "titleshot" | "cartridge" | "screenshot" => 4,
        "manual" | "walkthrough" => 2,
        "video" => 1,
        _ => 3,
    }
}

/// The size of a media the server does not tell.
fn usual_size(kind: usize) -> u64 {
    match media::ALL[kind].key {
        "video" => 10 * MB,
        "manual" => 8 * MB,
        "walkthrough" => 3 * MB,
        "marquee" | "wheel" | "boxside" => MB / 10,
        _ => MB / 2,
    }
}

/// A media the cache may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Item {
    /// The rank, ascending: what is kept last sorts first.
    pinned: bool,
    tier: u8,
    /// (negated: the first games of the server are kept)
    rom: std::cmp::Reverse<u32>,
    kind: u8,
    size: u32,
    cached: bool,
}

/// What to fetch, best first, and to remove, as (kind, game).
#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    fetch: Vec<(u8, u32)>,
    evict: Vec<(u8, u32)>,
}

/// Which of `items` fit in `limit` bytes; downloads stop at 90 % of it,
/// so that a full cache is not worked on at each synchronization.
fn plan(mut items: Vec<Item>, limit: u64) -> Plan {
    items.sort_unstable();
    let admit = limit - limit / 10;
    let mut plan = Plan::default();
    let mut used = 0u64;
    let cached: u64 = items
        .iter()
        .filter(|i| i.cached)
        .map(|i| u64::from(i.size))
        .sum();
    // a cache within its limit keeps what it has when nothing better comes
    let keep_all = cached <= limit;
    for i in items.iter().rev() {
        let size = u64::from(i.size);
        let room = if i.cached && keep_all { limit } else { admit };
        let fits = used + size <= room;
        if fits {
            used += size;
        }
        match (i.cached, fits) {
            (false, true) => plan.fetch.push((i.kind, i.rom.0)),
            (true, false) => plan.evict.push((i.kind, i.rom.0)),
            _ => {}
        }
    }
    plan
}

/// Whether the game of `record` is on the card already.
fn is_local(system: &System, record: &Record) -> bool {
    Path::new(&system.path).join(&record.file).exists()
}

/// The names in the system's folder, lower-cased: asked once instead of a
/// `stat` for each game.
fn local_names(system: &System) -> HashSet<String> {
    std::fs::read_dir(&system.path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect()
}

/// Calls `each` for every game shown from the server.
fn remote_games(config: &Config, systems: &[System], mut each: impl FnMut(&System, &Record)) {
    for name in sync::library_systems(&config.url) {
        let Some(system) = systems.iter().find(|s| s.name == name) else {
            continue;
        };
        if config.hidden_systems.contains(&name) {
            continue;
        }
        let local = local_names(system);
        let _ = snapshot::read(&sync::library_file(&config.url, &name), |r| {
            let first = r.file.split('/').next().unwrap_or(&r.file);
            if r.in_playlist || (local.contains(&first.to_lowercase()) && is_local(system, &r)) {
                return;
            }
            each(system, &r);
        });
    }
}

/// Brings the cache in line with the settings: removes what is no longer
/// wanted, fetches what is missing. `progress` gets the media done and
/// their number; returns how many were received.
pub fn update(
    config: &Config,
    systems: &[System],
    client: &Client,
    cancel: &AtomicBool,
    wait: &dyn Fn(),
    progress: &dyn Fn(usize, usize),
) -> Result<usize, Error> {
    let kinds: Vec<usize> = (0..media::COUNT)
        .filter(|k| config.fetches_from_library(*k))
        .collect();
    let on_disk = files(&config.url);
    if kinds.is_empty() && on_disk.is_empty() {
        return Ok(0);
    }
    let cached: HashMap<(u8, u32), u64> = on_disk
        .iter()
        .filter_map(|(k, id, size, path)| {
            // (`<id>.png.rommpart`: an interrupted download)
            let whole = path.extension().is_none_or(|e| e != "rommpart");
            whole.then_some(((u8::try_from(*k).ok()?, *id), *size))
        })
        .collect();

    let mut pinned: HashSet<(String, String)> = HashSet::new();
    for c in collections::read(&config.url) {
        if c.favorite || config.collections.contains(&c.key) {
            pinned.extend(c.games);
        }
    }
    let mut items = Vec::new();
    remote_games(config, systems, |system, r| {
        let is_pinned =
            !pinned.is_empty() && pinned.contains(&(system.name.clone(), r.file.clone()));
        for &kind in &kinds {
            let Some(m) = r.media(kind) else { continue };
            let have = cached.get(&(m.kind, r.rom_id));
            let size = have
                .copied()
                .unwrap_or(if m.size > 0 { m.size } else { usual_size(kind) });
            items.push(Item {
                pinned: is_pinned,
                tier: tier(kind, config),
                rom: std::cmp::Reverse(r.rom_id),
                kind: m.kind,
                size: u32::try_from(size).unwrap_or(u32::MAX),
                cached: have.is_some(),
            });
        }
    });
    drop(pinned);

    let wanted: HashSet<(u8, u32)> = items.iter().map(|i| (i.kind, i.rom.0)).collect();
    let total = on_disk.iter().map(|f| f.2).sum();
    let plan = plan(items, limit(config, total));
    let evict: HashSet<(u8, u32)> = plan.evict.into_iter().collect();
    for (kind, id, _, path) in on_disk {
        let key = (u8::try_from(kind).unwrap_or(u8::MAX), id);
        if !wanted.contains(&key) || evict.contains(&key) || !cached.contains_key(&key) {
            let _ = std::fs::remove_file(path);
        }
    }
    drop((wanted, evict, cached));
    let to_fetch: HashSet<(u8, u32)> = plan.fetch.into_iter().collect();
    let mut order = kinds;
    order.sort_by_key(|k| std::cmp::Reverse(tier(*k, config)));
    fetch(
        config, systems, client, &order, &to_fetch, cancel, wait, progress,
    )
}

/// Fetches the media of `to_fetch`: by kind in `order`, each in one pass
/// over the snapshots (which hold the addresses): nothing of the library
/// is kept in memory.
#[allow(clippy::too_many_arguments)]
fn fetch(
    config: &Config,
    systems: &[System],
    client: &Client,
    order: &[usize],
    to_fetch: &HashSet<(u8, u32)>,
    cancel: &AtomicBool,
    wait: &dyn Fn(),
    progress: &dyn Fn(usize, usize),
) -> Result<usize, Error> {
    let (count, mut done, mut received, mut failures) = (to_fetch.len(), 0, 0, 0);
    let mut stop = None;
    for &kind in order {
        let k = u8::try_from(kind).unwrap_or(u8::MAX);
        if !to_fetch.iter().any(|f| f.0 == k) {
            continue;
        }
        remote_games(config, systems, |_, r| {
            if stop.is_some() || !to_fetch.contains(&(k, r.rom_id)) {
                return;
            }
            wait();
            match download::fetch_one_media(client, config, r, kind, cancel) {
                Ok(true) => {
                    received += 1;
                    failures = 0;
                }
                Ok(false) => {}
                Err(Error::Cancelled) => stop = Some(Error::Cancelled),
                Err(e) => {
                    log::warn!("RomM: {} of game {}: {}", media::ALL[kind].key, r.rom_id, {
                        e.message()
                    });
                    failures += 1;
                    if failures >= MAX_FAILURES
                        || matches!(e, Error::Storage(_))
                        || e.is_unauthorized()
                    {
                        stop = Some(e);
                    }
                }
            }
            done += 1;
            progress(done, count);
        });
        if stop.is_some() || cancel.load(Ordering::Relaxed) {
            break;
        }
    }
    match stop {
        Some(Error::Cancelled) => Err(Error::Cancelled),
        Some(e) => {
            log::warn!("RomM: media not all received: {}", e.message());
            Ok(received)
        }
        None => Ok(received),
    }
}

/// CLEAN UP LOCAL CACHE: removes the caches of other servers, the media of
/// games that are gone or on the card, and interrupted media. Returns the
/// files and bytes removed.
pub fn clean_up(config: &Config, systems: &[System]) -> (usize, u64) {
    fn size_of(path: &Path) -> (usize, u64) {
        let mut sum = (0, 0);
        for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    let inside = size_of(&e.path());
                    sum = (sum.0 + inside.0, sum.1 + inside.1);
                }
                _ => sum = (sum.0 + 1, sum.1 + e.metadata().map_or(0, |m| m.len())),
            }
        }
        sum
    }
    let mut removed = (0, 0);
    let own = PathBuf::from(config::server_cache_dir(&config.url));
    for e in std::fs::read_dir(config::cache_root())
        .into_iter()
        .flatten()
        .flatten()
    {
        let is_server = e
            .file_name()
            .to_str()
            .is_some_and(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()));
        if is_server && e.path() != own && e.file_type().is_ok_and(|t| t.is_dir()) {
            let size = size_of(&e.path());
            if std::fs::remove_dir_all(e.path()).is_ok() {
                removed = (removed.0 + size.0, removed.1 + size.1);
            }
        }
    }
    let mut wanted = HashSet::new();
    remote_games(config, systems, |_, r| {
        wanted.extend(r.media.iter().map(|m| (usize::from(m.kind), r.rom_id)));
    });
    for (kind, id, size, path) in files(&config.url) {
        let partial = path.extension().is_some_and(|e| e == "rommpart");
        if (partial || !config.fetches_from_library(kind) || !wanted.contains(&(kind, id)))
            && std::fs::remove_file(path).is_ok()
        {
            removed = (removed.0 + 1, removed.1 + size);
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::super::snapshot::{Media, SnapshotWriter};
    use super::super::testing::{Answer, FakeServer, Home};
    use super::*;

    #[test]
    fn limits() {
        assert_eq!(limit_for("auto", 0, None), 2 * GB);
        assert_eq!(limit_for("auto", 0, Some((64 * GB, 60 * GB))), 64 * GB / 10);
        assert_eq!(limit_for("1024", 0, Some((640 * GB, 600 * GB))), GB);
        // the games' room comes first
        assert_eq!(limit_for("unlimited", GB, Some((100 * GB, 6 * GB))), 2 * GB);
        assert_eq!(limit_for("20480", 0, Some((100 * GB, 4 * GB))), 0);
    }

    fn item(rom: u32, tier: u8, pinned: bool, cached: bool) -> Item {
        Item {
            pinned,
            tier,
            rom: std::cmp::Reverse(rom),
            kind: 0,
            size: 10,
            cached,
        }
    }

    #[test]
    fn the_best_media_are_kept() {
        // room for two at the 90 % mark
        let all = vec![
            item(1, 1, false, true),
            item(2, 6, false, false),
            item(3, 1, true, false),
        ];
        let p = plan(all, 23);
        assert_eq!(p.fetch, [(0, 3), (0, 2)]);
        assert_eq!(p.evict, [(0, 1)]);
        // a stable cache is left alone
        let full = vec![item(1, 1, false, true), item(2, 1, false, true)];
        assert_eq!(plan(full.clone(), 20), Plan::default());
        // the setting was lowered
        assert_eq!(plan(full, 15).evict, [(0, 2)]);
    }

    #[test]
    fn the_cache_follows_the_settings() {
        let home = Home::new();
        let server = FakeServer::start(|_| Answer::ok(b"image".to_vec()));
        let mut config = Config {
            url: server.url.clone(),
            cache_size: "unlimited".into(),
            ..Config::default()
        };
        config.sync_media[0] = true;
        let systems = [System {
            name: "nes".into(),
            path: home.path("roms/nes"),
            extensions: vec![".nes".into()],
        }];
        let file = sync::library_file(&config.url, "nes");
        let mut w = SnapshotWriter::create(&file).unwrap();
        for id in 1..=3 {
            w.push(&Record {
                file: format!("{id}.nes"),
                rom_id: id,
                media: vec![Media {
                    extension: String::new(),
                    kind: 0,
                    size: 5,
                    url: format!("/assets/{id}.png"),
                }],
                ..Record::default()
            })
            .unwrap();
        }
        w.finish().unwrap();
        home.write("roms/nes/2.nes", b"");
        let run = |config: &Config| {
            update(
                config,
                &systems,
                &Client::of(config),
                &AtomicBool::new(false),
                &|| {},
                &|_, _| {},
            )
        };
        assert_eq!(run(&config), Ok(2)); // the second is on the card
        assert_eq!(server.requests().len(), 2);
        assert_eq!(usage(&config.url), 10);
        assert_eq!(run(&config), Ok(0));
        assert_eq!(server.requests().len(), 2);

        home.write("roms/nes/1.nes", b"");
        assert_eq!(clean_up(&config, &systems), (1, 5));
        config.sync_media[0] = false;
        assert_eq!(run(&config), Ok(0));
        assert_eq!(usage(&config.url), 0);
    }
}
