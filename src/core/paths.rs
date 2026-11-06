//! The directory layout (not in ES): Batocera's `Paths`, re-implemented
//! from its behavior. Every folder MiSTerStation's added features use
//! (music, saves, screenshots, decorations, manual...) comes from here, with
//! ES's paths (or Batocera's generic-build paths for the folders ES has
//! not) as defaults, and can be moved by an `emulationstation.ini` file of
//! `key=path` lines.
//!
//! Lean: Batocera looks for the file next to the binary, in
//! `~/.emulationstation` and in its parent (up to three `stat`s at every
//! start); MiSTerStation only reads `~/.emulationstation/emulationstation.ini`
//! (one failed `open` when it is absent), and only the first time a path
//! is asked for: a run that never needs one does no I/O at all.
//!
//! When the file exists, it is applied in two passes, like Batocera:
//!
//! 1. detection: each folder found next to the configuration folder
//!    (`<ini dir>/../<key>`, else `<ini dir>/../system/<key>`; for a
//!    `system.<name>` key, `<ini dir>/<name>` first) is used, `root` becomes
//!    the parent of the configuration folder and `log` the configuration
//!    folder; each file key found as a file in the configuration folder is
//!    used;
//! 2. overrides: each `key=path` line (not starting with `#` or `;`, `\`
//!    read as `/`, relative to the configuration folder, `~/` the home
//!    folder) whose path is an existing folder (an existing file for the
//!    file keys) replaces the value.
//!
//! The `config` key (Batocera's `batocera.conf`) is ignored: system-level
//! keys are kept in `es_settings.cfg` (`core::system_conf`).
//!
//! **On a Batocera installation** (`core::installation`) the defaults are
//! Batocera's own build's ([`Paths::batocera`]): its configuration folder
//! `/userdata/system/configs/emulationstation`, `/userdata/themes`,
//! `/userdata/screenshots`, `/usr/share/emulationstation` for the program
//! data, `batocera.conf` as the system configuration store
//! ([`Paths::system_conf`])... Batocera writes `/userdata` and
//! `/userdata/system` literally; here they are the parent of the home
//! folder and the home folder, which they are under Batocera's launcher
//! (`HOME=/userdata/system`) and in root's shell, so the paths are
//! Batocera's there, and a test run with another `HOME` keeps its files
//! apart. The detection pass is skipped (Batocera overwrites what it finds
//! with its own paths); `emulationstation.ini`, read from the
//! configuration folder, still overrides them.

use std::sync::{Arc, Mutex, PoisonError};

use super::test_lock;
use super::utils::file_system_util as fs;

/// The configuration file's name.
pub const SETTINGS_FILENAME: &str = "emulationstation.ini";

/// The paths (Batocera's `Paths` getters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paths {
    /// `root`: the storage root (parent of the home folder).
    pub root: String,
    /// `log`: the folder of `es_log.txt`.
    pub log: String,
    /// `screenshots`.
    pub screenshots: String,
    /// `saves`: save states.
    pub saves: String,
    /// `system.music`: the bundled music.
    pub music: String,
    /// `music`: the user's music.
    pub user_music: String,
    /// `system.themes`: the system-wide themes (ES's `/etc/emulationstation/themes`).
    pub themes: String,
    /// `themes`: the user's themes (ES's `~/.emulationstation/themes`).
    pub user_themes: String,
    /// `system.padtokey`.
    pub keyboard_mappings: String,
    /// `padtokey`.
    pub user_keyboard_mappings: String,
    /// `system.decorations`: bezel sets.
    pub decorations: String,
    /// `decorations`.
    pub user_decorations: String,
    /// `system.shaders`.
    pub shaders: String,
    /// `shaders`.
    pub user_shaders: String,
    /// `system.videofilters`.
    pub video_filters: String,
    /// `videofilters`.
    pub user_video_filters: String,
    /// `system.retroachievementsounds`.
    pub retroachievement_sounds: String,
    /// `retroachievementsounds`.
    pub user_retroachievement_sounds: String,
    /// `timezones`.
    pub time_zones: String,
    /// The folder of the binary.
    pub emulation_station: String,
    /// The configuration folder, `~/.emulationstation`.
    pub user_emulation_station: String,
    /// `manual`: the user manual file.
    pub user_manual: String,
    /// `versioninfo`: the version file.
    pub version_info: String,
    /// `kodi`: the Kodi binary.
    pub kodi: String,
    /// `config`: Batocera's system configuration file (`batocera.conf`) on
    /// a Batocera installation, empty elsewhere (the system keys are then
    /// kept in `es_settings.cfg`, see `core::system_conf`).
    pub system_conf: String,
}

