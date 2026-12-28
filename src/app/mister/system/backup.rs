//! The backup of the user's data (SYSTEM SETTINGS > STORAGE > BACKUP USER
//! DATA, Batocera's `batocera-sync` on MiSTer): a plain copy on a USB drive
//! or a network share, made only when the user asks.
//!
//! `misterstation-backup/` on the drive keeps the folders of the MiSTer
//! (`misterstation-backup/media/fat/saves/...`): copying `media/fat` back
//! onto a card restores everything, with any computer.
//!
//! What is copied ([`sources`]): the saves, the save states and the cores'
//! settings (`saves`, `savestates`, `config`), the favorites
//! (`_@Favorites`), `MiSTer.ini` and its alternatives, `downloader*.ini`,
//! the user's start-up script, MiSTerStation's own settings, collections
//! and accounts, and the gamelists. Not the games, the themes, the artwork,
//! the music nor the caches, and not the Wi-Fi's key.
//!
//! * A file is copied when it is new or changed ([`same_file`]): a second
//!   backup only writes the differences.
//! * The version a changed file replaces is moved to `previous/` (one per
//!   file): a save damaged since the last backup does not take the good one
//!   with it. A file deleted from the card stays in the backup.
//! * A file is written under another name, then renamed: a drive removed
//!   in the middle never leaves half a save under its name. The drive is
//!   flushed at the end.
//! * Links are not followed.
//!
//! Cost: nothing until asked; then one walk of the folders above and one
//! `stat` per file on both sides, and the changed files' copy through a
//! 128 KiB buffer.

use std::fs::{File, FileTimes};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use super::info::StorageKind;
use super::storage::{self, Drive};
use super::{Roots, main_root_dir};

/// The backup's folder, at the root of the drive.
pub const FOLDER: &str = "misterstation-backup";
/// The replaced versions, in [`FOLDER`].
const PREVIOUS: &str = "previous";
/// The name a file is written under before its own.
const PARTIAL: &str = ".misterstation-partial";
const BUFFER: usize = 128 * 1024;
/// 2020-01-01: a file dated before was written by a MiSTer whose clock was
/// not set, and its date says nothing.
const CLOCK_SET: Duration = Duration::from_hours(438_288);

/// The folders of Main's storage copied whole.
const MAIN_FOLDERS: [&str; 4] = ["saves", "savestates", "config", "_@Favorites"];
/// The folders of MiSTerStation left out: what can be downloaded or made
/// again, or is too big for a settings backup.
const LEFT_OUT: [&str; 7] = [
    "themes",
    "cache",
    "tmp",
    "music",
    "resources",
    "manual",
    "decorations",
];

/// What a backup did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub copied: usize,
    pub unchanged: usize,
    /// The files that could not be copied, and why.
    pub failed: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}

/// Why no backup was made.
#[derive(Debug)]
pub enum BackupError {
    /// Bytes needed, bytes free.
    NoSpace(u64, u64),
    Io(io::Error),
}

/// The drives that can take a backup: not Main's storage, which holds what
/// is copied, nor a share whose server does not answer.
#[must_use]
pub fn targets(roots: &Roots) -> Vec<Drive> {
    let mut drives = storage::drives(roots);
    drives.retain(|d| {
        !d.main_root
            && d.space.is_some()
            && (d.kind != StorageKind::Sd || main_root_dir(roots) != roots.media_fat)
    });
    drives
}

/// Whether `name`, at Main's root, is an INI file of the user: Main's own,
/// its alternatives or Downloader's.
pub(super) fn is_main_ini(name: &str) -> bool {
    name.to_ascii_lowercase()
        .strip_suffix(".ini")
        .is_some_and(|stem| {
            stem != "mister_example"
                && (stem.starts_with("mister") || stem.starts_with("downloader"))
        })
}

/// The files and folders to copy that exist. `user_es` is MiSTerStation's
/// folder, `gamelists` the systems' (wherever their games are).
#[must_use]
pub fn sources(roots: &Roots, user_es: &Path, gamelists: Vec<PathBuf>) -> Vec<PathBuf> {
    let root = main_root_dir(roots);
    let mut out: Vec<PathBuf> = MAIN_FOLDERS.iter().map(|d| root.join(d)).collect();
    out.push(roots.media_fat.join("linux/user-startup.sh"));
    for entry in entries(&root) {
        if is_main_ini(&entry) {
            out.push(root.join(entry));
        }
    }
    for entry in entries(user_es) {
        let left_out = LEFT_OUT.contains(&entry.as_str())
            || entry.starts_with("downloaded_")
            || entry.starts_with("es_log.txt");
        if !left_out {
            out.push(user_es.join(entry));
        }
    }
    out.extend(gamelists);
    out.retain(|p| p.symlink_metadata().is_ok_and(|m| !m.is_symlink()));
    out
}

/// The names in `dir`, sorted.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// The regular files of `path`, itself or below it, with their metadata.
fn walk(path: PathBuf, files: &mut Vec<(PathBuf, u64)>, failed: &mut Vec<(PathBuf, String)>) {
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) => return failed.push((path, e.to_string())),
    };
    if meta.is_file() {
        files.push((path, meta.len()));
    } else if meta.is_dir() {
        match std::fs::read_dir(&path) {
            Ok(dir) => {
                let mut below: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
                below.sort();
                for p in below {
                    walk(p, files, failed);
                }
            }
            Err(e) => failed.push((path, e.to_string())),
        }
    }
}

