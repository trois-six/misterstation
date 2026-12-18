//! UPDATES > SYSTEMS CATALOGUE: a newer MiSTer systems catalogue
//! ([`crate::app::mister::catalogue`]) installed without a MiSTerStation
//! release, on the user's request only.
//!
//! * **CHECK FOR A NEWER CATALOGUE**: the latest release of MiSTerStation,
//!   asked where the automatic check for updates asks
//!   (`update_check::release::url`: GitHub's API, or
//!   `MISTERSTATION_RELEASES_URL`, another server or a file), and its
//!   asset `mister-catalogue-<revision>.cfg` with
//!   `mister-catalogue-<revision>.cfg.sha256` (the highest revision when
//!   there are several: a catalogue-only update adds its file to the
//!   latest release). Only when the revision is newer than the catalogue
//!   in use are the two files downloaded. Without a network address it
//!   fails at once; an unset clock (no RTC, no time server yet) is waited
//!   for [`CLOCK_WAIT`] at most; the transfers have Downloader's timeouts
//!   and proxy.
//! * **INSTALL FROM A FILE**: the same two files copied to a
//!   `misterstation-offline-update` folder of the SD card, a USB drive or
//!   a share ([`super::local`]), with no network.
//!
//! Before anything is written ([`candidate`]): the SHA-256 of the file
//! must be the one of its `.sha256` (as for a MiSTerStation release,
//! [`super::release`]; releases are not signed), the whole file must pass
//! `catalogue::validate` with the catalogue attributes, its format and
//! minimum version must suit this MiSTerStation, its revision must be the
//! one of its name and newer than the catalogue in use. Then
//! [`install`] keeps the installed catalogue as the previous one and puts
//! the new one in place (`rename`s on the SD card).
//!
//! Cost: nothing until the menu opens; then the start of three small
//! files (`catalogue::read_header`). A check is one background call (the
//! menus' worker) with up to three transfers.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::fetch::{self, Fetcher};
use super::json::Json;
use super::local;
use crate::app::mister::catalogue::{
    self, Choice, FILE_PREFIX, FILE_SUFFIX, Header, MAX_SIZE, Source, Unusable,
};
use crate::app::mister::system::Roots;
use crate::app::mister::system::info::StorageKind;
use crate::core::utils::pugixml::XmlDocument;

/// The longest wait for the clock before HTTPS.
pub const CLOCK_WAIT: Duration = Duration::from_secs(10);

/// The most read of a release's description (GitHub's is a few KB, more
/// with many assets).
pub const MAX_RELEASE: u64 = 256 * 1024;

/// The most read of a `.sha256` file.
const MAX_CHECKSUM: u64 = 4096;

/// The checksum beside a catalogue file.
pub const CHECKSUM_SUFFIX: &str = ".sha256";

/// Why nothing was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueError {
    /// No network address.
    NoNetwork,
    /// The clock is not set: HTTPS cannot check certificates.
    Clock,
    /// A transfer or a file failed.
    Fetch(String),
    /// The latest release (its tag) has no catalogue.
    NotInRelease(String),
    /// The file is not the one its `.sha256` describes.
    Checksum(String),
    /// The file is not a valid catalogue.
    Invalid(String),
    /// A catalogue this MiSTerStation cannot load.
    Unusable(Unusable),
    /// Its revision is not newer than the one in use.
    NotNewer { revision: u32, in_use: u32 },
    /// The catalogue could not be saved (or restored).
    Save(String),
}

impl std::fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoNetwork => f.write_str("no network address"),
            Self::Clock => f.write_str("the clock is not set"),
            Self::Fetch(e) | Self::Checksum(e) | Self::Invalid(e) | Self::Save(e) => f.write_str(e),
            Self::NotInRelease(tag) => write!(f, "MiSTerStation {tag} has no systems catalogue"),
            Self::Unusable(e) => write!(f, "{e}"),
            Self::NotNewer { revision, in_use } => write!(
                f,
                "revision {revision} is not newer than the catalogue in use (revision {in_use})"
            ),
        }
    }
}

impl std::error::Error for CatalogueError {}

/// A valid catalogue, ready to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub data: Vec<u8>,
    pub header: Header,
    /// Its number of systems.
    pub systems: usize,
    /// The systems it adds to the catalogue in use, and those it does not
    /// have.
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// The latest release's catalogue (its revision) is not newer.
    UpToDate(u32),
    /// A newer catalogue, downloaded and checked.
    Available(Box<Candidate>),
}

