//! Transfers: databases and summaries to memory, files and archives to
//! disk, with MD5 and size verified.
//!
//! * HTTP(S) goes through `ureq` with rustls and the bundled Mozilla roots
//!   (already linked for the scrapers), with Downloader's timeouts (15 s
//!   to connect, `downloader_timeout` per read, 60 s at least) and its
//!   `http_proxy` option; any status but 200 is an error.
//! * A source that does not start with `http` is a local file (Downloader
//!   copies those: a `db_url` may be a path on the card).
//! * Downloads stream in 64 KiB chunks to a temporary path, the MD5
//!   computed on the way; the file is `fsync`ed, then checked (size and
//!   hash) before the caller renames it into place. A mismatch deletes it.
//! * Every chunk checks the cancel flag, so a cancelled update stops
//!   within one read.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::core::utils::redact;

/// Read buffer of a transfer.
pub const CHUNK: usize = 64 * 1024;

/// Opens a source for reading.
pub trait Fetcher: Send + Sync {
    /// A source the user chose (a `db_url`): any host, or a local file.
    fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>>;

    /// A source a database gave (its files, archives and summaries, the
    /// Linux release), checked by [`super::db::is_url_valid`]: only
    /// public addresses ([`NetFetcher`]).
    fn open_public(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
        self.open(url)
    }
}

/// A transfer error.
#[derive(Debug)]
pub enum FetchError {
    Io(io::Error),
    /// Wrong MD5 or size.
    Validation(String),
    Cancelled,
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Io(e) => write!(f, "{e}"),
            FetchError::Validation(s) => f.write_str(s),
            FetchError::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for FetchError {}

impl From<io::Error> for FetchError {
    fn from(e: io::Error) -> Self {
        FetchError::Io(e)
    }
}

/// HTTP(S) and local files.
pub struct NetFetcher {
    agent: ureq::Agent,
    /// The same, connecting to public addresses only
    /// ([`PublicResolver`]).
    public: ureq::Agent,
}

impl NetFetcher {
    /// `timeout`: Downloader's `downloader_timeout` (seconds, at least
    /// 60); `proxy`: its `http_proxy` (empty for none, the environment's
    /// `HTTP_PROXY`/`HTTPS_PROXY` then apply).
    pub fn new(timeout: i64, proxy: &str) -> io::Result<Self> {
        let read_timeout = Duration::from_secs(timeout.max(60) as u64);
        let proxy = if proxy.is_empty() {
            ureq::Proxy::try_from_env()
        } else {
            Some(
                ureq::Proxy::new(proxy)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?,
            )
        };
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(read_timeout))
            .proxy(proxy)
            .build();
        let public = ureq::Agent::with_parts(
            config.clone(),
            ureq::unversioned::transport::DefaultConnector::default(),
            PublicResolver::default(),
        );
        Ok(Self {
            agent: config.into(),
            public,
        })
    }
}

/// `GET url` with `agent`; any status but 200 is an error.
fn get(agent: &ureq::Agent, url: &str) -> io::Result<Box<dyn Read + 'static>> {
    let response = agent
        .get(url)
        .call()
        .map_err(|e| io::Error::other(format!("{}: {e}", redact::url(url))))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(io::Error::other(format!(
            "Bad http status! {}: {status}",
            redact::url(url)
        )));
    }
    Ok(Box::new(response.into_body().into_reader()))
}

impl Fetcher for NetFetcher {
    fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
        if !url.starts_with("http") {
            return Ok(Box::new(File::open(url)?));
        }
        get(&self.agent, url)
    }

    fn open_public(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
        if !super::db::is_url_valid(url) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{}: not a public http(s) URL", redact::url(url)),
            ));
        }
        get(&self.public, url)
    }
}

/// ureq's resolver, keeping the public addresses only
/// ([`super::db::is_public_ip`]).
///
/// [`super::db::is_url_valid`] only sees a URL's text: a name resolving to
/// a LAN address (a public name pointed at one, or DNS rebinding) and a
/// redirect to one got past it, so a database could have the board send
/// blind GETs to its LAN. The resolver sees every address ureq connects
/// to, redirects included. Through an HTTP proxy, the proxy resolves the
/// names (ureq asks this resolver for the proxy's own address only, which
/// the user chose and may be on the LAN): the destinations are not checked
/// then.
///
/// `ureq::unversioned` is outside ureq's semver promise: a ureq update may
/// need this adapted (the build fails, nothing silently changes).
#[derive(Debug, Default)]
struct PublicResolver(ureq::unversioned::resolver::DefaultResolver);

