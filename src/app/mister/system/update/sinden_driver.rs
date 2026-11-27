//! The Sinden light gun driver's program on a MiSTer
//! (`/media/fat/misterstation/sinden-driver`, which `core::sinden` runs),
//! installed and kept up to date by the updater: a step of an update, after
//! the databases, only when a Sinden was ever plugged
//! (`core::sinden::ever_seen`) or the setting `SindenDriverInstall` asks.
//!
//! The driver's releases are published on `trois-six/sinden-ui`, whose
//! `driver.lock` names the current one ([`LOCK_URL`]: version, tag, and
//! per target its file and SHA-256; sinden-driver's
//! `docs/releasing.md`). The step:
//!
//! 1. reads `driver.lock`; the installed program's `--version` is that
//!    version: nothing to do;
//! 2. downloads the [`TARGET`] file of the release next to the program
//!    (`sinden-driver.new`), bounded, SHA-256 checked;
//! 3. runs `sinden-driver.new --version`, which must print the version;
//! 4. renames it over the program (atomic): the previous program stays in
//!    place until the new one ran.
//!
//! A second way in, by the owner's decision of 2026-11-27: when a Sinden is
//! plugged and the program is missing (or does not run), `core::sinden`
//! asks [`install_on_plug`] for it, once per plug, on the shared background
//! worker (never the UI thread): the same step, without waiting for a
//! database update, the clock or the network beforehand. Without a network
//! it fails at once (no address, no route) or at the connect timeout (15 s);
//! the Sinden then stays disabled (`core::sinden`). The rest of the updates
//! never download anything on a plug.
//!
//! Development and tests: [`LOCK_ENV`] and [`RELEASES_ENV`] replace the
//! two URLs (a local path or `file://` URL works: the fetcher reads files),
//! for the tests and a release not published yet.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::fetch::{self, Fetcher};
use super::json::{self, Json};

/// sinden-ui's `driver.lock`.
pub const LOCK_URL: &str =
    "https://raw.githubusercontent.com/trois-six/sinden-ui/master/driver.lock";

/// sinden-ui's release downloads: `<this>/<tag>/<file>`.
pub const RELEASES_URL: &str = "https://github.com/trois-six/sinden-ui/releases/download";

/// The DE10-Nano's build (NEON on).
pub const TARGET: &str = "armv7-unknown-linux-musleabihf-cortex-a9";

/// Replaces [`LOCK_URL`] (development).
pub const LOCK_ENV: &str = "MISTERSTATION_SINDEN_DRIVER_LOCK";

/// Replaces [`RELEASES_URL`] (development).
pub const RELEASES_ENV: &str = "MISTERSTATION_SINDEN_DRIVER_RELEASES";

/// The setting installing the driver before a Sinden was ever plugged.
pub const INSTALL_SETTING: &str = "SindenDriverInstall";

/// The largest program accepted (the driver is about 1 MB).
pub const MAX_SIZE: u64 = 32 * 1024 * 1024;

/// Where and from where the program is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverSetup {
    /// The program (`core::sinden::MISTER_PROGRAM`).
    pub program: PathBuf,
    pub lock_url: String,
    pub releases_url: String,
}

impl DriverSetup {
    /// The real places, the environment's URLs over them.
    #[must_use]
    pub fn system() -> Self {
        let env = |name: &str, default: &str| {
            std::env::var(name)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        Self {
            program: PathBuf::from(crate::core::sinden::MISTER_PROGRAM),
            lock_url: env(LOCK_ENV, LOCK_URL),
            releases_url: env(RELEASES_ENV, RELEASES_URL),
        }
    }
}

/// What the step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverUpdate {
    /// The installed program is `driver.lock`'s version.
    UpToDate(String),
    /// A new program is in place: its version, and the previous one's.
    Installed {
        version: String,
        previous: Option<String>,
    },
}

/// The release `driver.lock` names for [`TARGET`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lock {
    pub version: String,
    pub tag: String,
    pub file: String,
    /// Lowercase hex.
    pub sha256: String,
}