/// The catalogue the menus compare with: the one the systems load
/// ([`catalogue::choose`], ES's file's revision read), and its systems'
/// names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InUse {
    pub choice: Choice,
    pub names: Vec<String>,
}

impl InUse {
    /// The catalogue in use under `user_es` (ES's file: `es_path`).
    #[must_use]
    pub fn read(user_es: &Path, es_path: &str, program: &str) -> Self {
        let choice = catalogue::choose(user_es, es_path, program, true);
        let names = system_names(Path::new(&choice.path));
        Self { choice, names }
    }

    /// Its revision (0: a file without one, or `es_systems_custom.cfg`).
    #[must_use]
    pub fn revision(&self) -> u32 {
        self.choice.revision.unwrap_or(0)
    }
}

/// The `<name>` of each system of the file at `path` (none when it cannot
/// be read).
fn system_names(path: &Path) -> Vec<String> {
    let mut doc = XmlDocument::new();
    if !doc.load_file(&path.to_string_lossy()).ok() {
        return Vec::new();
    }
    doc.child("systemList").map_or_else(Vec::new, |list| {
        list.children_named("system")
            .map(|s| s.child("name").map_or("", |n| n.text().get()).to_owned())
            .collect()
    })
}

/// The revision in a catalogue file's name (`mister-catalogue-12.cfg`:
/// 12, any case), `None` for another name.
#[must_use]
pub fn name_revision(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let digits = lower.strip_prefix(FILE_PREFIX)?.strip_suffix(FILE_SUFFIX)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|r| *r > 0)
}

/// The SHA-256 a `.sha256` file gives (sha256sum's line: the first word).
///
/// # Errors
///
/// Not 64 hexadecimal digits.
pub fn parse_checksum(text: &str) -> Result<String, CatalogueError> {
    let hex = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CatalogueError::Checksum(
            "the .sha256 file holds no SHA-256".to_owned(),
        ));
    }
    Ok(hex)
}

/// The SHA-256 of `data`, lowercase hexadecimal.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Checks `data` (a catalogue file named for revision `name_revision`,
/// whose `.sha256` holds `checksum`) for MiSTerStation `program`, against
/// the catalogue `in_use`.
///
/// # Errors
///
/// See [`CatalogueError`]: nothing is written.
pub fn candidate(
    data: Vec<u8>,
    checksum: &str,
    name_revision: u32,
    in_use: &InUse,
    program: &str,
) -> Result<Candidate, CatalogueError> {
    let expected = parse_checksum(checksum)?;
    let got = sha256_hex(&data);
    if got != expected {
        return Err(CatalogueError::Checksum(format!(
            "the file is corrupt: its SHA-256 is {got}, its .sha256 file says {expected}"
        )));
    }
    let text = std::str::from_utf8(&data)
        .map_err(|_| CatalogueError::Invalid("not UTF-8 text".to_owned()))?;
    let summary = catalogue::validate(text).map_err(CatalogueError::Invalid)?;
    let header = summary.header.ok_or_else(|| {
        CatalogueError::Invalid("not a catalogue: no catalogue-format".to_owned())
    })?;
    if header.revision != name_revision {
        return Err(CatalogueError::Invalid(format!(
            "the file is named for revision {name_revision} but holds revision {}",
            header.revision
        )));
    }
    header.usable(program).map_err(CatalogueError::Unusable)?;
    if header.revision <= in_use.revision() {
        return Err(CatalogueError::NotNewer {
            revision: header.revision,
            in_use: in_use.revision(),
        });
    }
    let missing = |a: &[String], b: &[String]| -> Vec<String> {
        a.iter().filter(|n| !b.contains(n)).cloned().collect()
    };
    Ok(Candidate {
        added: missing(&summary.names, &in_use.names),
        removed: missing(&in_use.names, &summary.names),
        systems: summary.names.len(),
        data,
        header,
    })
}

/// A catalogue asset of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// The release's tag.
    pub tag: String,
    pub revision: u32,
    /// The file's address and its checksum's.
    pub url: String,
    pub checksum_url: String,
}

