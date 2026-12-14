//! START LOCAL MEDIA UPDATE: the update read from a folder on the SD card,
//! a USB drive or a mounted share instead of the network (Batocera's
//! entry of the same name; the air-gap rule: everything the updater can
//! fetch also installs from files the user copies).
//!
//! The folder is `misterstation-offline-update/` at the root of a drive:
//!
//! ```text
//! misterstation-offline-update/
//!   mirror/<host>/<path>              every file by its URL
//!   misterstation-<...>.tar.gz        a MiSTerStation release (optional)
//!   misterstation-<...>.tar.gz.sha256 its checksum (sha256sum's line)
//! ```
//!
//! `mirror/` holds what START UPDATE would download, each file at the path
//! of its URL: `https://raw.githubusercontent.com/a/b/db.json.zip` is
//! `mirror/raw.githubusercontent.com/a/b/db.json.zip` (the scheme, a port,
//! the query and the fragment dropped, the path percent-decoded). The
//! databases keep their own URLs, so they are read unchanged: their MD5s,
//! sizes and fingerprints are the ones Downloader records, and the store
//! stays Downloader's. The Linux release Distribution names and the Sinden
//! driver (`driver.lock` and its release) come the same way.
//! `tools/offline-update/prepare_offline_update.py` fills the folder on a
//! computer.
//!
//! What runs is START UPDATE's run ([`super::run_update`] with
//! [`Setup::local`](super::Setup)): the run lock, the configuration of
//! `downloader.ini`, the importer with its checks (paths, MD5 and size,
//! temporary names, the store), the restart advice and the Linux offer;
//! only the source changes ([`MirrorFetcher`]): no network, no wait for
//! the clock. The databases of `downloader.ini` whose file is in the folder
//! run; the others are left as they are and named in the outcome
//! (`UpdateOutcome::not_in_folder`). A file missing from the folder fails
//! like a failed download, with its path in the folder.
//!
//! Cost: nothing until the menu entry opens; then [`find_sources`] reads
//! `/proc/self/mounts` and checks one folder per drive (one `stat` each,
//! plus the folder's listing and one `stat` per database when it exists).

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::config::{Config, DbSection};
use super::fetch::Fetcher;
use crate::app::mister::system::Roots;
use crate::app::mister::system::info::StorageKind;

/// The folder looked for at the root of each drive.
pub const FOLDER: &str = "misterstation-offline-update";

/// The files by URL, under [`FOLDER`].
pub const MIRROR: &str = "mirror";

/// A MiSTerStation release in the folder: `misterstation*.tar.gz`.
pub const RELEASE_PREFIX: &str = "misterstation";
pub const RELEASE_SUFFIX: &str = ".tar.gz";

/// An offline update folder found on a drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSource {
    /// The folder (in the roots' layout).
    pub path: PathBuf,
    /// The drive's mount point, in the real layout (`/media/usb0`).
    pub drive: String,
    pub kind: StorageKind,
    /// The databases of `downloader.ini` the folder holds, in the INI's
    /// order.
    pub databases: Vec<String>,
    /// The MiSTerStation release, its file name.
    pub release: Option<String>,
}

impl LocalSource {
    /// Whether there is anything to install.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.databases.is_empty() && self.release.is_none()
    }
}

/// The offline update folders of the SD card and of the mounted drives
/// (`/proc/self/mounts`: USB drives, network shares), the SD card first,
/// with what each holds for `config` (`None`: `downloader.ini` could not be
/// read, no database is counted). Blocking (a share may be slow): call it
/// on a worker.
#[must_use]
pub fn find_sources(roots: &Roots, config: Option<&Config>) -> Vec<LocalSource> {
    offline_folders(roots)
        .into_iter()
        .map(|(kind, drive, path)| {
            let mirror = MirrorFetcher::new(&path);
            let databases = config.map_or_else(Vec::new, |c| {
                c.databases
                    .iter()
                    .filter(|d| mirror.mirrors(&d.db_url))
                    .map(|d| d.id.clone())
                    .collect()
            });
            LocalSource {
                release: find_release(&path),
                path,
                drive,
                kind,
                databases,
            }
        })
        .collect()
}

