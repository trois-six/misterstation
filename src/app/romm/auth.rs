//! Pairing this device with a RomM server (Batocera's `RommAuth`).
//!
//! * RomM 5 and later: the device asks for a code, the user approves it on
//!   the server's web page (the address or its QR code shown on screen),
//!   and the device, asking every few seconds while that screen is open,
//!   receives its token ([`start`], [`poll`]).
//! * RomM 4: the user creates a pairing code on the server and types it
//!   here ([`exchange_code`]).
//!
//! Only the scopes the platform uses are asked for: no save scope outside
//! Batocera, where saves are not synchronized.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::client::{Client, Error, Json};
use super::config::{self, Config};
use crate::app::services::json;
use crate::app::update_check::PROGRAM_VERSION;
use crate::core::installation;
use crate::core::locale::tr;

/// What a server says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    pub version: String,
    /// RomM 5: the device pairing of [`start`].
    pub device_pairing: bool,
}

/// The major number of a version (`5.5.2`, `v5`), 0 when unreadable (a
/// development build): pairing codes, which every version takes.
fn major(version: &str) -> u32 {
    version
        .trim_start_matches(['v', 'V'])
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Asks the server of `config` who it is; no token is sent.
pub fn probe(config: &Config, cancel: &AtomicBool) -> Result<ServerInfo, Error> {
    let client = Client::new(&config.url, "", config.allow_self_signed);
    let answer = client.get("/api/heartbeat", cancel)?;
    let version = answer.get("SYSTEM").text("VERSION");
    Ok(ServerInfo {
        device_pairing: major(&version) >= 5,
        version,
    })
}

/// A pairing waiting for the user.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    /// The secret half: never shown nor logged.
    device_code: String,
    pub user_code: String,
    /// The page to open, where the code is typed.
    pub page: String,
    /// The page with the code in it, for the QR code.
    pub page_with_code: String,
    pub interval: Duration,
    pub expires_in: Duration,
}

/// The scopes asked for.
fn scopes() -> Vec<&'static str> {
    let mut scopes = vec![
        "me.read",
        "platforms.read",
        "roms.read",
        "collections.read",
        "devices.read",
        "devices.write",
        "roms.user.write",
    ];
    if installation::is_batocera() {
        scopes.extend(["firmware.read", "assets.read", "assets.write"]);
    }
    scopes
}

/// Asks for a pairing; the device's own identifier is made and kept if it
/// has none.
pub fn start(config: &mut Config, cancel: &AtomicBool) -> Result<Request, Error> {
    if config.credentials.client_device_id.is_empty() {
        config.credentials.client_device_id = config::new_client_device_id();
        config::save_credentials(&config.credentials);
    }
    let platform = if installation::is_batocera() {
        "batocera"
    } else if crate::app::mister::framebuffer::is_mister() {
        "mister"
    } else {
        "linux"
    };
    let mut body = String::new();
    let mut o = json::Object::begin(&mut body);
    o.string(
        "client_device_identifier",
        &config.credentials.client_device_id,
    )
    .string("name", &config::device_name())
    .string("client", "misterstation")
    .string("platform", platform)
    .string("client_version", PROGRAM_VERSION)
    .strings("requested_scopes", scopes());
    o.end();

    let client = Client::new(&config.url, "", config.allow_self_signed);
    let answer = client.post("/api/auth/device/init", &body, cancel)?;
    let page_of = |field: &str| {
        // a path of the server's own pages; anything else is not followed
        let path = answer.text(field);
        (!path.is_empty() && !path.contains("://")).then(|| client.url(&path))
    };
    let page = page_of("verification_path").unwrap_or_else(|| config.url.clone());
    let seconds = |field: &str, default: i64, max: i64| {
        let n = answer.integer(field, default);
        Duration::from_secs(if n <= 0 { default } else { n.min(max) }.unsigned_abs())
    };
    let request = Request {
        device_code: answer.text("device_code"),
        user_code: answer.text("user_code"),
        page_with_code: page_of("verification_path_complete").unwrap_or_else(|| page.clone()),
        page,
        interval: seconds("interval", 5, 60),
        expires_in: seconds("expires_in", 900, 3600),
    };
    if request.device_code.is_empty() || request.user_code.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(request)
}

