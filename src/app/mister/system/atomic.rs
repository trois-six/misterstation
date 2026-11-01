//! The atomic file writer of the system menus.
//!
//! Same procedure as `file_system_util::write_file_atomic` (which ES's own
//! files use) and as Main's `FileSave` and Update_All's INI writer: write a
//! temporary file next to the target, `fsync` it, `rename` it over the
//! target, `fsync` the directory. Readers (Main, daemons, Downloader) see
//! the old or the new content, never a truncated file.
//!
//! The difference is strictness: `write_file_atomic` falls back to writing
//! in place when the directory refuses the temporary file, which is right
//! for a gamelist but not for `/etc/shadow` or `wpa_supplicant.conf`. Here
//! any failure leaves the target untouched and is returned.
//!
//! Permissions: an explicit mode, else those of the existing target. They
//! are only set when they differ from what the new file got, since exFAT
//! (`/media/fat`) has no per-file modes and may refuse `chmod`; a refused
//! `chmod` is an error only when the mode was asked for.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The temporary file next to `target`: `<target>.<pid>.<n>.tmp`.
fn temp_path(target: &Path) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let mut name = target.as_os_str().to_owned();
    name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(name)
}

/// The file a write to `path` replaces: symlinks are followed so the link
/// itself is kept (`/etc/localtime -> /media/fat/linux/timezone`).
fn resolve(path: &Path) -> io::Result<PathBuf> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path),
        _ => Ok(path.to_path_buf()),
    }
}

/// Replaces `path` with `data` atomically. `mode`: the permission bits of
/// the new file (`0o600` for `/etc/shadow`); `None` keeps those of the
/// existing file. See the module documentation.
pub fn write_atomic(path: &Path, data: &[u8], mode: Option<u32>) -> io::Result<()> {
    let target = resolve(path)?;
    let wanted = mode.or_else(|| {
        std::fs::metadata(&target)
            .ok()
            .map(|m| m.permissions().mode() & 0o7777)
    });
    let tmp = temp_path(&target);
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        if let Some(m) = mode {
            // never readable by others in between, even for a moment
            options.mode(m & 0o777);
        }
        let mut file = options.open(&tmp)?;
        if let Some(m) = wanted {
            let got = file.metadata()?.permissions().mode() & 0o7777;
            if got != m
                && let Err(e) = file.set_permissions(std::fs::Permissions::from_mode(m))
                && mode.is_some()
            {
                return Err(e);
            }
        }
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, &target)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    sync_parent(&target);
    Ok(())
}

/// Makes a rename in `path`'s directory durable.
fn sync_parent(path: &Path) {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn mode_of(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o7777
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect()
    }

    #[test]
    fn replaces_content_and_keeps_permissions() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("dhcpcd.conf");
        std::fs::write(&f, "a much longer old content").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&f, b"new", None).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"new");
        assert_eq!(mode_of(&f), 0o640);
        assert!(leftovers(t.path()).is_empty());
    }

    #[test]
    fn explicit_mode_and_new_files() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("shadow");
        write_atomic(&f, b"root:x:1::::::\n", Some(0o600)).unwrap();
        assert_eq!(mode_of(&f), 0o600);
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic(&f, b"root:y:1::::::\n", Some(0o600)).unwrap();
        assert_eq!(mode_of(&f), 0o600);
        assert_eq!(std::fs::read(&f).unwrap(), b"root:y:1::::::\n");
    }

    #[test]
    fn writes_through_symlinks() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("timezone");
        std::fs::write(&target, "old").unwrap();
        let link = t.path().join("localtime");
        symlink(&target, &link).unwrap();
        write_atomic(&link, b"TZif", None).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"TZif");
    }

    #[test]
    fn failure_leaves_the_target_untouched() {
        let t = tempfile::tempdir().unwrap();
        // the target is a directory: the rename fails
        let d = t.path().join("dir");
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("keep"), "x").unwrap();
        assert!(write_atomic(&d, b"data", None).is_err());
        assert!(d.join("keep").exists());
        assert!(leftovers(t.path()).is_empty());
        // missing directory: no fallback anywhere
        assert!(write_atomic(&t.path().join("missing/file"), b"x", None).is_err());
    }
}
