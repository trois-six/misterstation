//! MiSTerStation's own release, for the automatic check for updates:
//! the latest release of MiSTerStation's repository (GitHub's API, the
//! release workflow's `v*` tags) compared with the running version.
//!
//! Only checked, never downloaded: the notice names the version, the user
//! installs its tarball (`docs/MISTER.md`, "Installation").
//!
//! `MISTERSTATION_RELEASES_URL` replaces the address: another server, a
//! file on the SD card or a USB drive (a path or `file://`), holding the
//! same JSON (`{"tag_name": "v0.2.0"}`). GitHub's latest release leaves
//! out drafts and pre-releases.

use std::io::{self, Read};
use std::time::Duration;

use crate::app::scrapers::rapid_json::Document;

/// GitHub's latest release of MiSTerStation.
pub const LATEST_URL: &str = "https://api.github.com/repos/trois-six/misterstation/releases/latest";

/// The variable that replaces [`LATEST_URL`].
pub const URL_VAR: &str = "MISTERSTATION_RELEASES_URL";

/// The most read of an answer (GitHub's is about 5 KB with the release
/// notes; more is not a release description).
pub const MAX_SIZE: u64 = 256 * 1024;

/// The address to ask: [`URL_VAR`], else [`LATEST_URL`].
#[must_use]
pub fn url() -> String {
    std::env::var(URL_VAR)
        .ok()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| LATEST_URL.to_owned())
}

/// The notice's text for MiSTerStation `version`.
#[must_use]
pub fn notice_text(version: &str) -> String {
    format!("MISTERSTATION {version}")
}

/// The release's tag (`tag_name`), `None` when the answer has none.
#[must_use]
pub fn latest_tag(body: &[u8]) -> Option<String> {
    let doc = Document::parse(body);
    if doc.has_parse_error() {
        return None;
    }
    doc.root()
        .string_member("tag_name")
        .filter(|t| !t.is_empty())
}

/// The numbers of a version (`v0.2.0`, `0.2.0-rc1`: `[0, 2, 0]`), `None`
/// when it does not start with one.
pub fn numbers(version: &str) -> Option<Vec<u64>> {
    let v = version.strip_prefix(['v', 'V']).unwrap_or(version);
    let end = v
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(v.len());
    let parts: Vec<u64> = v[..end]
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    (!parts.is_empty()).then_some(parts)
}

/// Whether `available` is a later version than `current` (missing numbers
/// count as 0; a version that cannot be read is never later).
pub fn is_newer(available: &str, current: &str) -> bool {
    let (Some(a), Some(c)) = (numbers(available), numbers(current)) else {
        return false;
    };
    let len = a.len().max(c.len());
    let at = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..len)
        .map(|i| at(&a, i).cmp(&at(&c, i)))
        .find(|o| o.is_ne())
        .is_some_and(std::cmp::Ordering::is_gt)
}

/// Asks `url` with `fetch`: the later version (without its `v`) when there
/// is one, `None` when `current` is the latest.
///
/// # Errors
///
/// The transfer's, or an answer without a tag.
pub fn check(
    fetch: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    url: &str,
    current: &str,
) -> Result<Option<String>, String> {
    check_answer(fetch, url, current).map(|(newer, _)| newer)
}

/// [`check`], with the release's description as it came (the MiSTer
/// check reads its assets: a newer systems catalogue, with no other
/// request).
///
/// # Errors
///
/// See [`check`].
pub fn check_answer(
    fetch: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    url: &str,
    current: &str,
) -> Result<(Option<String>, Vec<u8>), String> {
    let body = fetch(url).map_err(|e| format!("{url}: {e}"))?;
    let tag = latest_tag(&body).ok_or_else(|| format!("{url}: no release tag"))?;
    let version = tag.strip_prefix(['v', 'V']).unwrap_or(&tag);
    let newer = is_newer(version, current).then(|| version.to_owned());
    Ok((newer, body))
}

/// Reads `url`: HTTP(S) (15 s to connect, 60 s at most, any status but
/// 200 an error), else a local file (a path or `file://`), at most
/// [`MAX_SIZE`] bytes.
///
/// # Errors
///
/// The transfer's, or a status but 200.
pub fn fetch(url: &str) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    if !url.starts_with("http") {
        let path = url.strip_prefix("file://").unwrap_or(url);
        std::fs::File::open(path)?
            .take(MAX_SIZE)
            .read_to_end(&mut body)?;
        return Ok(body);
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_mins(1)))
        .build()
        .into();
    let response = agent
        .get(url)
        // GitHub's API refuses a request without one
        .header(
            "User-Agent",
            concat!("MiSTerStation/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(io::Error::other(format!("HTTP {status}")));
    }
    response
        .into_body()
        .into_reader()
        .take(MAX_SIZE)
        .read_to_end(&mut body)?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_their_numbers() {
        assert_eq!(numbers("v0.2.0"), Some(vec![0, 2, 0]));
        assert_eq!(numbers("1.10-rc1"), Some(vec![1, 10]));
        assert_eq!(numbers("latest"), None);
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v1.10.0", "1.9.3"));
        assert!(is_newer("0.1.1", "0.1"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        // a development build ahead of the release is not told to go back
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("nightly", "0.1.0"));
    }

    #[test]
    fn the_latest_tag_is_read() {
        assert_eq!(
            latest_tag(br#"{"url":"x","tag_name":"v0.2.0","draft":false}"#),
            Some("v0.2.0".to_owned())
        );
        assert_eq!(latest_tag(br#"{"message":"Not Found"}"#), None);
        assert_eq!(latest_tag(b"<html>"), None);
    }

    #[test]
    fn a_later_release_is_reported_from_a_local_file() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("latest.json");
        std::fs::write(&file, br#"{"tag_name":"v0.3.1"}"#).unwrap();
        let path = file.to_string_lossy().into_owned();
        assert_eq!(check(&fetch, &path, "0.2.0"), Ok(Some("0.3.1".to_owned())));
        assert_eq!(check(&fetch, &format!("file://{path}"), "0.3.1"), Ok(None));
        // the answer comes with it
        assert_eq!(
            check_answer(&fetch, &path, "0.3.1"),
            Ok((None, br#"{"tag_name":"v0.3.1"}"#.to_vec()))
        );
        let missing = t.path().join("none.json").to_string_lossy().into_owned();
        assert!(check(&fetch, &missing, "0.2.0").is_err());
    }

    #[test]
    fn a_refused_connection_fails_fast() {
        let (_listener, port) = crate::test_support::refused_port();
        let started = std::time::Instant::now();
        let url = format!("http://127.0.0.1:{port}/latest");
        assert!(check(&fetch, &url, "0.1.0").is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