/// The [`FOLDER`]s of the SD card and of the mounted drives, the SD card
/// first: `(kind, the drive's mount point in the real layout, the folder in
/// the roots' layout)`. One `stat` per drive. Blocking: call it on a
/// worker.
#[must_use]
pub fn offline_folders(roots: &Roots) -> Vec<(StorageKind, String, PathBuf)> {
    let mounts = std::fs::read_to_string(roots.proc_dir.join("self/mounts")).unwrap_or_default();
    let mut drives: Vec<(StorageKind, String)> = vec![(
        StorageKind::Sd,
        crate::app::mister::paths::MEDIA_FAT.to_owned(),
    )];
    for (kind, m) in crate::app::mister::system::storage::mounted_drives(&mounts) {
        if kind != StorageKind::Sd {
            drives.push((kind, m.mount_point));
        }
    }
    drives
        .into_iter()
        .filter_map(|(kind, drive)| {
            let path = roots.map(&drive).join(FOLDER);
            path.is_dir().then_some((kind, drive, path))
        })
        .collect()
}

/// The MiSTerStation release in `folder`: the greatest name of the form
/// `misterstation*.tar.gz` (the newest of dated or versioned names).
#[must_use]
pub fn find_release(folder: &Path) -> Option<String> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            n.len() > RELEASE_PREFIX.len() + RELEASE_SUFFIX.len()
                && n.to_ascii_lowercase().starts_with(RELEASE_PREFIX)
                && n.to_ascii_lowercase().ends_with(RELEASE_SUFFIX)
        })
        .max()
}

/// What a local update will run, decided from the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The databases whose file is in the folder, in the INI's order.
    pub databases: Vec<DbSection>,
    /// The databases of `downloader.ini` the folder does not hold.
    pub missing: Vec<String>,
    /// The MiSTerStation release file.
    pub release: Option<PathBuf>,
}

/// Why a local update cannot start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalError {
    /// The folder is gone (the drive was removed).
    NoFolder(PathBuf),
    /// Neither a database of `downloader.ini` nor a release is in it.
    Nothing(PathBuf),
}

impl std::fmt::Display for LocalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LocalError::NoFolder(p) => write!(f, "{} is not there", p.display()),
            LocalError::Nothing(p) => write!(
                f,
                "{} holds no database of downloader.ini and no MiSTerStation release",
                p.display()
            ),
        }
    }
}

impl std::error::Error for LocalError {}

/// Decides what the update of `folder` runs (`config`: `downloader.ini`).
///
/// # Errors
///
/// The folder is missing, or holds nothing this MiSTer can use: fails
/// before anything is written.
pub fn plan(folder: &Path, config: &Config) -> Result<Plan, LocalError> {
    if !folder.is_dir() {
        return Err(LocalError::NoFolder(folder.to_path_buf()));
    }
    let mirror = MirrorFetcher::new(folder);
    let (databases, missing): (Vec<_>, Vec<_>) = config
        .databases
        .iter()
        .cloned()
        .partition(|d| mirror.mirrors(&d.db_url));
    let plan = Plan {
        databases,
        missing: missing.into_iter().map(|d| d.id).collect(),
        release: find_release(folder).map(|n| folder.join(n)),
    };
    if plan.databases.is_empty() && plan.release.is_none() {
        return Err(LocalError::Nothing(folder.to_path_buf()));
    }
    Ok(plan)
}

/// The file of `url` under `mirror` (see the module documentation);
/// `None` for a URL that is not `http(s)://host/path`, or whose path would
/// leave the mirror (`..`, an absolute or empty component, a NUL).
#[must_use]
pub fn mirror_path(mirror: &Path, url: &str) -> Option<PathBuf> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    // userinfo and port dropped; a name or an IPv4 address (an IPv6
    // literal has colons, which FAT and exFAT refuse in a name)
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    if host.is_empty()
        || host == "."
        || host == ".."
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let decoded = String::from_utf8(percent_decode(path)).ok()?;
    let mut out = mirror.join(host.to_ascii_lowercase());
    let mut any = false;
    for part in decoded.split('/') {
        match part {
            "" => {}
            "." | ".." => return None,
            p if p.contains('\0') || p.contains('\\') => return None,
            p => {
                out.push(p);
                any = true;
            }
        }
    }
    any.then_some(out)
}

