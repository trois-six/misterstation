//! Downloading a game of the server (Batocera's `RommDownloader`), on a
//! worker thread.
//!
//! Every file is received beside its place, on the same card, under a
//! `.rommpart` name no system lists, checked (its size, and its MD5 when
//! the server knows the file's own), then renamed. Nothing of the user is
//! replaced: a file or folder already there under the game's name stops
//! the download, unless it is the very file (same size), which is kept —
//! that is also how a placement cut by a power loss is finished.
//!
//! A download cut by the network leaves its part: asking for the game
//! again goes on from there. One the user cancels, or that fails the
//! check, is removed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use super::client::{Client, Error};
use super::config::{self, Config};
use super::mapping;
use super::media;
use super::names;
use super::snapshot::{Kind, Part, Record};
use crate::app::content_installer;
use crate::core::locale::{self, tr};
use crate::core::utils::file_system_util;

/// The suffix of what is not complete yet.
const PART_SUFFIX: &str = ".rommpart";
/// The largest file received when the server does not tell the size.
const MAX_UNKNOWN: u64 = 64 * 1024 * 1024 * 1024;
/// The largest media.
const MAX_MEDIA: u64 = 512 * 1024 * 1024;

/// A file to receive.
pub struct Source<'a> {
    pub url: &'a str,
    /// 0 when unknown.
    pub size: u64,
    /// The limit for an unknown size.
    pub max: u64,
    /// The file's MD5, `""` when unknown.
    pub md5: &'a str,
}

fn storage(path: &Path, e: &std::io::Error) -> Error {
    Error::Storage(format!("{}: {e}", path.display()))
}

fn with_suffix(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART_SUFFIX);
    PathBuf::from(name)
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn create_dir(path: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(path).map_err(|e| storage(path, &e))
}

/// Receives `source` as `part`, checked; what cannot be resumed is
/// removed.
fn receive(
    client: &Client,
    source: &Source<'_>,
    part: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), Error> {
    let result = client
        .download(source.url, part, source.size, source.max, cancel, progress)
        .and_then(|_| {
            if source.md5.is_empty() {
                return Ok(());
            }
            let file = std::fs::File::open(part).map_err(|e| storage(part, &e))?;
            let md5 = crate::app::hasher::md5_of(file).map_err(|e| storage(part, &e))?;
            if md5.eq_ignore_ascii_case(source.md5) {
                Ok(())
            } else {
                Err(Error::Storage(
                    tr("THE FILE RECEIVED IS DAMAGED").to_owned(),
                ))
            }
        });
    if let Err(e) = &result
        && !matches!(e, Error::Unreachable(_))
    {
        let _ = std::fs::remove_file(part);
    }
    result
}

/// `from` becomes `to`, never replacing what is there.
fn place(from: &Path, to: &Path) -> Result<(), Error> {
    if let Some(parent) = to.parent() {
        create_dir(parent)?;
    }
    crate::app::mister::unpack::rename_no_replace(from, to)
        .map_err(|e| Error::Storage(e.to_string()))?;
    file_system_util::sync_parent(to);
    Ok(())
}

/// Receives one file at `target`, where nothing is.
pub fn fetch_file(
    client: &Client,
    source: &Source<'_>,
    target: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), Error> {
    if exists(target) {
        return Err(already_there(target));
    }
    let part = with_suffix(target);
    receive(client, source, &part, cancel, progress)?;
    place(&part, target)
}

fn already_there(path: &Path) -> Error {
    Error::Storage(format!(
        "{}\n{}",
        if path.is_dir() {
            tr("A FOLDER WITH THIS NAME ALREADY EXISTS")
        } else {
            tr("A FILE WITH THIS NAME ALREADY EXISTS")
        },
        path.display()
    ))
}

/// Whether `path` is `part`, already in place; an error when something
/// else is there.
fn is_in_place(path: &Path, part: &Part) -> Result<bool, Error> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() && part.size > 0 && m.len() == part.size => Ok(true),
        Ok(_) => Err(already_there(path)),
        Err(_) if exists(path) => Err(already_there(path)),
        Err(_) => Ok(false),
    }
}

/// The games being downloaded: one download at a time for each.
static ACTIVE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

struct Active(PathBuf);

impl Active {
    fn claim(path: &Path) -> Option<Self> {
        ACTIVE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_default()
            .insert(path.to_owned())
            .then(|| Self(path.to_owned()))
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        if let Some(active) = ACTIVE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            active.remove(&self.0);
        }
    }
}