/// Reads `driver.lock` for `target`.
///
/// # Errors
///
/// The lock is not JSON, misses a field or the target, names a file or
/// tag that is not a plain name, or gives a SHA-256 that is not 64 hex
/// digits.
pub fn parse_lock(bytes: &[u8], target: &str) -> Result<Lock, String> {
    let root = json::parse(bytes).map_err(|e| format!("driver.lock: {e}"))?;
    let text = |v: Option<&Json>, what: &str| {
        v.and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("driver.lock: no {what}"))
    };
    let asset = root
        .get("assets")
        .and_then(|a| a.get(target))
        .ok_or_else(|| format!("driver.lock: no {target} binary"))?;
    let lock = Lock {
        version: text(root.get("version"), "version")?,
        tag: text(root.get("tag"), "tag")?,
        file: text(asset.get("file"), "file")?,
        sha256: text(asset.get("sha256"), "sha256")?.to_ascii_lowercase(),
    };
    // names, not paths: they end up in a URL and next to the program
    let plain = |s: &str| {
        !s.contains(['/', '\\']) && s != "." && s != ".." && !s.chars().any(char::is_control)
    };
    if !plain(&lock.tag) || !plain(&lock.file) {
        return Err("driver.lock: a tag or file name is not a plain name".to_owned());
    }
    if lock.sha256.len() != 64 || !lock.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("driver.lock: bad sha256".to_owned());
    }
    Ok(lock)
}

/// A local file named by a `file://` URL is read as a path (the fetcher
/// opens any URL not starting with `http` as a file).
fn source(url: &str) -> &str {
    url.strip_prefix("file://").unwrap_or(url)
}

/// What `program --version` prints: `sinden-driver X.Y.Z` (`None`: it did
/// not run or printed something else).
#[must_use]
pub fn run_version(program: &Path) -> Option<String> {
    // a file just written may still be open in a child forked meanwhile
    // (until its exec): ETXTBSY, retried a moment
    for _ in 0..20 {
        match std::process::Command::new(program)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut words = text.lines().next()?.split_whitespace();
                return match (words.next(), words.next()) {
                    (Some("sinden-driver"), Some(version)) => Some(version.to_owned()),
                    _ => None,
                };
            }
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // a failure, or it did not run
            _ => return None,
        }
    }
    None
}

