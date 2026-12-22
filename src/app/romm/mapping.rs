//! From a game of RomM's answers to a [`Record`]: its system, how its
//! files are laid out here, its texts and its media (the middle part of
//! Batocera's `RommSync`).
//!
//! The rules for a game of several files, in Batocera's order:
//!
//! 1. every file is a disc the system loads and it lists playlists:
//!    [`Kind::Playlist`];
//! 2. the system's games are folders (`<game>.pc`): [`Kind::Folder`];
//! 3. one sheet at the top and its tracks: [`Kind::Sheet`].
//!
//! MiSTer's cores take no playlist and no folder: there, discs, or a sheet
//! with its tracks, go into a folder of the game's name, as MiSTer users
//! lay them out, and the first disc is the game ([`Kind::Set`]); the
//! others are listed beside it once downloaded.
//!
//! A game the system cannot load is left out.

use std::collections::HashMap;
use std::fmt::Write as _;

use super::client::Json;
use super::media;
use super::names;
use super::platforms::{self, System};
use super::snapshot::{Kind, Media, Part, Record};
use crate::app::scrapers::rapid_json::Value;
use crate::core::http_req::HttpReq;

/// The categories of RomM's files that are not the game.
const NOT_PLAYABLE: [&str; 9] = [
    "manual",
    "walkthrough",
    "soundtrack",
    "screenshot",
    "cheat",
    "patch",
    "update",
    "dlc",
    "mod",
];

/// Sheets describing a disc by its tracks, and the tracks, which are not
/// discs of their own then.
const SHEETS: [&str; 4] = [".cue", ".gdi", ".ccd", ".mds"];
const TRACKS: [&str; 9] = [
    ".bin", ".raw", ".img", ".sub", ".mdf", ".wav", ".ogg", ".flac", ".mp3",
];

/// The systems whose games are folders named `<game><extension>`.
const FOLDER_GAMES: [(&str, &[&str]); 7] = [
    ("dos", &[".pc", ".dos"]),
    ("atarist", &[".gemdos"]),
    ("ps3", &[".ps3"]),
    ("daphne", &[".daphne"]),
    ("easyrpg", &[".easyrpg"]),
    ("thextech", &[".smbx"]),
    ("sonicretro", &[".son"]),
];

/// Files whose `md5_hash` on RomM is not the file's own: it hashes what an
/// archive holds.
const ARCHIVES: [&str; 11] = [
    ".zip", ".7z", ".rar", ".tar", ".gz", ".tgz", ".bz2", ".xz", ".chd", ".rvz", ".cso",
];

/// Where RomM's static files are served.
const RESOURCES: &str = "/assets/romm/resources/";

/// What RomM has on its disk for a game (`/api/roms/media`): path → size.
pub type Stored = HashMap<String, u64>;

/// The number of a disc in a file's name: `(Disc 2)`, `(CD 2)`,
/// `(Disk 1 of 2)`, `(Disc B)`.
fn disc_number(name: &str) -> Option<u32> {
    let lower = name.to_lowercase();
    for (i, _) in lower.match_indices('(') {
        let inside = lower[i + 1..].split(')').next().unwrap_or("");
        for word in ["disque", "disc", "disk", "cd"] {
            let Some(rest) = inside.strip_prefix(word) else {
                continue;
            };
            let rest = rest.trim_start();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() {
                return digits.parse().ok();
            }
            let mut letters = rest.chars();
            if let Some(c) = letters.next().filter(char::is_ascii_lowercase)
                && letters.next().is_none_or(|n| n == ' ')
            {
                return Some(c as u32 - 'a' as u32 + 1);
            }
        }
    }
    None
}

/// The discs of `parts`, the numbered ones first and in order.
fn discs(parts: &[Part]) -> Vec<String> {
    let has_sheet = parts
        .iter()
        .any(|p| SHEETS.contains(&names::extension(&p.path).as_str()));
    let mut discs: Vec<&str> = parts
        .iter()
        .map(|p| p.path.as_str())
        .filter(|p| {
            let e = names::extension(p);
            e != ".m3u" && !(has_sheet && TRACKS.contains(&e.as_str()))
        })
        .collect();
    discs.sort_by_cached_key(|p| {
        let name = p.rsplit('/').next().unwrap_or(p);
        (disc_number(name).unwrap_or(u32::MAX), name.to_owned())
    });
    discs.into_iter().map(str::to_owned).collect()
}

