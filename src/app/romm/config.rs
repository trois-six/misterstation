//! The settings of the RomM integration and the credentials of the paired
//! device (Batocera's `RommConfig`).
//!
//! The settings are Batocera's keys, in its `batocera.conf` or, elsewhere,
//! in `es_settings.cfg` (`core::system_conf`). The token never goes there:
//! it is in `credentials.json`, written for its owner only (mode 0600
//! where the file system has modes: exFAT, MiSTer's card, has none, and
//! every process of a MiSTer is root anyway). It is never logged:
//! [`Config`] and [`Credentials`] print it as `<redacted>`.

use std::collections::BTreeSet;
use std::fmt;

use super::media;
use crate::app::scrapers::rapid_json::Document;
use crate::app::services::json;
use crate::core::utils::{file_system_util, redact};
use crate::core::{installation, paths, settings, system_conf};

pub const ENABLED: &str = "romm.enabled";
/// The synchronization at start; on unless turned off.
pub const SYNC_AT_START: &str = "romm.syncatstart";
pub const URL: &str = "romm.url";
/// ALLOW SELF-SIGNED CERTIFICATE.
pub const INSECURE: &str = "romm.insecure";
pub const SYNC_PREFIX: &str = "romm.sync.";
pub const WITH_ROM_PREFIX: &str = "romm.withrom.";
pub const IMAGE: &str = "romm.image";
pub const CACHE_SIZE: &str = "romm.cachesize";
pub const FAVORITES: &str = "romm.favorites";
pub const PLAY_SESSIONS: &str = "romm.playsessions";
pub const SYNC_SAVES: &str = "romm.syncsaves";
pub const HIDDEN_SYSTEMS: &str = "romm.hiddensystems";
pub const COLLECTIONS: &str = "romm.collections";

/// `credentials.json`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    pub token: String,
    pub token_expires_at: String,
    pub username: String,
    /// The device RomM knows this machine as (device pairing).
    pub device_id: String,
    /// The random identifier sent when pairing, kept from one pairing to
    /// the next.
    pub client_device_id: String,
    /// The server that gave the token.
    pub server: String,
    /// The scopes granted, comma-separated; empty when unknown.
    pub scopes: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    redact::REDACTED
                },
            )
            .field("server", &redact::url(&self.server))
            .field("scopes", &self.scopes)
            .finish_non_exhaustive()
    }
}

impl Credentials {
    /// Whether the token was granted `scope`; true when the scopes are
    /// unknown (the server then decides).
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.is_empty() || self.scopes.split(',').any(|s| s.trim() == scope)
    }
}

/// What follows the user between devices.
#[derive(Debug, Clone, Copy, Default)]
pub struct Follow {
    pub favorites: bool,
    pub play_time: bool,
    /// On a Batocera installation only.
    pub saves: bool,
}

/// The integration's settings, read once per use.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub enabled: bool,
    /// The server, normalized ([`normalize_url`]).
    pub url: String,
    pub allow_self_signed: bool,
    /// By media kind: fetched for the whole library.
    pub sync_media: [bool; media::COUNT],
    /// By media kind: fetched with a game.
    pub with_rom_media: [bool; media::COUNT],
    /// The media shown as the image, `None` for the cover.
    pub image: Option<usize>,
    /// `auto`, `unlimited` or megabytes.
    pub cache_size: String,
    pub follow: Follow,
    pub hidden_systems: BTreeSet<String>,
    pub collections: BTreeSet<String>,
    pub credentials: Credentials,
}

