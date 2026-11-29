//! The RAM tier of `mister::unpack`: an archived game Main_MiSTer cannot
//! read (a 7z, a gzip) or cannot read at a usable speed (a zipped disc),
//! at most [`LIMIT`] bytes once extracted, is extracted at each launch to
//! a per-launch folder of the tmpfs `/tmp` ([`ROOT`]), and the MGL names
//! the extracted file. The archive is never changed (the card stays
//! usable by Batocera).
//!
//! Names: Main names saves and states after the loaded file's name
//! (`FileGenerateSavePath`, `FileGenerateSavestatePath`: the part after
//! the last `/`), so a cartridge is extracted as `<launch>/<member's file
//! name>`, the name it has through Main's zip path (`<game>.zip/<member>`)
//! or as a plain file. A disc keeps its archive's layout below
//! `<launch>/<archive's name>/`, the folder an unpack in place makes, so
//! the cores naming their memory card after the game's folder (PSX, CD-i)
//! use the same card in both tiers.
//!
//! Lifetime: the launch registers the extracted game ([`register`]),
//! [`launch_path`](super::launch_path) hands it to the MGL, and it is
//! removed once the menu core is back ([`release`]), at the next launch
//! of an archive, or at the next start ([`clean`]). Main reads a
//! `type="f"` file whole when the core starts and a disc while the core
//! runs: nothing is removed before the menu core is back.
//!
//! Free when unused: one failed `lstat` of [`ROOT`] at start; nothing
//! else runs for a game that is not such an archive. One extraction at a
//! time, on the loading popup's worker; state on the UI thread.

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::{BUFFER_SIZE, Phase, Plan, UnpackError, extract};

/// The per-launch folders, on MiSTer Linux's tmpfs `/tmp`.
pub const ROOT: &str = "/tmp/misterstation-archives";

/// The largest game extracted in RAM (the sum of an archive's files for a
/// disc): 64 MiB, the largest cartridge of the listed systems (N64, 512
/// Mbit; GBA 32 MiB; the others 16 MiB at most) while the DE10-Nano has
/// about 440 MB available (shared with Main_MiSTer), the tmpfs half of the
/// RAM by default. Larger games are unpacked in place on their first
/// launch.
pub const LIMIT: u64 = 64 * 1024 * 1024;

/// Room left in `/tmp` besides the extracted files.
const MARGIN: u64 = 4 * 1024 * 1024;

/// The game the current launch extracted.
struct Extracted {
    archive: PathBuf,
    /// The per-launch folder.
    dir: PathBuf,
    entry: PathBuf,
}

thread_local! {
    static CURRENT: RefCell<Option<Extracted>> = const { RefCell::new(None) };
}

/// Numbers the per-launch folders of this process.
static NEXT: AtomicU32 = AtomicU32::new(0);

