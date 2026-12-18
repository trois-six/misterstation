//! Adds and removes database sections of `downloader.ini` and of
//! Update_All's own drop-in files, as Update_All and Downloader edit them,
//! keeping everything else byte for byte (OPTIONAL DATABASES; see
//! `docs/porting/mister-system-update.md`, "Optional databases").
//!
//! * **Update_All's files** (`catalog::UPDATE_ALL_FILES`: the BIOS and
//!   arcade ROMs databases, the artwork and manuals packs): such a
//!   database is added to its file (`downloader_<name>.ini` next to
//!   `downloader.ini`, created when missing), where Update_All lists it,
//!   and removed from it and from `downloader.ini` (where an earlier
//!   MiSTerStation, or a hand edit, may have put it); a file left without
//!   a section is deleted, as Update_All deletes it. So a database either
//!   tool enables shows enabled in the other, either removes it, and
//!   neither duplicates it.
//! * **Add**: `[<section>]` then `db_url = <url>` appended at the end of
//!   the file (Update_All's text for a new section), after a blank line,
//!   with the file's line endings (CRLF when its first line ends so). A
//!   missing or empty file is created. When the file lists no database
//!   (only `[MiSTer]`, or nothing), Downloader runs Distribution's
//!   database implicitly, and stops doing so once a section appears: the
//!   section Downloader used, `[distribution_mister]` with its `db_url`,
//!   is written first so that it is not lost.
//! * **Remove**: like Downloader's `update.sh --uninstall`
//!   (`ini_section_remover.py`): the header line and every line after it
//!   up to the next header (its keys, continuation lines, comments and
//!   blank lines), for every header of that id (any case; a repeated one
//!   too, which would otherwise take over). Comments above the header
//!   belong to the section before and stay. Removing the last database
//!   brings Distribution's back (Downloader's implicit default), as with
//!   Downloader.
//! * Headers are found as `configparser` finds them (`config::
//!   section_headers`): an indented `[x]` continuing a value is not one.
//! * Refused: a file Downloader would refuse (`config::read_text` fails:
//!   repeated keys, a line that is not `key = value`...), `[MiSTer]`,
//!   `[DEFAULT]` and `[distribution_mister]`, a database already listed
//!   (add), a database only another drop-in file lists (remove: that file
//!   is not `downloader.ini` nor Update_All's, and may belong to another
//!   tool). The edited text is read again before it is written: anything
//!   but the expected set of databases is refused.
//! * Only `downloader.ini` and Update_All's files are written, atomically
//!   (`atomic::write_atomic`); Update_All's file first, so that a failure
//!   in between leaves the database listed, never listed twice.
//!
//! Cost: nothing until the menu acts; an edit reads `downloader.ini` and
//! its drop-ins twice (before and after, in memory) and writes once (twice
//! for a database of Update_All's files that `downloader.ini` lists too).

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use super::super::atomic;
use super::catalog;
use super::config::{self, Config, ConfigError, DISTRIBUTION_MISTER_DB_ID};

/// Where a database is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Nowhere: Downloader does not install it.
    Absent,
    /// In `downloader.ini` (removable here).
    Main,
    /// In this file of Update_All's own, where Update_All keeps it
    /// (`catalog::update_all_file`; removable here).
    UpdateAll(PathBuf),
    /// Only in this drop-in file.
    DropIn(PathBuf),
}

/// Whether `file` is `name` next to `ini` (any case: Update_All reuses
/// the spelling it finds).
fn is_named(ini: &Path, file: &Path, name: &str) -> bool {
    file.parent() == Some(ini.parent().unwrap_or(Path::new(".")))
        && file
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
}

/// Where `id` (any case) is listed in `config` (read from `ini`).
#[must_use]
pub fn place(config: &Config, id: &str) -> Place {
    let id = id.to_lowercase();
    match config.database(&id) {
        None => Place::Absent,
        Some(d) if d.source == config.config_path => Place::Main,
        Some(d)
            if catalog::update_all_file(&id)
                .is_some_and(|name| is_named(&config.config_path, &d.source, name)) =>
        {
            Place::UpdateAll(d.source.clone())
        }
        Some(d) => Place::DropIn(d.source.clone()),
    }
}

/// Update_All's file `name` next to `ini`: the one there in any case,
/// else `name`.
fn update_all_path(ini: &Path, name: &str) -> PathBuf {
    config::drop_in_files(ini)
        .into_iter()
        .find(|f| is_named(ini, f, name))
        .unwrap_or_else(|| ini.parent().unwrap_or(Path::new(".")).join(name))
}

