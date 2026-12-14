//! Where OPTIONAL DATABASES gets Update_All's catalog and the user's own
//! databases from, on the user's request only:
//!
//! * **UPDATE THE LIST**: the latest release of Update_All (GitHub's API,
//!   [`RELEASES_URL`]: drafts and pre-releases left out), then its two
//!   files at that tag ([`SOURCES_URL`]). Without a network address it
//!   fails at once; an unset clock (no RTC, no time server yet) is waited
//!   for [`CLOCK_WAIT`] at most; the transfers have Downloader's timeouts
//!   (`fetch::NetFetcher`). `MISTERSTATION_UPDATE_ALL_RELEASES` and
//!   `MISTERSTATION_UPDATE_ALL_SOURCES` replace the two addresses (another
//!   server, or a folder: a path or `file://`).
//! * **LOAD THE LIST FROM A FILE**: an `update_all.pyz` (Update_All's
//!   program, a zip of its sources: the release's asset, or the one
//!   Update_All keeps on the SD card, [`UA_PYZ`]) found in an offline
//!   update folder of the SD card or a USB drive ([`super::local`]), with
//!   no network.
//! * **ADD A DATABASE FROM A FILE**: a database file (`.json`,
//!   `.json.zip`) of an offline update folder, its id read from the file.
//!
//! Nothing is written unless the files read give a valid catalog
//! ([`super::ua_catalog::parse`]): a failure keeps the list in use.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::catalog::{self, Catalog, Origin};
use super::fetch::{self, Fetcher};
use super::json::Json;
use super::local;
use super::ua_catalog::{self, DATABASES_PY, MODEL_PY, ParseError, UaCatalog};
use crate::app::mister::system::Roots;
use crate::app::mister::system::info::StorageKind;
use crate::core::utils::zip;

/// GitHub's latest release of Update_All.
pub const RELEASES_URL: &str =
    "https://api.github.com/repos/theypsilon/Update_All_MiSTer/releases/latest";
/// Update_All's files at a tag: `<this>/<tag>/src/update_all/<file>`.
pub const SOURCES_URL: &str = "https://raw.githubusercontent.com/theypsilon/Update_All_MiSTer";
/// Replaces [`RELEASES_URL`].
pub const RELEASES_VAR: &str = "MISTERSTATION_UPDATE_ALL_RELEASES";
/// Replaces [`SOURCES_URL`].
pub const SOURCES_VAR: &str = "MISTERSTATION_UPDATE_ALL_SOURCES";

/// The longest wait for the clock before HTTPS.
pub const CLOCK_WAIT: Duration = Duration::from_secs(10);

/// The largest file read (`settings_screen_model.py` is about 270 KB, a
/// release's description a few KB, a `update_all.pyz` about 1.2 MB).
pub const MAX_FILE: u64 = 4 * 1024 * 1024;

/// The largest database file whose id is read (a custom database is
/// small; Distribution's is about 2 MB zipped).
pub const MAX_DB_FILE: u64 = 16 * 1024 * 1024;

/// Update_All's program on the SD card (`update_all.sh` keeps it there).
pub const UA_PYZ: &str = "Scripts/.config/update_all/update_all.pyz";

/// The name of Update_All's program in an offline update folder.
pub const PYZ_NAME: &str = "update_all.pyz";

/// Why the list was not changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// No network address.
    NoNetwork,
    /// The clock is not set: HTTPS cannot check certificates.
    Clock,
    /// A transfer or a file failed.
    Fetch(String),
    /// The files are not what [`ua_catalog::parse`] reads.
    Format(ParseError),
    /// The list could not be saved.
    Save(String),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoNetwork => f.write_str("no network address"),
            Self::Clock => f.write_str("the clock is not set"),
            Self::Fetch(e) | Self::Save(e) => f.write_str(e),
            Self::Format(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// What a new list changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogUpdated {
    pub origin: Origin,
    /// The databases it offers.
    pub count: usize,
    /// The titles of the databases it adds and of those gone.
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// The time (seconds since the epoch) when the clock can be right, else
/// `None` (MiSTer boots at 1970 without an RTC or a time server).
#[must_use]
pub fn now() -> Option<i64> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let now = i64::try_from(now).ok()?;
    (now >= super::clock::MIN_PLAUSIBLE).then_some(now)
}

