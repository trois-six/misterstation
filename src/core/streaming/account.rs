//! The accounts of Plex and Jellyfin: the server, its token and the name
//! shown, in `music-sources/<service>.cfg` of the configuration folder
//! (mode 0600 where the file system has modes: the MiSTer's exFAT card
//! has none). `key=value` lines.
//!
//! The tokens are never logged, never in a URL, the settings, the web API
//! or the diagnostics.

use std::collections::BTreeMap;
use std::io::Read;

use super::Service;
use super::net::{Client, Result};
use super::{jellyfin, plex};
use crate::core::utils::file_system_util as fs;

/// The largest account file read.
const MAX_FILE: u64 = 64 * 1024;

/// An account's file.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Account(BTreeMap<String, String>);

/// The values are secrets.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

fn folder() -> String {
    format!(
        "{}/music-sources",
        crate::core::paths::get().user_emulation_station
    )
}

fn path(service: Service) -> String {
    format!("{}/{}.cfg", folder(), service.id())
}

impl Account {
    /// The account of `service`, empty when there is none.
    pub fn load(service: Service) -> Self {
        let mut text = Vec::new();
        let read = std::fs::File::open(path(service))
            .and_then(|f| f.take(MAX_FILE).read_to_end(&mut text));
        if read.is_err() {
            return Self::default();
        }
        Self(
            String::from_utf8_lossy(&text)
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        )
    }

    pub fn save(&self, service: Service) -> std::io::Result<()> {
        use std::fmt::Write;

        let mut text = String::new();
        for (key, value) in &self.0 {
            let _ = writeln!(text, "{key}={value}");
        }
        fs::create_directory(&folder());
        fs::write_file_atomic_private(&path(service), text.as_bytes())
    }

    pub fn get(&self, key: &str) -> &str {
        self.0.get(key).map_or("", String::as_str)
    }

    /// Sets `key`, or removes it when `value` is empty.
    pub fn set(&mut self, key: &str, value: &str) {
        // one line each
        let value: String = value.chars().filter(|c| !c.is_control()).collect();
        if value.is_empty() {
            self.0.remove(key);
        } else {
            self.0.insert(key.to_owned(), value);
        }
    }

    pub fn linked(&self) -> bool {
        !self.get("token").is_empty()
    }

    /// This installation's identifier for the service, made once: a random
    /// one, nothing of the machine.
    pub fn client_id(&mut self) -> String {
        if self.get("client_id").is_empty() {
            let id = format!("{:032x}", rand::random::<u128>());
            self.set("client_id", &id);
        }
        self.get("client_id").to_owned()
    }
}

/// The name of the linked account, `None` when there is none.
pub fn linked_name(service: Service) -> Option<String> {
    let account = Account::load(service);
    account.linked().then(|| match account.get("name") {
        "" => service.name().to_owned(),
        name => name.to_owned(),
    })
}

/// Forgets the account: its token and its name (the server's address and
/// the identifier are kept for the next time).
pub fn unlink(service: Service) -> std::io::Result<()> {
    let mut account = Account::load(service);
    // (Plex's "server" line holds a token)
    let keep: &[&str] = match service {
        Service::Jellyfin => &["client_id", "server", "insecure"],
        _ => &["client_id"],
    };
    account.0.retain(|key, _| keep.contains(&key.as_str()));
    account.save(service)
}

/// What the user typed.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Details {
    pub server: String,
    pub username: String,
    pub password: String,
}

/// What the pairing asks the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Open the address on another device and enter the code.
    Code { url: String, code: String },
    /// The server's address is needed; why.
    Server(String),
    /// The user's name and password are needed; why.
    Login(String),
    /// Done: the account's name.
    Linked(String),
}

/// Links an account: gives the code to `show`, waits for its approval,
/// saves the token. Returns [`Step::Linked`], or what must be typed first.
pub fn pair(
    service: Service,
    client: &Client,
    details: &Details,
    show: &mut dyn FnMut(Step),
) -> Result<Step> {
    match service {
        Service::Plex => plex::pair(client, show),
        Service::Jellyfin => jellyfin::pair(client, details, show),
        Service::Radio | Service::Audius => Ok(Step::Linked(service.name().to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_file_is_private_and_forgotten() {
        let _guard = fs::test_home_lock();
        let mut account = Account::load(Service::Plex);
        assert!(!account.linked());
        let id = account.client_id();
        assert_eq!(id.len(), 32);
        account.set("token", "s3cret\nserver=evil");
        account.set("server", "http://h:1");
        account.set("name", "Someone");
        account.save(Service::Plex).unwrap();

        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path(Service::Plex))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);

        let loaded = Account::load(Service::Plex);
        assert_eq!(loaded, account);
        assert_eq!(loaded.get("token"), "s3cretserver=evil");
        assert!(!format!("{loaded:?}").contains("s3cret"));
        assert_eq!(linked_name(Service::Plex).as_deref(), Some("Someone"));

        unlink(Service::Plex).unwrap();
        assert_eq!(linked_name(Service::Plex), None);
        let mut left = Account::load(Service::Plex);
        // (it holds a token)
        assert_eq!(left.get("server"), "");
        assert_eq!(left.client_id(), id);
        std::fs::remove_file(path(Service::Plex)).unwrap();
    }
}