/// The catalogue of the release GitHub's API describes in `body`: the
/// highest revision whose file and `.sha256` are both assets; `Ok(None)`
/// when it has none.
///
/// # Errors
///
/// Not a release description.
pub fn latest_asset(body: &[u8]) -> Result<Option<Asset>, CatalogueError> {
    let doc = super::json::parse(body).map_err(|e| CatalogueError::Fetch(e.to_string()))?;
    let tag = doc
        .str_of("tag_name")
        .ok_or_else(|| CatalogueError::Fetch("no tag_name in the release".to_owned()))?
        .to_owned();
    let assets: Vec<(&str, &str)> = doc
        .get("assets")
        .and_then(Json::as_arr)
        .unwrap_or_default()
        .iter()
        .filter_map(|a| Some((a.str_of("name")?, a.str_of("browser_download_url")?)))
        .collect();
    let best = assets
        .iter()
        .filter_map(|(name, url)| {
            let revision = name_revision(name)?;
            let sum = format!("{name}{CHECKSUM_SUFFIX}");
            let (_, checksum_url) = assets.iter().find(|(n, _)| *n == sum)?;
            Some((revision, (*url).to_owned(), (*checksum_url).to_owned()))
        })
        .max_by_key(|(revision, _, _)| *revision);
    Ok(best.map(|(revision, url, checksum_url)| Asset {
        tag: tag.clone(),
        revision,
        url,
        checksum_url,
    }))
}

/// A `file://` URL as the path the fetcher reads.
fn local_path(url: &str) -> &str {
    url.strip_prefix("file://").unwrap_or(url)
}

fn get(
    fetcher: &dyn Fetcher,
    url: &str,
    cancel: &AtomicBool,
    max: u64,
) -> Result<Vec<u8>, CatalogueError> {
    fetch::fetch_to_memory_max(fetcher, local_path(url), cancel, max)
        .map(|(data, _)| data)
        .map_err(|e| match e {
            fetch::FetchError::Io(e) => CatalogueError::Fetch(e.to_string()),
            e => CatalogueError::Fetch(format!("{url}: {e}")),
        })
}

/// CHECK FOR A NEWER CATALOGUE's transfers through `fetcher`: the release
/// at `releases_url`, then, when its catalogue is newer than `in_use`, the
/// catalogue and its checksum.
///
/// # Errors
///
/// A transfer failed, the release has no catalogue, or the catalogue is
/// not one to install ([`candidate`]).
pub fn check_release(
    fetcher: &dyn Fetcher,
    releases_url: &str,
    in_use: &InUse,
    program: &str,
    cancel: &AtomicBool,
) -> Result<Checked, CatalogueError> {
    let body = get(fetcher, releases_url, cancel, MAX_RELEASE)?;
    let Some(asset) = latest_asset(&body)? else {
        let tag = super::json::parse(&body)
            .ok()
            .and_then(|d| d.str_of("tag_name").map(str::to_owned))
            .unwrap_or_default();
        return Err(CatalogueError::NotInRelease(tag));
    };
    if asset.revision <= in_use.revision() {
        return Ok(Checked::UpToDate(asset.revision));
    }
    let checksum = get(fetcher, &asset.checksum_url, cancel, MAX_CHECKSUM)?;
    let data = get(fetcher, &asset.url, cancel, MAX_SIZE)?;
    let found = candidate(
        data,
        &String::from_utf8_lossy(&checksum),
        asset.revision,
        in_use,
        program,
    )?;
    log::info!(
        "MiSTer: systems catalogue revision {} found in MiSTerStation {}",
        asset.revision,
        asset.tag
    );
    Ok(Checked::Available(Box::new(found)))
}

/// CHECK FOR A NEWER CATALOGUE on the real system: `connected` says
/// whether MiSTer has a network address, `clock_usable` waits for the
/// clock.
///
/// # Errors
///
/// See [`CatalogueError`].
pub fn check_online(
    fetcher: &dyn Fetcher,
    releases_url: &str,
    connected: bool,
    clock_usable: &dyn Fn() -> bool,
    in_use: &InUse,
    program: &str,
    cancel: &AtomicBool,
) -> Result<Checked, CatalogueError> {
    if !connected {
        return Err(CatalogueError::NoNetwork);
    }
    // a file or a local server needs no certificate
    if releases_url.starts_with("https:") && !clock_usable() {
        return Err(CatalogueError::Clock);
    }
    check_release(fetcher, releases_url, in_use, program, cancel)
}

