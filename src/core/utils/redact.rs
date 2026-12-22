//! Secrets kept out of logs and error messages (MiSTerStation, not in ES).
//!
//! ES and Batocera log the commands they run and the URLs they fetch as
//! they are; a log that holds a Wi-Fi key, a password or an API key is a
//! bug (users attach `es_log.txt` to their reports). Every log line or
//! error message showing a command argument or a URL that can hold one
//! goes through these.

use std::borrow::Cow;

/// What a secret is replaced with.
pub const REDACTED: &str = "<redacted>";

/// The query keys whose values are secrets: ScreenScraper's user and
/// developer logins (`ssid`, `sspassword`, `devid`, `devpassword`),
/// TheGamesDB's `apikey`, tokens, OAuth secrets and pairing codes, matched without case.
const SECRET_KEYS: &[&str] = &[
    "ssid",
    "sspassword",
    "devid",
    "devpassword",
    "apikey",
    "api_key",
    "token",
    "client_secret",
    "x-plex-token",
    "secret",
    "password",
    // RomM's pairing
    "access_token",
    "raw_token",
    "device_code",
    "code",
];

/// `url` as it may be logged: the user and password of its authority
/// (`scheme://user:pass@host`) and the values of [`SECRET_KEYS`] in its
/// query replaced with [`REDACTED`]. Borrowed when there is nothing to hide.
pub fn url(url: &str) -> Cow<'_, str> {
    let mut out: Option<String> = None;

    // the authority's user information
    if let Some(scheme_end) = url.find("://") {
        let rest = &url[scheme_end + 3..];
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if let Some(at) = rest[..authority_end].rfind('@') {
            let start = scheme_end + 3;
            out = Some(format!("{}{REDACTED}{}", &url[..start], &url[start + at..]));
        }
    }

    let current = out.as_deref().unwrap_or(url);
    let Some(query_start) = current.find('?') else {
        return out.map_or(Cow::Borrowed(url), Cow::Owned);
    };
    let query_end = current[query_start..]
        .find('#')
        .map_or(current.len(), |i| query_start + i);
    let query = &current[query_start + 1..query_end];
    let secret = |pair: &str| {
        let key = pair.split_once('=').map_or(pair, |(k, _)| k);
        pair.contains('=') && SECRET_KEYS.iter().any(|s| s.eq_ignore_ascii_case(key))
    };
    if !query.split('&').any(secret) {
        return out.map_or(Cow::Borrowed(url), Cow::Owned);
    }

    let mut redacted = String::with_capacity(current.len());
    redacted.push_str(&current[..=query_start]);
    for (i, pair) in query.split('&').enumerate() {
        if i > 0 {
            redacted.push('&');
        }
        match pair.split_once('=') {
            Some((key, _)) if secret(pair) => {
                redacted.push_str(key);
                redacted.push('=');
                redacted.push_str(REDACTED);
            }
            _ => redacted.push_str(pair),
        }
    }
    redacted.push_str(&current[query_end..]);
    Cow::Owned(redacted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_without_secrets_are_borrowed() {
        for u in [
            "https://example.com/a/b.png",
            "https://example.com/a?maxwidth=10&x=1#frag",
            "file:///media/usb0/db.json",
            "https://example.com/mail@host",
            "",
        ] {
            assert!(matches!(url(u), Cow::Borrowed(_)), "{u}");
            assert_eq!(url(u), u);
        }
    }

    #[test]
    fn query_secrets_are_redacted() {
        assert_eq!(
            url(
                "https://api.screenscraper.fr/api2/mediaJeu.php?devid=a&devpassword=b&softname=es&ssid=me&sspassword=pw&media=box"
            ),
            "https://api.screenscraper.fr/api2/mediaJeu.php?devid=<redacted>&devpassword=<redacted>&softname=es&ssid=<redacted>&sspassword=<redacted>&media=box"
        );
        assert_eq!(
            url("https://x/?ApiKey=k&token=t&client_secret=s&password=p&api_key=a#f"),
            "https://x/?ApiKey=<redacted>&token=<redacted>&client_secret=<redacted>&password=<redacted>&api_key=<redacted>#f"
        );
        // a key without a value, and empty pairs, are kept
        assert_eq!(
            url("https://x/?token&&ssid="),
            "https://x/?token&&ssid=<redacted>"
        );
    }

    #[test]
    fn user_information_is_redacted() {
        assert_eq!(
            url("https://user:pw@example.com/db.json"),
            "https://<redacted>@example.com/db.json"
        );
        assert_eq!(
            url("ftp://u:p@a@host?ssid=x"),
            "ftp://<redacted>@host?ssid=<redacted>"
        );
    }
}