impl ureq::unversioned::resolver::Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.0.resolve(uri, config, timeout)?;
        if config.proxy().is_some_and(|p| p.uri() == uri) {
            return Ok(addrs);
        }
        let mut public = self.empty();
        for a in addrs.iter().filter(|a| super::db::is_public_ip(a.ip())) {
            public.push(*a);
        }
        if public.is_empty() {
            return Err(ureq::Error::Io(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{}: not a public address", uri.host().unwrap_or_default()),
            )));
        }
        Ok(public)
    }
}

/// What a transfer produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transferred {
    pub md5: String,
    pub size: u64,
}

/// The most a database or summary transfer, and the JSON a zipped one
/// inflates to, may take in memory (Distribution's `db.json` is about
/// 10 MB).
pub const MAX_IN_MEMORY: u64 = 64 * 1024 * 1024;

/// Copies `reader` to `sink`, computing the MD5; fails once more than
/// `limit` bytes came (the read stops there).
fn copy_hashed(
    mut reader: impl Read,
    mut sink: impl FnMut(&[u8]) -> io::Result<()>,
    limit: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Transferred, FetchError> {
    let mut ctx = md5::Context::new();
    let mut buf = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(FetchError::Cancelled);
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        if size.saturating_add(n as u64) > limit {
            return Err(FetchError::Validation(format!(
                "Size mismatch! more than {limit} bytes"
            )));
        }
        ctx.consume(&buf[..n]);
        sink(&buf[..n])?;
        size += n as u64;
        progress(n as u64);
    }
    Ok(Transferred {
        md5: format!("{:x}", ctx.finalize()),
        size,
    })
}

/// Reads a whole source into memory (databases, summaries), with its MD5
/// and size (Downloader's database fingerprint is those of the
/// transfer).
///
/// Downloader bug fixed: the transfer was unbounded, so an endless or
/// huge answer exhausted the memory Main_MiSTer shares (the OOM killer
/// may pick Main). It fails past [`MAX_IN_MEMORY`].
pub fn fetch_to_memory(
    fetcher: &dyn Fetcher,
    url: &str,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Transferred), FetchError> {
    let reader = fetcher.open(url)?;
    read_to_memory(reader, cancel, MAX_IN_MEMORY)
}

/// [`fetch_to_memory`] for a source a database gave (its summaries):
/// [`Fetcher::open_public`].
pub fn fetch_public_to_memory(
    fetcher: &dyn Fetcher,
    url: &str,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Transferred), FetchError> {
    let reader = fetcher.open_public(url)?;
    read_to_memory(reader, cancel, MAX_IN_MEMORY)
}

/// [`fetch_to_memory`] failing past `max` bytes (a source the user chose:
/// [`Fetcher::open`]).
///
/// # Errors
///
/// The transfer's, cancelled, or more than `max` bytes.
pub fn fetch_to_memory_max(
    fetcher: &dyn Fetcher,
    url: &str,
    cancel: &AtomicBool,
    max: u64,
) -> Result<(Vec<u8>, Transferred), FetchError> {
    read_to_memory(fetcher.open(url)?, cancel, max)
}

fn read_to_memory(
    reader: Box<dyn Read + '_>,
    cancel: &AtomicBool,
    max: u64,
) -> Result<(Vec<u8>, Transferred), FetchError> {
    let mut data = Vec::new();
    let t = copy_hashed(
        reader,
        |b| {
            data.extend_from_slice(b);
            Ok(())
        },
        max,
        cancel,
        &mut |_| {},
    )?;
    Ok((data, t))
}

