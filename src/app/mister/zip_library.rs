//! `mister::zip_library`: not an ES file (MiSTer platform layer).
//!
//! Multi-game zips as folders (Degauss parity, the owner's decision of
//! 2026-12-14; re-implemented from Degauss's documented behaviour, its
//! "ZIP libraries" notes, not from its code). Main_MiSTer opens a file
//! inside a zip through a path that goes through the archive
//! (`<archive>.zip/<folder>/<game>`, `FileIsZipped` and miniz's
//! `mz_zip_reader_locate_file`, which compares the requested name with the
//! stored bytes without regard to ASCII case), so a zip holding several
//! games is shown as a folder whose games are launched through that path,
//! nothing extracted.
//!
//! With `MiSTerZipFolders` on (GAMELIST OPTIONS, off by default: the
//! zips are opened only when the user asks for it), the scan of a system
//! whose zips Main reads ([`applies_to`]) reads each zip's central
//! directory ([`games`]):
//!
//! * two games or more (members a `<slot>` of the system loads): the zip
//!   is a folder, its internal folders taken from the members' paths;
//! * one: the game is listed in the zip's folder by its member path
//!   (`Game.zip/inner.ext`, Degauss's rule, the owner's decision of
//!   2026-12-22), the zip's gamelist entry its own while it has none;
//! * none: the zip stays what it was (a game launched through its member,
//!   `unpack::launch_path`) in a system listing zips, and is left out in
//!   one that does not (the Neo Geo, for the zips its `romsets.xml` does
//!   not name).
//!
//! What Main cannot open is left out, member by member ([`member_problem`]);
//! an archive whose central directory does not hold together is left out
//! whole (the caller keeps ES's rule for it).
//!
//! Bounded: at most [`MAX_ENTRIES`] members and [`MAX_CENTRAL_DIRECTORY`]
//! bytes of central directory, checked before anything is allocated; the
//! directory is dropped once the game paths are taken.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::Path;

use super::spec::{LaunchMode, MisterSpec};
use super::unpack;
use crate::core::utils::zip::{Archive, Entry, Limits, Options};

/// The setting: SHOW MULTI-GAME ZIPS AS FOLDERS.
pub const SETTING: &str = "MiSTerZipFolders";

/// The most members an archive may hold (Degauss's bound).
pub const MAX_ENTRIES: u64 = 100_000;

/// The largest central directory read (Degauss's bound).
pub const MAX_CENTRAL_DIRECTORY: u64 = 16 * 1024 * 1024;

/// The longest member name, in bytes (Main's buffers).
pub const MAX_MEMBER_NAME: usize = 260;

/// The longest path handed to Main, archive and member (Main's buffers).
pub const MAX_TARGET: usize = 1023;

/// The deepest folder the scan builds, counted from the system's folder,
/// the folders holding the archive and the archive itself included
/// (Degauss's walk limit).
pub const MAX_DEPTH: usize = 12;

/// How the archives are read: names as their bytes (Main's miniz does not
/// decode them), an encrypted member skipped on its own.
const OPTIONS: Options = Options {
    cp437_names: false,
    refuse_encrypted: false,
};

const LIMITS: Limits = Limits {
    central_directory: MAX_CENTRAL_DIRECTORY,
    entries: MAX_ENTRIES,
};

/// General purpose flag bit 13: the local header is masked (Main refuses
/// the whole archive).
const MASKED_LOCAL_HEADER: u16 = 1 << 13;

/// Whether the scan of the system of `spec` looks into its zips (no I/O):
/// a system launched through MGLs whose zips Main reads member by member,
/// that is one listing zips (`lists_zip`) whose core does not mount disc
/// images (those zips are unpacked, see `mister::unpack`), or one loading
/// ROM sets (the Neo Geo: the zips its catalogue does not name). Not a
/// system whose core loads a zip whole (a `<slot>` listing `.zip`), nor
/// one listed as Main's Cores menu.
#[must_use]
pub fn applies_to(spec: &MisterSpec, lists_zip: bool) -> bool {
    spec.mode == LaunchMode::Mgl
        && spec.browse.is_none()
        && !spec.has_slot_for("game.zip")
        && ((lists_zip && !spec.mounts_any(&unpack::DISC_ENTRY_EXTENSIONS)) || spec.lists_romsets())
}

/// A member left out, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// Its name, control characters escaped.
    pub name: String,
    pub reason: &'static str,
}

/// The games of a zip: their member paths (`/`-separated, as stored), in
/// central-directory order, and the members left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Games {
    pub games: Vec<String>,
    pub skipped: Vec<Skipped>,
}

/// Where `path` goes into a zip, as Main splits it (after its first
/// `.zip`, in any case): the archive and the member, when a member
/// follows (`<archive>.zip/<member>`).
#[must_use]
pub fn split_member(path: &str) -> Option<(&str, &str)> {
    let end = unpack::main_zip_split(path)?;
    let member = path[end..].strip_prefix('/')?;
    (!member.is_empty()).then(|| (&path[..end], member))
}