/// The folder keys, in Batocera's (sorted) order.
const FOLDER_KEYS: &[&str] = &[
    "decorations",
    "log",
    "music",
    "padtokey",
    "retroachievementsounds",
    "root",
    "saves",
    "screenshots",
    "shaders",
    "system.decorations",
    "system.music",
    "system.padtokey",
    "system.retroachievementsounds",
    "system.shaders",
    "system.themes",
    "system.videofilters",
    "themes",
    "timezones",
    "videofilters",
];

/// The file keys.
const FILE_KEYS: &[&str] = &["kodi", "manual", "versioninfo"];

impl Paths {
    /// The defaults: ES's paths, Batocera's generic-build ones for the
    /// folders ES has not, empty for the others.
    pub fn defaults(home: &str, exe: &str) -> Self {
        let user_es = format!("{home}/.emulationstation");
        Self {
            root: fs::get_parent(home),
            log: user_es.clone(),
            themes: "/etc/emulationstation/themes".to_owned(),
            user_themes: format!("{user_es}/themes"),
            music: format!("{user_es}/music"),
            keyboard_mappings: format!("{user_es}/padtokey"),
            user_manual: format!("{user_es}/notice.pdf"),
            emulation_station: exe.to_owned(),
            user_emulation_station: user_es,
            ..Self::default()
        }
    }

    /// Batocera's paths on a Batocera installation (Batocera's `Paths()`
    /// with `BATOCERA` defined), `/userdata/system` being `home` and
    /// `/userdata` its parent (see the module documentation).
    pub fn batocera(home: &str) -> Self {
        let root = fs::get_parent(home);
        Self {
            log: format!("{home}/logs"),
            screenshots: format!("{root}/screenshots"),
            saves: format!("{root}/saves"),
            music: "/usr/share/batocera/music".to_owned(),
            user_music: format!("{root}/music"),
            themes: "/usr/share/emulationstation/themes".to_owned(),
            user_themes: format!("{root}/themes"),
            keyboard_mappings: "/usr/share/evmapy".to_owned(),
            user_keyboard_mappings: format!("{home}/configs/evmapy"),
            decorations: "/usr/share/batocera/datainit/decorations".to_owned(),
            user_decorations: format!("{root}/decorations"),
            shaders: "/usr/share/batocera/shaders/configs".to_owned(),
            user_shaders: format!("{root}/shaders/configs"),
            video_filters: String::new(),
            user_video_filters: String::new(),
            retroachievement_sounds: "/usr/share/libretro/assets/sounds".to_owned(),
            user_retroachievement_sounds: format!("{root}/sounds/retroachievements"),
            time_zones: "/usr/share/zoneinfo/".to_owned(),
            emulation_station: "/usr/share/emulationstation".to_owned(),
            user_emulation_station: format!("{home}/configs/emulationstation"),
            user_manual: "/usr/share/batocera/doc/notice.pdf".to_owned(),
            version_info: "/usr/share/batocera/batocera.version".to_owned(),
            kodi: "/usr/bin/kodi".to_owned(),
            system_conf: format!("{home}/batocera.conf"),
            root,
        }
    }

    /// The field of a key.
    fn field(&mut self, key: &str) -> Option<&mut String> {
        Some(match key {
            "root" => &mut self.root,
            "log" => &mut self.log,
            "screenshots" => &mut self.screenshots,
            "saves" => &mut self.saves,
            "system.music" => &mut self.music,
            "music" => &mut self.user_music,
            "system.themes" => &mut self.themes,
            "themes" => &mut self.user_themes,
            "system.padtokey" => &mut self.keyboard_mappings,
            "padtokey" => &mut self.user_keyboard_mappings,
            "system.decorations" => &mut self.decorations,
            "decorations" => &mut self.user_decorations,
            "system.shaders" => &mut self.shaders,
            "shaders" => &mut self.user_shaders,
            "system.videofilters" => &mut self.video_filters,
            "videofilters" => &mut self.user_video_filters,
            "system.retroachievementsounds" => &mut self.retroachievement_sounds,
            "retroachievementsounds" => &mut self.user_retroachievement_sounds,
            "timezones" => &mut self.time_zones,
            "manual" => &mut self.user_manual,
            "versioninfo" => &mut self.version_info,
            "kodi" => &mut self.kodi,
            _ => return None,
        })
    }