/// Installs or updates the program (see the module documentation).
/// `version_of` runs a program's `--version` ([`run_version`]).
///
/// # Errors
///
/// Why nothing was installed (the lock, the download, its SHA-256, the
/// new program not running, the rename), the previous program kept.
pub fn update(
    setup: &DriverSetup,
    fetcher: &dyn Fetcher,
    version_of: &dyn Fn(&Path) -> Option<String>,
    cancel: &AtomicBool,
) -> Result<DriverUpdate, String> {
    let (bytes, _) = fetch::fetch_to_memory(fetcher, source(&setup.lock_url), cancel)
        .map_err(|e| format!("driver.lock: {e}"))?;
    let lock = parse_lock(&bytes, TARGET)?;
    let previous = setup
        .program
        .is_file()
        .then(|| version_of(&setup.program))
        .flatten();
    if previous.as_deref() == Some(lock.version.as_str()) {
        return Ok(DriverUpdate::UpToDate(lock.version));
    }
    let url = format!(
        "{}/{}/{}",
        setup.releases_url.trim_end_matches('/'),
        lock.tag,
        lock.file
    );
    let new = setup.program.with_file_name("sinden-driver.new");
    let result = (|| {
        download(fetcher, source(&url), &new, &lock.sha256, cancel)?;
        let ran = version_of(&new);
        if ran.as_deref() != Some(lock.version.as_str()) {
            return Err(format!(
                "the new Sinden driver does not run (--version: {})",
                ran.as_deref().unwrap_or("nothing")
            ));
        }
        std::fs::rename(&new, &setup.program)
            .map_err(|e| format!("{}: {e}", setup.program.display()))?;
        if let Some(dir) = setup.program.parent()
            && let Ok(d) = std::fs::File::open(dir)
        {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    Ok(DriverUpdate::Installed {
        version: lock.version,
        previous,
    })
}

/// The step for a program that is missing: its version, or why not.
///
/// # Errors
///
/// What [`update`] reports.
pub fn install_now(
    setup: &DriverSetup,
    fetcher: &dyn Fetcher,
    version_of: &dyn Fn(&Path) -> Option<String>,
) -> Result<String, String> {
    let cancel = AtomicBool::new(false);
    match update(setup, fetcher, version_of, &cancel)? {
        DriverUpdate::UpToDate(version) | DriverUpdate::Installed { version, .. } => Ok(version),
    }
}

/// The fetcher of the real places: `downloader.ini`'s timeout and proxy
/// when it has them (the defaults otherwise).
fn system_fetcher() -> Result<fetch::NetFetcher, String> {
    let ini = super::Setup::system().ini;
    let (timeout, proxy) = super::config::read(&ini, crate::app::mister::paths::MEDIA_FAT)
        .map_or((180, String::new()), |c| {
            (c.downloader_timeout, c.http_proxy)
        });
    fetch::NetFetcher::new(timeout, &proxy).map_err(|e| e.to_string())
}

/// `core::sinden`'s installer (MiSTer mode, [`crate::core::sinden::set_installer`]):
/// downloads the program when `program` is the MiSTer's, on the shared
/// background worker, then calls `done` there. `false` for another
/// program (one the user chose: never overwritten); nothing is started.
#[must_use]
pub fn install_on_plug(
    program: &Path,
    done: Box<dyn FnOnce(Result<String, String>) + Send>,
) -> bool {
    if program != Path::new(crate::core::sinden::MISTER_PROGRAM) {
        return false;
    }
    let setup = DriverSetup::system();
    crate::app::guis::gui_loading::run_in_background(move || {
        let result =
            system_fetcher().and_then(|fetcher| install_now(&setup, &fetcher, &run_version));
        done(result);
    });
    true
}

/// Downloads `url` to `dest` (mode 0755), at most [`MAX_SIZE`] bytes,
/// checking its SHA-256.
fn download(
    fetcher: &dyn Fetcher,
    url: &str,
    dest: &Path,
    sha256: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let fail = |e: io::Error| format!("{url}: {e}");
    let mut reader = fetcher.open(url).map_err(fail)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    let mut file = fetch::create_new_file(dest).map_err(fail)?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; fetch::CHUNK];
    let mut size = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_owned());
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(fail(e)),
        };
        size += n as u64;
        if size > MAX_SIZE {
            return Err(format!("{url}: more than {MAX_SIZE} bytes"));
        }
        ctx.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(fail)?;
    }
    file.set_permissions(std::fs::Permissions::from_mode(0o755))
        .map_err(fail)?;
    file.sync_all().map_err(fail)?;
    drop(file);
    let got = hex(ctx.finish().as_ref());
    if got != sha256 {
        return Err(format!("Bad hash on {url} ({sha256} != {got})"));
    }
    Ok(())
}

