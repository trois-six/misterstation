//! RomM's collections (Batocera's `RommCollections`): what the last
//! synchronization read, and the ones the user chose as ES's custom
//! collections.
//!
//! A chosen collection is a `custom-<name>.cfg` file as ES writes them:
//! every feature of ES's collections works on it. `collections-owned.txt`
//! lists the files made here: a file of the user is never taken over (the
//! collection then gets another name), rewritten or removed.

use std::collections::{BTreeMap, BTreeSet};

use super::config::{self, Config};
use super::platforms::System;
use crate::app::collection_system_manager::get_collections_folder;
use crate::app::library_index::{Reader, Writer};
use crate::core::settings;
use crate::core::utils::file_system_util;

/// A collection of the server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Collection {
    /// `c<id>`, or `s<id>` for a smart one: its name in the settings.
    pub key: String,
    pub smart: bool,
    /// The user's own favorites.
    pub favorite: bool,
    /// Of the paired account; else shared by [`Self::owner`].
    pub mine: bool,
    pub owner: String,
    pub name: String,
    /// The system and the file (from the system's folder) of the games
    /// this installation can show.
    pub games: Vec<(String, String)>,
}

impl Collection {
    pub fn display_name(&self) -> String {
        if self.mine {
            self.name.clone()
        } else {
            let owner = if self.owner.is_empty() {
                "shared"
            } else {
                &self.owner
            };
            format!("{} ({owner})", self.name)
        }
    }
}

const MAGIC: &str = "romm-collections-1";

fn snapshot_path(url: &str) -> String {
    format!("{}/collections.lib", config::server_cache_dir(url))
}

fn encode(collections: &[Collection]) -> Vec<u8> {
    let mut w = Writer::default();
    w.str(MAGIC);
    w.num(collections.len() as u64);
    for c in collections {
        w.str(&c.key);
        for b in [c.smart, c.favorite, c.mine] {
            w.u8(u8::from(b));
        }
        w.str(&c.owner);
        w.str(&c.name);
        w.num(c.games.len() as u64);
        for (system, file) in &c.games {
            w.str(system);
            w.str(file);
        }
    }
    w.buf
}

fn decode(data: &[u8]) -> Option<Vec<Collection>> {
    let mut r = Reader::new(data);
    if r.str()? != MAGIC {
        return None;
    }
    let mut collections = Vec::new();
    for _ in 0..r.num()? {
        let mut c = Collection {
            key: r.str()?.to_owned(),
            smart: r.bool()?,
            favorite: r.bool()?,
            mine: r.bool()?,
            owner: r.str()?.to_owned(),
            name: r.str()?.to_owned(),
            games: Vec::new(),
        };
        for _ in 0..r.num()? {
            c.games.push((r.str()?.to_owned(), r.str()?.to_owned()));
        }
        collections.push(c);
    }
    Some(collections)
}

/// The collections of the last synchronization with `url`.
pub fn read(url: &str) -> Vec<Collection> {
    std::fs::read(snapshot_path(url))
        .ok()
        .and_then(|data| decode(&data))
        .unwrap_or_default()
}

/// Keeps the collections; whether they changed.
pub fn write(url: &str, collections: &[Collection]) -> std::io::Result<bool> {
    let path = snapshot_path(url);
    let data = encode(collections);
    if std::fs::read(&path).is_ok_and(|old| old == data) {
        return Ok(false);
    }
    file_system_util::create_directory(&file_system_util::get_parent(&path));
    file_system_util::write_file_atomic(&path, &data)?;
    Ok(true)
}

/// A collection's name as a file name and an element of ES's
/// comma-separated setting.
fn es_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|,".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let name = name
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' ']);
    let name: String = name.chars().take(80).collect();
    if name.is_empty() {
        "RomM".to_owned()
    } else {
        name
    }
}

fn file_of(name: &str) -> String {
    format!("{}/custom-{name}.cfg", get_collections_folder())
}

fn owned_path() -> String {
    format!("{}/collections-owned.txt", config::config_dir())
}

