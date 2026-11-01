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

/// Read buffer of a transfer.
pub const CHUNK: usize = 64 * 1024;

/// Opens a source for reading.
pub trait Fetcher: Send + Sync {
    fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>>;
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
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(read_timeout))
            .proxy(proxy)
            .build()
            .into();
        Ok(Self { agent })
    }
}

impl Fetcher for NetFetcher {
    fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
        if !url.starts_with("http") {
            return Ok(Box::new(File::open(url)?));
        }
        let response = self
            .agent
            .get(url)
            .call()
            .map_err(|e| io::Error::other(format!("{url}: {e}")))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(io::Error::other(format!(
                "Bad http status! {url}: {status}"
            )));
        }
        Ok(Box::new(response.into_body().into_reader()))
    }
}

/// What a transfer produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transferred {
    pub md5: String,
    pub size: u64,
}

fn copy_hashed(
    mut reader: impl Read,
    mut sink: impl FnMut(&[u8]) -> io::Result<()>,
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
pub fn fetch_to_memory(
    fetcher: &dyn Fetcher,
    url: &str,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Transferred), FetchError> {
    let reader = fetcher.open(url)?;
    let mut data = Vec::new();
    let t = copy_hashed(
        reader,
        |b| {
            data.extend_from_slice(b);
            Ok(())
        },
        cancel,
        &mut |_| {},
    )?;
    Ok((data, t))
}

/// Downloads `url` to `dest` (created or truncated), `fsync`ed, then
/// checks the expected MD5 and size; on any error `dest` is removed.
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
        let reader = fetcher.open(url)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = File::create(dest)?;
        let t = copy_hashed(reader, |b| file.write_all(b), cancel, progress)?;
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

/// MD5 of a file (hex), `None` when it cannot be read.
pub fn md5_file(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut ctx = md5::Context::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => ctx.consume(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    Some(format!("{:x}", ctx.finalize()))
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
