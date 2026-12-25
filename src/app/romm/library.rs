//! The server's games among ES's (Batocera's `RommCatalog`).
//!
//! [`prepare`] reads the settings when ES (re)loads its systems, once;
//! [`inject`] then adds to each system, on the thread that loads it, the
//! games of its snapshot that are not on the card. They are ordinary games
//! marked [`FileData::is_remote`]: sorted, filtered, in the collections
//! and shown with a cloud. They are never written to a `gamelist.xml` nor
//! to the library index.
//!
//! The card wins: a file already there, whatever its case, is the user's
//! game, with the user's metadata.
//!
//! With the integration off, [`prepare`] reads one setting and [`inject`]
//! one atomic.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::config::{self, Config};
use super::download;
use super::media;
use super::platforms::System;
use super::snapshot::{self, Kind, Record};
use super::{collections, sync};
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::gamelist;
use crate::app::meta_data::MetaDataList;
use crate::app::system_data::SystemDataRef;
use crate::core::utils::file_system_util;

/// What the systems being loaded need.
struct Loading {
    config: Config,
    /// `<system>/<file>` of the user's favorites on the server.
    favorites: HashSet<String>,
    /// The cached media: kind and game.
    media: HashSet<(u8, u32)>,
}

static LOADING: Mutex<Option<Arc<Loading>>> = Mutex::new(None);
/// Whether the library may hold games of a server.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether the systems were loaded with a server's games.
pub fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// The kinds of media shown for the games of the server.
fn shown_media(config: &Config) -> impl Iterator<Item = usize> + '_ {
    (0..media::COUNT).filter(|i| config.fetches_from_library(*i))
}