/// A new per-launch folder below `root` (not created).
#[must_use]
pub fn launch_dir(root: &Path) -> PathBuf {
    root.join(format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// `plan` (a [`super::Scope::Ram`] plan, whose folders are relative)
/// placed in the per-launch folder `dir`.
#[must_use]
pub fn place(plan: &Plan, dir: &Path) -> Plan {
    let mut placed = plan.clone();
    placed.temp = dir.join(&plan.temp);
    placed.dest = dir.join(&plan.dest);
    placed
}

/// Checks that the file system of `root` (the tmpfs) holds `plan`.
///
/// # Errors
///
/// [`UnpackError::NoSpace`], or the file system cannot be queried.
pub fn check_space(plan: &Plan, root: &Path) -> Result<(), UnpackError> {
    let fs_dir = existing_ancestor(root);
    let st = rustix::fs::statvfs(fs_dir)
        .map_err(|e| UnpackError::io(format!("statvfs {}", fs_dir.display()), e.into()))?;
    let unit = if st.f_frsize > 0 {
        st.f_frsize
    } else {
        st.f_bsize
    };
    super::space_fits(
        plan,
        st.f_bsize.max(unit),
        st.f_bavail.saturating_mul(unit),
        MARGIN,
    )
}

fn existing_ancestor(path: &Path) -> &Path {
    path.ancestors()
        .find(|p| p.is_dir())
        .unwrap_or(Path::new("/"))
}

/// Extracts `plan` (a [`super::Scope::Ram`] plan) to the new per-launch
/// folder `dir` (below the root, created here; the root must not be a
/// link): returns the game to launch. `progress` and `cancel` as for
/// [`super::unpack`]. On an error or a cancel `dir` is removed.
///
/// # Errors
///
/// The extraction failed or was cancelled.
pub fn extract_to(
    plan: &Plan,
    dir: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
) -> Result<PathBuf, UnpackError> {
    let root = dir.parent().unwrap_or(Path::new("/"));
    let io = |what: &str, p: &Path, e| UnpackError::io(format!("{what} {}", p.display()), e);
    make_private(root)?;
    fs::create_dir(dir).map_err(|e| io("create", dir, e))?;
    let placed = place(plan, dir);
    let mut buf = vec![0u8; BUFFER_SIZE];
    // a disc's folder of the archive's name
    let result = fs::create_dir_all(&placed.temp)
        .map_err(|e| io("create", &placed.temp, e))
        .and_then(|()| extract(&placed, cancel, progress, &mut |_| Ok(()), &mut buf));
    match result {
        Ok(()) => Ok(placed.entry_path()),
        Err(e) => {
            remove(dir);
            Err(e)
        }
    }
}

/// Creates `root` (mode 0700) when missing. `/tmp` is writable by all:
/// never write through a link planted there, nor in a folder another user
/// owns or can write to (who could swap a per-launch folder for a link
/// between its creation and the writes): such a folder is removed (a link
/// is refused) and created again.
fn make_private(root: &Path) -> Result<(), UnpackError> {
    let io = |what: &str, e| UnpackError::io(format!("{what} {}", root.display()), e);
    let unsafe_root = || UnpackError::Unsafe(format!("{} is not a private folder", root.display()));
    let create = || match fs::DirBuilder::new().mode(0o700).create(root) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(io("create", e)),
        _ => Ok(()),
    };
    let private = |m: &fs::Metadata| {
        m.uid() == rustix::process::geteuid().as_raw() && m.mode() & 0o022 == 0
    };

    if let Some(parent) = root.parent() {
        fs::create_dir_all(parent).map_err(|e| io("create", e))?;
    }
    create()?;
    let meta = fs::symlink_metadata(root).map_err(|e| io("stat", e))?;
    if !meta.is_dir() {
        return Err(UnpackError::Unsafe(format!(
            "{} is not a folder",
            root.display()
        )));
    }
    if !private(&meta) {
        log::warn!("MiSTer: {} is not private, created again", root.display());
        remove(root);
        create()?;
        let meta = fs::symlink_metadata(root).map_err(|e| io("stat", e))?;
        if !meta.is_dir() || !private(&meta) {
            return Err(unsafe_root());
        }
    }
    Ok(())
}

/// The current launch's game, extracted from `archive` to `entry` in the
/// per-launch folder `dir`.
pub fn register(archive: &Path, dir: &Path, entry: &Path) {
    CURRENT.with(|c| {
        *c.borrow_mut() = Some(Extracted {
            archive: archive.to_path_buf(),
            dir: dir.to_path_buf(),
            entry: entry.to_path_buf(),
        });
    });
}

/// The extracted game of `archive`, when the current launch made it and
/// it is still there.
#[must_use]
pub fn entry_for(archive: &Path) -> Option<PathBuf> {
    CURRENT.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|e| e.archive == archive)
            .map(|e| e.entry.clone())
            .filter(|entry| fs::symlink_metadata(entry).is_ok_and(|m| m.is_file()))
    })
}

/// Removes the current launch's extracted game (the menu core is back, or
/// another archive is launched).
pub fn release() {
    if let Some(e) = CURRENT.with(|c| c.borrow_mut().take()) {
        remove(&e.dir);
    }
}

/// Removes `root` and the extracted games in it (at start: what a crash
/// or a power cut left; before each extraction). One failed `lstat` when
/// there is none.
pub fn clean(root: &Path) {
    CURRENT.with(|c| {
        let mut current = c.borrow_mut();
        if current.as_ref().is_some_and(|e| e.dir.starts_with(root)) {
            *current = None;
        }
    });
    if fs::symlink_metadata(root).is_ok() {
        remove(root);
    }
}

/// Removes `dir` (a link is removed, never followed).
fn remove(dir: &Path) {
    let removed = match fs::symlink_metadata(dir) {
        Err(_) => return,
        Ok(m) if m.is_dir() => fs::remove_dir_all(dir),
        Ok(_) => fs::remove_file(dir),
    };
    match removed {
        Ok(()) => log::info!("MiSTer: removed {}", dir.display()),
        Err(e) => log::error!("MiSTer: cannot remove {}: {e}", dir.display()),
    }
}