/// Why an edit was refused; the file is unchanged.
#[derive(Debug)]
pub enum EditError {
    /// Downloader would refuse the file as it is.
    Config(ConfigError),
    /// `[MiSTer]`, `[DEFAULT]` or `[distribution_mister]`.
    Reserved(String),
    /// Add: already listed (in this file).
    AlreadyListed(PathBuf),
    /// Remove: not in `downloader.ini` nor in Update_All's file.
    NotListed(String),
    /// Remove: only this drop-in file lists it.
    InDropIn(PathBuf),
    /// The edited text would not give the expected databases.
    Check(String),
    Io(io::Error),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(e) => write!(f, "{e}"),
            Self::Reserved(id) => write!(f, "section '{id}' is not an optional database"),
            Self::AlreadyListed(p) => write!(f, "already listed in {}", p.display()),
            Self::NotListed(id) => write!(f, "'{id}' is not listed"),
            Self::InDropIn(p) => write!(f, "listed in {}, not in downloader.ini", p.display()),
            Self::Check(e) => write!(f, "the edited file would be wrong: {e}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EditError {}

impl From<ConfigError> for EditError {
    fn from(e: ConfigError) -> Self {
        Self::Config(e)
    }
}

/// What a removal changed besides the section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Removed {
    /// The file lists no database any more: Downloader runs Distribution's
    /// again (it was not listed before).
    pub distribution_back: bool,
    /// A drop-in file lists it too: Downloader still installs it.
    pub still_in_drop_in: bool,
}

/// `\r\n` when the first line ends so, else `\n`.
fn newline(text: &[u8]) -> &'static [u8] {
    match text.iter().position(|&b| b == b'\n') {
        Some(i) if i > 0 && text[i - 1] == b'\r' => b"\r\n",
        _ => b"\n",
    }
}

/// `text` with `sections` (`(name, db_url)`) appended, each after a blank
/// line (none at the start of an empty file), with `text`'s line endings.
#[must_use]
pub fn append_sections(text: &[u8], sections: &[(&str, &str)]) -> Vec<u8> {
    let nl = newline(text);
    let mut out = Vec::with_capacity(text.len() + 160 * sections.len());
    out.extend_from_slice(text);
    let blank = |s: &[u8]| s.iter().all(u8::is_ascii_whitespace);
    if !blank(text) {
        if !out.ends_with(b"\n") {
            out.extend_from_slice(nl);
        }
        // the last line, without its line ending
        let body = &out[..out.len() - 1];
        let last = body
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(body, |i| &body[i + 1..]);
        if !blank(last) {
            out.extend_from_slice(nl);
        }
    }
    for (i, (name, url)) in sections.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(nl);
        }
        out.push(b'[');
        out.extend_from_slice(name.as_bytes());
        out.push(b']');
        out.extend_from_slice(nl);
        out.extend_from_slice(b"db_url = ");
        out.extend_from_slice(url.as_bytes());
        out.extend_from_slice(nl);
    }
    out
}