/// Where a pairing is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll {
    Pending,
    /// Asked too often: wait longer.
    SlowDown,
    /// Paired: the credentials are saved.
    Approved,
    Denied,
    Expired,
}

/// Asks whether the user approved `request`.
pub fn poll(config: &mut Config, request: &Request, cancel: &AtomicBool) -> Result<Poll, Error> {
    let client = Client::new(&config.url, "", config.allow_self_signed);
    let mut body = String::new();
    let mut o = json::Object::begin(&mut body);
    o.string("device_code", &request.device_code);
    o.end();
    match client.post("/api/auth/device/token", &body, cancel) {
        Ok(answer) => {
            let token = answer.text("access_token");
            if token.is_empty() {
                return Err(Error::Invalid);
            }
            let c = &mut config.credentials;
            c.token = token;
            c.token_expires_at = answer.text("expires_at");
            c.device_id = answer.text("device_id");
            c.scopes = answer.joined("scopes", ",");
            c.server.clone_from(&config.url);
            finish(config, cancel)?;
            Ok(Poll::Approved)
        }
        Err(Error::Http(429, _)) => Ok(Poll::SlowDown),
        Err(Error::Http(status, detail)) => match detail.as_str() {
            "authorization_pending" => Ok(Poll::Pending),
            "slow_down" => Ok(Poll::SlowDown),
            "access_denied" => Ok(Poll::Denied),
            "expired_token" => Ok(Poll::Expired),
            _ => Err(Error::Http(status, detail)),
        },
        Err(e) => Err(e),
    }
}

/// Exchanges a pairing code made on the server for a token.
pub fn exchange_code(config: &mut Config, code: &str, cancel: &AtomicBool) -> Result<(), String> {
    let client = Client::new(&config.url, "", config.allow_self_signed);
    let mut body = String::new();
    let mut o = json::Object::begin(&mut body);
    o.string("code", code.trim());
    o.end();
    let answer = client
        .post("/api/client-tokens/exchange", &body, cancel)
        .map_err(|e| match e {
            Error::Http(400 | 401 | 403 | 404 | 422 | 429, _) => {
                tr("INVALID OR EXPIRED PAIRING CODE").to_owned()
            }
            e => e.message(),
        })?;
    let token = answer.text("raw_token");
    if token.is_empty() {
        return Err(Error::Invalid.message());
    }
    let c = &mut config.credentials;
    c.token = token;
    c.token_expires_at = answer.text("expires_at");
    c.device_id.clear();
    c.scopes = answer.joined("scopes", ",");
    c.server.clone_from(&config.url);
    // a token that cannot read the library is of no use
    Client::of(config)
        .get("/api/platforms", cancel)
        .map_err(|e| e.message())?;
    finish(config, cancel).map_err(|e| e.message())
}