/// The games of the zip `archive` for the system of `spec`: its members a
/// `<slot>` lists, at most `max_folders` folders deep in the archive.
///
/// # Errors
///
/// The archive cannot be read, its central directory does not hold
/// together, or Main would split its path elsewhere (a `.zip` earlier in
/// it): the reason.
pub fn games(spec: &MisterSpec, archive: &str, max_folders: usize) -> Result<Games, String> {
    let entries = read(archive)?;
    let problems = problems(&entries, archive.len());
    let mut out = Games::default();
    for (entry, problem) in entries.iter().zip(&problems) {
        if entry.is_dir() {
            continue;
        }
        if let Some(reason) = problem {
            out.skipped.push(Skipped {
                name: escaped(entry),
                reason,
            });
            continue;
        }
        if !spec.has_slot_for(&entry.name) {
            continue;
        }
        if entry.name.matches('/').count() > max_folders {
            out.skipped.push(Skipped {
                name: escaped(entry),
                reason: "folder past the maximum depth",
            });
            continue;
        }
        out.games.push(entry.name.clone());
    }
    Ok(out)
}

/// Checks before a launch that the zip `archive` holds `member` as Main
/// finds it (ASCII case ignored), and that the scan would list it.
///
/// # Errors
///
/// The archive cannot be read, does not hold the member, or the member is
/// one Main cannot open: the reason.
pub fn check_member(archive: &str, member: &str) -> Result<(), String> {
    let entries = read(archive)?;
    let problems = problems(&entries, archive.len());
    let found = entries
        .iter()
        .position(|e| !e.is_dir() && e.name.eq_ignore_ascii_case(member))
        .ok_or_else(|| "not in the archive".to_owned())?;
    problems[found].map_or(Ok(()), |reason| Err(reason.to_owned()))
}

/// The central directory of `archive`, checked as a whole.
fn read(archive: &str) -> Result<Vec<Entry>, String> {
    if unpack::main_zip_split(archive) != Some(archive.len()) {
        return Err("\".zip\" earlier in its path (Main would open another file)".to_owned());
    }
    if archive.chars().any(char::is_control) {
        return Err("a control character in its path".to_owned());
    }
    let file = File::open(Path::new(archive)).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let zip = Archive::open_with_limits(file, OPTIONS, LIMITS).map_err(|e| e.to_string())?;
    for e in &zip.entries {
        if e.flags & MASKED_LOCAL_HEADER != 0 {
            return Err(format!("member \"{}\": masked local header", escaped(e)));
        }
        if e.local_offset.saturating_add(e.compressed_size) > len {
            return Err(format!(
                "member \"{}\": its data does not fit the archive",
                escaped(e)
            ));
        }
    }
    Ok(zip.entries)
}

/// Why Main cannot open each member of `entries` (`None`: it can), the
/// archive's path being `archive_len` bytes long: its own problem
/// ([`member_problem`]), else a path another member has too, ASCII case
/// ignored, or a file whose path is also a folder's (the whole group is
/// left out rather than one chosen: Main's lookup could land on either).
fn problems(entries: &[Entry], archive_len: usize) -> Vec<Option<&'static str>> {
    let key = |e: &Entry| e.name.trim_end_matches('/').to_ascii_lowercase();
    let mut files: HashMap<String, u32> = HashMap::new();
    let mut folders: HashSet<String> = HashSet::new();
    for e in entries {
        let k = key(e);
        if e.is_dir() {
            folders.insert(k.clone());
        } else {
            *files.entry(k.clone()).or_default() += 1;
        }
        let mut at = 0;
        while let Some(i) = k[at..].find('/') {
            folders.insert(k[..at + i].to_owned());
            at += i + 1;
        }
    }
    entries
        .iter()
        .map(|e| {
            member_problem(e, archive_len).or_else(|| {
                let k = key(e);
                let conflict = if e.is_dir() {
                    files.contains_key(&k)
                } else {
                    files.get(&k).is_some_and(|&n| n > 1) || folders.contains(&k)
                };
                conflict.then_some("duplicate or case-ambiguous member path")
            })
        })
        .collect()
}

/// Why Main cannot open the member `e` of an archive whose path is
/// `archive_len` bytes long, on its own (Degauss's member rules).
fn member_problem(e: &Entry, archive_len: usize) -> Option<&'static str> {
    if !e.name_is_utf8 {
        return Some("unsupported legacy ZIP filename encoding");
    }
    if e.symlink {
        return Some("symbolic link");
    }
    if !e.is_dir() {
        if e.is_encrypted() {
            return Some("encrypted entry");
        }
        if e.method != 0 && e.method != 8 {
            return Some("unsupported compression method");
        }
    }
    let name = e.name.trim_end_matches('/');
    if name.len() > MAX_MEMBER_NAME {
        return Some("member name over 260 bytes");
    }
    if archive_len + 1 + name.len() > MAX_TARGET {
        return Some("path over 1,023 bytes");
    }
    if name.contains(['\\', ':']) {
        return Some("backslash or colon in the name");
    }
    if name.chars().any(char::is_control) {
        return Some("control character in the name");
    }
    if name.starts_with(char::is_whitespace) || name.ends_with(char::is_whitespace) {
        return Some("leading or trailing whitespace in the name");
    }
    if name
        .split('/')
        .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Some("traversal or empty path segment");
    }
    if unpack::main_zip_split(name).is_some() {
        return Some("nested archive");
    }
    None
}

/// The member's name for a log line: control characters escaped (the
/// bytes that are not UTF-8 show as U+FFFD, the reader's replacement).
fn escaped(e: &Entry) -> String {
    let mut out = String::with_capacity(e.name.len());
    for c in e.name.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests;