/// Downloads `url` to `dest` (created or truncated), `fsync`ed, then
/// checks the expected MD5 and size; on any error `dest` is removed.
/// `url` comes from a database ([`Fetcher::open_public`]).
pub fn download_to(
    fetcher: &dyn Fetcher,
    url: &str,
    dest: &Path,
    expected_md5: Option<&str>,
    expected_size: Option<u64>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Transferred, FetchError> {
    let result = (|| {
        let reader = fetcher.open_public(url)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = create_new_file(dest)?;
        // Downloader bug fixed: the size was only compared at the end, so
        // an endless answer filled `/tmp` (RAM) or the card first; the
        // transfer now stops past the declared size
        let limit = expected_size.unwrap_or(u64::MAX);
        let t = copy_hashed(reader, |b| file.write_all(b), limit, cancel, progress).map_err(
            |e| match e {
                FetchError::Validation(_) => {
                    FetchError::Validation(format!("Size mismatch! {url}: more than {limit} bytes"))
                }
                e => e,
            },
        )?;
        file.sync_all()?;
        if let Some(size) = expected_size
            && size != t.size
        {
            return Err(FetchError::Validation(format!(
                "Size mismatch! {url}: calculated size {} != {size}",
                t.size
            )));
        }
        if let Some(md5) = expected_md5
            && !md5.eq_ignore_ascii_case(&t.md5)
        {
            return Err(FetchError::Validation(format!(
                "Bad hash on {url} ({md5} != {})",
                t.md5
            )));
        }
        Ok(t)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

/// Creates `path` as a new file, removing what was there first.
///
/// Downloader bug fixed: temporary and backup files were opened with
/// `O_TRUNC` through any symlink at their path, so a USB stick or share
/// with `game.nes._downloader_in_progress` linking to `linux/zImage_dtb`
/// had the kernel truncated. A link is removed instead of followed, and
/// `O_EXCL` never opens an existing file (nor a link put back since).
pub fn create_new_file(path: &Path) -> io::Result<File> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// MD5 of a file (hex), `None` when it cannot be read.
pub fn md5_file(path: &Path) -> Option<String> {
    crate::app::hasher::md5_of(File::open(path).ok()?).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Serves URLs from memory, counting requests.
    #[derive(Default)]
    pub(crate) struct MemFetcher {
        pub files: Mutex<HashMap<String, Vec<u8>>>,
        pub requests: Mutex<Vec<String>>,
    }

    impl MemFetcher {
        pub(crate) fn add(&self, url: &str, data: &[u8]) {
            self.files
                .lock()
                .unwrap()
                .insert(url.to_owned(), data.to_vec());
        }
    }

    impl Fetcher for MemFetcher {
        fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
            self.requests.lock().unwrap().push(url.to_owned());
            match self.files.lock().unwrap().get(url) {
                Some(d) => Ok(Box::new(io::Cursor::new(d.clone()))),
                None => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("404 {url}"),
                )),
            }
        }
    }

    #[test]
    fn downloads_verify_hash_and_size() {
        let t = tempfile::tempdir().unwrap();
        let f = MemFetcher::default();
        f.add("https://x/a", b"hello");
        let cancel = AtomicBool::new(false);
        let dest = t.path().join("d/a.tmp");
        let md5 = format!("{:x}", md5::compute(b"hello"));
        let mut total = 0;
        let r = download_to(
            &f,
            "https://x/a",
            &dest,
            Some(&md5),
            Some(5),
            &cancel,
            &mut |n| total += n,
        )
        .unwrap();
        assert_eq!(r.size, 5);
        assert_eq!(total, 5);
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello");
        assert_eq!(md5_file(&dest).unwrap(), md5);
        assert!(matches!(
            download_to(
                &f,
                "https://x/a",
                &dest,
                Some("00"),
                None,
                &cancel,
                &mut |_| {}
            ),
            Err(FetchError::Validation(_))
        ));
        assert!(!dest.exists());
        assert!(matches!(
            download_to(
                &f,
                "https://x/a",
                &dest,
                None,
                Some(4),
                &cancel,
                &mut |_| {}
            ),
            Err(FetchError::Validation(_))
        ));
        assert!(
            download_to(
                &f,
                "https://x/missing",
                &dest,
                None,
                None,
                &cancel,
                &mut |_| {}
            )
            .is_err()
        );
        cancel.store(true, Ordering::Relaxed);
        assert!(matches!(
            download_to(&f, "https://x/a", &dest, None, None, &cancel, &mut |_| {}),
            Err(FetchError::Cancelled)
        ));
    }

    /// Answers every URL with an endless body.
    struct Endless;

    impl Fetcher for Endless {
        fn open(&self, _: &str) -> io::Result<Box<dyn Read + '_>> {
            Ok(Box::new(io::repeat(b'x')))
        }
    }

    #[test]
    fn transfers_stop_past_their_size() {
        let t = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let dest = t.path().join("a.zip");
        let r = download_to(
            &Endless,
            "https://x/a",
            &dest,
            None,
            Some(1000),
            &cancel,
            &mut |_| {},
        );
        assert!(matches!(r, Err(FetchError::Validation(_))), "{r:?}");
        assert!(!dest.exists());
        let r = fetch_to_memory_max(&Endless, "https://x/db.json", &cancel, 100_000);
        assert!(matches!(r, Err(FetchError::Validation(_))), "{r:?}");
        // exactly the limit is fine
        let f = MemFetcher::default();
        f.add("https://x/b", &[1u8; 100]);
        assert_eq!(
            fetch_to_memory_max(&f, "https://x/b", &cancel, 100)
                .unwrap()
                .1
                .size,
            100
        );
    }

    #[test]
    fn downloads_replace_a_symlink_instead_of_following_it() {
        let t = tempfile::tempdir().unwrap();
        let kernel = t.path().join("zImage_dtb");
        std::fs::write(&kernel, b"kernel").unwrap();
        let dest = t.path().join("game.nes._downloader_in_progress");
        std::os::unix::fs::symlink(&kernel, &dest).unwrap();
        let f = MemFetcher::default();
        f.add("https://x/a", b"rom");
        let cancel = AtomicBool::new(false);
        // a failed download (wrong hash) neither
        assert!(
            download_to(
                &f,
                "https://x/a",
                &dest,
                Some("00"),
                None,
                &cancel,
                &mut |_| {}
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&kernel).unwrap(), b"kernel");
        std::os::unix::fs::symlink(&kernel, &dest).unwrap();
        download_to(
            &f,
            "https://x/a",
            &dest,
            None,
            Some(3),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(&kernel).unwrap(), b"kernel");
        assert!(std::fs::symlink_metadata(&dest).unwrap().is_file());
        assert_eq!(std::fs::read(&dest).unwrap(), b"rom");
    }

    #[test]
    fn database_sources_reach_public_addresses_only() {
        use ureq::unversioned::resolver::Resolver;
        use ureq::unversioned::transport::NextTimeout;
        // SEC-10: what a name resolves to is checked, not its text
        let r = PublicResolver::default();
        let config = ureq::config::Config::default();
        let resolve = |url: &str, config: &ureq::config::Config| {
            r.resolve(&url.parse().unwrap(), config, NextTimeout::default())
        };
        assert!(resolve("http://localhost:8080/x", &config).is_err());
        assert!(resolve("http://127.0.0.1/x", &config).is_err());
        assert!(resolve("http://[::ffff:10.0.0.1]/x", &config).is_err());
        let ok = resolve("http://8.8.8.8/x", &config).unwrap();
        assert_eq!(ok[..], [std::net::SocketAddr::from(([8, 8, 8, 8], 80))]);
        // the proxy the user chose may be on the LAN
        let proxy = ureq::Proxy::new("http://192.168.1.2:3128").unwrap();
        let config = ureq::Agent::config_builder()
            .proxy(Some(proxy.clone()))
            .build();
        assert!(resolve(&proxy.uri().to_string(), &config).is_ok());
        assert!(resolve("http://192.168.1.3:3128", &config).is_err());
        // and the user's own sources go anywhere, local files included
        let f = NetFetcher::new(60, "").unwrap();
        let t = tempfile::tempdir().unwrap();
        let local = t.path().join("db.json");
        std::fs::write(&local, b"{}").unwrap();
        assert!(f.open(local.to_str().unwrap()).is_ok());
        assert!(f.open_public(local.to_str().unwrap()).is_err());
        let e = f.open_public("http://127.0.0.1:9/x").err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn local_paths_are_read_directly() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("db.json");
        std::fs::write(&p, b"{}").unwrap();
        let f = NetFetcher::new(180, "").unwrap();
        let (data, tr) = fetch_to_memory(&f, p.to_str().unwrap(), &AtomicBool::new(false)).unwrap();
        assert_eq!(data, b"{}");
        assert_eq!(tr.size, 2);
        assert!(
            NetFetcher::new(180, "::bad proxy::").is_err()
                || NetFetcher::new(180, "http://proxy:3128").is_ok()
        );
    }
}