fn cached_media(config: &Config) -> HashSet<(u8, u32)> {
    let mut found = HashSet::new();
    let dir = config::server_cache_dir(&config.url);
    for i in shown_media(config) {
        let Ok(kind) = u8::try_from(i) else { continue };
        for e in std::fs::read_dir(format!("{dir}/{}", media::ALL[i].folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = e.file_name();
            // (`12.png.rommpart` is not one)
            if let Some((id, extension)) = name.to_str().and_then(|n| n.split_once('.'))
                && !extension.contains('.')
                && let Ok(id) = id.parse()
            {
                found.insert((kind, id));
            }
        }
    }
    found
}

/// The systems are about to be loaded: `systems` gives the ones of
/// `es_systems.cfg`. ES's custom collections are made to match the
/// server's.
pub fn prepare(systems: impl FnOnce() -> Vec<System>) {
    let mut loading = None;
    if config::is_enabled() || collections::has_owned() {
        let config = Config::load();
        let usable = config.is_usable();
        collections::apply(&config, usable, &systems());
        if usable && sync::library_dir(&config.url).is_dir() {
            let favorites = if config.follow.favorites {
                collections::read(&config.url)
                    .into_iter()
                    .filter(|c| c.favorite)
                    .flat_map(|c| c.games)
                    .map(|(system, file)| format!("{system}/{file}"))
                    .collect()
            } else {
                HashSet::new()
            };
            loading = Some(Arc::new(Loading {
                favorites,
                media: cached_media(&config),
                config,
            }));
        }
    }
    ACTIVE.store(loading.is_some(), Ordering::Relaxed);
    *LOADING.lock().unwrap_or_else(PoisonError::into_inner) = loading;
}

/// The systems are loaded.
pub fn loaded() {
    if is_active() {
        *LOADING.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// The folder a system's downloads go to: its own, or, for the MiSTer
/// whose games are all on a drive, the first one that exists.
pub fn download_folder<'a>(start_path: &'a str, roots: &'a [String]) -> &'a str {
    if roots.is_empty() || Path::new(start_path).is_dir() {
        return start_path;
    }
    roots
        .iter()
        .find(|r| Path::new(r).is_dir())
        .map_or(start_path, String::as_str)
}

pub fn folder_of(system: &SystemDataRef) -> &str {
    let env = system.get_system_env_data();
    if env.has_several_roots() {
        download_folder(&env.start_path, env.storage_roots())
    } else {
        &env.start_path
    }
}

fn set_media(md: &mut MetaDataList, config: &Config, r: &Record, has: impl Fn(u8) -> bool) {
    let path = |kind: usize| {
        let m = r.media(kind).filter(|m| has(m.kind))?;
        let dir = config::server_cache_dir(&config.url);
        Some(format!(
            "{dir}/{}/{}",
            media::ALL[kind].folder,
            r.media_file(m)
        ))
    };
    // a game the gamelist describes already (`ParseGamelistOnly`): what it
    // names may be another file of the cache, or gone with the game
    let cache = config::server_cache_dir(&config.url);
    for m in &media::ALL {
        let current = md.get(m.field);
        if !current.is_empty() && (current.starts_with(&cache) || !Path::new(current).exists()) {
            md.set_str(m.field, "");
        }
    }
    for (i, m) in media::ALL.iter().enumerate().filter(|(_, m)| !m.image_only) {
        if md.get(m.field).is_empty()
            && let Some(path) = path(i)
        {
            md.set(m.field, path);
        }
    }
    let image = config.image.and_then(path).or_else(|| {
        media::index("coverlarge")
            .filter(|_| md.get("image").is_empty())
            .and_then(path)
    });
    if let Some(image) = image {
        md.set("image", image);
    }
}

fn set_texts(md: &mut MetaDataList, r: &Record) {
    for (key, value) in [
        ("name", &r.name),
        ("desc", &r.desc),
        ("genre", &r.genre),
        ("developer", &r.developer),
        ("publisher", &r.publisher),
        ("players", &r.players),
        ("rating", &r.rating),
        ("releasedate", &r.release_date),
        ("cheevosHash", &r.cheevos_hash),
    ] {
        if !value.is_empty() {
            md.set_str(key, value);
        }
    }
    if r.cheevos_id > 0 {
        md.set("cheevosId", r.cheevos_id.to_string());
    }
}

/// Adds the server's games of `system` (its folder scanned, its gamelist
/// read); whether there are any.
pub fn inject(system: &SystemDataRef) -> bool {
    if !is_active() {
        return false;
    }
    let loading = LOADING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let Some(l) = loading else { return false };
    let name = system.get_name();
    if system.is_hidden() || l.config.hidden_systems.contains(name) {
        return false;
    }
    let snapshot = sync::library_file(&l.config.url, name);
    if !snapshot.exists() {
        return false;
    }

    // (listed rather than asked for one by one: one read of a folder the
    // scan has just read)
    let roots = system.get_system_env_data().storage_roots();
    let on_card: HashSet<String> = roots
        .iter()
        .filter_map(|r| std::fs::read_dir(r).ok())
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect();
    let folder = folder_of(system);
    let mut added = 0usize;
    let result = snapshot::read(&snapshot, |r| {
        if r.in_playlist {
            return;
        }
        let first = r.file.split('/').next().unwrap_or(&r.file);
        if on_card.contains(&first.to_lowercase())
            && (r.kind != Kind::Set || roots.iter().any(|d| Path::new(d).join(&r.file).exists()))
        {
            return;
        }
        let Some(game) =
            gamelist::find_or_create_file(system, &format!("{folder}/{}", r.file), FileType::Game)
        else {
            return;
        };
        if game.get_type() != FileType::Game || game.is_remote() {
            return;
        }
        game.set_remote(true);
        let mut md = game.metadata.borrow_mut();
        // read from a playlist or sheet that is not here (`ParseGamelistOnly`):
        // once downloaded, its discs would be games of their own
        if !md.get("multidisk").is_empty() {
            md.set_str("multidisk", "");
        }
        set_texts(&mut md, &r);
        set_media(&mut md, &l.config, &r, |k| l.media.contains(&(k, r.rom_id)));
        if l.favorites.contains(&format!("{name}/{}", r.file)) {
            md.set("favorite", "true");
        }
        md.reset_changed_flag();
        added += 1;
    });
    if let Err(e) = result {
        log::warn!("RomM: {}: {e}", snapshot.display());
    }
    if added > 0 {
        log::info!("RomM: system \"{name}\": {added} games on the server");
    }
    added > 0
}

/// A game and what the server says of it.
pub struct Known {
    pub config: Config,
    /// The folder of the game's system its file is relative to.
    pub folder: PathBuf,
    pub record: Record,
}

/// Where to look a game up: made on the UI thread, read on any.
#[derive(Debug, Clone)]
pub struct Key {
    system: String,
    path: String,
    folders: Vec<String>,
}

impl Key {
    /// The key of `game` (of the game a collection's entry shows).
    pub fn of(game: &FileDataRef) -> Self {
        let source = game.get_source_file_data();
        let system = source.get_system();
        Self {
            system: system.get_name().to_owned(),
            path: source.get_path().to_owned(),
            folders: system.get_system_env_data().storage_roots().to_vec(),
        }
    }

    #[cfg(test)]
    pub fn for_test(system: &str, path: &str, folder: &str) -> Self {
        Self {
            system: system.to_owned(),
            path: path.to_owned(),
            folders: vec![folder.to_owned()],
        }
    }

    /// The name of the game's system.
    pub fn system(&self) -> &str {
        &self.system
    }

    /// The game's path.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What the server has for the game, on the card or not. Reads the
    /// system's snapshot: for a worker thread when it can be large.
    pub fn find(&self) -> Option<Known> {
        if !config::is_enabled() {
            return None;
        }
        let config = Config::load();
        if !config.is_usable() {
            return None;
        }
        let (folder, file) = self.folders.iter().find_map(|f| {
            let rest = self.path.strip_prefix(f.as_str())?.strip_prefix('/')?;
            Some((f, rest))
        })?;
        let record = snapshot::find(&sync::library_file(&config.url, &self.system), file)?;
        Some(Known {
            config,
            folder: PathBuf::from(folder),
            record,
        })
    }
}

fn downloaded_path() -> String {
    format!("{}/downloaded.txt", config::config_dir())
}

/// The paths of the games downloaded from the server.
pub fn downloaded() -> std::collections::BTreeSet<String> {
    std::fs::read_to_string(downloaded_path())
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

fn record_downloaded(path: &str, present: bool) {
    let mut paths = downloaded();
    let changed = if present {
        paths.insert(path.to_owned())
    } else {
        paths.remove(path)
    };
    if !changed {
        return;
    }
    let text: String = paths.iter().flat_map(|p| [p, "\n"]).collect();
    let file = downloaded_path();
    file_system_util::create_directory(&config::config_dir());
    if let Err(e) = file_system_util::write_file_atomic(&file, text.as_bytes()) {
        log::error!("RomM: {file}: {e}");
    }
}

/// A game of the server is on the card now: no longer remote, its texts
/// and media (moved from the cache to where ES's scraper puts them) saved
/// in the gamelist.
pub fn on_downloaded(game: &FileDataRef, known: &Known) {
    let source = game.get_source_file_data();
    source.set_remote(false);
    record_downloaded(source.get_path(), true);
    crate::app::library_index::touched(source.get_system().get_name());
    place_media(&source, known);
    crate::app::collection_system_manager::refresh_collection_systems(&source);
}

/// The cached media DOWNLOAD ALONG WITH ROM asks for go beside the game.
pub fn place_media(source: &FileDataRef, known: &Known) {
    use crate::app::scrapers::scraper;
    let Known { config, record, .. } = known;
    let cached =
        |kind: usize| download::media_path(&config.url, record, kind).filter(|p| p.exists());
    let large = media::index("coverlarge").and_then(cached).is_some();
    let media_root = source.storage_root().to_owned();
    let stem = crate::app::file_data::path_stem(source.get_path()).into_owned();
    {
        let mut md = source.metadata.borrow_mut();
        for (i, m) in media::ALL.iter().enumerate() {
            let Some(from) = cached(i) else { continue };
            // the large cover takes the place of the small one
            if m.key == "cover" && large {
                let _ = std::fs::remove_file(from);
                continue;
            }
            let folder = scraper::media_kind(m.field).map_or("images", |k| k.folder);
            let extension = from
                .extension()
                .map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
            let to = format!("{media_root}/{folder}/{stem}-{}{extension}", m.suffix);
            if !move_file(&from, Path::new(&to)) {
                continue;
            }
            let is_image = config.image == Some(i);
            if !m.image_only {
                md.set(m.field, to.clone());
            }
            if is_image || (m.key == "coverlarge" && config.image.is_none()) {
                md.set("image", to);
            }
        }
        // paths into the cache, whose files moved
        let dir = config::server_cache_dir(&config.url);
        for m in &media::ALL {
            if md.get(m.field).starts_with(&dir) && !Path::new(md.get(m.field)).exists() {
                md.set_str(m.field, "");
            }
        }
        md.set_dirty();
    }
    source.get_system().on_meta_data_save_point();
    gamelist::save_to_gamelist_recovery(source);
}

/// Moves a file, across storages too; a file already there (a media the
/// user scraped) is kept and used.
fn move_file(from: &Path, to: &Path) -> bool {
    if to.exists() {
        let _ = std::fs::remove_file(from);
        return true;
    }
    if let Some(parent) = to.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        log::warn!("RomM: {}: {e}", parent.display());
        return false;
    }
    if std::fs::rename(from, to).is_ok() {
        return true;
    }
    match std::fs::copy(from, to) {
        Ok(_) => {
            let _ = std::fs::remove_file(from);
            true
        }
        Err(e) => {
            log::warn!("RomM: {}: {e}", to.display());
            let _ = std::fs::remove_file(to);
            false
        }
    }
}

/// DELETE GAME for a game the server has: its files are removed and it is
/// offered for download again. `false` (nothing done) for another game.
pub fn delete_local(game: &FileDataRef) -> bool {
    if !is_active() || game.is_remote() {
        return false;
    }
    let Some(known) = Key::of(game).find() else {
        return false;
    };
    // its media: ES's own fields and the ones placed beside the game
    let fields: HashSet<&str> = media::ALL.iter().map(|m| m.field).collect();
    let owned: Vec<String> = fields
        .iter()
        .map(|f| game.metadata.borrow().get(f).to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    game.delete_game_files();
    for file in download::other_files(&known.folder, &known.record) {
        game.delete_owned_file(&file.to_string_lossy());
    }
    if matches!(known.record.kind, Kind::Set | Kind::Playlist) {
        // (only when nothing of the user is left in it)
        let _ = std::fs::remove_dir(known.folder.join(&known.record.folder));
    }
    if Path::new(game.get_path()).exists() {
        // refused (a link, a file of MiSTer): still there
        return true;
    }
    for path in &owned {
        if !is_shared(game, path, &fields) {
            game.delete_owned_file(path);
        }
    }
    gamelist::remove_from_gamelist_recovery(game);
    {
        let mut md = game.metadata.borrow_mut();
        for f in &fields {
            md.set_str(f, "");
        }
        set_media(&mut md, &known.config, &known.record, |k| {
            download::media_path(&known.config.url, &known.record, usize::from(k))
                .is_some_and(|p| p.exists())
        });
        md.reset_changed_flag();
    }
    game.set_remote(true);
    record_downloaded(game.get_path(), false);
    crate::app::collection_system_manager::refresh_collection_systems(game);
    log::info!("RomM: {} deleted, still on the server", game.get_path());
    true
}

/// Whether another game of the system shows the media at `path`.
fn is_shared(game: &FileDataRef, path: &str, fields: &HashSet<&str>) -> bool {
    game.get_system()
        .get_root_folder()
        .get_files_recursive(FileType::Game.mask(), false)
        .iter()
        .any(|g| {
            g != game && {
                let md = g.metadata.borrow();
                fields.iter().any(|f| md.get(f) == path)
            }
        })
}

#[cfg(test)]
mod tests {
    use super::super::snapshot::{Part, SnapshotWriter};
    use super::super::testing::{Answer, FakeServer, Home};
    use super::*;
    use crate::app::system_data::{SystemData, system_vector};
    use crate::app::{collection_system_manager, gamelist as lists};
    use crate::core::system_conf;

    /// A home with the systems `snes` and `psx`, paired with `url`.
    fn world(url: &str) -> Home {
        let home = Home::new();
        crate::test_support::set_gamelist_settings();
        crate::core::settings::set_string("CollectionSystemsAuto", "");
        crate::core::settings::set_string("CollectionSystemsCustom", "");
        collection_system_manager::ensure_init_for_tests();
        let system = |name: &str, extensions: &str| {
            format!(
                "<system><name>{name}</name><fullname>{name}</fullname><path>{}</path>\
                 <extension>{extensions}</extension><command>x</command>\
                 <platform>{name}</platform></system>",
                home.path(&format!("roms/{name}"))
            )
        };
        let text = format!(
            "<systemList>{}{}</systemList>",
            system("snes", ".sfc .zip"),
            system("psx", ".cue .chd .m3u")
        );
        home.write(".emulationstation/es_systems.cfg", text.as_bytes());
        std::fs::create_dir_all(home.path("roms/psx")).unwrap();
        home.write("roms/snes/Mine.sfc", b"mine");

        system_conf::set(config::ENABLED, "1");
        system_conf::set(config::URL, url);
        config::save_credentials(&config::Credentials {
            token: "t".into(),
            server: url.into(),
            ..Default::default()
        });
        write(
            url,
            "snes",
            &[
                game("mine.SFC", 1),
                game("Zelda.sfc", 2),
                Record {
                    in_playlist: true,
                    ..game("Hidden.sfc", 3)
                },
            ],
        );
        write(url, "psx", &[game("Disc.chd", 4)]);
        home
    }

    fn game(file: &str, id: u32) -> Record {
        Record {
            file: file.into(),
            rom_id: id,
            file_id: id * 10,
            size: 4,
            name: format!("{file} of the server"),
            desc: "text".into(),
            ..Record::default()
        }
    }

    fn write(url: &str, system: &str, records: &[Record]) {
        let mut w = SnapshotWriter::create(&sync::library_file(url, system)).unwrap();
        for r in records {
            w.push(r).unwrap();
        }
        w.finish().unwrap();
    }

    fn games(system: &str) -> Vec<FileDataRef> {
        system_vector()
            .iter()
            .filter(|s| s.get_name() == system)
            .flat_map(|s| {
                s.get_root_folder()
                    .get_files_recursive(FileType::Game.mask(), false)
            })
            .collect()
    }

    fn listed(system: &str) -> Vec<(String, bool)> {
        let mut all: Vec<_> = games(system)
            .iter()
            .map(|g| {
                let name = g.get_path().rsplit('/').next().unwrap().to_owned();
                (name, g.is_remote())
            })
            .collect();
        all.sort();
        all
    }

    fn remote(name: &str) -> FileDataRef {
        games("snes")
            .into_iter()
            .find(|g| g.get_path().ends_with(name))
            .unwrap()
    }

    #[test]
    fn the_games_of_the_server_are_listed_beside_the_users() {
        let home = world("http://nas");
        assert!(SystemData::load_config(false));
        assert!(is_active());
        assert_eq!(
            listed("snes"),
            [
                ("Mine.sfc".to_owned(), false),
                ("Zelda.sfc".to_owned(), true)
            ]
        );
        // a system of which nothing is on the card
        assert_eq!(listed("psx"), [("Disc.chd".to_owned(), true)]);
        let zelda = remote("Zelda.sfc");
        assert_eq!(zelda.get_name(), "Zelda.sfc of the server");

        // nothing of them is ever written
        zelda.metadata.borrow_mut().set("desc", "changed");
        remote("Mine.sfc").metadata.borrow_mut().set("desc", "own");
        lists::update_gamelist(&zelda.get_system());
        let written = std::fs::read_to_string(home.path("roms/snes/gamelist.xml"))
            .or_else(|_| {
                std::fs::read_to_string(home.path(".emulationstation/gamelists/snes/gamelist.xml"))
            })
            .unwrap();
        assert!(written.contains("own"), "{written}");
        assert!(!written.contains("Zelda"), "{written}");

        // a hidden system, then no integration
        system_conf::set(config::HIDDEN_SYSTEMS, "psx");
        SystemData::load_config(false);
        assert!(listed("psx").is_empty());
        system_conf::set(config::ENABLED, "0");
        SystemData::load_config(false);
        assert!(!is_active());
        assert_eq!(listed("snes"), [("Mine.sfc".to_owned(), false)]);
        SystemData::delete_systems();
    }

    #[test]
    fn a_game_comes_and_goes() {
        let server = FakeServer::start(|_| Answer::ok(b"game".to_vec()));
        let _home = world(&server.url);
        assert!(SystemData::load_config(false));
        let zelda = remote("Zelda.sfc");
        let key = Key::of(&zelda);
        let known = super::super::queue::run(
            &key,
            &std::sync::atomic::AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        on_downloaded(&zelda, &known);
        assert_eq!(std::fs::read(zelda.get_path()).unwrap(), b"game");
        assert!(!zelda.is_remote());
        assert!(downloaded().contains(zelda.get_path()));

        assert!(delete_local(&zelda));
        assert!(!Path::new(zelda.get_path()).exists());
        assert!(zelda.is_remote());
        assert!(downloaded().is_empty());
        SystemData::delete_systems();
    }

    #[test]
    fn a_folder_with_the_users_files_stays() {
        let home = world("http://nas");
        let part = |path: &str| Part {
            path: path.into(),
            ..Part::default()
        };
        write(
            "http://nas",
            "psx",
            &[Record {
                kind: Kind::Set,
                folder: "Riven".into(),
                parts: vec![part("a.chd"), part("b.chd")],
                ..game("Riven/a.chd", 9)
            }],
        );
        home.write("roms/psx/Riven/a.chd", b"a");
        home.write("roms/psx/Riven/b.chd", b"b");
        let mine = home.write("roms/psx/Riven/notes.txt", b"mine");
        assert!(SystemData::load_config(false));
        let riven = games("psx")
            .into_iter()
            .find(|g| g.get_path().ends_with("a.chd"))
            .unwrap();
        assert!(!riven.is_remote());
        assert!(delete_local(&riven));
        assert!(!Path::new(riven.get_path()).exists());
        assert!(Path::new(&mine).exists());
        SystemData::delete_systems();
    }

    /// Upstream's 9e8b4269: a playlist that is not on the card was read, and
    /// its empty list of discs kept.
    #[test]
    fn a_multi_disc_game_that_is_not_here_keeps_nothing_of_its_playlist() {
        let server = FakeServer::start(|_| Answer::ok(b"game".to_vec()));
        let url = server.url.clone();
        let home = world(&url);
        crate::core::settings::set_bool("RemoveMultiDiskContent", true);
        system_conf::set("romm.sync.cover", "1");
        let cover = |id: u32| snapshot::Media {
            url: format!("/assets/romm/resources/roms/{id}/c.png"),
            ..snapshot::Media::default()
        };
        let part = |n: u32| Part {
            id: n,
            size: 4,
            path: format!("G (Disc {n}).chd"),
            ..Part::default()
        };
        write(
            &url,
            "psx",
            &[Record {
                kind: Kind::Playlist,
                folder: "G".into(),
                parts: vec![part(1), part(2)],
                discs: vec!["G (Disc 1).chd".into(), "G (Disc 2).chd".into()],
                size: 8,
                media: vec![cover(9)],
                ..game("G.m3u", 9)
            }],
        );
        let cache = config::server_cache_dir(&url);
        std::fs::create_dir_all(format!("{cache}/covers")).unwrap();
        std::fs::write(format!("{cache}/covers/9.png"), b"png").unwrap();
        // the gamelist describes the game, deleted since, and is trusted
        crate::core::settings::set_bool("ParseGamelistOnly", true);
        home.write(
            "roms/psx/gamelist.xml",
            format!(
                "<gameList><game><path>./G.m3u</path><name>G</name>\
                 <image>{cache}/covers/8.png</image>\
                 <marquee>./images/gone.png</marquee></game></gameList>"
            )
            .as_bytes(),
        );
        for trusted in [true, false] {
            crate::core::settings::set_bool("ParseGamelistOnly", trusted);
            SystemData::load_config(false);
            assert_eq!(listed("psx"), [("G.m3u".to_owned(), true)]);
            let g = games("psx").remove(0);
            let md = g.metadata.borrow();
            assert_eq!(md.get("multidisk"), "", "{trusted}");
            assert!(md.get("image").ends_with("covers/9.png"), "{trusted}");
            assert_eq!(md.get("marquee"), "", "{trusted}");
            assert!(!md.was_changed());
        }

        // downloaded, then loaded again: still one game
        let g = games("psx").remove(0);
        let known = super::super::queue::run(
            &Key::of(&g),
            &std::sync::atomic::AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        on_downloaded(&g, &known);
        drop(g);
        SystemData::load_config(false);
        assert_eq!(listed("psx"), [("G.m3u".to_owned(), false)]);
        SystemData::delete_systems();
    }
}