/// RomM's hash of a file, when it is the file's own.
fn own_md5(file: &Value) -> String {
    let md5 = file.text("md5_hash").to_lowercase();
    let own = !ARCHIVES.contains(&names::extension(&file.text("file_name")).as_str())
        && file.get("archive_members").items().is_empty();
    if own && md5.len() == 32 && md5.bytes().all(|b| b.is_ascii_hexdigit()) {
        md5
    } else {
        String::new()
    }
}

fn is_playable(file: &Value) -> bool {
    let category = file.text("category").to_lowercase();
    !NOT_PLAYABLE.contains(&category.as_str())
}

/// The name of a file here: its extension as the system lists it, when it
/// only lists one case (the folder scan compares exactly).
fn listed_name(name: &str, system: &System) -> String {
    let extension = &name[names::stem(name).len()..];
    if system.extensions.iter().any(|e| e == extension) {
        return name.to_owned();
    }
    match system
        .extensions
        .iter()
        .find(|e| e.eq_ignore_ascii_case(extension))
    {
        Some(listed) => format!("{}{listed}", names::stem(name)),
        None => name.to_owned(),
    }
}

/// What the synchronization knows about the installation.
pub struct Installation<'a> {
    pub systems: &'a [System],
    /// Games are launched by MiSTer's cores.
    pub mister: bool,
}

/// A game's system, its record and the server's identifier of the file it
/// starts from.
type Laid = (usize, Record, u32);

/// How the files of `rom` are laid out here, and its system.
fn layout(rom: &Value, candidates: &[usize], here: &Installation<'_>) -> Option<Laid> {
    let mut parts = Vec::new();
    let folder = rom.text("full_path");
    for file in rom.get("files").items().iter().filter(|f| is_playable(f)) {
        let full = file.text("full_path");
        let path = full
            .strip_prefix(&folder)
            .filter(|_| !folder.is_empty())
            .and_then(|p| p.strip_prefix('/'))
            .map_or_else(|| file.text("file_name"), str::to_owned);
        parts.push(Part {
            id: file.id("id"),
            rom_id: 0,
            size: file.count("file_size_bytes"),
            path: names::relative_path(&path)?,
            md5: own_md5(file),
        });
    }
    if parts.is_empty() || parts.iter().any(|p| p.id == 0) {
        return None;
    }
    if parts.len() == 1 {
        return one_file(parts.remove(0), candidates, here);
    }

    let discs = discs(&parts);
    let first = discs.first()?;
    let game = Several {
        name: names::file_name(&rom.text("fs_name"))?,
        size: parts.iter().map(|p| p.size).sum(),
        // the system that lists its discs (its folder games are tried with
        // the first candidate, whatever they hold)
        loads: platforms::system_for(&names::extension(first), candidates, here.systems),
        has_sheet: discs
            .iter()
            .any(|d| SHEETS.contains(&names::extension(d).as_str())),
        parts,
        discs,
    };
    let (system, record, id) = game
        .as_discs(here)
        .or_else(|| game.as_folder(candidates, here))
        .or_else(|| game.as_sheet())?;
    let mut parts = game.parts;
    if matches!(record.kind, Kind::Set | Kind::Playlist) {
        // (made here, from the discs)
        parts.retain(|p| !is_playlist(&p.path));
    }
    Some((system, Record { parts, ..record }, id))
}

fn is_playlist(path: &str) -> bool {
    names::extension(path) == ".m3u"
}

fn one_file(part: Part, candidates: &[usize], here: &Installation<'_>) -> Option<Laid> {
    let name = names::last_part(&part.path)?;
    let system = platforms::system_for(&names::extension(&name), candidates, here.systems)?;
    Some((
        system,
        Record {
            file: listed_name(&name, &here.systems[system]),
            size: part.size,
            md5: part.md5,
            ..Record::default()
        },
        part.id,
    ))
}

/// A game of several files (their records are made without the parts).
struct Several {
    name: String,
    size: u64,
    parts: Vec<Part>,
    /// The files a system loads, in order (one at least).
    discs: Vec<String>,
    /// The system that lists them.
    loads: Option<usize>,
    /// A sheet and its tracks among them.
    has_sheet: bool,
}

impl Several {
    fn id_of(&self, path: &str) -> u32 {
        self.parts
            .iter()
            .find(|p| p.path == path)
            .map_or(0, |p| p.id)
    }