/// `bytes` in lowercase hex.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(2 * bytes.len());
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The SHA-256 of `bytes`, in lowercase hex (tests).
#[cfg(test)]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mister::system::update::fetch::tests::MemFetcher;

    const LOCK: &str = "https://lock/driver.lock";

    fn sha(bytes: &[u8]) -> String {
        sha256_hex(bytes)
    }

    fn lock_json(version: &str, file: &str, sha256: &str) -> String {
        format!(
            r#"{{"version":"{version}","tag":"driver-v{version}","assets":{{"armv7-unknown-linux-musleabihf":{{"file":"x","sha256":"{}"}},"{TARGET}":{{"file":"{file}","sha256":"{sha256}"}}}}}}"#,
            "0".repeat(64)
        )
    }

    /// The fake programs' `--version`: their content, `sinden-driver X`.
    fn version_of(path: &Path) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        text.strip_prefix("sinden-driver ")
            .map(|v| v.trim().to_owned())
    }

    fn setup(dir: &Path) -> DriverSetup {
        DriverSetup {
            program: dir.join("misterstation/sinden-driver"),
            lock_url: LOCK.to_owned(),
            releases_url: "https://rel/download/".to_owned(),
        }
    }

    fn serve(f: &MemFetcher, version: &str, program: &[u8], sha256: Option<&str>) {
        let file = format!("sinden-driver-{version}-{TARGET}");
        let sha256 = sha256.map_or_else(|| sha(program), str::to_owned);
        f.add(LOCK, lock_json(version, &file, &sha256).as_bytes());
        f.add(
            &format!("https://rel/download/driver-v{version}/{file}"),
            program,
        );
    }

    #[test]
    fn the_lock_names_the_mister_s_binary() {
        let lock = parse_lock(lock_json("1.2.3", "f", &"A".repeat(64)).as_bytes(), TARGET).unwrap();
        assert_eq!(
            lock,
            Lock {
                version: "1.2.3".into(),
                tag: "driver-v1.2.3".into(),
                file: "f".into(),
                sha256: "a".repeat(64),
            }
        );
        assert!(parse_lock(b"{}", TARGET).is_err());
        assert!(parse_lock(lock_json("1", "../x", &"a".repeat(64)).as_bytes(), TARGET).is_err());
        assert!(parse_lock(lock_json("1", "f", "abc").as_bytes(), TARGET).is_err());
        assert!(parse_lock(lock_json("1", "f", &"a".repeat(64)).as_bytes(), "other").is_err());
    }

    #[test]
    fn the_driver_is_installed_then_updated_then_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let setup = setup(dir.path());
        let cancel = AtomicBool::new(false);
        let f = MemFetcher::default();
        // first install
        serve(&f, "0.2.0", b"sinden-driver 0.2.0\n", None);
        assert_eq!(
            update(&setup, &f, &version_of, &cancel),
            Ok(DriverUpdate::Installed {
                version: "0.2.0".into(),
                previous: None
            })
        );
        assert_eq!(version_of(&setup.program).as_deref(), Some("0.2.0"));
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&setup.program)
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }
        assert!(!setup.program.with_file_name("sinden-driver.new").exists());
        // the same version: nothing downloaded
        let before = f.requests.lock().unwrap().len();
        assert_eq!(
            update(&setup, &f, &version_of, &cancel),
            Ok(DriverUpdate::UpToDate("0.2.0".into()))
        );
        assert_eq!(f.requests.lock().unwrap().len(), before + 1);
        // a new release
        serve(&f, "0.3.0", b"sinden-driver 0.3.0\n", None);
        assert_eq!(
            update(&setup, &f, &version_of, &cancel),
            Ok(DriverUpdate::Installed {
                version: "0.3.0".into(),
                previous: Some("0.2.0".into())
            })
        );
        assert_eq!(version_of(&setup.program).as_deref(), Some("0.3.0"));
    }

    #[test]
    fn a_bad_download_keeps_the_previous_driver() {
        let dir = tempfile::tempdir().unwrap();
        let setup = setup(dir.path());
        let cancel = AtomicBool::new(false);
        let f = MemFetcher::default();
        serve(&f, "0.2.0", b"sinden-driver 0.2.0\n", None);
        update(&setup, &f, &version_of, &cancel).unwrap();
        let new = setup.program.with_file_name("sinden-driver.new");
        // wrong hash
        serve(&f, "0.3.0", b"sinden-driver 0.3.0\n", Some(&"0".repeat(64)));
        let e = update(&setup, &f, &version_of, &cancel).unwrap_err();
        assert!(e.contains("Bad hash"), "{e}");
        assert_eq!(version_of(&setup.program).as_deref(), Some("0.2.0"));
        assert!(!new.exists());
        // a program that does not run (or is another version)
        serve(&f, "0.3.0", b"garbage", None);
        let e = update(&setup, &f, &version_of, &cancel).unwrap_err();
        assert!(e.contains("does not run"), "{e}");
        assert_eq!(version_of(&setup.program).as_deref(), Some("0.2.0"));
        assert!(!new.exists());
        // no lock
        let empty = MemFetcher::default();
        assert!(update(&setup, &empty, &version_of, &cancel).is_err());
        assert_eq!(version_of(&setup.program).as_deref(), Some("0.2.0"));
    }

    #[test]
    fn local_files_stand_for_sinden_ui() {
        // a local copy of sinden-ui (a release not published yet): the
        // lock and the release from a folder (`file://` or a plain path),
        // a real program run
        let dir = tempfile::tempdir().unwrap();
        let rel = dir.path().join("releases/driver-v9.9.9");
        std::fs::create_dir_all(&rel).unwrap();
        let script = b"#!/bin/sh\necho sinden-driver 9.9.9\n";
        let file = format!("sinden-driver-9.9.9-{TARGET}");
        std::fs::write(rel.join(&file), script).unwrap();
        let lock = dir.path().join("driver.lock");
        std::fs::write(&lock, lock_json("9.9.9", &file, &sha(script))).unwrap();
        let setup = DriverSetup {
            program: dir.path().join("fat/misterstation/sinden-driver"),
            lock_url: format!("file://{}", lock.display()),
            releases_url: dir.path().join("releases").display().to_string(),
        };
        let fetcher = fetch::NetFetcher::new(60, "").unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            update(&setup, &fetcher, &run_version, &cancel),
            Ok(DriverUpdate::Installed {
                version: "9.9.9".into(),
                previous: None
            })
        );
        assert_eq!(run_version(&setup.program).as_deref(), Some("9.9.9"));
        assert_eq!(
            update(&setup, &fetcher, &run_version, &cancel),
            Ok(DriverUpdate::UpToDate("9.9.9".into()))
        );
    }
    /// A local copy of sinden-ui under `dir` serving `script` as the
    /// release `9.9.9`, whose lock says `lock_sha`; the setup using it.
    fn local_release(dir: &Path, script: &[u8], lock_sha: Option<&str>) -> DriverSetup {
        let rel = dir.join("releases/driver-v9.9.9");
        std::fs::create_dir_all(&rel).unwrap();
        let file = format!("sinden-driver-9.9.9-{TARGET}");
        std::fs::write(rel.join(&file), script).unwrap();
        let lock = dir.join("driver.lock");
        let sha256 = lock_sha.map_or_else(|| sha(script), str::to_owned);
        std::fs::write(&lock, lock_json("9.9.9", &file, &sha256)).unwrap();
        DriverSetup {
            program: dir.join("fat/misterstation/sinden-driver"),
            lock_url: format!("file://{}", lock.display()),
            releases_url: format!("file://{}", dir.join("releases").display()),
        }
    }

    #[test]
    fn a_missing_program_is_downloaded_on_a_plug() {
        let dir = tempfile::tempdir().unwrap();
        let setup = local_release(dir.path(), b"#!/bin/sh\necho sinden-driver 9.9.9\n", None);
        let fetcher = fetch::NetFetcher::new(60, "").unwrap();
        assert!(!setup.program.exists());
        assert_eq!(
            install_now(&setup, &fetcher, &run_version),
            Ok("9.9.9".to_owned())
        );
        assert_eq!(run_version(&setup.program).as_deref(), Some("9.9.9"));
    }

    #[test]
    fn a_download_that_fails_leaves_no_program() {
        let fetcher = fetch::NetFetcher::new(60, "").unwrap();
        // a bad hash
        let dir = tempfile::tempdir().unwrap();
        let setup = local_release(
            dir.path(),
            b"#!/bin/sh\necho sinden-driver 9.9.9\n",
            Some(&"0".repeat(64)),
        );
        let e = install_now(&setup, &fetcher, &run_version).unwrap_err();
        assert!(e.contains("Bad hash"), "{e}");
        assert!(!setup.program.exists());
        assert!(!setup.program.with_file_name("sinden-driver.new").exists());
        // no network: nothing listens at the address, the connection is
        // refused at once (no address and no route end as fast)
        let offline = DriverSetup {
            program: dir.path().join("offline/sinden-driver"),
            lock_url: "http://127.0.0.1:9/driver.lock".to_owned(),
            releases_url: "http://127.0.0.1:9/releases".to_owned(),
        };
        let start = std::time::Instant::now();
        let e = install_now(&offline, &fetcher, &run_version).unwrap_err();
        assert!(e.contains("driver.lock"), "{e}");
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        assert!(!offline.program.exists());
    }

    #[test]
    fn only_the_mister_s_program_is_installed_on_a_plug() {
        // a program the user chose is never written over
        assert!(!install_on_plug(
            Path::new("/opt/sinden-driver"),
            Box::new(|_| panic!("not started"))
        ));
    }
}
