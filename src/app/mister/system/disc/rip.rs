//! COPY TO LIBRARY: a disc written to a system's games folder as
//! `<name>/<name>.cue` and its raw tracks ([`super::layout`]), the layout
//! MiSTer's cores and MiSTerStation's own unpacker use (one folder per
//! game: the PSX and CD-i cores key their memory cards on it).
//!
//! Never replaces anything: the tracks are written into a hidden folder
//! of the games folder ([`WORK_FOLDER`], removed first when a crash left
//! one), synced, then the folder is renamed to `<name>` with
//! `RENAME_NOREPLACE` (exFAT has it; elsewhere `<name>` is created with
//! `mkdir`, which fails on anything there, and the files moved into it).
//! The cue sheet is written last: a folder without it is not a game.
//! On an error or a cancel the hidden folder is removed.
//!
//! The free space is checked first; every sector is tried three times,
//! a mode transition reads as silence ([`Layout::in_transition`]), any
//! other bad sector stops the copy at once with its address. The drive
//! reads at its fastest. Writes go through a 1 MiB buffer (MiSTer mounts
//! its card `sync`), and the written pages are dropped from the page
//! cache every 32 MiB, so a 700 MB disc does not fill the RAM Main shares.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::num::NonZeroU64;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::drive::{Sector, SectorReader};
use super::layout::Layout;
use crate::core::sys::cdrom::RAW_SECTOR;

/// The hidden folder a copy is written into.
pub const WORK_FOLDER: &str = ".misterstation-disc-copy";
/// The write buffer.
const BUFFER: usize = 1 << 20;
/// Written bytes between page cache drops.
const DROP_EVERY: u64 = 32 << 20;
/// Room kept free besides the copy (the game list written after it).
const RESERVE: u64 = 4 << 20;
/// The tries of a sector.
const ATTEMPTS: u32 = 3;

/// Why a copy did not end.
#[derive(Debug)]
pub enum RipError {
    /// `<name>` is already in the games folder.
    Exists(PathBuf),
    NoSpace {
        needed: u64,
        available: u64,
    },
    /// A sector could not be read.
    Read {
        lba: u32,
        error: io::Error,
    },
    Io {
        what: String,
        error: io::Error,
    },
    Cancelled,
}