/// A catalogue file found in an offline update folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueFile {
    pub path: PathBuf,
    pub revision: u32,
    /// The drive's mount point, in the real layout (`/media/usb0`).
    pub drive: String,
    pub kind: StorageKind,
}

/// The highest revision of `folder`'s catalogue files.
fn best_in(folder: &Path) -> Option<(u32, PathBuf)> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let revision = name_revision(&name)?;
            Some((revision, folder.join(name)))
        })
        .max_by_key(|(revision, _)| *revision)
}

/// INSTALL FROM A FILE's files: the highest revision of each offline
/// update folder (SD card first). Blocking: call it on a worker.
#[must_use]
pub fn catalogue_files(roots: &Roots) -> Vec<CatalogueFile> {
    local::offline_folders(roots)
        .into_iter()
        .filter_map(|(kind, drive, folder)| {
            let (revision, path) = best_in(&folder)?;
            Some(CatalogueFile {
                path,
                revision,
                drive,
                kind,
            })
        })
        .collect()
}

/// Reads and checks the catalogue file at `path` and its `.sha256`.
///
/// # Errors
///
/// A file missing or too large, or see [`candidate`].
pub fn read_file(path: &Path, in_use: &InUse, program: &str) -> Result<Candidate, CatalogueError> {
    let shown = path.display();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let revision = name_revision(&name)
        .ok_or_else(|| CatalogueError::Fetch(format!("{shown}: not a catalogue file name")))?;
    let read = |p: &Path, max: u64| -> Result<Vec<u8>, CatalogueError> {
        let mut data = Vec::new();
        std::fs::File::open(p)
            .and_then(|f| f.take(max + 1).read_to_end(&mut data))
            .map_err(|e| CatalogueError::Fetch(format!("{}: {e}", p.display())))?;
        if data.len() as u64 > max {
            return Err(CatalogueError::Fetch(format!("{}: too large", p.display())));
        }
        Ok(data)
    };
    let mut sum = path.as_os_str().to_owned();
    sum.push(CHECKSUM_SUFFIX);
    let checksum = read(Path::new(&sum), MAX_CHECKSUM).map_err(|e| {
        CatalogueError::Checksum(format!(
            "{e} (the catalogue cannot be checked without its .sha256)"
        ))
    })?;
    let data = read(path, MAX_SIZE)?;
    candidate(
        data,
        &String::from_utf8_lossy(&checksum),
        revision,
        in_use,
        program,
    )
}

fn save_err(path: &Path) -> impl Fn(io::Error) -> CatalogueError + '_ {
    move |e| CatalogueError::Save(format!("{}: {e}", path.display()))
}

/// Installs `data` (a [`Candidate`]'s) as the catalogue under `user_es`:
/// written beside it first, then the installed one becomes the previous
/// one (replacing it) and the new one takes its name.
///
/// # Errors
///
/// A write or a rename failed: the catalogue installed before stays.
pub fn install(user_es: &Path, data: &[u8]) -> Result<(), CatalogueError> {
    let installed = catalogue::installed_path(user_es);
    let previous = catalogue::previous_path(user_es);
    let folder = installed.parent().unwrap_or(user_es);
    std::fs::create_dir_all(folder).map_err(save_err(folder))?;
    let mut staged = installed.as_os_str().to_owned();
    staged.push(".new");
    let staged = PathBuf::from(staged);
    crate::app::mister::system::atomic::write_atomic(&staged, data, None)
        .map_err(save_err(&staged))?;
    let had = installed.exists();
    if had && let Err(e) = std::fs::rename(&installed, &previous) {
        let _ = std::fs::remove_file(&staged);
        return Err(save_err(&previous)(e));
    }
    if let Err(e) = std::fs::rename(&staged, &installed) {
        if had {
            let _ = std::fs::rename(&previous, &installed);
        }
        let _ = std::fs::remove_file(&staged);
        return Err(save_err(&installed)(e));
    }
    sync_folder(folder);
    Ok(())
}

/// Makes the renames in `folder` durable (best effort: the SD card's
/// file system may refuse).
fn sync_folder(folder: &Path) {
    if let Ok(f) = std::fs::File::open(folder) {
        let _ = f.sync_all();
    }
}