/// A game to download.
pub struct Download<'a> {
    pub config: &'a Config,
    /// The system's folder.
    pub folder: &'a Path,
    pub record: &'a Record,
    pub cancel: &'a AtomicBool,
}

impl Download<'_> {
    /// Downloads the game, then its media DOWNLOAD ALONG WITH ROM asks for
    /// (one that fails never fails the game). `progress` gets the bytes
    /// received and the total. Returns the game's path.
    pub fn run(&self, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, Error> {
        let target = self.folder.join(&self.record.file);
        let Some(_active) = Active::claim(&target) else {
            return Err(Error::Storage(
                tr("THIS GAME IS ALREADY BEING DOWNLOADED").to_owned(),
            ));
        };
        create_dir(self.folder)?;
        let client = Client::of(self.config);
        log::info!(
            "RomM: downloading game {} to {}",
            self.record.rom_id,
            target.display()
        );
        match self.record.kind {
            Kind::Single => self.single(&client, &target, progress)?,
            Kind::Loose => self.loose(&client, &target, progress)?,
            Kind::Playlist | Kind::Folder | Kind::Sheet | Kind::Set => {
                self.parts(&client, &target, progress)?;
            }
        }
        fetch_media(&client, self.config, self.record, self.cancel, false);
        Ok(target)
    }

    fn check_space(&self, needed: u64) -> Result<(), Error> {
        content_installer::check_free_space(&self.folder.to_string_lossy(), needed)
            .map_err(Error::Storage)
    }

    fn single(
        &self,
        client: &Client,
        target: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Error> {
        let r = self.record;
        if exists(target) {
            return Err(already_there(target));
        }
        let have = std::fs::metadata(with_suffix(target)).map_or(0, |m| m.len());
        self.check_space(r.size.saturating_sub(have))?;
        fetch_file(
            client,
            &Source {
                url: &mapping::content_url(r.rom_id, r.file_id, &r.file),
                size: r.size,
                max: MAX_UNKNOWN,
                md5: &r.md5,
            },
            target,
            self.cancel,
            &mut |n| progress(n, r.size),
        )
    }

    fn receive_part(
        &self,
        client: &Client,
        part: &Part,
        to: &Path,
        done: u64,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Error> {
        let rom = if part.rom_id > 0 {
            part.rom_id
        } else {
            self.record.rom_id
        };
        let name = part.path.rsplit('/').next().unwrap_or(&part.path);
        receive(
            client,
            &Source {
                url: &mapping::content_url(rom, part.id, name),
                size: part.size,
                max: MAX_UNKNOWN,
                md5: &part.md5,
            },
            to,
            self.cancel,
            &mut |n| progress(done + n, self.record.size),
        )
    }

    /// A playlist of the server: its discs, then the playlist, which makes
    /// the game appear.
    fn loose(
        &self,
        client: &Client,
        target: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Error> {
        let r = self.record;
        if exists(target) {
            return Err(already_there(target));
        }
        let mut missing = Vec::new();
        for part in &r.parts {
            let path = self.folder.join(&part.path);
            if !is_in_place(&path, part)? {
                missing.push((part, path));
            }
        }
        self.check_space(missing.iter().map(|(p, _)| p.size).sum())?;
        let mut done = r.size - missing.iter().map(|(p, _)| p.size).sum::<u64>().min(r.size);
        for (part, path) in missing {
            let staged = with_suffix(&path);
            self.receive_part(client, part, &staged, done, progress)?;
            place(&staged, &path)?;
            done += part.size;
        }
        // as the server's, with the discs' names as they are here
        let lines: Vec<&str> = r.parts.iter().map(|p| p.path.as_str()).collect();
        write_playlist(target, &lines)
    }

    /// A game of several files: all received in a folder of their own,
    /// then placed.
    fn parts(
        &self,
        client: &Client,
        target: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Error> {
        let r = self.record;
        let folder = self.folder.join(&r.folder);
        let staging = with_suffix(&folder);
        // where each part ends
        let home: &Path = if r.kind == Kind::Sheet {
            self.folder
        } else {
            &folder
        };
        if exists(target) {
            return Err(already_there(target));
        }
        if exists(&folder) && r.kind == Kind::Folder {
            return Err(already_there(&folder));
        }
        let mut missing = Vec::new();
        for part in &r.parts {
            let to = home.join(&part.path);
            if !is_in_place(&to, part)? {
                missing.push((part, to));
            }
        }
        // a link left there would lead the files elsewhere
        if exists(&staging) && !staging.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(already_there(&staging));
        }
        let staged = |part: &Part| staging.join(&part.path);
        let needed = missing
            .iter()
            .map(|(p, _)| {
                p.size
                    .saturating_sub(std::fs::metadata(staged(p)).map_or(0, |m| m.len()))
            })
            .sum();
        self.check_space(needed)?;
        let mut done = r.size - missing.iter().map(|(p, _)| p.size).sum::<u64>().min(r.size);
        for (part, _) in &missing {
            let to = staged(part);
            if let Some(parent) = to.parent() {
                create_dir(parent)?;
            }
            if let Err(e) = self.receive_part(client, part, &to, done, progress) {
                if e == Error::Cancelled {
                    let _ = std::fs::remove_dir_all(&staging);
                }
                return Err(e);
            }
            done += part.size;
        }

        if exists(&folder) || r.kind == Kind::Sheet {
            // the game's own file last: it makes the game appear
            missing.sort_by_key(|(_, to)| *to == target);
            for (part, to) in &missing {
                place(&staged(part), to)?;
            }
            let _ = std::fs::remove_dir_all(&staging);
        } else {
            std::fs::rename(&staging, &folder).map_err(|e| storage(&folder, &e))?;
            file_system_util::sync_parent(&folder);
        }
        if r.kind == Kind::Playlist {
            let lines: Vec<String> = r
                .discs
                .iter()
                .map(|d| format!("{}/{d}", r.folder))
                .collect();
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            write_playlist(target, &lines)?;
        }
        Ok(())
    }
}

fn write_playlist(target: &Path, lines: &[&str]) -> Result<(), Error> {
    let mut text = lines.join("\n");
    text.push('\n');
    file_system_util::write_file_atomic(&target.to_string_lossy(), text.as_bytes())
        .map_err(|e| storage(target, &e))
}

/// The cached copy of a media.
pub fn media_path(url: &str, record: &Record, kind: usize) -> Option<PathBuf> {
    let file = record.media_file(record.media(kind)?);
    Some(
        Path::new(&config::server_cache_dir(url))
            .join(media::ALL[kind].folder)
            .join(file),
    )
}

/// Receives a media into the cache; `false` when it is there already.
pub fn fetch_one_media(
    client: &Client,
    config: &Config,
    record: &Record,
    kind: usize,
    cancel: &AtomicBool,
) -> Result<bool, Error> {
    let (Some(m), Some(path)) = (record.media(kind), media_path(&config.url, record, kind)) else {
        return Ok(false);
    };
    if path.exists() {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        create_dir(parent)?;
    }
    fetch_file(
        client,
        &Source {
            url: &m.url,
            // (the list may be older than the file: no exact size)
            size: 0,
            max: MAX_MEDIA,
            md5: "",
        },
        &path,
        cancel,
        &mut |_| {},
    )?;
    Ok(true)
}

/// The media DOWNLOAD ALONG WITH ROM asks for, into the cache, from where
/// they go beside the game. `again`: the cached ones too.
pub fn fetch_media(
    client: &Client,
    config: &Config,
    record: &Record,
    cancel: &AtomicBool,
    again: bool,
) -> usize {
    let mut fetched = 0;
    for kind in (0..media::COUNT).filter(|k| config.fetches_with_rom(*k)) {
        if again && let Some(path) = media_path(&config.url, record, kind) {
            let _ = std::fs::remove_file(path);
        }
        match fetch_one_media(client, config, record, kind, cancel) {
            Ok(true) => fetched += 1,
            Ok(false) => {}
            Err(Error::Cancelled) => return fetched,
            Err(e) => {
                log::warn!(
                    "RomM: {} of game {}: {}",
                    media::ALL[kind].key,
                    record.rom_id,
                    e.message()
                );
                // away: not a timeout for each
                if matches!(e, Error::Unreachable(_)) {
                    return fetched;
                }
            }
        }
    }
    fetched
}

/// `12.3 MB`, `1.25 GB`.
pub fn format_size(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        locale::fmt(tr("{} GB"), &[&format!("{:.2}", mb / 1024.0)])
    } else {
        locale::fmt(tr("{} MB"), &[&format!("{mb:.1}")])
    }
}

/// The files of a downloaded game besides its own, for a deletion: what
/// ES does not find by itself.
pub fn other_files(folder: &Path, record: &Record) -> Vec<PathBuf> {
    let base = match record.kind {
        Kind::Single | Kind::Folder => return Vec::new(),
        Kind::Sheet | Kind::Loose => folder.to_owned(),
        Kind::Playlist | Kind::Set => folder.join(&record.folder),
    };
    record
        .parts
        .iter()
        .filter(|p| names::relative_path(&p.path).as_deref() == Some(&p.path))
        .map(|p| base.join(&p.path))
        .filter(|p| *p != folder.join(&record.file))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::super::testing::{Answer, FakeServer, Home};
    use super::*;

    const DATA: &[u8] = b"0123456789abcdefghij";

    fn part(id: u32, path: &str) -> Part {
        Part {
            id,
            rom_id: 0,
            size: DATA.len() as u64,
            path: path.into(),
            md5: String::new(),
        }
    }

    fn server() -> FakeServer {
        FakeServer::start(|r| Answer::ranged(DATA.to_vec(), r))
    }

    fn run(home: &Home, server: &FakeServer, record: &Record) -> Result<PathBuf, Error> {
        let config = Config {
            url: server.url.clone(),
            ..Config::default()
        };
        Download {
            config: &config,
            folder: Path::new(&home.path("roms/psx")),
            record,
            cancel: &AtomicBool::new(false),
        }
        .run(&mut |_, _| {})
    }

    fn files(home: &Home) -> Vec<String> {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), base, out);
                } else {
                    let p = e.path();
                    out.push(p.strip_prefix(base).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        let base = PathBuf::from(home.path("roms/psx"));
        let mut out = Vec::new();
        walk(&base, &base, &mut out);
        out.sort();
        out
    }

    fn single() -> Record {
        Record {
            file: "g.chd".into(),
            rom_id: 1,
            file_id: 7,
            size: DATA.len() as u64,
            ..Record::default()
        }
    }

    #[test]
    fn a_file_is_received_checked_and_never_replaces_one() {
        let home = Home::new();
        let server = server();
        let mut r = single();
        r.md5 = format!("{:x}", md5::compute(DATA));
        let path = run(&home, &server, &r).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), DATA);
        assert_eq!(files(&home), ["g.chd"]);
        assert_eq!(server.requests()[0].query, "file_ids=7");

        std::fs::write(&path, b"mine").unwrap();
        assert!(matches!(run(&home, &server, &r), Err(Error::Storage(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"mine");
        assert_eq!(server.requests().len(), 1);

        // damaged on the way
        std::fs::remove_file(&path).unwrap();
        r.md5 = "0".repeat(32);
        assert!(run(&home, &server, &r).is_err());
        assert!(files(&home).is_empty());
    }

    #[test]
    fn a_cut_download_goes_on() {
        let home = Home::new();
        let n = Arc::new(AtomicUsize::new(0));
        let count = n.clone();
        let server = FakeServer::start(move |r| {
            let answer = Answer::ranged(DATA.to_vec(), r);
            if count.fetch_add(1, Ordering::Relaxed) == 0 {
                answer.cut_after(8)
            } else {
                answer
            }
        });
        let r = single();
        assert!(matches!(
            run(&home, &server, &r),
            Err(Error::Unreachable(_))
        ));
        assert_eq!(files(&home), ["g.chd.rommpart"]);
        let path = run(&home, &server, &r).unwrap();
        assert_eq!(server.requests()[1].header("range"), "bytes=8-");
        assert_eq!(std::fs::read(path).unwrap(), DATA);
        assert_eq!(files(&home), ["g.chd"]);
    }

    #[test]
    fn a_cancelled_download_leaves_nothing() {
        let home = Home::new();
        let server = server();
        let config = Config {
            url: server.url.clone(),
            ..Config::default()
        };
        let set = Record {
            kind: Kind::Set,
            folder: "G".into(),
            file: "G/a.chd".into(),
            parts: vec![part(1, "a.chd"), part(2, "b.chd")],
            size: 40,
            ..single()
        };
        for r in [single(), set] {
            let cancel = AtomicBool::new(false);
            let result = Download {
                config: &config,
                folder: Path::new(&home.path("roms/psx")),
                record: &r,
                cancel: &cancel,
            }
            .run(&mut |_, _| cancel.store(true, Ordering::Relaxed));
            assert_eq!(result, Err(Error::Cancelled));
            assert!(files(&home).is_empty());
        }
    }

    #[test]
    fn games_of_several_files() {
        let server = server();
        let game = |kind, file: &str, folder: &str, parts: &[&str]| Record {
            kind,
            file: file.into(),
            folder: folder.into(),
            parts: parts
                .iter()
                .enumerate()
                .map(|(i, p)| part(u32::try_from(i).unwrap() + 1, p))
                .collect(),
            discs: parts.iter().map(|p| (*p).to_owned()).collect(),
            size: (DATA.len() * parts.len()) as u64,
            ..single()
        };
        let playlist = game(Kind::Playlist, "G.m3u", "G", &["1.chd", "2.chd"]);
        let home = Home::new();
        run(&home, &server, &playlist).unwrap();
        assert_eq!(files(&home), ["G.m3u", "G/1.chd", "G/2.chd"]);
        assert_eq!(
            std::fs::read_to_string(home.path("roms/psx/G.m3u")).unwrap(),
            "G/1.chd\nG/2.chd\n"
        );
        // cut between the folder and the playlist: finished without asking
        // for the discs again
        std::fs::remove_file(home.path("roms/psx/G.m3u")).unwrap();
        let asked = server.requests().len();
        run(&home, &server, &playlist).unwrap();
        assert_eq!(server.requests().len(), asked);
        assert_eq!(files(&home).len(), 3);
        assert_eq!(other_files(Path::new("/r"), &playlist).len(), 2);
        drop(home);

        let home = Home::new();
        let sheet = game(Kind::Sheet, "g.cue", "g", &["g.cue", "g.bin"]);
        run(&home, &server, &sheet).unwrap();
        assert_eq!(files(&home), ["g.bin", "g.cue"]);
        assert_eq!(
            other_files(Path::new("/r"), &sheet),
            [Path::new("/r/g.bin")]
        );
        drop(home);

        // a folder of the user with the game's name: completed, nothing
        // replaced
        let home = Home::new();
        home.write("roms/psx/G/save.txt", b"mine");
        let set = game(Kind::Set, "G/1.chd", "G", &["1.chd", "2.chd"]);
        run(&home, &server, &set).unwrap();
        assert_eq!(files(&home), ["G/1.chd", "G/2.chd", "G/save.txt"]);
        std::fs::remove_file(home.path("roms/psx/G/1.chd")).unwrap();
        std::fs::write(home.path("roms/psx/G/2.chd"), b"other").unwrap();
        assert!(run(&home, &server, &set).is_err());
        assert_eq!(files(&home), ["G/2.chd", "G/save.txt"]);
        drop(home);

        let home = Home::new();
        let folder = game(Kind::Folder, "G.pc", "G.pc", &["GAME.EXE", "D/A.DAT"]);
        run(&home, &server, &folder).unwrap();
        assert_eq!(files(&home), ["G.pc/D/A.DAT", "G.pc/GAME.EXE"]);
        assert!(run(&home, &server, &folder).is_err());
        drop(home);

        let home = Home::new();
        home.write("roms/psx/1.chd", DATA);
        let mut loose = game(Kind::Loose, "L.m3u", "", &["1.chd", "2.chd"]);
        loose.parts[1].rom_id = 55;
        let asked = server.requests().len();
        run(&home, &server, &loose).unwrap();
        assert_eq!(files(&home), ["1.chd", "2.chd", "L.m3u"]);
        assert_eq!(server.requests().len(), asked + 1);
        assert!(server.paths().last().unwrap().starts_with("/api/roms/55/"));
    }

    #[test]
    fn media_come_along_and_never_fail_the_game() {
        let home = Home::new();
        let server = FakeServer::start(|r| {
            if r.path.contains("missing") {
                Answer::status(404, "")
            } else {
                Answer::ok(DATA.to_vec())
            }
        });
        let mut config = Config {
            url: server.url.clone(),
            ..Config::default()
        };
        config.with_rom_media = [true; media::COUNT];
        let mut r = single();
        for (kind, url) in [(0, "/assets/x/c.png"), (1, "/assets/missing.png")] {
            r.media.push(super::super::snapshot::Media {
                extension: String::new(),
                kind,
                size: 3,
                url: url.into(),
            });
        }
        Download {
            config: &config,
            folder: Path::new(&home.path("roms/psx")),
            record: &r,
            cancel: &AtomicBool::new(false),
        }
        .run(&mut |_, _| {})
        .unwrap();
        assert!(media_path(&config.url, &r, 0).unwrap().exists());
        assert!(!media_path(&config.url, &r, 1).unwrap().exists());
    }
}