    /// Discs: a folder of its name on a MiSTer, a playlist elsewhere.
    fn as_discs(&self, here: &Installation<'_>) -> Option<Laid> {
        let i = self.loads?;
        let system = &here.systems[i];
        let only_discs = self.parts.iter().all(|p| {
            let e = names::extension(&p.path);
            e == ".m3u" || system.lists(&e) || (self.has_sheet && TRACKS.contains(&e.as_str()))
        });
        if !only_discs {
            return None;
        }
        let (name, first) = (&self.name, self.discs.first()?);
        let record = Record {
            size: self.size,
            folder: name.clone(),
            ..Record::default()
        };
        let record = if here.mister {
            if is_playlist(first) {
                return None;
            }
            Record {
                file: format!("{name}/{first}"),
                kind: Kind::Set,
                ..record
            }
        } else if system.lists(".m3u") {
            Record {
                file: format!("{name}.m3u"),
                kind: Kind::Playlist,
                discs: self.discs.clone(),
                ..record
            }
        } else {
            return None;
        };
        Some((i, record, self.id_of(first)))
    }

    /// A folder that is the game, for the systems that have some.
    fn as_folder(&self, candidates: &[usize], here: &Installation<'_>) -> Option<Laid> {
        let own = names::extension(&self.name);
        candidates.iter().find_map(|&i| {
            let system = &here.systems[i];
            let (_, extensions) = FOLDER_GAMES.iter().find(|(s, _)| *s == system.name)?;
            let listed = || extensions.iter().filter(|e| system.lists(e));
            let extension = listed().find(|e| **e == own).or_else(|| listed().next())?;
            let file = if own == *extension {
                self.name.clone()
            } else {
                format!("{}{extension}", self.name)
            };
            let record = Record {
                folder: file.clone(),
                file,
                size: self.size,
                kind: Kind::Folder,
                ..Record::default()
            };
            Some((i, record, self.id_of(self.discs.first()?)))
        })
    }

    /// One sheet at the top, its tracks beside it.
    fn as_sheet(&self) -> Option<Laid> {
        let system = self.loads?;
        let [sheet] = &self.discs[..] else {
            return None;
        };
        let is_track = |path: &str| TRACKS.contains(&names::extension(path).as_str());
        if !self.has_sheet
            || sheet.contains('/')
            || !self
                .parts
                .iter()
                .all(|p| p.path == *sheet || is_track(&p.path))
        {
            return None;
        }
        let record = Record {
            file: sheet.clone(),
            folder: names::stem(sheet).to_owned(),
            size: self.size,
            kind: Kind::Sheet,
            ..Record::default()
        };
        Some((system, record, self.id_of(sheet)))
    }
}

/// ES's date of RomM's release date (milliseconds).
fn es_date(milliseconds: i64) -> String {
    if milliseconds <= 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(milliseconds / 1000, 0)
        .map(|d| d.format("%Y%m%dT000000").to_string())
        .unwrap_or_default()
}

/// The seconds of one of RomM's dates (UTC when it does not say).
pub fn epoch(date: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(date)
        .map(|d| d.timestamp())
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(date, "%Y-%m-%dT%H:%M:%S%.f")
                .map(|d| d.and_utc().timestamp())
        })
        .ok()
}