/// RESTORE THE PREVIOUS CATALOGUE: the previous catalogue under `user_es`
/// (checked again for MiSTerStation `program`) and the installed one
/// change places. Returns the restored one's header.
///
/// # Errors
///
/// No previous catalogue, it is no longer valid or usable, or a rename
/// failed (nothing changed then).
pub fn restore_previous(user_es: &Path, program: &str) -> Result<Header, CatalogueError> {
    let installed = catalogue::installed_path(user_es);
    let previous = catalogue::previous_path(user_es);
    let data = std::fs::read(&previous).map_err(save_err(&previous))?;
    let text = std::str::from_utf8(&data)
        .map_err(|_| CatalogueError::Invalid("not UTF-8 text".to_owned()))?;
    let header = catalogue::validate(text)
        .map_err(CatalogueError::Invalid)?
        .header
        .ok_or_else(|| CatalogueError::Invalid("not a catalogue".to_owned()))?;
    header.usable(program).map_err(CatalogueError::Unusable)?;
    let folder = installed.parent().unwrap_or(user_es);
    let mut swap = installed.as_os_str().to_owned();
    swap.push(".swap");
    let swap = PathBuf::from(swap);
    let had = installed.exists();
    if had {
        std::fs::rename(&installed, &swap).map_err(save_err(&installed))?;
    }
    if let Err(e) = std::fs::rename(&previous, &installed) {
        if had {
            let _ = std::fs::rename(&swap, &installed);
        }
        return Err(save_err(&previous)(e));
    }
    if had && let Err(e) = std::fs::rename(&swap, &previous) {
        log::warn!("MiSTer: the replaced systems catalogue was not kept: {e}");
        let _ = std::fs::remove_file(&swap);
    }
    sync_folder(folder);
    Ok(header)
}

/// USE THE BUILT-IN CATALOGUE: the installed catalogue under `user_es`
/// becomes the previous one (RESTORE THE PREVIOUS CATALOGUE brings it
/// back).
///
/// # Errors
///
/// The rename failed: nothing changed.
pub fn use_builtin(user_es: &Path) -> Result<(), CatalogueError> {
    let installed = catalogue::installed_path(user_es);
    let previous = catalogue::previous_path(user_es);
    std::fs::rename(&installed, &previous).map_err(save_err(&installed))?;
    sync_folder(installed.parent().unwrap_or(user_es));
    Ok(())
}

/// What SYSTEMS CATALOGUE shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The catalogue the systems load now from the files.
    pub in_use: Choice,
    /// The one they were loaded with (`None`: not loaded yet).
    pub loaded: Option<Choice>,
    /// ES's file's revision (the built-in catalogue's).
    pub builtin: Option<u32>,
    /// The installed catalogue's header, when there is one.
    pub installed: Option<Result<Header, String>>,
    /// The previous catalogue's header, when there is one.
    pub previous: Option<Result<Header, String>>,
}

impl State {
    /// Reads the state under `user_es` (ES's file: `es_path`).
    #[must_use]
    pub fn read(user_es: &Path, es_path: &str, program: &str, loaded: Option<Choice>) -> Self {
        let header = |p: PathBuf| {
            p.exists().then(|| {
                catalogue::read_header(&p).and_then(|h| h.ok_or_else(|| "not a catalogue".into()))
            })
        };
        let in_use = catalogue::choose(user_es, es_path, program, true);
        let builtin = match in_use.source {
            Source::Custom => None,
            // read by `choose` already
            Source::BuiltIn => in_use.revision,
            Source::Installed => catalogue::read_header(Path::new(es_path))
                .ok()
                .flatten()
                .map(|h| h.revision),
        };
        Self {
            in_use,
            loaded,
            builtin,
            installed: header(catalogue::installed_path(user_es)),
            previous: header(catalogue::previous_path(user_es)),
        }
    }

    /// Whether the systems load another catalogue than the one in use now
    /// (installed or restored since): a reload applies it.
    #[must_use]
    pub fn reload_pending(&self) -> bool {
        self.loaded.as_ref().is_some_and(|l| {
            l.path != self.in_use.path || l.revision.is_some() && l.revision != self.in_use.revision
        })
    }
}

#[cfg(test)]
mod tests;