    /// The paths for a home folder and binary folder: the defaults, then
    /// `<home>/.emulationstation/emulationstation.ini` if it exists.
    pub fn load(home: &str, exe: &str) -> Self {
        if super::installation::is_batocera() {
            return Self::load_batocera(home);
        }
        let mut paths = Self::defaults(home, exe);
        let path = format!("{}/{SETTINGS_FILENAME}", paths.user_emulation_station);
        // the read is the existence check: one failed `open` when absent
        let Ok(text) = std::fs::read(&path) else {
            return paths;
        };
        let text = String::from_utf8_lossy(&text);
        let relative_to = paths.user_emulation_station.clone();
        paths.detect(&relative_to);
        paths.apply_overrides(&text, &relative_to);
        log::info!("Paths: loaded {path}");
        paths
    }

    /// [`load`](Self::load) on a Batocera installation: Batocera's paths,
    /// then the overrides of `emulationstation.ini` in its configuration
    /// folder (no detection pass).
    fn load_batocera(home: &str) -> Self {
        let mut paths = Self::batocera(home);
        let path = format!("{}/{SETTINGS_FILENAME}", paths.user_emulation_station);
        if let Ok(text) = std::fs::read(&path) {
            let relative_to = paths.user_emulation_station.clone();
            paths.apply_overrides(&String::from_utf8_lossy(&text), &relative_to);
            log::info!("Paths: loaded {path}");
        }
        paths
    }

    /// The detection pass (see the module documentation).
    fn detect(&mut self, relative_to: &str) {
        let user_es = self.user_emulation_station.clone();
        for &key in FOLDER_KEYS {
            let found = match key {
                "root" => Some(fs::get_parent(relative_to)),
                "log" => Some(user_es.clone()),
                _ => {
                    let candidates = match key.strip_prefix("system.") {
                        Some(name) => [
                            format!("{user_es}/{name}"),
                            format!("{relative_to}/../system/{name}"),
                        ],
                        None => [
                            format!("{relative_to}/../{key}"),
                            format!("{relative_to}/../system/{key}"),
                        ],
                    };
                    candidates
                        .iter()
                        .map(|c| fs::get_canonical_path(c))
                        .find(|dir| fs::is_directory(dir))
                }
            };
            if let (Some(found), Some(field)) = (found, self.field(key)) {
                *field = found;
            }
        }
        for &key in FILE_KEYS {
            let file = fs::resolve_relative_path(key, relative_to, true, true);
            if fs::is_regular_file(&file)
                && let Some(field) = self.field(key)
            {
                *field = file;
            }
        }
    }

    /// The overrides pass (see the module documentation).
    fn apply_overrides(&mut self, text: &str, relative_to: &str) {
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let value = value.replace('\\', "/");
            if key.is_empty() || value.is_empty() {
                continue;
            }
            let path = fs::resolve_relative_path(&value, relative_to, true, true);
            // Batocera bug fixed: Batocera requires a folder for every key,
            // so the file keys (`manual`...) could not be overridden.
            let valid = if FILE_KEYS.contains(&key) {
                fs::is_regular_file(&path)
            } else {
                fs::is_directory(&path)
            };
            if !valid {
                continue;
            }
            if let Some(field) = self.field(key) {
                *field = path;
            }
        }
    }
}

/// The paths, with the home and binary folders and the installation kind
/// they were computed for.
type Cached = (String, String, bool, Arc<Paths>);

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// The paths of the current home folder: computed on first use (see the
/// module documentation), again if the home folder changed.
pub fn get() -> Arc<Paths> {
    test_lock::assert_read("paths::get");
    let home = fs::get_home_path();
    let exe = fs::get_exe_path();
    let batocera = super::installation::is_batocera();
    if let Some((h, e, b, paths)) = &*CACHE.lock().unwrap_or_else(PoisonError::into_inner)
        && *h == home
        && *e == exe
        && *b == batocera
    {
        return paths.clone();
    }
    let paths = Arc::new(Paths::load(&home, &exe));
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) =
        Some((home, exe, batocera, paths.clone()));
    paths
}

