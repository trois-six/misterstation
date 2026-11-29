//! System-level configuration (not in ES): Batocera's `SystemConf` key/value
//! store and its per-system overrides of global settings, re-implemented
//! from their behavior.
//!
//! Keys:
//!
//! * `global.<option>`: the value for every system;
//! * `<system>.<option>`: the value for one system;
//! * `<system>["<rom file>"].<option>`: the value for one game (see
//!   [`configuration_name`]);
//! * other system-level keys (`system.hostname`, `wifi.enabled`...).
//!
//! A game option is looked up game → system → global, an empty value or
//! `auto` falling through to the next level ([`get_current_game_setting`]).
//!
//! Storage: Batocera writes these keys to `batocera.conf`; MiSTerStation
//! keeps them in `es_settings.cfg` as `<string>` entries, as Batocera
//! itself does when it has no `batocera.conf`. Setting a key to `""` or
//! `auto` removes it, so nothing is stored, and nothing extra is saved,
//! for options left at their default: with no key set the settings file is
//! ES's own and each lookup is one map search (the key is built in a
//! reused per-thread buffer: no allocation once warmed up).
//!
//! **On a Batocera installation** (`core::installation`), the store is
//! Batocera's `batocera.conf` (`core::paths`' `system_conf`), as in
//! Batocera, so that Batocera's own tools (its `emulatorlauncher`, the
//! `batocera-settings` scripts, its launcher's `system.language`) see what
//! the menus set: `key=value` lines read once, at the first lookup (lines
//! starting with `#` or `;`, without `=` or with an empty key or value are
//! skipped), Batocera's defaults for its few keys with one
//! (`system.hostname`, `kodi.enabled`...), and [`save`] writing the
//! changed keys back in place ([`save`]), with the settings file
//! (`settings::save_file`). `system.language` is then the file's key, not
//! the `Language` setting.
//!
//! Booleans are `"1"` / `"0"` strings ([`get_bool`], [`set_bool`]).
//!
//! Per-system overrides of global settings (`<system>.FavoritesFirst`,
//! `<system>.FolderViewMode`...): [`system_bool_setting`],
//! [`system_string_setting`], [`system_override`]. They are Batocera
//! settings (`Settings`, not `SystemConf`): in `es_settings.cfg` on every
//! installation.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use super::installation;
use super::settings;
use super::test_lock;
use super::utils::{file_system_util, string_util};

/// Batocera's `system.language` is the `Language` setting.
fn map_settings_name(name: &str) -> &str {
    if name == "system.language" {
        return "Language";
    }

    name
}

thread_local! {
    /// The buffer the composed keys are built in.
    static KEY: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Calls `f` with `parts` concatenated, built in the per-thread buffer.
fn with_key<R>(parts: &[&str], f: impl FnOnce(&str) -> R) -> R {
    KEY.with(|key| match key.try_borrow_mut() {
        Ok(mut key) => {
            key.clear();
            for part in parts {
                key.push_str(part);
            }
            f(&key)
        }
        // re-entered from `f`: use a fresh string
        Err(_) => f(&parts.concat()),
    })
}

/// Whether a value is "unset": empty or `auto`.
fn is_unset(value: &str) -> bool {
    value.is_empty() || value == "auto"
}

// ---- batocera.conf (Batocera installation) ---------------------------------

/// Batocera's `SystemConf` defaults: the value of these keys when the file
/// does not set them.
const BATOCERA_DEFAULTS: &[(&str, &str)] = &[
    ("audio.bgmusic", "1"),
    ("global.ai_service_enabled", "0"),
    ("global.netplay_public_announce", "1"),
    ("global.retroachievements", "0"),
    ("global.retroachievements.hardcore", "0"),
    ("global.retroachievements.leaderboards", "0"),
    ("global.retroachievements.password", ""),
    ("global.retroachievements.screenshot", "0"),
    ("global.retroachievements.username", ""),
    ("global.retroachievements.verbose", "0"),
    ("kodi.atstartup", "0"),
    ("kodi.enabled", "1"),
    ("system.hostname", "BATOCERA"),
    ("wifi.enabled", "0"),
];

/// Keys whose line is kept even when emptied (Batocera's
/// `dontRemoveValue`).
const DONT_REMOVE_VALUE: &[&str] = &["audio.device"];

/// The default of a `batocera.conf` key: Batocera's, else the one
/// MiSTerStation's settings give the key.
fn batocera_default(name: &str) -> Option<&'static str> {
    BATOCERA_DEFAULTS
        .iter()
        .find(|(k, _)| *k == name)
        .map(|(_, v)| *v)
        .or_else(|| match settings::added_default(name) {
            Some(settings::AddedDefault::String(v)) => Some(v),
            _ => None,
        })
}