fn env_or(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

/// A `file://` URL as the path the fetcher reads.
#[must_use]
pub fn local_path(url: &str) -> &str {
    url.strip_prefix("file://").unwrap_or(url)
}

fn get(fetcher: &dyn Fetcher, url: &str, cancel: &AtomicBool) -> Result<Vec<u8>, CatalogError> {
    let (data, _) = fetch::fetch_to_memory_max(fetcher, local_path(url), cancel, MAX_FILE)
        .map_err(|e| match e {
            fetch::FetchError::Io(e) => CatalogError::Fetch(e.to_string()),
            e => CatalogError::Fetch(format!("{url}: {e}")),
        })?;
    Ok(data)
}

fn text(data: Vec<u8>, what: &str) -> Result<String, CatalogError> {
    String::from_utf8(data).map_err(|_| CatalogError::Fetch(format!("{what}: not UTF-8 text")))
}

/// Whether `tag` can be put in a URL as it is.
fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 128
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The latest release's tag and publication date, from GitHub's answer.
///
/// # Errors
///
/// Not JSON, or no valid `tag_name`.
pub fn latest_release(body: &[u8]) -> Result<(String, Option<String>), CatalogError> {
    let doc = super::json::parse(body).map_err(|e| CatalogError::Fetch(e.to_string()))?;
    let tag = doc
        .str_of("tag_name")
        .filter(|t| valid_tag(t))
        .ok_or_else(|| CatalogError::Fetch("no valid tag_name in the release".to_owned()))?;
    let published = doc
        .get("published_at")
        .and_then(Json::as_str)
        .filter(|p| p.len() >= 10 && p.is_ascii())
        .map(str::to_owned);
    Ok((tag.to_owned(), published))
}

/// UPDATE THE LIST's transfers: the latest release at `releases_url`, its
/// files under `sources_url`, through `fetcher`.
///
/// # Errors
///
/// A transfer failed, or the files are not a catalog.
pub fn fetch_release(
    fetcher: &dyn Fetcher,
    releases_url: &str,
    sources_url: &str,
    now: Option<i64>,
    cancel: &AtomicBool,
) -> Result<(UaCatalog, Origin), CatalogError> {
    let (tag, published) = latest_release(&get(fetcher, releases_url, cancel)?)?;
    let base = sources_url.trim_end_matches('/');
    let file = |name: &str| -> Result<String, CatalogError> {
        let url = format!("{base}/{tag}/src/update_all/{name}");
        text(get(fetcher, &url, cancel)?, name)
    };
    let dbs = file(DATABASES_PY)?;
    let model = file(MODEL_PY)?;
    let parsed = ua_catalog::parse(&dbs, &model).map_err(CatalogError::Format)?;
    Ok((
        parsed,
        Origin::Release {
            tag,
            published,
            at: now,
        },
    ))
}

/// The two files and the commit of an `update_all.pyz`.
///
/// # Errors
///
/// Not a zip, or a file missing or too large.
pub fn read_pyz(path: &Path, now: Option<i64>) -> Result<(UaCatalog, Origin), CatalogError> {
    let io_err = |e: io::Error| CatalogError::Fetch(format!("{}: {e}", path.display()));
    let file = File::open(path).map_err(io_err)?;
    let mut archive = zip::Archive::open(file, zip::Options::PYTHON).map_err(io_err)?;
    let mut member = |name: &str| -> Result<Option<String>, CatalogError> {
        let Some(i) = archive.entries.iter().position(|e| e.name == name) else {
            return Ok(None);
        };
        let data = archive.read_to_vec(i, MAX_FILE).map_err(io_err)?;
        text(data, name).map(Some)
    };
    let missing = |name: &str| CatalogError::Fetch(format!("{}: no {name}", path.display()));
    let dbs =
        member(&format!("update_all/{DATABASES_PY}"))?.ok_or_else(|| missing(DATABASES_PY))?;
    let model = member(&format!("update_all/{MODEL_PY}"))?.ok_or_else(|| missing(MODEL_PY))?;
    let commit = member("commit.py")?.and_then(|c| ua_catalog::pyz_commit(&c));
    let parsed = ua_catalog::parse(&dbs, &model).map_err(CatalogError::Format)?;
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok((
        parsed,
        Origin::File {
            name,
            commit,
            at: now,
        },
    ))
}

/// Replaces the list saved at `cache` (or the built-in one) with `new`.
///
/// # Errors
///
/// The list could not be saved: the one in use is unchanged.
pub fn save_new(
    cache: &Path,
    new: UaCatalog,
    origin: Origin,
) -> Result<CatalogUpdated, CatalogError> {
    let old = catalog::load(cache).catalog;
    let updated: Catalog = old.updated(new, origin);
    catalog::save(cache, &updated).map_err(|e| CatalogError::Save(e.to_string()))?;
    let titles = |a: &Catalog, b: &Catalog| -> Vec<String> {
        a.dbs
            .iter()
            .filter(|d| !b.dbs.iter().any(|e| e.id() == d.id()))
            .map(|d| d.title.to_string())
            .collect()
    };
    Ok(CatalogUpdated {
        origin: updated.origin.clone(),
        count: updated.dbs.len(),
        added: titles(&updated, &old),
        removed: titles(&old, &updated),
    })
}

/// UPDATE THE LIST on the real system: `connected` says whether MiSTer
/// has a network address, `clock_usable` waits for the clock.
///
/// # Errors
///
/// See [`CatalogError`]; the list in use is then unchanged.
pub fn update_from_network(
    fetcher: &dyn Fetcher,
    cache: &Path,
    connected: bool,
    clock_usable: &dyn Fn() -> bool,
    now: Option<i64>,
    cancel: &AtomicBool,
) -> Result<CatalogUpdated, CatalogError> {
    if !connected {
        return Err(CatalogError::NoNetwork);
    }
    if !clock_usable() {
        return Err(CatalogError::Clock);
    }
    let (new, origin) = fetch_release(
        fetcher,
        &env_or(RELEASES_VAR, RELEASES_URL),
        &env_or(SOURCES_VAR, SOURCES_URL),
        now,
        cancel,
    )?;
    save_new(cache, new, origin)
}

/// A file found on the SD card or a drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    pub path: PathBuf,
    /// The drive's mount point, in the real layout (`/media/usb0`).
    pub drive: String,
    pub kind: StorageKind,
}