/// `path` below the backup's folder: its absolute path, without the `/`.
fn relative(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect()
}

/// Whether the backup's `copy` is `source` as it is now: the same size and
/// date (to 2 seconds, FAT's precision), else, or when the date was given
/// by a clock never set, the same content.
fn same_file(source: &Path, copy: &Path) -> io::Result<bool> {
    let Ok(b) = copy.symlink_metadata() else {
        return Ok(false);
    };
    let a = source.metadata()?;
    if !b.is_file() || a.len() != b.len() {
        return Ok(false);
    }
    let since = |m: &std::fs::Metadata| {
        m.modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .filter(|t| *t > CLOCK_SET)
    };
    if let (Some(a), Some(b)) = (since(&a), since(&b))
        && a.abs_diff(b) <= Duration::from_secs(2)
    {
        return Ok(true);
    }
    let (mut a, mut b) = (File::open(source)?, File::open(copy)?);
    let (mut x, mut y) = (vec![0; BUFFER], vec![0; BUFFER]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

/// Copies `source` under another name next to `target`, then gives it its
/// name; the version it replaces goes to `previous`.
fn copy_file(source: &Path, target: &Path, previous: &Path, buffer: &mut [u8]) -> io::Result<()> {
    let create_parent = |p: &Path| p.parent().map_or(Ok(()), std::fs::create_dir_all);
    create_parent(target)?;
    let mut partial = target.as_os_str().to_owned();
    partial.push(PARTIAL);
    let partial = PathBuf::from(partial);
    let copied = (|| {
        let mut from = File::open(source)?;
        // an earlier interrupted copy may be there, never a link to follow
        let _ = std::fs::remove_file(&partial);
        let mut to = File::create_new(&partial)?;
        loop {
            let n = from.read(buffer)?;
            if n == 0 {
                break;
            }
            to.write_all(&buffer[..n])?;
        }
        // refused by some drives: the next backup compares the content
        if let Ok(date) = from.metadata().and_then(|m| m.modified()) {
            let _ = to.set_times(FileTimes::new().set_modified(date));
        }
        to.sync_data()?;
        drop(to);
        if target.symlink_metadata().is_ok() {
            create_parent(previous)?;
            std::fs::rename(target, previous)?;
        }
        std::fs::rename(&partial, target)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    copied
}

/// Copies `sources` to the drive mounted on `drive`. `progress` gets the
/// files done and their number; `cancel` stops between two files. Blocking:
/// call it on the menu's worker.
///
/// # Errors
///
/// The drive has not enough room, or cannot be written at all. A file that
/// fails alone is in [`Outcome::failed`].
pub fn run(
    sources: Vec<PathBuf>,
    drive: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> Result<Outcome, BackupError> {
    let mut outcome = Outcome::default();
    let mut files = Vec::new();
    for source in sources {
        // what is on the drive itself (a merged library's gamelist) would
        // be lost with it: no use copying it there
        if !source.starts_with(drive) {
            walk(source, &mut files, &mut outcome.failed);
        }
    }
    files.sort();
    files.dedup();

    let folder = drive.join(FOLDER);
    std::fs::create_dir_all(&folder).map_err(BackupError::Io)?;

    // what changed first: the room needed is known before writing
    let mut changed = Vec::new();
    let mut needed = 0;
    for (source, size) in files {
        if cancel.load(Ordering::Acquire) {
            outcome.cancelled = true;
            return Ok(outcome);
        }
        let rel = relative(&source);
        match same_file(&source, &folder.join(&rel)) {
            Ok(true) => outcome.unchanged += 1,
            Ok(false) => {
                needed += size;
                changed.push((source, rel));
            }
            Err(e) => outcome.failed.push((source, e.to_string())),
        }
    }
    if let Ok((total, free)) = storage::space(drive)
        && total > 0
        && needed > free
    {
        return Err(BackupError::NoSpace(needed, free));
    }

    let mut buffer = vec![0; BUFFER];
    let total = changed.len();
    for (i, (source, rel)) in changed.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            outcome.cancelled = true;
            break;
        }
        progress(i, total);
        let previous = folder.join(PREVIOUS).join(&rel);
        match copy_file(&source, &folder.join(&rel), &previous, &mut buffer) {
            Ok(()) => outcome.copied += 1,
            Err(e) => {
                log::warn!("backup: {}: {e}", source.display());
                outcome.failed.push((source, e.to_string()));
            }
        }
    }
    // the names too are on the drive before it is said to be done
    File::open(&folder)
        .and_then(|f| Ok(rustix::fs::syncfs(&f)?))
        .map_err(BackupError::Io)?;
    log::info!(
        "backup to {}: {} copied, {} unchanged, {} failed",
        folder.display(),
        outcome.copied,
        outcome.unchanged,
        outcome.failed.len()
    );
    Ok(outcome)
}

#[cfg(test)]
mod tests;