impl std::fmt::Display for RipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exists(p) => write!(f, "{} already exists", p.display()),
            Self::NoSpace { needed, available } => {
                write!(f, "{needed} bytes needed, {available} available")
            }
            Self::Read { lba, error } => write!(f, "sector {lba}: {error}"),
            Self::Io { what, error } => write!(f, "{what}: {error}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for RipError {}

fn io_error(what: &str, path: &Path) -> impl FnOnce(io::Error) -> RipError {
    let what = format!("{what} {}", path.display());
    move |error| RipError::Io { what, error }
}

/// A copy to make.
#[derive(Debug, Clone)]
pub struct Rip {
    /// The system's games folder (made when missing).
    pub folder: PathBuf,
    /// The game's folder and file names.
    pub name: String,
    pub layout: Layout,
}

impl Rip {
    /// Where the game goes: `<folder>/<name>`.
    #[must_use]
    pub fn destination(&self) -> PathBuf {
        self.folder.join(&self.name)
    }

    /// The cue sheet it ends with.
    #[must_use]
    pub fn cue_path(&self) -> PathBuf {
        self.destination().join(format!("{}.cue", self.name))
    }
}

/// The bytes free for a non-root user under `path` (what MiSTer's exFAT
/// card gives everyone).
fn available(path: &Path) -> io::Result<u64> {
    let st = rustix::fs::statvfs(path)?;
    Ok(st.f_bavail.saturating_mul(st.f_frsize))
}

/// Copies the disc `reader` reads (see the module docs); `progress` gets
/// the bytes done and the total. Returns the cue sheet's path.
///
/// # Errors
///
/// See [`RipError`]; nothing is left behind.
pub fn rip(
    reader: &mut dyn SectorReader,
    rip: &Rip,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, RipError> {
    let destination = rip.destination();
    if fs::symlink_metadata(&destination).is_ok() {
        return Err(RipError::Exists(destination));
    }
    fs::create_dir_all(&rip.folder).map_err(io_error("create", &rip.folder))?;
    let total = rip.layout.total_bytes();
    let work = rip.folder.join(WORK_FOLDER);
    // what an interrupted copy left (one copy at a time)
    if fs::symlink_metadata(&work).is_ok() {
        fs::remove_dir_all(&work).map_err(io_error("remove", &work))?;
    }
    let free = available(&rip.folder).map_err(io_error("statvfs", &rip.folder))?;
    let needed = total + RESERVE;
    if free < needed {
        return Err(RipError::NoSpace {
            needed,
            available: free,
        });
    }
    fs::create_dir(&work).map_err(io_error("create", &work))?;
    reader.set_speed(0);
    let result = write_tracks(reader, rip, &work, cancel, progress)
        .and_then(|()| finish(rip, &work, &destination));
    if result.is_err()
        && fs::symlink_metadata(&work).is_ok()
        && let Err(e) = fs::remove_dir_all(&work)
    {
        log::error!("Physical disc: cannot remove {}: {e}", work.display());
    }
    result.map(|()| rip.cue_path())
}

/// The track files and the cue sheet, in `work`.
fn write_tracks(
    reader: &mut dyn SectorReader,
    rip: &Rip,
    work: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), RipError> {
    let total = rip.layout.total_bytes();
    let mut buffer: Vec<u8> = Vec::with_capacity(BUFFER);
    let mut sector: Box<Sector> = Box::new([0; RAW_SECTOR]);
    let mut done = 0u64;
    progress(0, total);
    for (i, track) in rip.layout.tracks.iter().enumerate() {
        let path = work.join(rip.layout.file_name(&rip.name, i));
        let mut file = create(&path)?;
        let mut since_drop = 0u64;
        for lba in track.file_start..track.file_end {
            if cancel.load(Ordering::Relaxed) {
                return Err(RipError::Cancelled);
            }
            read(reader, &rip.layout, lba, &mut sector)?;
            buffer.extend_from_slice(&sector[..]);
            if buffer.len() + RAW_SECTOR > BUFFER {
                file.write_all(&buffer).map_err(io_error("write", &path))?;
                since_drop += buffer.len() as u64;
                done += buffer.len() as u64;
                buffer.clear();
                progress(done, total);
                if since_drop >= DROP_EVERY {
                    drop_cache(&file);
                    since_drop = 0;
                }
            }
        }
        file.write_all(&buffer).map_err(io_error("write", &path))?;
        done += buffer.len() as u64;
        buffer.clear();
        file.sync_all().map_err(io_error("sync", &path))?;
        drop_cache(&file);
        progress(done, total);
    }
    let cue = work.join(format!("{}.cue", rip.name));
    let mut file = create(&cue)?;
    file.write_all(rip.layout.cue_sheet(&rip.name).as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(io_error("write", &cue))?;
    File::open(work)
        .and_then(|d| d.sync_all())
        .map_err(io_error("sync", work))
}

/// A new file (never an existing one).
fn create(path: &Path) -> Result<File, RipError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io_error("create", path))
}

/// Sector `lba`, tried [`ATTEMPTS`] times (silence in a transition).
fn read(
    reader: &mut dyn SectorReader,
    layout: &Layout,
    lba: u32,
    sector: &mut Sector,
) -> Result<(), RipError> {
    let mut last = None;
    for _ in 0..ATTEMPTS {
        match reader.read_sector(lba, sector) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
    }
    if layout.in_transition(lba) {
        log::warn!("Physical disc: sector {lba} unreadable, copied as silence");
        sector.fill(0);
        return Ok(());
    }
    Err(RipError::Read {
        lba,
        error: last.unwrap_or_else(|| io::Error::from_raw_os_error(libc::EIO)),
    })
}

/// Drops `file`'s written pages from the page cache (best effort).
fn drop_cache(file: &File) {
    let _ = rustix::fs::fadvise(
        file.as_fd(),
        0,
        None::<NonZeroU64>,
        rustix::fs::Advice::DontNeed,
    );
}

/// `work` renamed to `destination`, never over anything.
fn finish(rip: &Rip, work: &Path, destination: &Path) -> Result<(), RipError> {
    match rustix::fs::renameat_with(
        rustix::fs::CWD,
        work,
        rustix::fs::CWD,
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        Ok(()) => {}
        Err(rustix::io::Errno::EXIST | rustix::io::Errno::NOTEMPTY) => {
            return Err(RipError::Exists(destination.to_path_buf()));
        }
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS) => {
            move_into_new_folder(work, destination)?;
        }
        Err(e) => {
            return Err(io_error("rename", work)(e.into()));
        }
    }
    File::open(&rip.folder)
        .and_then(|d| d.sync_all())
        .map_err(io_error("sync", &rip.folder))
}

/// Without `RENAME_NOREPLACE`: `destination` made with `mkdir` (which
/// fails on anything there), `work`'s files moved into it, the cue sheet
/// last.
fn move_into_new_folder(work: &Path, destination: &Path) -> Result<(), RipError> {
    match fs::create_dir(destination) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(RipError::Exists(destination.to_path_buf()));
        }
        Err(e) => return Err(io_error("create", destination)(e)),
    }
    let moved = (|| {
        let mut names: Vec<_> = fs::read_dir(work)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<io::Result<_>>()?;
        // the cue sheet last
        names.sort_by_key(|n| Path::new(n).extension().is_some_and(|e| e == "cue"));
        for name in names {
            fs::rename(work.join(&name), destination.join(&name))?;
        }
        fs::remove_dir(work)?;
        File::open(destination)?.sync_all()
    })();
    moved.map_err(|e| {
        let _ = fs::remove_dir_all(destination);
        io_error("move into", destination)(e)
    })
}