/// `batocera.conf` in memory (Batocera's `confMap` and `changedConf`).
#[derive(Debug, Default)]
pub struct ConfFile {
    /// The file.
    path: String,
    /// The values read or set.
    map: BTreeMap<String, String>,
    /// The keys set since the last save.
    changed: BTreeSet<String>,
}

impl ConfFile {
    /// `loadSystemConf`: the `key=value` lines of `path` (none when it
    /// cannot be read).
    pub fn load(path: &str) -> Self {
        let mut conf = Self {
            path: path.to_owned(),
            ..Self::default()
        };
        match std::fs::read(path) {
            Ok(bytes) => conf.parse(&String::from_utf8_lossy(&bytes)),
            Err(_) => log::error!("Unable to open {path}"),
        }
        conf
    }

    /// The `key=value` lines of `text`.
    fn parse(&mut self, text: &str) {
        for (key, value) in string_util::key_value_lines(text, false) {
            self.map.insert(key.to_owned(), value.to_owned());
        }
    }

    /// `SystemConf::get`: the value, else Batocera's default, else `""`.
    pub fn get(&self, name: &str) -> &str {
        self.map
            .get(name)
            .map(String::as_str)
            .or_else(|| batocera_default(name))
            .unwrap_or("")
    }

    /// `SystemConf::set`: stores `value` as is (`""` and `auto` included:
    /// they remove the line when saved). Returns whether it changed.
    ///
    /// Batocera bug fixed (SEC-7): the file has no escape, so a value
    /// holding a line break (a game name in the startup game's command)
    /// wrote lines of its own, any key read back at the next start; such a
    /// value, or a key holding one (a per-game key holds the game's file
    /// name), is refused (logged, nothing changed).
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        if value.contains(['\n', '\r']) {
            log::error!("SystemConf: the value of {name} holds a line break: not set");
            return false;
        }
        // (a per-game key holds the game's file name)
        if name.contains(['\n', '\r']) {
            log::error!("SystemConf: the key {name:?} holds a line break: not set");
            return false;
        }
        if self.map.get(name).is_some_and(|v| v == value) {
            return false;
        }
        self.map.insert(name.to_owned(), value.to_owned());
        self.changed.insert(name.to_owned());
        GENERATION.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// `getKeysStartingWith`.
    pub fn keys_starting_with(&self, prefix: &str) -> Vec<String> {
        self.map
            .range(prefix.to_owned()..)
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// The text `saveSystemConf` writes over `text` (the file's current
    /// lines): each changed key replaces its line, or its commented-out
    /// line (`#key=` / `;key=`), every one of them; an emptied (`""` or
    /// `auto`) key's lines are removed, except for `audio.device`; a key
    /// without a line is appended unless emptied.
    ///
    /// Batocera quirk kept: Batocera means to remove a line set back to its
    /// default, but looks the default up with the `=` appended, so it never
    /// finds it and the line stays; other tools (`emulatorlauncher`, the
    /// `batocera-settings` scripts) may rely on these lines.
    ///
    /// The file is handled as bytes, as Batocera's `std::getline` reads it:
    /// a line no key changes is written back as it was (a Latin-1 SSID or
    /// comment, a `\r` before the `\n`).
    pub fn saved_text(&self, text: &[u8]) -> Vec<u8> {
        let mut pieces: Vec<&[u8]> = text.split(|&b| b == b'\n').collect();
        if text.is_empty() || text.ends_with(b"\n") {
            pieces.pop();
        }
        let mut lines: Vec<Option<Cow<'_, [u8]>>> =
            pieces.into_iter().map(|l| Some(Cow::Borrowed(l))).collect();
        for name in &self.changed {
            let key = format!("{name}=");
            let value = self.map.get(name).map_or("", String::as_str);
            let keep = !is_unset(value) || DONT_REMOVE_VALUE.contains(&name.as_str());
            let mut found = false;
            for line in lines.iter_mut() {
                let Some(current) = line.as_deref() else {
                    continue;
                };
                if current.len() < 3 {
                    continue;
                }
                let matches = current.starts_with(key.as_bytes())
                    || ((current[0] == b'#' || current[0] == b';')
                        && current[1..].starts_with(key.as_bytes()));
                if !matches {
                    continue;
                }
                *line = keep.then(|| Cow::Owned(format!("{key}{value}").into_bytes()));
                found = true;
            }
            if !found && !is_unset(value) {
                lines.push(Some(Cow::Owned(format!("{key}{value}").into_bytes())));
            }
        }
        let mut out = Vec::with_capacity(text.len() + 64);
        for line in lines.into_iter().flatten() {
            out.extend_from_slice(&line);
            out.push(b'\n');
        }
        out
    }

    /// `saveSystemConf`: writes the changed keys back (see
    /// [`saved_text`](Self::saved_text)); `false` when nothing changed or
    /// the file cannot be read (Batocera does not create it).
    ///
    /// Not in Batocera: a file that would get the content it holds is not
    /// written (a key set to the value it had, or emptied without a line:
    /// the menus' save functions store `""` for an unset key, run when a
    /// reload deletes the menus). Batocera rewrites it identical.
    pub fn save(&mut self) -> bool {
        if self.changed.is_empty() {
            return false;
        }
        let Ok(current) = std::fs::read(&self.path) else {
            log::error!("Unable to open for saving :  {}", self.path);
            return false;
        };
        // (as bytes, not converted to UTF-8: see `saved_text`)
        let text = self.saved_text(&current);
        if text == current {
            self.changed.clear();
            return false;
        }
        // Batocera writes a temporary file and copies it over the file;
        // here an atomic replacement that keeps links and permissions
        if let Err(e) = file_system_util::write_file_atomic(&self.path, &text) {
            log::error!("Unable to open for saving :  {}: {e}", self.path);
            return false;
        }
        self.changed.clear();
        true
    }
}

/// The `batocera.conf` of the current home folder, loaded on first use.
static CONF: Mutex<Option<ConfFile>> = Mutex::new(None);

/// The number of changes of `batocera.conf`'s values so far (loads and
/// changing [`set`]s).
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// Not in Batocera (performance): the number of changes of
/// `batocera.conf` so far, for values computed from the system settings
/// (a folder's displayed list). Elsewhere the keys are settings: see
/// [`settings::generation`].
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Relaxed)
}

