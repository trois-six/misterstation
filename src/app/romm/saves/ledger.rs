//! The ledger of the saves synchronized: for each game, the snapshot of
//! the server its files come from (`saves/<server>.json`, the format of
//! Batocera's EmulationStation, which may have written it).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use super::super::client::Json;
use super::super::config;
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::json::Object;
use crate::core::utils::file_system_util;

/// The channel every device shares, the web player's too.
pub const DEFAULT_CHANNEL: &str = "default";

/// One reader or writer at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// A conflict the user was not asked about, or did not settle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conflict {
    /// Found once the game was over: the server has this device's save.
    pub after_play: bool,
    /// The server refuses to replace a save made in hardcore mode.
    pub hardcore: bool,
    pub current: i64,
    pub device: String,
    pub date: String,
}

/// What is known of the save of a game.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // (Batocera's file as it is)
pub struct Entry {
    pub channel: String,
    pub label: String,
    /// The snapshot the files here come from, 0 for none.
    pub held: i64,
    /// The hash of the files then ([`super::layout::Local::print`]).
    pub held_print: String,
    /// The user went back to it: kept until played.
    pub by_choice: bool,
    /// Played, and not sent yet.
    pub launched: bool,
    /// Not sent: the server was away.
    pub dirty: bool,
    pub conflict: Option<Conflict>,
    /// The automatic state last synchronized, and who made it.
    pub auto_hash: String,
    pub auto_from_cloud: bool,
    pub auto_device: String,
    /// The held snapshot: made in hardcore mode, with a save, by.
    pub held_hardcore: bool,
    pub held_save: bool,
    pub held_device: String,
    /// The changes not sent yet were made in hardcore mode.
    pub local_hardcore: bool,
    /// Batocera's: carried.
    pub sigil_print: bool,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            label: DEFAULT_CHANNEL.to_owned(),
            channel: String::new(),
            held: 0,
            held_print: String::new(),
            by_choice: false,
            launched: false,
            dirty: false,
            conflict: None,
            auto_hash: String::new(),
            auto_from_cloud: false,
            auto_device: String::new(),
            held_hardcore: false,
            held_save: false,
            held_device: String::new(),
            local_hardcore: false,
            sigil_print: false,
        }
    }
}

impl Entry {
    fn parse(v: &Value) -> Self {
        let flag = |name: &str| v.boolean(name, false);
        let conflict = v.get("conflict");
        let mut label = v.text("label");
        if label.is_empty() {
            DEFAULT_CHANNEL.clone_into(&mut label);
        }
        Self {
            channel: v.text("channel"),
            label,
            held: v.integer("held", 0),
            held_print: v.text("heldPrint"),
            by_choice: flag("byChoice"),
            launched: flag("launched"),
            dirty: flag("dirty"),
            conflict: conflict.is_object().then(|| Conflict {
                after_play: conflict.boolean("afterPlay", false),
                hardcore: conflict.boolean("hardcore", false),
                current: conflict.integer("currentId", 0),
                device: conflict.text("currentDevice"),
                date: conflict.text("currentDate"),
            }),
            auto_hash: v.text("autoHash"),
            auto_from_cloud: flag("autoFromCloud"),
            auto_device: v.text("autoDevice"),
            held_hardcore: flag("heldHardcore"),
            held_save: flag("heldSave"),
            held_device: v.text("heldDevice"),
            local_hardcore: flag("localHardcore"),
            sigil_print: flag("sigilPrint"),
        }
    }

    fn write(&self) -> String {
        let mut out = String::new();
        let mut o = Object::begin(&mut out);
        o.string("channel", &self.channel)
            .string("label", &self.label)
            .int("held", self.held)
            .string("heldPrint", &self.held_print)
            .bool("byChoice", self.by_choice)
            .bool("launched", self.launched)
            .bool("dirty", self.dirty)
            .string("autoHash", &self.auto_hash)
            .bool("autoFromCloud", self.auto_from_cloud)
            .string("autoDevice", &self.auto_device)
            .bool("heldHardcore", self.held_hardcore)
            .bool("heldSave", self.held_save)
            .string("heldDevice", &self.held_device);
        if self.sigil_print {
            o.bool("sigilPrint", true);
        }
        if self.local_hardcore {
            o.bool("localHardcore", true);
        }
        if let Some(c) = &self.conflict {
            let mut conflict = String::new();
            let mut inner = Object::begin(&mut conflict);
            inner
                .bool("afterPlay", c.after_play)
                .bool("hardcore", c.hardcore)
                .int("currentId", c.current)
                .string("currentDevice", &c.device)
                .string("currentDate", &c.date);
            inner.end();
            o.raw("conflict", &conflict);
        }
        o.end();
        out
    }
}

fn path(url: &str) -> String {
    let dir = config::server_cache_dir(url);
    let name = dir.rsplit('/').next().unwrap_or_default();
    format!("{}/saves/{name}.json", config::config_dir())
}

fn read(url: &str) -> BTreeMap<String, Entry> {
    let Ok(text) = std::fs::read(path(url)) else {
        return BTreeMap::new();
    };
    let doc = Document::parse(&text);
    doc.root()
        .get("games")
        .members()
        .filter(|(_, v)| v.is_object())
        .map(|(k, v)| (String::from_utf8_lossy(k).into_owned(), Entry::parse(v)))
        .collect()
}

/// The entry of the game at `game`.
pub fn get(url: &str, game: &str) -> Entry {
    let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    read(url).remove(game).unwrap_or_default()
}

/// Writes the entry of the game at `game`.
pub fn put(url: &str, game: &str, entry: &Entry) {
    let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut games = read(url);
    games.insert(game.to_owned(), entry.clone());
    let mut inner = String::new();
    let mut o = Object::begin(&mut inner);
    for (path, entry) in &games {
        o.raw(path, &entry.write());
    }
    o.end();
    let mut out = String::new();
    let mut o = Object::begin(&mut out);
    o.raw("games", &inner);
    o.end();
    let file = path(url);
    file_system_util::create_directory(&file_system_util::get_parent(&file));
    if let Err(e) = file_system_util::write_file_atomic(&file, out.as_bytes()) {
        log::error!("RomM: {file}: {e}");
    }
}

/// The games played whose save was not sent.
pub fn waiting(url: &str) -> Vec<String> {
    let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    read(url)
        .into_iter()
        .filter(|(_, e)| e.launched || e.dirty)
        .map(|(path, _)| path)
        .collect()
}