/// A path of the server as the address to ask for: what a URL cannot hold
/// is encoded (RomM sends `?ts=2026-10-14 23:49:27`).
fn encoded(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    for &b in path.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?%".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// The path of a static file as `/api/roms/media` lists it, `None` for an
/// address elsewhere (never fetched: the media come from the server only).
fn resource(path: &str) -> Option<&str> {
    if path.is_empty() || path.contains("://") {
        return None;
    }
    let path = path.split('?').next().unwrap_or(path);
    let path = path
        .find(RESOURCES)
        .map_or(path, |i| &path[i + RESOURCES.len()..]);
    let path = path.trim_start_matches('/');
    (!path.is_empty() && !path.split('/').any(|p| p == "..")).then_some(path)
}

/// The media of `rom`, each kind from the first source that has it.
fn media_of(rom: &Value, stored: Option<&Stored>) -> Vec<Media> {
    let mut found: Vec<Media> = Vec::new();
    let mut add = |key: &str, path: String| {
        let Some(kind) = media::index(key).and_then(|i| u8::try_from(i).ok()) else {
            return;
        };
        if found.iter().any(|m| m.kind == kind) {
            return;
        }
        let Some(name) = resource(&path) else {
            return;
        };
        let size = match stored {
            // recorded, but not on the server's disk: the next source
            Some(stored) => match stored.get(name) {
                Some(size) => *size,
                None => return,
            },
            None => 0,
        };
        let query = path.find('?').map_or("", |i| &path[i..]);
        found.push(Media {
            kind,
            size,
            url: encoded(&format!("{RESOURCES}{name}{query}")),
        });
    };

    let manual = rom.text("path_manual");
    if names::extension(manual.split('?').next().unwrap_or("")) == ".pdf" {
        add("manual", manual);
    }
    add("cover", rom.text("path_cover_small"));
    add("video", rom.text("path_video"));
    let sources = [rom.get("ss_metadata"), rom.get("gamelist_metadata")];
    for (key, field) in [
        ("marquee", "marquee_path"),
        ("bezel", "bezel_path"),
        ("box", "box2d_path"),
        ("boxback", "box2d_back_path"),
        ("box3d", "box3d_path"),
        ("fanart", "fanart_path"),
        ("titleshot", "title_screen_path"),
        ("wheel", "logo_path"),
        ("mix", "miximage_path"),
        ("mixv2", "miximage_v2_path"),
        ("cartridge", "physical_path"),
        ("boxside", "box2d_side_path"),
        ("video", "video_normalized_path"),
    ] {
        for source in sources {
            add(key, source.text(field));
        }
    }
    let large = rom.text("path_cover_large");
    let shot = rom
        .get("merged_screenshots")
        .at(0)
        .get_string()
        .into_owned();
    add("coverlarge", large.clone());
    add("screenshot", shot.clone());
    // no cover: what looks the most like one
    add("cover", large);
    add("cover", shot);
    for field in [
        "title_screen_path",
        "miximage_path",
        "miximage_v2_path",
        "box2d_path",
    ] {
        for source in sources {
            add("cover", source.text(field));
        }
    }

    // the documents the user put on the server win over the scraped ones
    for file in rom.get("files").items() {
        let key = match file.text("category").to_lowercase().as_str() {
            "manual" => "manual",
            "walkthrough" => "walkthrough",
            _ => continue,
        };
        let name = file.text("file_name");
        let (Some(kind), true) = (
            media::index(key).and_then(|i| u8::try_from(i).ok()),
            names::extension(&name) == ".pdf" && file.id("id") > 0,
        ) else {
            continue;
        };
        found.retain(|m| m.kind != kind || !m.url.starts_with(RESOURCES));
        if !found.iter().any(|m| m.kind == kind) {
            found.push(Media {
                kind,
                size: file.count("file_size_bytes"),
                url: content_url(rom.id("id"), file.id("id"), &name),
            });
        }
    }
    found
}

/// Where a file of a game is downloaded from.
pub fn content_url(rom_id: u32, file_id: u32, name: &str) -> String {
    format!(
        "/api/roms/{rom_id}/content/{}?file_ids={file_id}",
        HttpReq::url_encode(name)
    )
}

/// The game `rom` as a record and its system's position; `None` when this
/// installation cannot show it.
pub fn record(
    rom: &Value,
    candidates: &[usize],
    here: &Installation<'_>,
    stored: Option<&Stored>,
) -> Option<(usize, Record)> {
    if rom.id("id") == 0
        || rom.boolean("missing_from_fs", false)
        || !rom.boolean("has_file_on_disk", true)
    {
        return None;
    }
    let (system, mut r, file_id) = layout(rom, candidates, here)?;
    r.rom_id = rom.id("id");
    r.platform_id = rom.id("platform_id");
    r.file_id = file_id;
    if r.file_id == 0 {
        return None;
    }

    r.cheevos_id = rom.id("ra_id");
    let file = rom
        .get("files")
        .items()
        .iter()
        .find(|f| f.id("id") == file_id);
    r.cheevos_hash = file
        .map(|f| f.text("ra_hash"))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| rom.text("ra_hash"))
        .to_uppercase();

    r.name = rom.text("name");
    if r.name.is_empty() {
        r.name = rom.text("fs_name_no_ext");
    }
    r.desc = rom.text("summary");
    let meta = rom.get("metadatum");
    r.genre = meta.joined("genres", ", ");
    r.developer = meta.joined("developers", ", ");
    r.publisher = meta.joined("publishers", ", ");
    if r.developer.is_empty() {
        r.developer = meta.get("companies").at(0).get_string().into_owned();
    }
    r.players = meta.text("player_count");
    r.release_date = es_date(meta.integer("first_release_date", 0));
    let rating = meta.number("average_rating", 0.0);
    if rating > 0.0 {
        r.rating = format!("{:.2}", (rating / 100.0).min(1.0));
    }
    r.media = media_of(rom, stored);
    Some((system, r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scrapers::rapid_json::Document;

    fn system(name: &str, extensions: &str) -> System {
        System {
            name: name.into(),
            path: format!("/roms/{name}"),
            extensions: extensions.split(' ').map(str::to_owned).collect(),
        }
    }

    fn map(json: &str, system: System, mister: bool) -> Option<Record> {
        let doc = Document::parse(json.as_bytes());
        assert!(!doc.has_parse_error(), "{json}");
        let systems = [system];
        let here = Installation {
            systems: &systems,
            mister,
        };
        record(doc.root(), &[0], &here, None).map(|(_, r)| r)
    }

    fn rom(files: &[&str]) -> String {
        let files: Vec<String> = files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                format!(
                    r#"{{"id":{},"file_name":"{}","full_path":"psx/Game/{f}","file_size_bytes":10,
                    "md5_hash":"D41D8CD98F00B204E9800998ECF8427E"}}"#,
                    i + 1,
                    f.rsplit('/').next().unwrap()
                )
            })
            .collect();
        format!(
            r#"{{"id":5,"platform_id":2,"fs_name":"Game","full_path":"psx/Game","files":[{}]}}"#,
            files.join(",")
        )
    }

    #[test]
    fn a_game_of_one_file() {
        let r = map(
            r#"{"id":1,"platform_id":2,"name":"Zelda","summary":"text","fs_name":"z.NES",
            "full_path":"nes/z.NES","ra_id":12,"ra_hash":"ab",
            "path_cover_small":"/assets/romm/resources/roms/1/s.png?ts=2026-10-14 23:49:27",
            "path_video":"https://elsewhere/v.mp4","path_manual":"roms/1/m.pdf",
            "metadatum":{"genres":["RPG","Action"],"companies":["Nintendo"],"player_count":"1-2",
            "first_release_date":509328000000,"average_rating":87.5},
            "files":[{"id":8,"file_name":"notes.pdf","category":"manual","full_path":"nes/notes.pdf"},
            {"id":9,"file_name":"z.NES","full_path":"nes/z.NES","file_size_bytes":40976,
            "md5_hash":"d41d8cd98f00b204e9800998ecf8427e"}]}"#,
            system("nes", ".nes .zip"),
            false,
        )
        .unwrap();
        assert_eq!((r.file.as_str(), r.file_id, r.size), ("z.nes", 9, 40976));
        assert_eq!((r.kind, r.md5.len()), (Kind::Single, 32));
        assert_eq!(
            (r.genre.as_str(), r.developer.as_str(), r.players.as_str()),
            ("RPG, Action", "Nintendo", "1-2")
        );
        assert_eq!(
            (r.rating.as_str(), r.release_date.as_str()),
            ("0.88", "19860221T000000")
        );
        assert_eq!((r.cheevos_id, r.cheevos_hash.as_str()), (12, "AB"));
        assert_eq!(
            r.media(0).unwrap().url,
            "/assets/romm/resources/roms/1/s.png?ts=2026-10-14%2023:49:27"
        );
        // never from another server
        assert_eq!(r.media(media::index("video").unwrap()), None);
        assert_eq!(
            r.media(media::index("manual").unwrap()).unwrap().url,
            "/api/roms/1/content/notes.pdf?file_ids=8"
        );
    }

    #[test]
    fn an_archive_has_no_hash_of_its_own() {
        let json = rom(&["g.zip"]);
        assert_eq!(map(&json, system("psx", ".zip"), true).unwrap().md5, "");
        let json = rom(&["g.chd"]);
        assert_eq!(map(&json, system("psx", ".chd"), true).unwrap().md5, "");
    }

    #[test]
    fn discs_are_a_playlist_on_batocera_and_a_folder_on_mister() {
        let json = rom(&[
            "Game (Disc 2).chd",
            "Game (Disc 10).chd",
            "Game (Disc 1).chd",
        ]);
        let r = map(&json, system("psx", ".chd .m3u"), false).unwrap();
        assert_eq!((r.kind, r.file.as_str()), (Kind::Playlist, "Game.m3u"));
        assert_eq!(
            r.discs,
            [
                "Game (Disc 1).chd",
                "Game (Disc 2).chd",
                "Game (Disc 10).chd"
            ]
        );
        assert_eq!((r.size, r.file_id), (30, 3));
        let r = map(&json, system("psx", ".chd"), true).unwrap();
        assert_eq!(
            (r.kind, r.file.as_str(), r.folder.as_str()),
            (Kind::Set, "Game/Game (Disc 1).chd", "Game")
        );
        assert_eq!(r.parts.len(), 3);
        // neither: left out
        assert_eq!(map(&json, system("psx", ".chd"), false), None);
    }

    #[test]
    fn a_sheet_and_its_tracks() {
        let json = rom(&["g (Track 1).bin", "g.cue", "g (Track 2).bin"]);
        let r = map(&json, system("psx", ".cue"), false).unwrap();
        assert_eq!(
            (r.kind, r.file.as_str(), r.file_id),
            (Kind::Sheet, "g.cue", 2)
        );
        let r = map(&json, system("psx", ".cue"), true).unwrap();
        assert_eq!((r.kind, r.file.as_str()), (Kind::Set, "Game/g.cue"));
        // something the system does not load among them
        let json = rom(&["g.cue", "g.bin", "readme.exe"]);
        assert_eq!(map(&json, system("psx", ".cue"), false), None);
    }

    #[test]
    fn folder_games() {
        let json = rom(&["GAME.EXE", "DATA/A.DAT"]);
        let r = map(&json, system("dos", ".pc .zip"), false).unwrap();
        assert_eq!((r.kind, r.file.as_str()), (Kind::Folder, "Game.pc"));
        assert_eq!(r.parts[1].path, "DATA/A.DAT");
        assert_eq!(map(&json, system("nes", ".nes"), false), None);
    }

    #[test]
    fn hostile_answers_are_left_out() {
        let nes = || system("nes", ".nes");
        let one = |name: &str, path: &str| {
            format!(
                r#"{{"id":1,"full_path":"x","fs_name":"{name}","files":[{{"id":2,"file_name":"{name}","full_path":"{path}"}}]}}"#
            )
        };
        assert_eq!(map(&one("../../../etc/x.nes", ""), nes(), true), None);
        assert_eq!(map(&one("a.nes", "x/../../a.nes"), nes(), true), None);
        assert_eq!(map(&one("/a.nes", "/a.nes"), nes(), true), None);
        assert_eq!(map(&one("gamelist.xml", ""), nes(), true), None);
        assert_eq!(
            map(&one("a:b.nes", ""), nes(), true).unwrap().file,
            "a_b.nes"
        );
        assert_eq!(map("[]", nes(), true), None);
        assert_eq!(map(r#"{"id":1,"files":7}"#, nes(), true), None);
        assert_eq!(resource("/assets/romm/resources/../../x"), None);
    }

    #[test]
    fn media_missing_from_the_disk_of_the_server_are_not_listed() {
        let doc = Document::parse(
            br#"{"path_cover_small":"roms/1/s.png","path_cover_large":"roms/1/l.png"}"#,
        );
        let stored = Stored::from([("roms/1/l.png".to_owned(), 99)]);
        let media = media_of(doc.root(), Some(&stored));
        assert_eq!(media.len(), 2);
        assert!(
            media
                .iter()
                .all(|m| m.size == 99 && m.url.ends_with("l.png"))
        );
    }

    #[test]
    fn numbers_and_dates() {
        for (name, n) in [
            ("A (Disc 2).chd", Some(2)),
            ("A (CD3).chd", Some(3)),
            ("A (USA) (Disk 1 of 2).chd", Some(1)),
            ("A (Disc B).chd", Some(2)),
            ("A (Discovery).chd", None),
            ("A.chd", None),
        ] {
            assert_eq!(disc_number(name), n, "{name}");
        }
        assert_eq!(epoch("1970-01-02T00:00:00+00:00"), Some(86400));
        assert_eq!(epoch("1970-01-01T00:00:01.5"), Some(1));
        assert_eq!(epoch("yesterday"), None);
    }
}