/// Calls `f` with `batocera.conf` on a Batocera installation (loaded on
/// first use); `None` elsewhere, where the keys are settings.
fn with_conf<R>(f: impl FnOnce(&mut ConfFile) -> R) -> Option<R> {
    if !installation::is_batocera() {
        return None;
    }
    let mut conf = CONF.lock().unwrap_or_else(PoisonError::into_inner);
    // the file of the current home folder (it only changes in tests)
    let stale = match &*conf {
        None => true,
        Some(c) => cfg!(test) && c.path != super::paths::get().system_conf,
    };
    if stale {
        *conf = Some(ConfFile::load(&super::paths::get().system_conf));
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
    conf.as_mut().map(f)
}

/// `SystemConf::saveSystemConf`: on a Batocera installation, writes the
/// keys changed since the last save to `batocera.conf`; nothing elsewhere
/// (the keys are saved with the settings). Returns whether it wrote.
pub fn save() -> bool {
    test_lock::assert_read("system_conf::save");
    with_conf(ConfFile::save).unwrap_or(false)
}

/// Forgets the loaded `batocera.conf` (tests).
#[cfg(test)]
pub(crate) fn reset_conf() {
    *CONF.lock().unwrap_or_else(PoisonError::into_inner) = None;
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

// ---- the store ---------------------------------------------------------------

/// `SystemConf::get`: the value of `name`, `""` when it is not set.
pub fn get(name: &str) -> String {
    test_lock::assert_read("system_conf::get");
    if let Some(v) = with_conf(|c| c.get(name).to_owned()) {
        return v;
    }
    settings::get_string_or(map_settings_name(name), "")
}

/// Whether [`get`]`(name)` is `expected`, without the allocation (what a
/// frame asks of a setting it already knows).
#[must_use]
pub fn is(name: &str, expected: &str) -> bool {
    test_lock::assert_read("system_conf::is");
    if let Some(same) = with_conf(|c| c.get(name) == expected) {
        return same;
    }
    settings::get_string_or(map_settings_name(name), "") == expected
}

/// `SystemConf::set`: stores `value`, `""` and `auto` removing the key
/// (an added setting such as `Language` keeps `""` as a value when it
/// has another default). Returns whether the value changed.
pub fn set(name: &str, value: &str) -> bool {
    test_lock::assert_held("system_conf::set");
    if let Some(changed) = with_conf(|c| c.set(name, value)) {
        return changed;
    }
    settings_set(map_settings_name(name), value)
}

/// [`set`] in the settings: `auto` stored as `""`, a key set to its added
/// default (or `""`) removed.
fn settings_set(name: &str, value: &str) -> bool {
    let value = if value == "auto" { "" } else { value };
    let default = match settings::added_default(name) {
        Some(settings::AddedDefault::String(d)) => d,
        _ => "",
    };
    let old = settings::get_string_or(name, default);
    if old == value {
        return false;
    }
    settings::set_string_unless_default(name, value, default);
    true
}

/// `SystemConf::getBool`: `"1"` is true; with `default_value` true,
/// anything but `"0"` is.
pub fn get_bool(name: &str, default_value: bool) -> bool {
    test_lock::assert_read("system_conf::get_bool");
    let is_true = |v: &str| if default_value { v != "0" } else { v == "1" };
    if let Some(v) = with_conf(|c| is_true(c.get(name))) {
        return v;
    }
    settings::with_string(map_settings_name(name), |v| is_true(v.unwrap_or("")))
}

/// `SystemConf::setBool`: `"1"` / `"0"`.
pub fn set_bool(name: &str, value: bool) -> bool {
    set(name, if value { "1" } else { "0" })
}

/// `SystemConf::getKeysStartingWith`.
pub fn keys_starting_with(prefix: &str) -> Vec<String> {
    test_lock::assert_read("system_conf::keys_starting_with");
    if let Some(keys) = with_conf(|c| c.keys_starting_with(prefix)) {
        return keys;
    }
    settings::string_keys_starting_with(prefix)
}

/// The value of a composed setting when it is set (neither empty nor
/// `auto`).
fn lookup(parts: &[&str]) -> Option<String> {
    with_key(parts, |key| {
        settings::with_string(key, |v| v.filter(|v| !is_unset(v)).map(str::to_owned))
    })
}

/// The value of a composed `SystemConf` key when it is set (neither empty
/// nor `auto`): `batocera.conf` on a Batocera installation, else the
/// settings.
fn conf_lookup(parts: &[&str]) -> Option<String> {
    with_key(parts, |key| {
        with_conf(|c| Some(c.get(key)).filter(|v| !is_unset(v)).map(str::to_owned)).unwrap_or_else(
            || settings::with_string(key, |v| v.filter(|v| !is_unset(v)).map(str::to_owned)),
        )
    })
}

/// `FileData::getConfigurationName`: `<system>["<file name>"]`, the file
/// name without its `=` and `#` (they would break a `batocera.conf` line).
#[must_use]
pub fn configuration_name(system: &str, game_path: &str) -> String {
    let file_name = file_system_util::get_file_name(game_path).replace(['=', '#'], "");
    format!("{system}[\"{file_name}\"]")
}

/// MiSTerStation (a disc archive unpacked in place, `mister::unpack`): the
/// game's own options (`<system>["<old file>"].<key>`) follow it to
/// `new_path`. The caller saves (`save`, `settings::save_file`). Returns
/// whether one moved.
#[must_use]
pub fn move_game_settings(system: &str, old_path: &str, new_path: &str) -> bool {
    let old = configuration_name(system, old_path) + ".";
    let new = configuration_name(system, new_path) + ".";
    if old == new {
        return false;
    }
    let mut moved = false;
    for key in keys_starting_with(&old) {
        let value = get(&key);
        set(&format!("{new}{}", &key[old.len()..]), &value);
        set(&key, "");
        moved = true;
    }
    moved
}

/// `FileData::getCurrentGameSetting`: the game's value of `setting`, else
/// its system's, else the global one (`""` when none is set). `system` is
/// the game's own system (the source system for a collection entry).
pub fn get_current_game_setting(system: &str, game_path: &str, setting: &str) -> String {
    test_lock::assert_read("system_conf::get_current_game_setting");
    let game = configuration_name(system, game_path);
    if let Some(v) = conf_lookup(&[&game, ".", setting]) {
        return v;
    }
    if let Some(v) = conf_lookup(&[system, ".", setting]) {
        return v;
    }
    with_key(&["global.", setting], |key| {
        with_conf(|c| c.get(key).to_owned()).unwrap_or_else(|| settings::get_string_or(key, ""))
    })
}

/// The per-system override of a global setting: `<system>.<name>` when it
/// is set (neither empty nor `auto`).
pub fn system_override(system: &str, name: &str) -> Option<String> {
    test_lock::assert_read("system_conf::system_override");
    lookup(&[system, ".", name])
}

/// `SystemData::getBoolSetting`: `<system>.<name>` `"1"` / `"0"` overrides
/// the global bool setting `name`; any other value uses it.
pub fn system_bool_setting(system: &str, name: &str) -> bool {
    test_lock::assert_read("system_conf::system_bool_setting");
    let over = with_key(&[system, ".", name], |key| {
        settings::with_string(key, |v| match v {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        })
    });
    over.unwrap_or_else(|| settings::get_bool(name))
}

/// A string setting with its per-system override (`FolderViewMode`,
/// `ShowFlags`...): `<system>.<name>` when set, else the global `name`.
pub fn system_string_setting(system: &str, name: &str) -> String {
    test_lock::assert_read("system_conf::system_string_setting");
    lookup(&[system, ".", name]).unwrap_or_else(|| settings::get_string(name))
}

/// Sets (or, with `""` / `auto`, removes) the override `<system>.<name>`
/// (a setting on every installation, as Batocera's).
pub fn set_system_override(system: &str, name: &str, value: &str) -> bool {
    test_lock::assert_held("system_conf::set_system_override");
    settings_set(&format!("{system}.{name}"), value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempHome;

    /// The test lock, and a settings instance created from an empty home.
    struct Env {
        _home: TempHome,
    }

    impl Env {
        fn new() -> Self {
            let home = TempHome::new();
            settings::reset();
            let _ = get("create the instance");
            Self { _home: home }
        }
    }

    #[test]
    fn get_set_and_removal() {
        let _env = Env::new();
        assert_eq!(get("global.mstest.core"), "");
        assert!(set("global.mstest.core", "fceumm"));
        assert!(!set("global.mstest.core", "fceumm"));
        assert_eq!(get("global.mstest.core"), "fceumm");
        assert_eq!(
            keys_starting_with("global.mstest."),
            vec!["global.mstest.core"]
        );
        // "auto" and "" remove the key
        assert!(set("global.mstest.core", "auto"));
        assert_eq!(get("global.mstest.core"), "");
        assert!(keys_starting_with("global.mstest.").is_empty());
        assert!(!set("global.mstest.core", ""));
    }

    /// `is` is `get` compared, without the allocation.
    #[test]
    fn is_compares_the_value() {
        let _env = Env::new();
        assert!(is("global.mstest.core", ""));
        assert!(!is("global.mstest.core", "fceumm"));
        assert!(set("global.mstest.core", "fceumm"));
        assert!(is("global.mstest.core", "fceumm"));
        assert!(!is("global.mstest.core", ""));
        assert!(!is("global.mstest.core", "fceum"));
    }

    #[test]
    fn language_is_the_language_setting() {
        let _env = Env::new();
        assert_eq!(get("system.language"), "en_US");
        assert!(set("system.language", "fr_FR"));
        assert_eq!(settings::get_string("Language"), "fr_FR");
        // the default is not stored
        assert!(set("system.language", "en_US"));
        assert!(settings::string_keys_starting_with("Language").is_empty());
        // "" is a value of its own here
        assert!(set("system.language", ""));
        assert_eq!(get("system.language"), "");
        assert_eq!(
            settings::string_keys_starting_with("Language"),
            vec!["Language"]
        );
    }

    #[test]
    fn bools() {
        let _env = Env::new();
        assert!(!get_bool("mstest.flag", false));
        assert!(get_bool("mstest.flag", true));
        set_bool("mstest.flag", true);
        assert_eq!(get("mstest.flag"), "1");
        assert!(get_bool("mstest.flag", false));
        set_bool("mstest.flag", false);
        assert!(!get_bool("mstest.flag", true));
        set("mstest.flag", "yes");
        assert!(!get_bool("mstest.flag", false));
        assert!(get_bool("mstest.flag", true));
    }

    #[test]
    fn configuration_names() {
        assert_eq!(
            configuration_name("snes", "/roms/snes/Super Mario World (U).zip"),
            "snes[\"Super Mario World (U).zip\"]"
        );
        assert_eq!(
            configuration_name("nes", "/r/a=b#c.nes"),
            "nes[\"abc.nes\"]"
        );
    }

    #[test]
    fn game_system_global_cascade() {
        let _env = Env::new();
        let game = "/roms/snes/Game.zip";
        assert_eq!(get_current_game_setting("snes", game, "mstest"), "");
        set("global.mstest", "g");
        assert_eq!(get_current_game_setting("snes", game, "mstest"), "g");
        set("snes.mstest", "s");
        assert_eq!(get_current_game_setting("snes", game, "mstest"), "s");
        assert_eq!(
            get_current_game_setting("nes", "/roms/nes/x.nes", "mstest"),
            "g"
        );
        set("snes[\"Game.zip\"].mstest", "x");
        assert_eq!(get_current_game_setting("snes", game, "mstest"), "x");
        // auto / empty fall through (an "auto" read from a file)
        settings::set_string("snes[\"Game.zip\"].mstest", "auto");
        assert_eq!(get_current_game_setting("snes", game, "mstest"), "s");
        settings::set_string("snes.mstest", "");
        assert_eq!(get_current_game_setting("snes", game, "mstest"), "g");
        // the global value is returned as is
        settings::set_string("global.mstest", "auto");
        assert_eq!(get_current_game_setting("snes", game, "mstest"), "auto");
    }

    #[test]
    fn per_system_overrides() {
        let _env = Env::new();
        settings::set_bool("FavoritesFirst", false);
        assert!(!system_bool_setting("snes", "FavoritesFirst"));
        set_system_override("snes", "FavoritesFirst", "1");
        assert!(system_bool_setting("snes", "FavoritesFirst"));
        assert!(!system_bool_setting("nes", "FavoritesFirst"));
        settings::set_bool("FavoritesFirst", true);
        assert!(system_bool_setting("nes", "FavoritesFirst"));
        set_system_override("nes", "FavoritesFirst", "0");
        assert!(!system_bool_setting("nes", "FavoritesFirst"));
        // other values use the global setting
        set_system_override("nes", "FavoritesFirst", "2");
        assert!(system_bool_setting("nes", "FavoritesFirst"));

        assert_eq!(system_string_setting("snes", "FolderViewMode"), "never");
        set_system_override("snes", "FolderViewMode", "always");
        assert_eq!(system_string_setting("snes", "FolderViewMode"), "always");
        assert_eq!(
            system_override("snes", "FolderViewMode").as_deref(),
            Some("always")
        );
        set_system_override("snes", "FolderViewMode", "auto");
        assert_eq!(system_string_setting("snes", "FolderViewMode"), "never");
        assert_eq!(system_override("snes", "FolderViewMode"), None);
    }

    #[test]
    fn nothing_set_leaves_the_settings_unchanged() {
        let _env = Env::new();
        let before = settings::test_state();
        let _ = get_current_game_setting("snes", "/r/g.zip", "core");
        let _ = system_bool_setting("snes", "ShowFoldersFirst");
        let _ = system_string_setting("snes", "FolderViewMode");
        let _ = get_bool("global.retroachievements", false);
        assert_eq!(settings::test_state(), before);
    }

    #[test]
    fn batocera_conf_lines_are_saved_in_place() {
        let mut conf = ConfFile::default();
        conf.parse(
            "# comment=1\n;x=2\nsystem.language=fr_FR\n#global.ratio=4/3\n\
             audio.device=hdmi\nwifi.ssid=home\nno equal sign\nempty=\n=x\n",
        );
        assert_eq!(conf.get("system.language"), "fr_FR");
        assert_eq!(conf.get("x"), "");
        assert_eq!(conf.get("empty"), "");
        // Batocera's defaults
        assert_eq!(conf.get("system.hostname"), "BATOCERA");
        assert_eq!(conf.get("kodi.enabled"), "1");
        assert!(!conf.set("system.language", "fr_FR"));
        assert!(conf.set("system.language", "de_DE"));
        assert!(conf.set("global.ratio", "16/9"));
        assert!(conf.set("wifi.ssid", "auto"));
        assert!(conf.set("audio.device", ""));
        assert!(conf.set("snes.core", "snes9x"));
        assert!(conf.set("nes.core", ""));
        assert!(conf.set("kodi.enabled", "1"));
        assert_eq!(
            conf.keys_starting_with("wifi."),
            vec!["wifi.ssid".to_owned()]
        );
        assert_eq!(
            conf.saved_text(
                b"# comment=1\n;x=2\nsystem.language=fr_FR\n#global.ratio=4/3\n\
                 audio.device=hdmi\nwifi.ssid=home\nno equal sign\n"
            ),
            // the commented line takes the value; an emptied key's line goes,
            // but audio.device's; new keys at the end; a value set back to
            // its default is still written (Batocera quirk)
            b"# comment=1\n;x=2\nsystem.language=de_DE\nglobal.ratio=16/9\n\
             audio.device=\nno equal sign\nkodi.enabled=1\nsnes.core=snes9x\n"
        );
        // the lines no key changes are written back byte for byte (a
        // Latin-1 SSID, CRLF endings); a last line without a newline gets one
        assert_eq!(
            conf.saved_text(b"wifi2.ssid=Caf\xe9\r\n# \xe9t\xe9\r\nsystem.language=fr_FR\r\nx=1"),
            b"wifi2.ssid=Caf\xe9\r\n# \xe9t\xe9\r\nsystem.language=de_DE\nx=1\n\
              global.ratio=16/9\nkodi.enabled=1\nsnes.core=snes9x\n"
        );
        assert_eq!(
            conf.saved_text(b""),
            b"global.ratio=16/9\nkodi.enabled=1\nsnes.core=snes9x\nsystem.language=de_DE\n"
        );
    }

    /// UPDATE GAMELISTS rewrote `batocera.conf` unchanged (GAME SETTINGS'
    /// save functions store `""` for its unset keys when the reload
    /// deletes the menu): a file that keeps its content is not written.
    #[test]
    fn batocera_conf_kept_as_is_is_not_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("batocera.conf");
        let text = "system.language=fr_FR\n#global.ratio=4/3\n";
        std::fs::write(&path, text).unwrap();
        let inode = || std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap());
        let ino = inode();
        let mut conf = ConfFile::load(path.to_str().unwrap());
        // an unset key emptied, a key set to its value
        assert!(conf.set("global.autosave", ""));
        assert!(!conf.set("system.language", "fr_FR"));
        assert!(!conf.save());
        assert_eq!(inode(), ino);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        // a change is written
        assert!(conf.set("global.autosave", "1"));
        assert!(conf.save());
        assert_ne!(inode(), ino);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{text}global.autosave=1\n")
        );
    }

    /// SEC-7 (Batocera bug fixed): a value with a line break wrote lines
    /// of its own; a startup command naming a game `x<LF>global.bootgame.cmd=...`
    /// came back at the next start as the injected command. Refused.
    #[test]
    fn values_with_line_breaks_are_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("batocera.conf");
        std::fs::write(&path, "system.language=en_US\n").unwrap();
        let path = path.to_str().unwrap();
        let mut conf = ConfFile::load(path);
        assert!(conf.set("global.bootgame.path", "/r/a.zip"));
        for value in [
            "emu \"x\nglobal.bootgame.cmd=touch ran #\" /r/a.zip",
            "emu \rglobal.bootgame.cmd=touch ran",
        ] {
            assert!(!conf.set("global.bootgame.cmd", value));
            assert!(!conf.set("global.bootgame.path", value));
        }
        // a key holding the game's file name
        assert!(!conf.set("snes[\"a\nglobal.bootgame.cmd=x\"].emulator", "b"));
        assert!(conf.save());
        let reloaded = ConfFile::load(path);
        assert_eq!(reloaded.get("global.bootgame.cmd"), "");
        assert_eq!(reloaded.get("global.bootgame.path"), "/r/a.zip");
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "system.language=en_US\nglobal.bootgame.path=/r/a.zip\n"
        );
    }

    #[test]
    fn batocera_installation_uses_batocera_conf() {
        let _env = Env::new();
        crate::core::installation::set_batocera_for_test(true);
        reset_conf();
        let home = file_system_util::get_home_path();
        let path = format!("{home}/batocera.conf");
        std::fs::write(&path, "system.language=fr_FR\n#global.ratio=auto\n").unwrap();
        // system.language is the file's key, not the Language setting
        assert_eq!(get("system.language"), "fr_FR");
        assert_eq!(settings::get_string("Language"), "en_US");
        assert_eq!(get("system.hostname"), "BATOCERA");
        assert!(get_bool("kodi.enabled", false));
        assert!(set("global.ratio", "16/9"));
        assert_eq!(
            get_current_game_setting("snes", "/r/g.zip", "ratio"),
            "16/9"
        );
        assert!(set("snes[\"g.zip\"].ratio", "4/3"));
        assert_eq!(get_current_game_setting("snes", "/r/g.zip", "ratio"), "4/3");
        assert_eq!(
            keys_starting_with("global."),
            vec!["global.ratio".to_owned()]
        );
        // nothing in the settings
        assert!(settings::string_keys_starting_with("global.").is_empty());
        // per-system overrides stay settings
        assert!(set_system_override("snes", "FolderViewMode", "always"));
        assert_eq!(settings::get_string("snes.FolderViewMode"), "always");
        // written with the settings
        std::fs::create_dir_all(crate::core::paths::user_es()).unwrap();
        settings::save_file();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "system.language=fr_FR\nglobal.ratio=16/9\nsnes[\"g.zip\"].ratio=4/3\n"
        );
        assert!(!save());
        // a missing file is not created
        std::fs::remove_file(&path).unwrap();
        reset_conf();
        assert_eq!(get("system.language"), "");
        assert!(set("global.ratio", "4/3"));
        assert!(!save());
        assert!(!std::path::Path::new(&path).exists());
    }
}