/// The configuration folder: ES's `~/.emulationstation`, Batocera's
/// `/userdata/system/configs/emulationstation` on a Batocera installation
/// (Batocera's `Paths::getUserEmulationStationPath`): `user_emulation_station`
/// of [`get`], which `emulationstation.ini` never moves, computed from the
/// home folder without reading that file (the configuration files are
/// found before the other paths are needed).
pub fn user_es() -> String {
    let home = fs::get_home_path();
    if super::installation::is_batocera() {
        home + "/configs/emulationstation"
    } else {
        home + "/.emulationstation"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_ini(home: &std::path::Path, text: &str) {
        std::fs::create_dir_all(home.join(".emulationstation")).unwrap();
        std::fs::write(home.join(".emulationstation").join(SETTINGS_FILENAME), text).unwrap();
    }

    #[test]
    fn defaults_are_es_paths() {
        let _lock = test_lock::lock();
        let p = Paths::load("/nonexistent/home/pi", "/opt/ms");
        assert_eq!(p, Paths::defaults("/nonexistent/home/pi", "/opt/ms"));
        assert_eq!(p.root, "/nonexistent/home");
        assert_eq!(
            p.user_emulation_station,
            "/nonexistent/home/pi/.emulationstation"
        );
        assert_eq!(p.log, p.user_emulation_station);
        assert_eq!(p.themes, "/etc/emulationstation/themes");
        assert_eq!(
            p.user_themes,
            "/nonexistent/home/pi/.emulationstation/themes"
        );
        assert_eq!(p.music, "/nonexistent/home/pi/.emulationstation/music");
        assert_eq!(p.user_music, "");
        assert_eq!(p.saves, "");
        assert_eq!(p.emulation_station, "/opt/ms");
        assert_eq!(p.system_conf, "");
    }

    #[test]
    fn batocera_installation_uses_batocera_s_paths() {
        let _lock = test_lock::lock();
        crate::core::installation::set_batocera_for_test(true);
        let p = Paths::load("/nonexistent/userdata/system", "/opt/ms");
        assert_eq!(p, Paths::batocera("/nonexistent/userdata/system"));
        // under Batocera's launcher, HOME is /userdata/system
        let p = Paths::batocera("/userdata/system");
        assert_eq!(p.root, "/userdata");
        assert_eq!(
            p.user_emulation_station,
            "/userdata/system/configs/emulationstation"
        );
        assert_eq!(p.emulation_station, "/usr/share/emulationstation");
        assert_eq!(p.log, "/userdata/system/logs");
        assert_eq!(p.screenshots, "/userdata/screenshots");
        assert_eq!(p.saves, "/userdata/saves");
        assert_eq!(p.music, "/usr/share/batocera/music");
        assert_eq!(p.user_music, "/userdata/music");
        assert_eq!(p.themes, "/usr/share/emulationstation/themes");
        assert_eq!(p.user_themes, "/userdata/themes");
        assert_eq!(p.keyboard_mappings, "/usr/share/evmapy");
        assert_eq!(p.user_keyboard_mappings, "/userdata/system/configs/evmapy");
        assert_eq!(p.decorations, "/usr/share/batocera/datainit/decorations");
        assert_eq!(p.user_decorations, "/userdata/decorations");
        assert_eq!(p.shaders, "/usr/share/batocera/shaders/configs");
        assert_eq!(p.user_shaders, "/userdata/shaders/configs");
        assert_eq!(p.time_zones, "/usr/share/zoneinfo/");
        assert_eq!(
            p.retroachievement_sounds,
            "/usr/share/libretro/assets/sounds"
        );
        assert_eq!(
            p.user_retroachievement_sounds,
            "/userdata/sounds/retroachievements"
        );
        assert_eq!(p.system_conf, "/userdata/system/batocera.conf");
        assert_eq!(p.user_manual, "/usr/share/batocera/doc/notice.pdf");
        assert_eq!(p.version_info, "/usr/share/batocera/batocera.version");
        assert_eq!(p.kodi, "/usr/bin/kodi");
    }

    #[test]
    fn batocera_overrides_come_from_its_configuration_folder() {
        let _lock = fs::test_home_lock();
        crate::core::installation::set_batocera_for_test(true);
        let dir = tempfile::tempdir().unwrap();
        let base = fs::get_canonical_path(dir.path().to_str().unwrap());
        let home = format!("{base}/system");
        let user_es_dir = format!("{home}/configs/emulationstation");
        std::fs::create_dir_all(&user_es_dir).unwrap();
        std::fs::create_dir_all(format!("{base}/shots")).unwrap();
        // a folder ES's detection would take is ignored
        std::fs::create_dir_all(format!("{base}/videofilters")).unwrap();
        std::fs::write(
            format!("{user_es_dir}/{SETTINGS_FILENAME}"),
            format!("screenshots={base}/shots\n"),
        )
        .unwrap();
        fs::set_home_path(&home);
        let p = get();
        assert_eq!(p.screenshots, format!("{base}/shots"));
        assert_eq!(p.user_video_filters, "");
        assert_eq!(user_es(), user_es_dir);
        // the cache follows the installation kind
        crate::core::installation::set_batocera_for_test(false);
        assert_eq!(user_es(), format!("{home}/.emulationstation"));
    }

    #[test]
    fn detection_and_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::get_canonical_path(dir.path().to_str().unwrap());
        let home = format!("{base}/home");
        std::fs::create_dir_all(format!("{base}/home/music")).unwrap();
        std::fs::create_dir_all(format!("{base}/home/system/saves")).unwrap();
        std::fs::create_dir_all(format!("{home}/.emulationstation/decorations")).unwrap();
        std::fs::create_dir_all(format!("{base}/shots")).unwrap();
        std::fs::create_dir_all(format!("{home}/.emulationstation/bezels")).unwrap();
        std::fs::write(format!("{home}/.emulationstation/manual"), "pdf").unwrap();
        std::fs::write(format!("{base}/doc.pdf"), "pdf").unwrap();
        write_ini(
            std::path::Path::new(&home),
            &format!(
                "# comment=1\n; screenshots=/x\nscreenshots={base}/shots\n\
                 decorations=./bezels\nthemes=/does/not/exist\n\
                 versioninfo={base}/doc.pdf\nmanual={base}/shots\nunknown={base}\n\
                 empty=\n=x\nno equal sign\n"
            ),
        );
        let _lock = test_lock::lock();
        let p = Paths::load(&home, "/opt/ms");
        let user_es = format!("{home}/.emulationstation");
        // detection
        assert_eq!(p.root, home);
        assert_eq!(p.log, user_es);
        assert_eq!(p.user_music, format!("{home}/music"));
        assert_eq!(p.saves, format!("{home}/system/saves"));
        assert_eq!(p.decorations, format!("{user_es}/decorations"));
        assert_eq!(p.user_manual, format!("{user_es}/manual"));
        // overrides
        assert_eq!(p.screenshots, format!("{base}/shots"));
        assert_eq!(p.user_decorations, format!("{user_es}/bezels"));
        assert_eq!(p.version_info, format!("{base}/doc.pdf"));
        // a missing folder, or a folder for a file key, is ignored
        assert_eq!(p.user_themes, format!("{user_es}/themes"));
        assert_eq!(p.user_manual, format!("{user_es}/manual"));
    }

    #[test]
    fn global_paths_follow_the_home_folder() {
        let _home = fs::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap().to_owned();
        fs::set_home_path(&home);
        assert_eq!(
            get().user_emulation_station,
            format!("{home}/.emulationstation")
        );
        assert!(Arc::ptr_eq(&get(), &get()));
        let other = tempfile::tempdir().unwrap();
        let other_home = other.path().to_str().unwrap().to_owned();
        std::fs::create_dir_all(other.path().join("saves")).unwrap();
        write_ini(other.path(), "");
        fs::set_home_path(&other_home);
        assert_eq!(
            get().saves,
            format!("{}/saves", fs::get_canonical_path(&other_home))
        );
    }
}