/// `text` without the sections of `id` (any case): each header and the
/// lines after it up to the next header. `None` when no section has that
/// id.
///
/// # Errors
///
/// `configparser` would refuse the text.
pub fn remove_sections(text: &[u8], id: &str, file: &Path) -> Result<Option<Vec<u8>>, ConfigError> {
    let headers = config::section_headers(&String::from_utf8_lossy(text), file)?;
    let id = id.to_lowercase();
    let matches = |name: &str| name != "DEFAULT" && name.to_lowercase() == id;
    if !headers.iter().any(|(_, name)| matches(name)) {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(text.len());
    let mut removing = false;
    let mut next = headers.iter().peekable();
    // the lines of `str::lines` (a final line without `\n` included)
    for (n, line) in text.split_inclusive(|&b| b == b'\n').enumerate() {
        if let Some((_, name)) = next.next_if(|(i, _)| *i == n) {
            removing = matches(name);
        }
        if !removing {
            out.extend_from_slice(line);
        }
    }
    Ok(Some(out))
}

/// `edited` (a file of Update_All's without a section) as Update_All saves
/// it: `None` (deleted) when nothing but blank lines is left, else without
/// its trailing blank lines.
fn tidy(edited: Vec<u8>) -> Option<Vec<u8>> {
    if edited.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    let nl = newline(&edited);
    let end = edited
        .iter()
        .rposition(|b| !matches!(b, b'\r' | b'\n'))
        .map_or(0, |i| i + 1);
    let mut out = edited;
    out.truncate(end);
    out.extend_from_slice(nl);
    Some(out)
}

/// Reads `ini` (missing: empty).
fn read_bytes(ini: &Path) -> Result<Vec<u8>, EditError> {
    match std::fs::read(ini) {
        Ok(b) => Ok(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(EditError::Io(e)),
    }
}

/// Whether the text of `ini` has a database section of its own.
fn lists_databases(text: &str, ini: &Path) -> Result<bool, ConfigError> {
    Ok(config::section_headers(text, ini)?
        .iter()
        .any(|(_, name)| name != "DEFAULT" && !name.eq_ignore_ascii_case("mister")))
}

/// `(id, db_url)` of every database of `config`.
fn db_set(config: &Config) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = config
        .databases
        .iter()
        .map(|d| (d.id.clone(), d.db_url.clone()))
        .collect();
    v.sort();
    v
}

/// Adds the database `section` with `db_url` to `ini` (see the module
/// documentation). `base`: Downloader's `base_path` default.
///
/// # Errors
///
/// Why the file was left unchanged (see [`EditError`]).
pub fn add_database(ini: &Path, base: &str, section: &str, db_url: &str) -> Result<(), EditError> {
    let id = section.to_lowercase();
    if catalog::is_reserved(section) {
        return Err(EditError::Reserved(section.to_owned()));
    }
    let bytes = read_bytes(ini)?;
    let text = String::from_utf8_lossy(&bytes);
    let before = config::read_text(ini, &text, base)?;
    if let Some(d) = before.database(&id) {
        return Err(EditError::AlreadyListed(d.source.clone()));
    }
    if let Some(name) = catalog::update_all_file(&id) {
        let file = update_all_path(ini, name);
        return add_to_file(ini, base, &text, &before, &file, section, db_url);
    }
    let mut sections: Vec<(&str, &str)> = Vec::with_capacity(2);
    if !lists_databases(&text, ini)? {
        // Downloader's implicit default, written so that it stays
        if let Some(d) = before.database(DISTRIBUTION_MISTER_DB_ID) {
            sections.push((DISTRIBUTION_MISTER_DB_ID, d.db_url.as_str()));
        }
    }
    sections.push((section, db_url));
    let edited = append_sections(&bytes, &sections);
    let after = config::read_text(ini, &String::from_utf8_lossy(&edited), base)?;
    let mut expected = db_set(&before);
    expected.push((id.clone(), db_url.to_owned()));
    expected.sort();
    if db_set(&after) != expected || place(&after, &id) != Place::Main {
        return Err(EditError::Check(format!("'{id}' not added as expected")));
    }
    atomic::write_atomic(ini, &edited, None).map_err(EditError::Io)
}

/// Adds `section` at the end of Update_All's `file` (see the module
/// documentation); `main` and `before` are `ini`'s text and configuration.
fn add_to_file(
    ini: &Path,
    base: &str,
    main: &str,
    before: &Config,
    file: &Path,
    section: &str,
    db_url: &str,
) -> Result<(), EditError> {
    let id = section.to_lowercase();
    let bytes = read_bytes(file)?;
    let edited = append_sections(&bytes, &[(section, db_url)]);
    let text = String::from_utf8_lossy(&edited);
    let after = config::read_text_with(ini, main, base, Some((file, Some(&text))))?;
    let mut expected = db_set(before);
    expected.push((id.clone(), db_url.to_owned()));
    expected.sort();
    if db_set(&after) != expected || place(&after, &id) != Place::UpdateAll(file.to_path_buf()) {
        return Err(EditError::Check(format!("'{id}' not added as expected")));
    }
    atomic::write_atomic(file, &edited, None).map_err(EditError::Io)
}

/// Removes the database `id` (any case) from `ini` (see the module
/// documentation). `base`: Downloader's `base_path` default.
///
/// # Errors
///
/// Why the file was left unchanged (see [`EditError`]).
pub fn remove_database(ini: &Path, base: &str, id: &str) -> Result<Removed, EditError> {
    if catalog::is_reserved(id) {
        return Err(EditError::Reserved(id.to_owned()));
    }
    let id = id.to_lowercase();
    let bytes = read_bytes(ini)?;
    let before = config::read_text(ini, &String::from_utf8_lossy(&bytes), base)?;
    let edited = remove_sections(&bytes, &id, ini)?;
    // Update_All's file: `(file, its text then, None: deleted)`
    let mut in_file: Option<(PathBuf, Option<Vec<u8>>)> = None;
    if let Some(name) = catalog::update_all_file(&id) {
        let file = update_all_path(ini, name);
        if let Some(e) = remove_sections(&read_bytes(&file)?, &id, &file)? {
            in_file = Some((file, tidy(e)));
        }
    }
    if edited.is_none() && in_file.is_none() {
        return Err(match place(&before, &id) {
            Place::DropIn(p) => EditError::InDropIn(p),
            _ => EditError::NotListed(id),
        });
    }
    let main = String::from_utf8_lossy(edited.as_deref().unwrap_or(&bytes));
    let file_text = in_file
        .as_ref()
        .map(|(f, e)| (f, e.as_deref().map(String::from_utf8_lossy)));
    let after = config::read_text_with(
        ini,
        &main,
        base,
        file_text.as_ref().map(|(f, t)| (f.as_path(), t.as_deref())),
    )?;
    let removed = Removed {
        distribution_back: before.database(DISTRIBUTION_MISTER_DB_ID).is_none()
            && after.database(DISTRIBUTION_MISTER_DB_ID).is_some(),
        still_in_drop_in: matches!(place(&after, &id), Place::DropIn(_)),
    };
    // every other database stays as it was
    let others = |c: &Config| -> Vec<(String, String)> {
        db_set(c)
            .into_iter()
            .filter(|(d, _)| {
                *d != id && !(removed.distribution_back && d == DISTRIBUTION_MISTER_DB_ID)
            })
            .collect()
    };
    if others(&before) != others(&after)
        || matches!(place(&after, &id), Place::Main | Place::UpdateAll(_))
    {
        return Err(EditError::Check(format!("'{id}' not removed as expected")));
    }
    match in_file {
        Some((file, Some(text))) => atomic::write_atomic(&file, &text, None),
        Some((file, None)) => std::fs::remove_file(&file),
        None => Ok(()),
    }
    .map_err(EditError::Io)?;
    if let Some(edited) = edited {
        atomic::write_atomic(ini, &edited, None).map_err(EditError::Io)?;
    }
    Ok(removed)
}

/// A database of the user's own, checked as Downloader reads it: `id` a
/// section name `configparser` reads back as it is, not `[MiSTer]`,
/// `[DEFAULT]` or Distribution's; `url` an `http(s)` URL with a host, or
/// an absolute path on the card or a drive (a `file://` URL is turned into
/// its path: Downloader opens a `db_url` that does not start with `http`
/// as a file, and has no `file://`), naming a `.json` or `.zip` file
/// (Downloader refuses any other type). Returns the trimmed id and the
/// `db_url` to write. Downloader also requires the database's own `db_id`
/// to be this id; that is checked when the file is read (from a file
/// here, at the next update otherwise).
///
/// # Errors
///
/// What is wrong, as shown.
pub fn custom_database(id: &str, url: &str) -> Result<(String, String), String> {
    let id = id.trim();
    if !catalog::is_valid_section(id) {
        return Err(format!(
            "'{id}' cannot be a database id: printable characters only, no space, \
             no [ ] ; # = : \\ or quote"
        ));
    }
    if catalog::is_reserved(id) {
        return Err(format!("'{id}' is not an optional database"));
    }
    let url = url.trim();
    let bad = |why: &str| Err(format!("'{url}' {why}"));
    if url.is_empty() {
        return bad("is not a URL");
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return bad("holds a space or a control character");
    }
    let lower = url.to_ascii_lowercase();
    let db_url = if lower.starts_with("http://") || lower.starts_with("https://") {
        let rest = &url[url.find("://").map_or(0, |i| i + 3)..];
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        if host.is_empty() {
            return bad("has no host");
        }
        url.to_owned()
    } else {
        if lower.contains("://") && !lower.starts_with("file://") {
            return bad("is not http, https or a file");
        }
        let path = url
            .get(7..)
            .filter(|_| lower.starts_with("file://"))
            .unwrap_or(url);
        if !path.starts_with('/') {
            return bad("is not an absolute path");
        }
        path.to_owned()
    };
    let name = db_url.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let typed = matches!(name.rsplit_once('.'), Some((stem, "json" | "zip")) if !stem.is_empty());
    if !typed || name.starts_with('.') {
        return bad("does not name a .json or .zip database file");
    }
    Ok((id.to_owned(), db_url))
}

#[cfg(test)]
#[path = "ini_edit_tests.rs"]
mod tests;