fn read_set(key: &str) -> BTreeSet<String> {
    system_conf::get(key)
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether the integration is switched on: the only thing read while it is
/// off.
pub fn is_enabled() -> bool {
    system_conf::get_bool(ENABLED, false)
}

/// Whether a paired device synchronizes at start (the owner's decision:
/// the one use of the network at start, which can be turned off).
pub fn syncs_at_start() -> bool {
    system_conf::get_bool(SYNC_AT_START, true)
}

impl Config {
    /// The settings and, when a server is set, the credentials file.
    pub fn load() -> Self {
        let url = normalize_url(&system_conf::get(URL));
        let mut sync_media = [false; media::COUNT];
        let mut with_rom_media = [false; media::COUNT];
        for (i, m) in media::ALL.iter().enumerate() {
            let value = system_conf::get(&format!("{SYNC_PREFIX}{}", m.key));
            sync_media[i] = if value.is_empty() && !m.legacy.is_empty() {
                system_conf::get_bool(m.legacy, false)
            } else {
                value == "1"
            };
            with_rom_media[i] =
                system_conf::get_bool(&format!("{WITH_ROM_PREFIX}{}", m.key), false);
        }
        let cache_size = system_conf::get(CACHE_SIZE);
        Self {
            enabled: is_enabled(),
            allow_self_signed: system_conf::get_bool(INSECURE, false),
            sync_media,
            with_rom_media,
            image: media::index(&system_conf::get(IMAGE)).filter(|i| media::ALL[*i].can_be_image),
            cache_size: if cache_size.is_empty() {
                "auto".to_owned()
            } else {
                cache_size
            },
            follow: Follow {
                favorites: system_conf::get_bool(FAVORITES, false),
                play_time: system_conf::get_bool(PLAY_SESSIONS, false),
                // Batocera only (owner's decision)
                saves: installation::is_batocera() && system_conf::get_bool(SYNC_SAVES, false),
            },
            hidden_systems: read_set(HIDDEN_SYSTEMS),
            collections: read_set(COLLECTIONS),
            credentials: if url.is_empty() {
                Credentials::default()
            } else {
                read_credentials()
            },
            url,
        }
    }

    /// Paired with the server of the settings.
    pub fn is_paired(&self) -> bool {
        !self.credentials.token.is_empty()
            && !self.url.is_empty()
            && self.credentials.server == self.url
    }

    /// Switched on, with a server this device is paired with: nothing
    /// reaches the network otherwise.
    pub fn is_usable(&self) -> bool {
        self.enabled && self.is_paired()
    }

    /// Whether media kind `i` is kept for the whole library: selected, or
    /// the image shown.
    pub fn fetches_from_library(&self, i: usize) -> bool {
        self.sync_media[i] || self.image == Some(i)
    }

    /// Whether media kind `i` comes with a downloaded game.
    pub fn fetches_with_rom(&self, i: usize) -> bool {
        self.fetches_from_library(i) || self.with_rom_media[i]
    }
}

/// Saves a set of names in the setting `key`.
pub fn save_set(key: &str, values: &BTreeSet<String>) {
    let text: Vec<&str> = values.iter().map(String::as_str).collect();
    system_conf::set(key, &text.join(","));
    persist();
}

/// Writes the settings changed: `batocera.conf` on a Batocera
/// installation, `es_settings.cfg` elsewhere.
pub fn persist() {
    system_conf::save();
    settings::save_file();
}

/// A server address as typed: spaces and trailing slashes removed, `http`
/// when no scheme is given.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if url.is_empty() {
        return String::new();
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        url.to_owned()
    } else {
        format!("http://{url}")
    }
}

/// The folder of the credentials and of what waits to be sent:
/// `configs/romm` on Batocera (as its own ES), `~/.emulationstation/romm`
/// elsewhere.
pub fn config_dir() -> String {
    let user_es = paths::user_es();
    if installation::is_batocera() {
        format!("{}/romm", file_system_util::get_parent(&user_es))
    } else {
        format!("{user_es}/romm")
    }
}

fn credentials_path() -> String {
    format!("{}/credentials.json", config_dir())
}

/// The cache of every server.
pub fn cache_root() -> String {
    if installation::is_batocera() {
        format!("{}/cache/romm", file_system_util::get_home_path())
    } else {
        format!("{}/cache/romm", paths::user_es())
    }
}

/// FNV-1a, 64 bits: Batocera's name of a server's cache folder.
pub fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The cache of the server at `url`.
pub fn server_cache_dir(url: &str) -> String {
    format!("{}/{:016x}", cache_root(), fnv1a(url.as_bytes()))
}

fn read_credentials() -> Credentials {
    let Ok(text) = std::fs::read(credentials_path()) else {
        return Credentials::default();
    };
    let doc = Document::parse(&text);
    let field = |name: &str| doc.root().string_member(name).unwrap_or_default();
    Credentials {
        token: field("token"),
        token_expires_at: field("token_expires_at"),
        username: field("username"),
        device_id: field("device_id"),
        client_device_id: field("client_device_identifier"),
        server: normalize_url(&field("server")),
        scopes: field("scopes"),
    }
}