/// The `update_all.pyz` files LOAD THE LIST FROM A FILE offers: the one
/// of each offline update folder (SD card first), then Update_All's own.
#[must_use]
pub fn catalog_files(roots: &Roots) -> Vec<FoundFile> {
    let mut found: Vec<FoundFile> = local::offline_folders(roots)
        .into_iter()
        .map(|(kind, drive, folder)| FoundFile {
            path: folder.join(PYZ_NAME),
            drive,
            kind,
        })
        .filter(|f| f.path.is_file())
        .collect();
    let own = roots.media_fat.join(UA_PYZ);
    if own.is_file() {
        found.push(FoundFile {
            path: own,
            drive: crate::app::mister::paths::MEDIA_FAT.to_owned(),
            kind: StorageKind::Sd,
        });
    }
    found
}

/// Whether `name` is a database file's (`.json`, `.json.zip`).
fn is_db_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    let ext = |s: &str| {
        s.rsplit_once('.')
            .map(|(stem, e)| (stem.to_owned(), e.to_owned()))
    };
    let json = |s: &str| ext(s).is_some_and(|(stem, e)| e == "json" && !stem.is_empty());
    !lower.starts_with('.')
        && (json(&lower) || ext(&lower).is_some_and(|(stem, e)| e == "zip" && json(&stem)))
}

/// The database files ADD A DATABASE FROM A FILE offers: the `.json` and
/// `.json.zip` files at the top of each offline update folder, by name.
#[must_use]
pub fn database_files(roots: &Roots) -> Vec<FoundFile> {
    let mut found = Vec::new();
    for (kind, drive, folder) in local::offline_folders(roots) {
        let Ok(dir) = std::fs::read_dir(&folder) else {
            continue;
        };
        let mut names: Vec<String> = dir
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| is_db_file(n))
            .collect();
        names.sort();
        found.extend(names.into_iter().map(|n| FoundFile {
            path: folder.join(n),
            drive: drive.clone(),
            kind,
        }));
    }
    found
}