fn owned() -> BTreeSet<String> {
    std::fs::read_to_string(owned_path())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether files made here are left: what [`apply`] has to do when the
/// integration is off.
pub fn has_owned() -> bool {
    std::path::Path::new(&owned_path()).exists()
}

/// Makes ES's custom collections match the ones chosen in COLLECTIONS
/// (none when the integration is not `active`), before ES loads them. A
/// new one is shown at once; the user may then hide it in ES's menu.
pub fn apply(config: &Config, active: bool, systems: &[System]) {
    let owned = owned();
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    if active && !config.collections.is_empty() {
        let mut collections = read(&config.url);
        collections.retain(|c| config.collections.contains(&c.key));
        collections.sort_by(|a, b| a.key.cmp(&b.key));
        for c in &collections {
            let base = es_name(&c.display_name());
            let mut name = base.clone();
            let mut n = 1;
            while wanted.contains_key(&name)
                || (!owned.contains(&name) && std::path::Path::new(&file_of(&name)).exists())
            {
                name = if n == 1 {
                    format!("{base} (RomM)")
                } else {
                    format!("{base} (RomM {n})")
                };
                n += 1;
            }
            let mut text = String::new();
            for (system, file) in &c.games {
                let Some(s) = systems.iter().find(|s| s.name == *system) else {
                    continue;
                };
                let path = format!("{}/{file}", s.path);
                // a hidden system shows its downloaded games only
                if config.hidden_systems.contains(system) && !std::path::Path::new(&path).exists() {
                    continue;
                }
                text.push_str(&path);
                text.push('\n');
            }
            wanted.insert(name, text);
        }
    }
    if wanted.is_empty() && owned.is_empty() {
        return;
    }

    let mut shown: Vec<String> = settings::get_string("CollectionSystemsCustom")
        .split(',')
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect();
    let before = shown.clone();
    for name in owned.iter().filter(|n| !wanted.contains_key(*n)) {
        file_system_util::remove_file(&file_of(name));
        shown.retain(|n| n != name);
        log::info!("RomM: collection \"{name}\" removed");
    }
    // the list of the files first: one written after a power cut is ours
    if wanted.is_empty() {
        let _ = std::fs::remove_file(owned_path());
    } else {
        let mut text = String::new();
        for name in wanted.keys() {
            text.push_str(name);
            text.push('\n');
        }
        file_system_util::create_directory(&config::config_dir());
        file_system_util::create_directory(&get_collections_folder());
        if let Err(e) = file_system_util::write_file_atomic(&owned_path(), text.as_bytes()) {
            log::error!("RomM: {}: {e}", owned_path());
            return;
        }
    }
    for (name, text) in &wanted {
        let path = file_of(name);
        if std::fs::read(&path).is_ok_and(|old| old == text.as_bytes()) {
            continue;
        }
        if let Err(e) = file_system_util::write_file_atomic(&path, text.as_bytes()) {
            log::error!("RomM: {path}: {e}");
            continue;
        }
        if !owned.contains(name) && !shown.contains(name) {
            shown.push(name.clone());
        }
    }
    if shown != before {
        settings::set_string("CollectionSystemsCustom", &shown.join(","));
        settings::save_file();
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Home;
    use super::*;

    fn collection(key: &str, name: &str) -> Collection {
        Collection {
            key: key.into(),
            name: name.into(),
            mine: true,
            games: vec![("nes".into(), "a.nes".into()), ("gone".into(), "b".into())],
            ..Default::default()
        }
    }

    #[test]
    fn chosen_collections_become_es_collections_and_go_away() {
        let home = Home::new();
        let systems = [System {
            name: "nes".into(),
            path: "/roms/nes".into(),
            extensions: vec![],
        }];
        let mut config = Config {
            url: "http://nas".into(),
            collections: ["c1".to_owned(), "s2".to_owned()].into(),
            ..Default::default()
        };
        let all = [
            collection("c1", "Best: of?"),
            collection("s2", "Mine"),
            collection("c3", "Other"),
        ];
        assert!(write(&config.url, &all).unwrap());
        assert!(!write(&config.url, &all).unwrap());
        assert_eq!(read(&config.url), all);

        // a collection of the user has the name of one of the server
        settings::set_string("CollectionSystemsCustom", "Mine");
        let mine = home.write(".emulationstation/collections/custom-Mine.cfg", b"x\n");
        apply(&config, true, &systems);
        let file = |n: &str| {
            std::fs::read_to_string(
                home.path(&format!(".emulationstation/collections/custom-{n}.cfg")),
            )
        };
        assert_eq!(file("Best- of-").unwrap(), "/roms/nes/a.nes\n");
        assert_eq!(file("Mine (RomM)").unwrap(), "/roms/nes/a.nes\n");
        assert_eq!(std::fs::read(&mine).unwrap(), b"x\n");
        assert_eq!(
            settings::get_string("CollectionSystemsCustom"),
            "Mine,Best- of-,Mine (RomM)"
        );

        // hidden by the user in ES's menu: stays hidden
        settings::set_string("CollectionSystemsCustom", "Mine");
        config.collections.remove("c1");
        apply(&config, true, &systems);
        assert!(file("Best- of-").is_err());
        assert_eq!(settings::get_string("CollectionSystemsCustom"), "Mine");

        // the integration switched off
        apply(&config, false, &systems);
        assert!(file("Mine (RomM)").is_err() && !has_owned());
        assert_eq!(std::fs::read(&mine).unwrap(), b"x\n");
    }

    #[test]
    fn names() {
        assert_eq!(es_name(" ../a,b "), "-a-b");
        assert_eq!(es_name("..."), "RomM");
        let shared = Collection {
            name: "A".into(),
            owner: "bob".into(),
            ..Default::default()
        };
        assert_eq!(shared.display_name(), "A (bob)");
        assert_eq!(decode(b"junk"), None);
    }
}