/// Writes `credentials.json`, readable by its owner only.
pub fn save_credentials(c: &Credentials) -> bool {
    let mut out = String::new();
    let mut o = json::Object::begin(&mut out);
    o.string("server", &c.server)
        .string("token", &c.token)
        .string("token_expires_at", &c.token_expires_at)
        .string("username", &c.username)
        .string("device_id", &c.device_id)
        .string("client_device_identifier", &c.client_device_id)
        .string("scopes", &c.scopes);
    o.end();
    file_system_util::create_directory(&config_dir());
    let path = credentials_path();
    match file_system_util::write_file_atomic_private(&path, out.as_bytes()) {
        Ok(()) => true,
        Err(e) => {
            log::error!("RomM: cannot write {path}: {e}");
            false
        }
    }
}

/// Forgets the pairing; the device's own identifier stays, so that a later
/// pairing updates the same device on the server.
pub fn clear_credentials() {
    let kept = Credentials {
        client_device_id: read_credentials().client_device_id,
        ..Credentials::default()
    };
    if !save_credentials(&kept) {
        // better no file than a token the user asked to forget
        let _ = std::fs::remove_file(credentials_path());
    }
}

/// A random identifier for this device (a version 4 UUID).
pub fn new_client_device_id() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let hex = format!("{:032x}", u128::from_be_bytes(b));
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// The device's name on the server: its host name.
pub fn device_name() -> String {
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let name = name.trim();
    if name.is_empty() {
        "MiSTerStation".to_owned()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Home;
    use super::*;

    #[test]
    fn urls_are_normalized() {
        assert_eq!(
            normalize_url(" 192.168.1.2:8080/ "),
            "http://192.168.1.2:8080"
        );
        assert_eq!(normalize_url("https://romm.lan//"), "https://romm.lan");
        assert_eq!(normalize_url("HTTP://nas"), "HTTP://nas");
        assert_eq!(normalize_url("  "), "");
        assert_eq!(normalize_url("/"), "");
    }

    #[test]
    fn nothing_is_usable_until_switched_on_and_paired() {
        let _home = Home::new();
        let c = Config::load();
        assert!(!c.enabled && !c.is_paired() && !c.is_usable());
        assert_eq!(c.cache_size, "auto");
        assert!(!c.sync_media.contains(&true) && !c.with_rom_media.contains(&true));

        system_conf::set(URL, "nas:8080/");
        save_credentials(&Credentials {
            token: "t".into(),
            server: "http://nas:8080".into(),
            ..Default::default()
        });
        let c = Config::load();
        assert!(c.is_paired() && !c.is_usable());
        system_conf::set_bool(ENABLED, true);
        assert!(Config::load().is_usable());
        // another server: the token is not for it
        system_conf::set(URL, "other");
        assert!(!Config::load().is_paired());
    }

    #[test]
    fn the_token_is_private_and_never_printed() {
        use std::os::unix::fs::PermissionsExt;
        let _home = Home::new();
        system_conf::set(URL, "nas");
        let c = Credentials {
            token: "s3cret".into(),
            username: "me".into(),
            client_device_id: "id".into(),
            server: "http://nas".into(),
            scopes: "roms.read,me.read".into(),
            ..Default::default()
        };
        assert!(save_credentials(&c));
        let mode = std::fs::metadata(credentials_path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let config = Config::load();
        assert_eq!(config.credentials, c);
        assert!(!format!("{config:?}").contains("s3cret"));
        assert!(c.has_scope("me.read") && !c.has_scope("assets.write"));

        clear_credentials();
        let config = Config::load();
        assert!(!config.is_paired());
        assert_eq!(config.credentials.client_device_id, "id");
        assert!(
            !std::fs::read_to_string(credentials_path())
                .unwrap()
                .contains("s3cret")
        );
    }

    #[test]
    fn media_settings_read_the_legacy_keys_until_set() {
        let _home = Home::new();
        system_conf::set("romm.covers", "1");
        assert!(Config::load().sync_media[0]);
        system_conf::set("romm.sync.cover", "0");
        assert!(!Config::load().sync_media[0]);
        system_conf::set(IMAGE, "manual"); // not an image
        assert_eq!(Config::load().image, None);
        system_conf::set(IMAGE, "box3d");
        let c = Config::load();
        let i = media::index("box3d").unwrap();
        assert!(c.image == Some(i) && c.fetches_from_library(i) && c.fetches_with_rom(i));
    }

    #[test]
    fn device_ids_are_uuids() {
        let id = new_client_device_id();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert_ne!(id, new_client_device_id());
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