/// The value of a hexadecimal digit.
fn hex_digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// `%XX` sequences to bytes (`urllib.parse.unquote`); a `%` not followed
/// by two hex digits stays.
fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (
                b.get(i + 1).and_then(|&c| hex_digit(c)),
                b.get(i + 2).and_then(|&c| hex_digit(c)),
            )
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The fetcher of a local update: every `http(s)` URL is read from the
/// folder's [`MIRROR`]; any other source (a `db_url` that is a path on the
/// card, a `file://` URL) is a local file, as with [`super::fetch::NetFetcher`].
/// Never opens a socket.
#[derive(Debug, Clone)]
pub struct MirrorFetcher {
    mirror: PathBuf,
}

impl MirrorFetcher {
    /// The fetcher of the offline update `folder`.
    #[must_use]
    pub fn new(folder: &Path) -> Self {
        Self {
            mirror: folder.join(MIRROR),
        }
    }

    /// The local file `url` is read from.
    #[must_use]
    pub fn file_of(&self, url: &str) -> Option<PathBuf> {
        if url.starts_with("http") {
            mirror_path(&self.mirror, url)
        } else {
            Some(PathBuf::from(url.strip_prefix("file://").unwrap_or(url)))
        }
    }

    /// Whether `url` can be read (one `stat`).
    #[must_use]
    pub fn has(&self, url: &str) -> bool {
        self.file_of(url).is_some_and(|p| p.is_file())
    }

    /// Whether the folder's mirror holds `url`, an `http(s)` URL (one
    /// `stat`): a database whose `db_url` is a path on the card is not in
    /// any folder.
    #[must_use]
    pub fn mirrors(&self, url: &str) -> bool {
        url.starts_with("http") && self.has(url)
    }
}

impl Fetcher for MirrorFetcher {
    fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
        let Some(path) = self.file_of(url) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{url}: no place in the offline update folder"),
            ));
        };
        match File::open(&path) {
            Ok(f) => Ok(Box::new(f)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{url}: not in the offline update folder ({})",
                    path.display()
                ),
            )),
            Err(e) => Err(io::Error::new(e.kind(), format!("{}: {e}", path.display()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_map_to_the_mirror() {
        let m = Path::new("/u/mirror");
        let p = |u: &str| mirror_path(m, u).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            p("https://raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip")
                .as_deref(),
            Some("/u/mirror/raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip")
        );
        // scheme, port, userinfo, query and fragment dropped; decoded
        assert_eq!(
            p("http://user@Host.example:8080/a%20b/%28c%29.mra?raw=true#x").as_deref(),
            Some("/u/mirror/host.example/a b/(c).mra")
        );
        // never outside the mirror
        for bad in [
            "https://h/../etc/passwd",
            "https://h/a/%2e%2e/b",
            "https://h/a/..%2fb",
            "https://../x",
            "https://h/",
            "https://h",
            "https://h/a%00b",
            "https://h/a%5cb",
            "ftp://h/a",
            "https://h%2f/a",
            "https://[::1]/a",
        ] {
            assert_eq!(p(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_fetcher_reads_the_mirror_and_says_what_is_missing() {
        let t = tempfile::tempdir().unwrap();
        let f = MirrorFetcher::new(t.path());
        let file = t.path().join("mirror/h.example/db.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"{}").unwrap();
        let mut text = String::new();
        f.open("https://h.example/db.json")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "{}");
        assert!(f.has("http://h.example/db.json"));
        let e = f
            .open_public("https://h.example/missing.rbf")
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert!(e.to_string().contains("not in the offline update folder"));
        assert!(f.open("https://h.example/../x").is_err());
        // a local db_url (a path on the card) stays a path
        assert!(f.has(&file.to_string_lossy()));
        assert!(f.has(&format!("file://{}", file.display())));
        // but such a database is not in the folder
        assert!(f.mirrors("https://h.example/db.json"));
        assert!(!f.mirrors(&file.to_string_lossy()));
    }

    #[test]
    fn the_release_is_the_greatest_name() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(find_release(t.path()), None);
        for n in [
            "misterstation-v1.0.0-mister.tar.gz",
            "misterstation-v1.2.0-mister.tar.gz",
            "misterstation-v1.2.0-mister.tar.gz.sha256",
            "other.tar.gz",
            "misterstation.tar.gz.part",
        ] {
            std::fs::write(t.path().join(n), b"").unwrap();
        }
        assert_eq!(
            find_release(t.path()).as_deref(),
            Some("misterstation-v1.2.0-mister.tar.gz")
        );
    }
}