#[cfg(test)]
mod tests {
    use super::super::drive::tests::MemoryDisc;
    use super::super::layout::TrackMode;
    use super::*;

    fn memory(n: u32) -> MemoryDisc {
        MemoryDisc {
            sectors: (0..n).map(|i| [(i % 251) as u8; RAW_SECTOR]).collect(),
            reads: 0,
            bad: vec![],
        }
    }

    fn plan(folder: &Path) -> Rip {
        Rip {
            folder: folder.join("PSX"),
            name: "Game".to_owned(),
            layout: Layout::new(
                &[(1, 0, TrackMode::Mode2), (2, 600, TrackMode::Audio)],
                1000,
            )
            .unwrap(),
        }
    }

    #[test]
    fn a_disc_is_copied_as_cue_and_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let rip_plan = plan(dir.path());
        let mut disc = memory(1000);
        disc.bad = vec![500];
        let mut seen = Vec::new();
        let cue = rip(
            &mut disc,
            &rip_plan,
            &AtomicBool::new(false),
            &mut |d, t| {
                seen.push((d, t));
            },
        )
        .unwrap();
        assert_eq!(cue, dir.path().join("PSX/Game/Game.cue"));
        let track1 = fs::read(dir.path().join("PSX/Game/Game (Track 1).bin")).unwrap();
        let track2 = fs::read(dir.path().join("PSX/Game/Game (Track 2).bin")).unwrap();
        assert_eq!(track1.len(), 450 * RAW_SECTOR);
        assert_eq!(track2.len(), 550 * RAW_SECTOR);
        assert_eq!(track1[449 * RAW_SECTOR], (449 % 251) as u8);
        // the unreadable sector in the transition is silence
        let at = (500 - 450) * RAW_SECTOR;
        assert!(track2[at..at + RAW_SECTOR].iter().all(|&b| b == 0));
        assert_eq!(track2[0], (450 % 251) as u8);
        assert_eq!(
            fs::read_to_string(&cue).unwrap(),
            rip_plan.layout.cue_sheet("Game")
        );
        assert_eq!(seen.first(), Some(&(0, 1000 * RAW_SECTOR as u64)));
        assert_eq!(
            seen.last(),
            Some(&(1000 * RAW_SECTOR as u64, 1000 * RAW_SECTOR as u64))
        );
        assert!(!dir.path().join("PSX").join(WORK_FOLDER).exists());

        // never over an existing game
        let mut disc = memory(1000);
        assert!(matches!(
            rip(
                &mut disc,
                &rip_plan,
                &AtomicBool::new(false),
                &mut |_, _| {}
            ),
            Err(RipError::Exists(_))
        ));
        assert_eq!(disc.reads, 0);
    }

    #[test]
    fn a_bad_sector_or_a_cancel_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let rip_plan = plan(dir.path());
        let mut disc = memory(1000);
        disc.bad = vec![10];
        let e = rip(
            &mut disc,
            &rip_plan,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(matches!(e, RipError::Read { lba: 10, .. }), "{e}");
        assert_eq!(disc.reads, 10 + ATTEMPTS as usize);
        assert!(!rip_plan.destination().exists());
        assert!(!dir.path().join("PSX").join(WORK_FOLDER).exists());

        // a work folder left by a crash is removed first; a cancel
        fs::create_dir_all(dir.path().join("PSX").join(WORK_FOLDER).join("x")).unwrap();
        let cancel = AtomicBool::new(true);
        let e = rip(&mut memory(1000), &rip_plan, &cancel, &mut |_, _| {}).unwrap_err();
        assert!(matches!(e, RipError::Cancelled), "{e}");
        assert!(!dir.path().join("PSX").join(WORK_FOLDER).exists());
        assert!(!rip_plan.destination().exists());
    }

    #[test]
    fn without_rename_noreplace_the_files_move_into_a_new_folder() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        fs::create_dir(&work).unwrap();
        fs::write(work.join("a.bin"), b"a").unwrap();
        fs::write(work.join("a.cue"), b"c").unwrap();
        let to = dir.path().join("Game");
        move_into_new_folder(&work, &to).unwrap();
        assert_eq!(fs::read(to.join("a.cue")).unwrap(), b"c");
        assert!(!work.exists());
        // an existing folder is not merged into
        fs::create_dir(&work).unwrap();
        assert!(matches!(
            move_into_new_folder(&work, &to),
            Err(RipError::Exists(_))
        ));
        assert_eq!(
            RipError::NoSpace {
                needed: 2,
                available: 1
            }
            .to_string(),
            "2 bytes needed, 1 available"
        );
    }
}