/// Reads the account's name, for the menu, and saves the credentials.
fn finish(config: &mut Config, cancel: &AtomicBool) -> Result<(), Error> {
    if let Ok(me) = Client::of(config).get("/api/users/me", cancel) {
        config.credentials.username = me.text("username");
    }
    if config::save_credentials(&config.credentials) {
        Ok(())
    } else {
        Err(Error::Storage(tr("CANNOT SAVE THE PAIRING").to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Answer, FakeServer, Home};
    use super::*;
    use crate::app::scrapers::rapid_json::Document;
    use crate::core::system_conf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static GO: AtomicBool = AtomicBool::new(false);

    fn config(server: &FakeServer) -> Config {
        system_conf::set(config::URL, &server.url);
        Config::load()
    }

    #[test]
    fn versions() {
        assert_eq!(major("5.5.2"), 5);
        assert_eq!(major("v4.0.0-beta"), 4);
        assert_eq!(major("development"), 0);
    }

    #[test]
    fn a_device_is_paired_once_approved() {
        let _home = Home::new();
        let polls = AtomicUsize::new(0);
        let server = FakeServer::start(move |r| match r.path.as_str() {
            "/api/heartbeat" => Answer::json(r#"{"SYSTEM":{"VERSION":"5.5.2"}}"#),
            "/api/auth/device/init" => Answer::json(
                r#"{"device_code":"dev","user_code":"AB-CD","verification_path":"/pair",
                "verification_path_complete":"/pair?code=AB-CD","interval":0,"expires_in":60}"#,
            ),
            "/api/auth/device/token" => {
                assert_eq!(r.text(), r#"{"device_code":"dev"}"#);
                match polls.fetch_add(1, Ordering::Relaxed) {
                    0 => Answer::status(400, r#"{"detail":"authorization_pending"}"#),
                    1 => Answer::status(429, ""),
                    2 => Answer::status(400, r#"{"detail":"access_denied"}"#),
                    3 => Answer::status(400, r#"{"detail":"expired_token"}"#),
                    _ => Answer::json(
                        r#"{"access_token":"tok","device_id":"7","scopes":["me.read","roms.read"]}"#,
                    ),
                }
            }
            "/api/users/me" => {
                assert_eq!(r.header("authorization"), "Bearer tok");
                Answer::json(r#"{"username":"alice"}"#)
            }
            _ => Answer::status(404, ""),
        });
        let mut config = config(&server);
        assert!(probe(&config, &GO).unwrap().device_pairing);
        let request = start(&mut config, &GO).unwrap();
        assert_eq!(request.user_code, "AB-CD");
        assert_eq!(
            request.page_with_code,
            format!("{}/pair?code=AB-CD", server.url)
        );
        assert_eq!(request.interval, Duration::from_secs(5));

        // no save scope outside Batocera
        let sent = server.requests();
        let init = Document::parse(&sent[1].body);
        assert!(
            !init
                .root()
                .joined("requested_scopes", ",")
                .contains("assets")
        );
        assert_eq!(
            init.root().text("client_device_identifier"),
            Config::load().credentials.client_device_id
        );

        let mut next = || poll(&mut config, &request, &GO).unwrap();
        assert_eq!(next(), Poll::Pending);
        assert_eq!(next(), Poll::SlowDown);
        assert_eq!(next(), Poll::Denied);
        assert_eq!(next(), Poll::Expired);
        assert!(!Config::load().is_paired());
        assert_eq!(next(), Poll::Approved);
        let saved = Config::load();
        assert!(saved.is_paired());
        assert_eq!(saved.credentials.username, "alice");
        assert_eq!(saved.credentials.scopes, "me.read,roms.read");
    }

    #[test]
    fn a_pairing_code_is_exchanged_and_checked() {
        let _home = Home::new();
        let server = FakeServer::start(|r| match r.path.as_str() {
            "/api/client-tokens/exchange" if r.text().contains("GOOD") => {
                Answer::json(r#"{"raw_token":"good"}"#)
            }
            "/api/client-tokens/exchange" if r.text().contains("BLIND") => {
                Answer::json(r#"{"raw_token":"blind"}"#)
            }
            "/api/platforms" if r.header("authorization") == "Bearer good" => Answer::json("[]"),
            "/api/platforms" => Answer::status(403, r#"{"detail":"Forbidden"}"#),
            _ => Answer::status(404, r#"{"detail":"Not found"}"#),
        });
        let mut c = config(&server);
        assert_eq!(
            exchange_code(&mut c, "WRONG", &GO),
            Err("INVALID OR EXPIRED PAIRING CODE".to_owned())
        );
        assert!(exchange_code(&mut c, "BLIND", &GO).is_err());
        assert!(!Config::load().is_paired());
        exchange_code(&mut c, " GOOD ", &GO).unwrap();
        assert!(Config::load().is_paired());
    }

    #[test]
    fn a_verification_page_elsewhere_is_not_shown() {
        let _home = Home::new();
        let server = FakeServer::start(|_| {
            Answer::json(
                r#"{"device_code":"d","user_code":"u","verification_path":"http://evil/x"}"#,
            )
        });
        let mut c = config(&server);
        assert_eq!(start(&mut c, &GO).unwrap().page, server.url);
    }
}