/// The `db_id` of the database file at `path` (Downloader's check: the
/// section must be this id).
///
/// # Errors
///
/// The file cannot be read, is too large, or is not a database.
pub fn database_id(path: &Path) -> Result<String, String> {
    let shown = path.display();
    let file = File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let mut data = Vec::new();
    file.take(MAX_DB_FILE + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("{shown}: {e}"))?;
    if data.len() as u64 > MAX_DB_FILE {
        return Err(format!("{shown}: too large"));
    }
    let doc = super::importer::load_transfer(&path.to_string_lossy(), data)?;
    doc.str_of("db_id")
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("{shown}: not a database (no db_id)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mister::system::update::fetch::NetFetcher;
    use crate::core::utils::zip::test_zip::{Member, build};

    const TAG: &str = "UpdateAll_2026-12-10_22.45.44";

    fn fixture(name: &str) -> String {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/mister-system/update-all")
            .join(TAG);
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    /// A server in a folder: the release answer and the files at the tag.
    fn server(dir: &Path, model: &str) -> (String, String) {
        let release = dir.join("latest.json");
        std::fs::write(
            &release,
            format!(
                r#"{{"tag_name": "{TAG}", "published_at": "2026-12-10T22:45:47Z", "draft": false}}"#
            ),
        )
        .unwrap();
        let files = dir.join("ua").join(TAG).join("src/update_all");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join(DATABASES_PY), fixture(DATABASES_PY)).unwrap();
        std::fs::write(files.join(MODEL_PY), model).unwrap();
        (
            format!("file://{}", release.display()),
            format!("file://{}/", dir.join("ua").display()),
        )
    }

    #[test]
    fn the_release_answer_gives_its_tag() {
        assert_eq!(
            latest_release(
                br#"{"tag_name": "UpdateAll_1", "published_at": "2026-01-02T00:00:00Z"}"#
            )
            .unwrap(),
            (
                "UpdateAll_1".to_owned(),
                Some("2026-01-02T00:00:00Z".to_owned())
            )
        );
        for bad in [
            &b"{}"[..],
            br#"{"tag_name": "../x"}"#,
            br#"{"tag_name": "a b"}"#,
            b"<html>",
        ] {
            assert!(latest_release(bad).is_err());
        }
    }

    #[test]
    fn the_list_is_updated_from_a_release_through_the_fetcher() {
        let t = tempfile::tempdir().unwrap();
        let (releases, sources) = server(t.path(), &fixture(MODEL_PY));
        let cache = t.path().join("fat/misterstation").join(catalog::CACHE_FILE);
        let fetcher = NetFetcher::new(60, "").unwrap();
        let cancel = AtomicBool::new(false);
        let (new, origin) = fetch_release(&fetcher, &releases, &sources, Some(5), &cancel).unwrap();
        assert_eq!(
            origin,
            Origin::Release {
                tag: TAG.into(),
                published: Some("2026-12-10T22:45:47Z".into()),
                at: Some(5),
            }
        );
        let updated = save_new(&cache, new, origin.clone()).unwrap();
        assert_eq!(updated.origin, origin);
        // the same release as the built-in list: nothing new
        assert!(updated.added.is_empty() && updated.removed.is_empty());
        let in_use = catalog::load(&cache);
        assert_eq!(in_use.catalog.origin, origin);
        assert_eq!(in_use.catalog.dbs, Catalog::builtin().dbs);
    }

    #[test]
    fn a_changed_format_keeps_the_list_in_use() {
        let t = tempfile::tempdir().unwrap();
        let model = fixture(MODEL_PY).replace("def _main_menu(", "def _main_menu_v2(");
        let (releases, sources) = server(t.path(), &model);
        let cache = t.path().join(catalog::CACHE_FILE);
        let fetcher = NetFetcher::new(60, "").unwrap();
        let cancel = AtomicBool::new(false);
        let e = fetch_release(&fetcher, &releases, &sources, None, &cancel).unwrap_err();
        assert!(matches!(e, CatalogError::Format(_)), "{e:?}");
        assert!(!cache.exists());
    }

    #[test]
    fn without_network_or_clock_nothing_is_fetched() {
        struct Never;
        impl Fetcher for Never {
            fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
                panic!("fetched {url}")
            }
        }
        let t = tempfile::tempdir().unwrap();
        let cache = t.path().join(catalog::CACHE_FILE);
        let cancel = AtomicBool::new(false);
        assert_eq!(
            update_from_network(&Never, &cache, false, &|| true, None, &cancel),
            Err(CatalogError::NoNetwork)
        );
        assert_eq!(
            update_from_network(&Never, &cache, true, &|| false, None, &cancel),
            Err(CatalogError::Clock)
        );
        assert!(!cache.exists());
    }

    #[test]
    fn a_missing_file_fails_cleanly() {
        let t = tempfile::tempdir().unwrap();
        let (releases, _) = server(t.path(), &fixture(MODEL_PY));
        let fetcher = NetFetcher::new(60, "").unwrap();
        let cancel = AtomicBool::new(false);
        let e = fetch_release(&fetcher, &releases, "/nonexistent", None, &cancel).unwrap_err();
        assert!(matches!(e, CatalogError::Fetch(_)), "{e:?}");
    }

    #[test]
    fn a_pyz_is_read_with_its_commit() {
        let t = tempfile::tempdir().unwrap();
        let dbs = fixture(DATABASES_PY);
        let model = fixture(MODEL_PY);
        // (the real one starts with a `#!` line, its offsets counted from
        // the file's start: an ordinary zip for the reader)
        let zip = build(&[
            Member::file("__main__.py", b"print()"),
            Member::file("commit.py", b"default_commit = 'ece63f8'\n"),
            Member::file("update_all/databases.py", dbs.as_bytes()),
            Member::file("update_all/settings_screen_model.py", model.as_bytes()),
        ]);
        let path = t.path().join(PYZ_NAME);
        std::fs::write(&path, &zip).unwrap();
        let (c, origin) = read_pyz(&path, None).unwrap();
        assert_eq!(c.dbs, Catalog::builtin().dbs);
        assert_eq!(
            origin,
            Origin::File {
                name: PYZ_NAME.into(),
                commit: Some("ece63f8".into()),
                at: None,
            }
        );
        // without the model
        std::fs::write(
            &path,
            build(&[Member::file("update_all/databases.py", dbs.as_bytes())]),
        )
        .unwrap();
        assert!(matches!(read_pyz(&path, None), Err(CatalogError::Fetch(_))));
        std::fs::write(&path, b"not a zip").unwrap();
        assert!(matches!(read_pyz(&path, None), Err(CatalogError::Fetch(_))));
    }

    #[test]
    fn files_are_found_in_the_offline_folders() {
        let t = tempfile::tempdir().unwrap();
        let roots = Roots::under(t.path());
        std::fs::create_dir_all(roots.proc_dir.join("self")).unwrap();
        std::fs::write(roots.proc_dir.join("self/mounts"), "").unwrap();
        assert!(catalog_files(&roots).is_empty());
        assert!(database_files(&roots).is_empty());
        let folder = roots.media_fat.join(local::FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(PYZ_NAME), b"x").unwrap();
        std::fs::write(folder.join("b.json.zip"), b"x").unwrap();
        std::fs::write(folder.join("a.JSON"), b"x").unwrap();
        std::fs::write(folder.join("notes.txt"), b"x").unwrap();
        std::fs::write(folder.join(".hidden.json"), b"x").unwrap();
        let own = roots.media_fat.join(UA_PYZ);
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, b"x").unwrap();
        let pyz: Vec<PathBuf> = catalog_files(&roots).into_iter().map(|f| f.path).collect();
        assert_eq!(pyz, [folder.join(PYZ_NAME), own]);
        let dbs: Vec<PathBuf> = database_files(&roots).into_iter().map(|f| f.path).collect();
        assert_eq!(dbs, [folder.join("a.JSON"), folder.join("b.json.zip")]);
    }

    #[test]
    fn a_database_file_gives_its_id() {
        let t = tempfile::tempdir().unwrap();
        let json = t.path().join("my.json");
        std::fs::write(
            &json,
            br#"{"db_id": "My/DB", "files": {}, "folders": {}, "timestamp": 1}"#,
        )
        .unwrap();
        assert_eq!(database_id(&json).unwrap(), "My/DB");
        let zipped = t.path().join("my.json.zip");
        std::fs::write(
            &zipped,
            build(&[Member::file("my.json", br#"{"db_id": "z", "files": {}}"#)]),
        )
        .unwrap();
        assert_eq!(database_id(&zipped).unwrap(), "z");
        std::fs::write(&json, b"{}").unwrap();
        assert!(database_id(&json).is_err());
        assert!(database_id(&t.path().join("none.json")).is_err());
    }
}
