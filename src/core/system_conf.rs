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
//! Booleans are `"1"` / `"0"` strings ([`get_bool`], [`set_bool`]).
//!
//! Per-system overrides of global settings (`<system>.FavoritesFirst`,
//! `<system>.FolderViewMode`...): [`system_bool_setting`],
//! [`system_string_setting`], [`system_override`].

use std::cell::RefCell;

use super::settings;
use super::test_lock;
use super::utils::file_system_util;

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

/// `SystemConf::get`: the value of `name`, `""` when it is not set.
pub fn get(name: &str) -> String {
    test_lock::assert_read("system_conf::get");
    settings::get_string_or(map_settings_name(name), "")
}

/// `SystemConf::set`: stores `value`, `""` and `auto` removing the key
/// (an added setting such as `Language` keeps `""` as a value when it
/// has another default). Returns whether the value changed.
pub fn set(name: &str, value: &str) -> bool {
    test_lock::assert_held("system_conf::set");
    let name = map_settings_name(name);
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
    settings::with_string(map_settings_name(name), |v| {
        let v = v.unwrap_or("");
        if default_value { v != "0" } else { v == "1" }
    })
}

/// `SystemConf::setBool`: `"1"` / `"0"`.
pub fn set_bool(name: &str, value: bool) -> bool {
    set(name, if value { "1" } else { "0" })
}

/// `SystemConf::getKeysStartingWith`.
pub fn keys_starting_with(prefix: &str) -> Vec<String> {
    test_lock::assert_read("system_conf::keys_starting_with");
    settings::string_keys_starting_with(prefix)
}

/// The value of a composed key when it is set (neither empty nor `auto`).
fn lookup(parts: &[&str]) -> Option<String> {
    with_key(parts, |key| {
        settings::with_string(key, |v| v.filter(|v| !is_unset(v)).map(str::to_owned))
    })
}

/// `FileData::getConfigurationName`: `<system>["<file name>"]`, the file
/// name without its `=` and `#` (they would break a `batocera.conf` line).
pub fn configuration_name(system: &str, game_path: &str) -> String {
    let file_name = file_system_util::get_file_name(game_path).replace(['=', '#'], "");
    format!("{system}[\"{file_name}\"]")
}

/// `FileData::getCurrentGameSetting`: the game's value of `setting`, else
/// its system's, else the global one (`""` when none is set). `system` is
/// the game's own system (the source system for a collection entry).
pub fn get_current_game_setting(system: &str, game_path: &str, setting: &str) -> String {
    test_lock::assert_read("system_conf::get_current_game_setting");
    let game = configuration_name(system, game_path);
    if let Some(v) = lookup(&[&game, ".", setting]) {
        return v;
    }
    if let Some(v) = lookup(&[system, ".", setting]) {
        return v;
    }
    with_key(&["global.", setting], |key| {
        settings::get_string_or(key, "")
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

/// Sets (or, with `""` / `auto`, removes) the override `<system>.<name>`.
pub fn set_system_override(system: &str, name: &str, value: &str) -> bool {
    set(&format!("{system}.{name}"), value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_lock;

    /// The test lock, and a settings instance created from an empty home.
    struct Env {
        _lock: test_lock::TestLock,
        _home: tempfile::TempDir,
    }

    impl Env {
        fn new() -> Self {
            let lock = file_system_util::test_home_lock();
            let home = tempfile::tempdir().unwrap();
            file_system_util::set_home_path(home.path().to_str().unwrap());
            settings::reset();
            let _ = get("create the instance");
            Self {
                _lock: lock,
                _home: home,
            }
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
}
