//! Port of `es-core/src/Settings.{h,cpp}`: the settings singleton
//! (`Settings::getInstance()->getBool("X")` is `settings::get_bool("X")`).
//!
//! The instance is created on first use, like `getInstance()`: defaults,
//! then `~/.emulationstation/es_settings.cfg`. It is process-wide behind a
//! mutex rather than thread-local: ES has a single instance that its worker
//! threads (`ThreadedLoading`, scrapers, video) read too, and a
//! thread-local copy would not see values set at run time (command line
//! options are never saved). Each call holds the lock only for the map
//! access.
//!
//! Preprocessor branches of `setDefaults` (MiSTerStation targets the
//! DE10-Nano and PCs, not a Raspberry Pi): `_RPI_` is **not** defined
//! (`MaxVRAM` 100, `AudioDevice` "Master"); `_OMX_` is the `omxplayer`
//! feature (`ScreenSaverOmxPlayer` true and the `Subtitle*` keys).
//!
//! MiSTerStation additions: the keys of Batocera's features with
//! Batocera's defaults ([`added_default`]), which read as their default
//! when unset and are saved only once changed, so the saved file stays
//! ES's own while they are left alone; non-inserting getters and
//! "remove when default" setters for the keys built at run time
//! (`core::system_conf`).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::scripting;
use super::test_lock;
use super::utils::file_system_util;
use super::utils::input_deps::{self, SettingGetter};
use super::utils::pugixml::{self, XmlDocument, XmlNode};
use super::utils::xml_writer::{self, Writer};

pub const ONE_MINUTE_IN_MS: i32 = 1000 * 60;

/// Where the VSYNC menu row keeps its value across restarts (Batocera
/// saves `VSync` itself; ES never saves it, since it is the `--vsync`
/// command-line option): applied to `VSync` at startup when `--vsync` is
/// not given. Saved only when off, so `es_settings.cfg` stays ES's. In
/// Batocera's form of the file (a Batocera installation) it is read from
/// and written as Batocera's `VSync`.
pub const SAVED_VSYNC: &str = "SavedVSync";

/// Where MiSTer's SCREEN ROTATION row (SYSTEM SETTINGS > DISPLAY) keeps its
/// value across restarts: applied to `ScreenRotate` at startup when
/// `--screenrotate` is not given. [`SCREEN_ROTATE_AUTO`] by default and
/// then not written, so `es_settings.cfg` stays ES's; an explicit 0, 1, 2
/// or 3 is written.
pub const SAVED_SCREEN_ROTATE: &str = "SavedScreenRotate";

/// [`SAVED_SCREEN_ROTATE`]'s AUTO (its default): the screen follows
/// Main_MiSTer's `osd_rotate` (0 degrees outside MiSTer).
pub const SCREEN_ROTATE_AUTO: i32 = -1;

/// The SCREEN OFFSET X row's [`SAVED_SCREEN_ROTATE`]: applied to
/// `ScreenOffsetX` unless `--screenoffset` is given.
pub const SAVED_SCREEN_OFFSET_X: &str = "SavedScreenOffsetX";

/// The SCREEN OFFSET Y row's, applied to `ScreenOffsetY`.
pub const SAVED_SCREEN_OFFSET_Y: &str = "SavedScreenOffsetY";

// these values are NOT saved to es_settings.xml
// since they're set through command-line arguments, and not the in-program settings menu
const SETTINGS_DONT_SAVE: &[&str] = &[
    "Debug",
    "DebugGrid",
    "DebugText",
    "DebugImage",
    "ForceKid",
    "ForceKiosk",
    "IgnoreGamelist",
    "HideConsole",
    "ShowExit",
    "ConfirmQuit",
    "SplashScreen",
    "VSync",
    "FullscreenBorderless",
    "Windowed",
    "WindowWidth",
    "WindowHeight",
    "ScreenWidth",
    "ScreenHeight",
    "ScreenOffsetX",
    "ScreenOffsetY",
    "ScreenRotate",
    "MonitorID",
];

/// The default value of a key MiSTerStation adds to ES's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AddedDefault {
    Bool(bool),
    Int(i32),
    Float(f32),
    String(&'static str),
}

/// The keys MiSTerStation adds to ES's (Batocera's features), with
/// Defaults of ES's own keys follow Batocera's (the owner's decision);
/// the reference tests switch to ES's values ([`use_es_defaults`]) to
/// compare the rest of the settings logic with ES.
static ES_DEFAULTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn batocera_or_es<T>(batocera: T, es: T) -> T {
    if ES_DEFAULTS.load(std::sync::atomic::Ordering::Relaxed) {
        es
    } else {
        batocera
    }
}

/// For the reference tests: the next instance ([`reset`]) uses ES's
/// defaults for the ES keys whose Batocera default differs.
#[doc(hidden)]
pub fn use_es_defaults(es: bool) {
    ES_DEFAULTS.store(es, std::sync::atomic::Ordering::Relaxed);
}

/// The ES keys whose default follows Batocera's, with ES's value.
/// `SortAllSystems` follows it on a Batocera installation only (see
/// [`OFF_BATOCERA_DEFAULTS`]).
pub const BATOCERA_DEFAULTED_KEYS: &[&str] = &[
    "CollectionSystemsAuto",
    "EnableSounds",
    "MaxVRAM",
    "PowerSaverMode",
    "Scraper",
    "ScraperResizeWidth",
    "SortAllSystems",
    "StartupSystem",
    "ThreadedLoading",
    "TransitionStyle",
    "UIMode_passkey",
];

/// Batocera's `MaxVRAM` default (MB) from the system RAM (MB): 128 up
/// to 1 GB (and when the RAM is unknown), 256 up to 2 GB, 384 up to 4 GB,
/// 512 above.
fn default_max_vram(total_ram_mb: u64) -> i32 {
    match total_ram_mb {
        0..=1024 => 128,
        1025..=2048 => 256,
        2049..=4096 => 384,
        _ => 512,
    }
}

/// The system RAM in MB (`sysinfo`), 0 when unknown.
fn total_system_memory_mb() -> u64 {
    let info = rustix::system::sysinfo();
    (info.totalram as u64).saturating_mul(u64::from(info.mem_unit)) / (1024 * 1024)
}

/// Batocera's defaults, sorted by name (byte order; checked by a test).
///
/// Unlike ES's defaults they are not inserted in the maps: the getters fall
/// back to this table (one binary search, no allocation), and `saveFile`
/// skips a key of the table whose value is its default. So an
/// `es_settings.cfg` saved with these keys left alone is byte-identical to
/// ES's, and a key the user changed is saved like any ES setting.
const ADDED_DEFAULTS: &[(&str, AddedDefault)] = {
    use AddedDefault::{Bool as B, Float as F, Int as I, String as S};
    &[
        ("AlternateSplashScreen", S("")),
        ("AntiAliasing", I(0)),
        // Degauss: the display shape game artwork is sized for
        // (`image_component::ARTWORK_ASPECT_RATIO`)
        ("ArtworkAspectRatio", S("")),
        ("AsyncImages", B(true)),
        // upstream 7f5010e5: the brightness box (`window_overlays`)
        ("BrightnessPopup", B(true)),
        ("CheckBiosesAtLaunch", B(true)),
        ("CheevosCheckIndexesAtStart", B(false)),
        ("ClockMode12", B(false)),
        // Degauss: duplicate presses dropped (`backend::debounce`)
        ("DebouncePresses", B(false)),
        ("DefaultGridSize", S("")),
        ("DisabledManualScrapers", S("")),
        ("DrawClock", B(true)),
        ("DrawGunCrosshair", B(true)),
        // MiSTerStation (the owner's decision of 2026-12-18): the engines
        // left out of manual searches unless chosen (Libretro) that the user
        // ticked in INCLUDED SCRAPERS (`scraper::in_manual_search`)
        ("EnabledManualScrapers", S("")),
        ("ExitOnRebootRequired", B(false)),
        ("FavoritesFirst", B(false)),
        ("FirstJoystickOnly", B(false)),
        // Degauss: a folder shows its single game's artwork
        // (`FileData::folder_artwork_game`)
        ("FolderArtworkFromGame", B(false)),
        ("FolderViewMode", S("never")),
        ("FontScale", S("")),
        ("ForceSmallScreen", S("")),
        ("FpsLimit", I(0)),
        ("FullScreenMenu", S("")),
        // Degauss: the tags of the names the game lists show
        // (`views::gamelist::name_tags`)
        ("GameNameDisplay", S("")),
        ("GameOptionsAtNorth", B(false)),
        ("GameTransitionStyle", S("auto")),
        // the owner's decision (not Batocera's): the light guns navigate
        // the menus (`gun_manager::MENU_NAVIGATION`)
        ("GunMenuNavigation", B(true)),
        ("GunMoveTolerence", F(2.5)),
        // Batocera: the button opening the control center with HOTKEY (a
        // Batocera installation)
        ("HOTKEY_CONTROLCENTER", S("a")),
        ("HfsDBPass", S("")),
        ("HfsDBUser", S("")),
        ("HiddenSystems", S("")),
        ("HiddenSystemsShowGames", B(true)),
        ("HideUniqueGroups", B(true)),
        ("HideWindow", B(false)),
        ("HideWindowFullReinit", B(false)),
        ("IGDBClientID", S("")),
        ("IGDBSecret", S("")),
        ("INPUT P1GUID", S("")),
        ("INPUT P1NAME", S("DEFAULT")),
        ("INPUT P1PATH", S("")),
        ("INPUT P2GUID", S("")),
        ("INPUT P2NAME", S("DEFAULT")),
        ("INPUT P2PATH", S("")),
        ("INPUT P3GUID", S("")),
        ("INPUT P3NAME", S("DEFAULT")),
        ("INPUT P3PATH", S("")),
        ("INPUT P4GUID", S("")),
        ("INPUT P4NAME", S("DEFAULT")),
        ("INPUT P4PATH", S("")),
        ("INPUT P5GUID", S("")),
        ("INPUT P5NAME", S("DEFAULT")),
        ("INPUT P5PATH", S("")),
        ("INPUT P6GUID", S("")),
        ("INPUT P6NAME", S("DEFAULT")),
        ("INPUT P6PATH", S("")),
        ("INPUT P7GUID", S("")),
        ("INPUT P7NAME", S("DEFAULT")),
        ("INPUT P7PATH", S("")),
        ("INPUT P8GUID", S("")),
        ("INPUT P8NAME", S("DEFAULT")),
        ("INPUT P8PATH", S("")),
        ("IndexDirectoryDepth", I(0)), // 0 = unlimited
        ("InvertButtons", B(false)),
        // Degauss: X and Y swapped (`input_config::INVERT_XY_BUTTONS`)
        ("InvertXYButtons", B(false)),
        ("Language", S("en_US")),
        ("LastFileBrowserFolder", S("")),
        ("LastSystem", S("")),
        // MiSTerStation: the library index (`app::library_index`), a cache
        // of the systems' folder scans and gamelists; no menu
        ("LibraryIndex", B(true)),
        // MiSTerStation (Degauss parity): the Libretro scraper's local
        // mirror (`scrapers::libretro_scraper`), empty: libretro's servers
        ("LibretroMirror", S("")),
        ("LoadEmptySystems", B(false)),
        ("LogLevel", S("")),
        ("MenuFontScale", S("")),
        // MiSTerStation (Degauss parity): where the MiSTer Artwork scraper
        // finds the databases (`scrapers::mister_artwork_scraper`), empty:
        // the `docs` folders of the SD card and the USB drives
        ("MiSTerArtworkFolder", S("")),
        // MiSTer mode: AUTO's core build, "standard" or "retroachievements"
        // first (`mister::core_variants`, EMULATOR SETTINGS)
        ("MiSTerCorePreference", S("standard")),
        // MiSTerStation (Degauss parity): GAMELIST OPTIONS > HIDE ARCADE
        // GAMES WITHOUT ROMS, MiSTer mode (`mister::arcade_roms`)
        ("MiSTerHideArcadeWithoutRoms", B(false)),
        // MiSTer mode: PHYSICAL DISCS (SYSTEM SETTINGS > STORAGE), "off",
        // "ask" or "auto" (`mister::system::disc`)
        ("MiSTerPhysicalDiscs", S("off")),
        // MiSTerStation (Degauss parity): GAMELIST OPTIONS > SHOW
        // MULTI-GAME ZIPS AS FOLDERS, MiSTer mode (`mister::zip_library`)
        ("MiSTerZipFolders", B(false)),
        ("MusicVolume", I(128)),
        // Batocera's netplay (a Batocera installation)
        ("NetPlayAutomaticallyCreateLobby", B(false)),
        ("NetPlayCheckIndexesAtStart", B(false)),
        ("NetPlayShowMissingGames", B(false)),
        ("NetPlayShowOnlyRelayServerGames", B(false)),
        ("OptimizeVRAM", B(true)),
        ("OptimizeVideo", B(true)),
        // Batocera installation: SYSTEM SETTINGS > OVERCLOCK and FRONTEND
        // DEVELOPER OPTIONS > OVERSCAN (batocera-overclock, batocera-config)
        ("Overclock", S("none")),
        ("Overscan", B(false)),
        // Degauss: personal folders in the system view (`personal_home`)
        ("PersonalHome", B(false)),
        ("PortableCollections", B(false)),
        ("PreloadMedias", B(false)),
        // Degauss: the artwork around the selected game read at rest
        // (`views::artwork_prefetch`); on by default, unlike Degauss's
        // (owner's decision of 2026-12-24)
        ("PreloadNeighbourArtwork", B(true)),
        ("PreloadUI", B(false)),
        ("PublicWebAccess", B(false)),
        ("QuickJumpLetter", B(false)),
        ("RecentlyScrappedFilter", I(3)),
        ("RemoveMultiDiskContent", B(true)),
        ("RetroachievementsMenuitem", B(true)),
        ("RightStickVolume", B(true)),
        // MiSTer SYSTEM SETTINGS > DISPLAY (`ScreenOffsetX/Y` and
        // `ScreenRotate` are ES's command-line options, never saved): read
        // at startup unless `--screenoffset` / `--screenrotate` is given
        ("SavedScreenOffsetX", I(0)),
        ("SavedScreenOffsetY", I(0)),
        ("SavedScreenRotate", I(SCREEN_ROTATE_AUTO)),
        // the VSYNC menu row's value (Batocera saves `VSync`, which is ES's
        // `--vsync` and never saved): read at startup unless `--vsync` is given
        ("SavedVSync", B(true)),
        ("ScrapeBezel", B(false)),
        ("ScrapeBoxBack", B(false)),
        ("ScrapeCartridge", B(false)),
        ("ScrapeDescription", B(true)),
        ("ScrapeFanart", B(false)),
        ("ScrapeManual", B(false)),
        ("ScrapeMap", B(false)),
        ("ScrapeNames", B(true)),
        ("ScrapeOverWrite", B(true)),
        ("ScrapePadToKey", B(true)),
        ("ScrapeShortTitle", B(false)),
        ("ScrapeTitleShot", B(false)),
        ("ScrapeVideos", B(false)),
        ("ScraperMediaFilter", I(1)),
        ("ScraperRegion", S("")),
        ("ScrapperImageSrc", S("ss")),
        ("ScrapperLogoSrc", S("wheel")),
        ("ScrapperThumbSrc", S("box-2D")),
        ("ScreenSaverDateFormat", S("%Y-%m-%d")),
        ("ScreenSaverDateTime", B(false)),
        ("ScreenSaverDecorations", S("systems")),
        ("ScreenSaverMarquee", B(true)),
        ("ScreenSaverTimeFormat", S("%H:%M:%S")),
        ("ScreenScraperPass", S("")),
        ("ScreenScraperUser", S("")),
        ("ScrollLoadMedias", B(false)),
        ("ShowBattery", S("text")),
        ("ShowCheevosIcon", B(true)),
        ("ShowControllerActivity", B(true)),
        ("ShowControllerBattery", B(true)),
        ("ShowControllerNotifications", B(true)),
        ("ShowFilenames", B(false)),
        ("ShowFlags", S("")),
        ("ShowFoldersFirst", B(true)),
        ("ShowGunIconOnGames", B(true)),
        ("ShowGunsNotifications", B(true)),
        ("ShowManualIcon", B(false)),
        ("ShowNetworkIndicator", B(true)),
        ("ShowParentFolder", B(true)),
        ("ShowSaveStates", B(false)),
        ("ShowSpinnerIconOnGames", B(true)),
        ("ShowTags", S("")),
        ("ShowTrackballIconOnGames", B(true)),
        ("ShowWheelIconOnGames", B(true)),
        // MiSTer mode: the Sinden cores database was offered
        // (`guis::mister::sinden_cores`)
        ("SindenCoresOffered", B(false)),
        // the Sinden driver's program (`core::sinden::program`; empty:
        // next to MiSTerStation on a MiSTer, else in PATH), and the MiSTer
        // updater installing it before a Sinden was ever plugged
        // (`update::sinden_driver`); in the file only, no menu row
        ("SindenDriverInstall", B(false)),
        ("SindenDriverPath", S("")),
        ("SlideshowScreenSaverCustomVideoSource", B(false)),
        ("SlideshowScreenSaverGameName", B(true)),
        ("SlideshowScreenSaverVideoDir", S("")),
        ("SlideshowScreenSaverVideoRecurse", B(false)),
        ("SortSystems", S("manufacturer")),
        ("SplashScreenProgress", B(true)),
        // Degauss: a countdown before the startup game
        // (`gui_startup_game`)
        ("StartupGamePrompt", B(false)),
        ("StartupOnGameList", B(false)),
        ("StopMusicOnScreenSaver", B(true)),
        ("TTS", B(false)),
        // Degauss: the sideways scrolling speed of the texts
        // (`text_component::TEXT_SCROLL_SPEED`)
        ("TextScrollSpeed", S("normal")),
        ("ThemeColorSet", S("")),
        ("ThemeDialect", S("auto")),
        ("ThemeGamelistView", S("")),
        ("ThemeIconSet", S("")),
        ("ThemeMenu", S("")),
        ("ThemeRegionName", S("")),
        ("ThemeSystemView", S("")),
        ("UseCustomCollectionsSystemEx", S("")),
        ("UseFileCache", B(true)),
        ("UseOSK", B(true)),
        ("VideoLowersMusic", B(true)),
        ("VolumePopup", B(true)),
        // Batocera runs its web API at every start; off a Batocera
        // installation see `OFF_BATOCERA_DEFAULTS`
        ("WebApi", B(true)),
        ("WebApiDestructive", B(false)),
        ("WebApiToken", S("")),
        ("audio.audius.playlist", S("")),
        ("audio.bgmusic", B(true)),
        ("audio.display_titles", B(true)),
        ("audio.display_titles_time", I(10)),
        ("audio.ingame_volume", I(70)),
        ("audio.jellyfin.playlist", S("")),
        ("audio.persystem", B(false)),
        ("audio.plex.playlist", S("")),
        ("audio.radio.playlist", S("")),
        ("audio.source", S("")),
        ("audio.stream_in_games", B(false)),
        ("audio.thememusics", B(true)),
        ("audio.useFavoriteMusic", B(false)),
        // Batocera's automatic check for updates (`batocera.conf`: 1),
        // a `SystemConf` key (`app::update_check`)
        ("updates.enabled", S("1")),
    ]
};

/// Added keys set from the command line (`--exit-on-reboot-required`,
/// `--splash-image`): never saved, whatever their type (ES's own list
/// keeps its quirk of not applying to strings).
const ADDED_DONT_SAVE: &[&str] = &["AlternateSplashScreen", "ExitOnRebootRequired"];

/// Keys earlier MiSTerStation versions had and no longer read: an
/// `es_settings.cfg` holding one still loads (the key goes to the maps like
/// any unknown key, and nothing reads it), and it is left out of the next
/// save so it does not linger in the file.
///
/// * `MiSTerSystemMenus`: turned the MiSTer system menus on (off by
///   default). They are always shown in MiSTer mode now: Batocera's
///   behavior, with no switch to turn it off.
const REMOVED_KEYS: &[&str] = &["MiSTerSystemMenus"];

/// Added keys saved even at their default once stored: their default
/// depends on the theme and the installation, so a value the user chose
/// must be kept as such (`AsyncImages`, see
/// `texture_resource::async_images`).
const ADDED_SAVED_AT_DEFAULT: &[&str] = &["AsyncImages"];

/// The added keys whose default in [`ADDED_DEFAULTS`] (Batocera's) holds
/// on a Batocera installation only, with their default elsewhere (RetroPie
/// / ES files, MiSTer), the owner's decisions of 2026-11-11:
///
/// * `SortSystems` `""`: ES's system order (with ES's `SortAllSystems`
///   off, see [`Settings::set_defaults`]), where Batocera sorts by
///   manufacturer;
/// * `WebApi` off: the web API runs at every start on a Batocera
///   installation only, where Batocera's own services call it.
///
/// Sorted by name.
const OFF_BATOCERA_DEFAULTS: &[(&str, AddedDefault)] = &[
    ("SortSystems", AddedDefault::String("")),
    ("WebApi", AddedDefault::Bool(false)),
];

/// The default of a key MiSTerStation adds to ES's, if `name` is one: on
/// the installation MiSTerStation runs on for the keys of
/// [`OFF_BATOCERA_DEFAULTS`] (an atomic load once the installation is
/// known).
pub fn added_default(name: &str) -> Option<AddedDefault> {
    let i = ADDED_DEFAULTS
        .binary_search_by(|(key, _)| (*key).cmp(name))
        .ok()?;
    if let Ok(j) = OFF_BATOCERA_DEFAULTS.binary_search_by(|(key, _)| (*key).cmp(name))
        && !super::installation::is_batocera()
    {
        return Some(OFF_BATOCERA_DEFAULTS[j].1);
    }
    Some(ADDED_DEFAULTS[i].1)
}

/// Whether `saveFile` leaves out an entry of the added keys: on the
/// added "don't save" list, or `is_default` of its default (unless saved
/// at its default).
fn added_unsaved(name: &str, is_default: impl FnOnce(AddedDefault) -> bool) -> bool {
    ADDED_DONT_SAVE.contains(&name)
        || REMOVED_KEYS.contains(&name)
        || (!ADDED_SAVED_AT_DEFAULT.contains(&name) && added_default(name).is_some_and(is_default))
}

/// Batocera's "don't save" keys that are not on ES's list: left out of
/// Batocera's form of the file (`to_xml_batocera`).
const BATOCERA_DONT_SAVE: &[&str] = &[
    "AlternateSplashScreen",
    "BuildMultiDiskContentCache",
    "DebugMouse",
    "ExitOnRebootRequired",
    "PackGamelists",
    "SplashScreenProgress",
];

/// Batocera 43.1's defaults (`Settings::setDefaults`, a Linux build) of
/// the keys MiSTerStation neither has nor adds, when they are not the
/// type's zero value: a value read from Batocera's file is saved back
/// unless it is this default (without it, `AllImagesAsync=false` read as a
/// key without default holding `false`, and was dropped). Sorted by name.
const BATOCERA_ONLY_DEFAULTS: &[(&str, AddedDefault)] = &[
    ("AllImagesAsync", AddedDefault::Bool(true)),
    ("INPUT P1", AddedDefault::String("DEFAULT")),
    ("INPUT P2", AddedDefault::String("DEFAULT")),
    ("INPUT P3", AddedDefault::String("DEFAULT")),
    ("INPUT P4", AddedDefault::String("DEFAULT")),
    ("INPUT P5", AddedDefault::String("DEFAULT")),
    ("SystemVolume", AddedDefault::Int(95)),
];

/// [`BATOCERA_ONLY_DEFAULTS`]'s default of `name`, if it is one.
fn batocera_only_default(name: &str) -> Option<AddedDefault> {
    BATOCERA_ONLY_DEFAULTS
        .binary_search_by(|(key, _)| (*key).cmp(name))
        .ok()
        .map(|i| BATOCERA_ONLY_DEFAULTS[i].1)
}

/// The keys whose default here differs from Batocera 43.1's on the
/// Raspberry Pi: `HideWindow` (Batocera: true outside x86), `MaxVRAM`
/// (Batocera 43.1: by board, here by RAM as in later Batocera versions).
/// A value of these read from the settings file is saved back in
/// Batocera's form even when it is our default, since it is not
/// Batocera's.
const BATOCERA_DIFFERING_DEFAULTS: [&str; 2] = ["HideWindow", "MaxVRAM"];

/// `class Settings`: the maps (`std::map`, ordered by key). Two instances
/// are equal when their maps are.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    bool_map: BTreeMap<String, bool>,
    int_map: BTreeMap<String, i32>,
    float_map: BTreeMap<String, f32>,
    string_map: BTreeMap<String, String>,
    map_int_map: BTreeMap<String, BTreeMap<String, i32>>,
    /// Bit `i`: the `i`-th key of [`BATOCERA_DIFFERING_DEFAULTS`] was read
    /// from the settings file. Not in ES.
    differing_from_file: u8,
    /// What the settings file holds compared with these values. Not in ES
    /// (see [`save_file_to`](Self::save_file_to)).
    file_state: FileState,
}

/// The settings holding a secret: `es_settings.cfg` is written readable
/// by its owner only (mode 0600) while one of them is set.
const SECRET_SETTINGS: [&str; 4] = [
    "ScreenScraperPass",
    "HfsDBPass",
    "IGDBSecret",
    "WebApiToken",
];

/// What `es_settings.cfg` holds compared with the values of a
/// [`Settings`] (Batocera's `mWasChanged`, by content).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum FileState {
    /// Unknown: the next save writes.
    #[default]
    Unknown,
    /// The values read from the file, unchanged since.
    Loaded,
    /// The hash of the content the values gave when last read or written
    /// (taken before the first change after the file was read).
    Saved(u64),
}

/// The hash [`FileState::Saved`] keeps of a content.
fn content_hash(content: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut h);
    h.finish()
}

impl PartialEq for Settings {
    fn eq(&self, other: &Self) -> bool {
        self.bool_map == other.bool_map
            && self.int_map == other.int_map
            && self.float_map == other.float_map
            && self.string_map == other.string_map
            && self.map_int_map == other.map_int_map
    }
}

fn s(v: &str) -> String {
    v.to_owned()
}

/// Appends `value` as `xml_writer::format_int` formats it (`to_string`),
/// without a `String` of its own.
fn push_int(out: &mut String, value: i32) {
    use std::fmt::Write;
    let _ = write!(out, "{value}");
}

/// `~/.emulationstation/es_settings.cfg` (Batocera's configuration folder on
/// a Batocera installation).
fn settings_path() -> String {
    super::paths::user_es() + "/es_settings.cfg"
}

impl Settings {
    /// `Settings()`: defaults, then the settings file.
    fn new() -> Self {
        let mut settings = Self::default();
        settings.set_defaults();
        // A missing or unparseable file leaves the state unknown, so the
        // first save writes it (ES writes at every save; ES's file is
        // created by the first one).
        if settings.load_file_from(&settings_path()) {
            settings.file_state = FileState::Loaded;
        }
        settings
    }

    /// `setDefaults`: Clear everything and load default values.
    ///
    /// ES quirk: only the bool and int maps are cleared.
    pub fn set_defaults(&mut self) {
        self.bool_map.clear();
        self.int_map.clear();

        let b = &mut self.bool_map;
        let i = &mut self.int_map;
        let st = &mut self.string_map;

        b.insert(s("BackgroundJoystickInput"), false);
        b.insert(s("ParseGamelistOnly"), false);
        b.insert(s("AsyncFileIO"), false);
        b.insert(s("ShowHiddenFiles"), false);
        b.insert(s("DrawFramerate"), false);
        b.insert(s("ShowExit"), true);
        b.insert(s("ConfirmQuit"), true);
        b.insert(s("FullscreenBorderless"), false);
        b.insert(s("Windowed"), false);
        b.insert(s("SplashScreen"), true);
        st.insert(s("StartupSystem"), s(batocera_or_es("lastsystem", "")));
        b.insert(s("DisableKidStartMenu"), true);

        b.insert(s("VSync"), true);

        b.insert(s("EnableSounds"), batocera_or_es(false, true));
        b.insert(s("ShowHelpPrompts"), true);
        b.insert(s("DoublePressRemovesFromFavs"), false);
        b.insert(s("ScrapeRatings"), true);
        b.insert(s("IgnoreGamelist"), false);
        b.insert(s("HideConsole"), true);
        b.insert(s("QuickSystemSelect"), true);
        b.insert(s("MoveCarousel"), true);

        b.insert(s("ThreadedLoading"), batocera_or_es(true, false));

        b.insert(s("Debug"), false);
        b.insert(s("DebugGrid"), false);
        b.insert(s("DebugText"), false);
        b.insert(s("DebugImage"), false);

        i.insert(s("ScreenSaverTime"), 5 * ONE_MINUTE_IN_MS);
        #[allow(clippy::erasing_op)]
        i.insert(s("SystemSleepTime"), 0 * ONE_MINUTE_IN_MS);
        b.insert(s("SystemSleepTimeHintDisplayed"), false);
        i.insert(s("ScraperResizeWidth"), batocera_or_es(640, 400));
        i.insert(s("ScraperResizeHeight"), 0);
        // Batocera's default scales with the system RAM (ES: 80 on a
        // Raspberry Pi build, 100 otherwise)
        i.insert(
            s("MaxVRAM"),
            batocera_or_es(default_max_vram(total_system_memory_mb()), 100),
        );

        st.insert(s("TransitionStyle"), s(batocera_or_es("auto", "fade")));
        st.insert(s("ThemeSet"), s(""));
        st.insert(s("ScreenSaverBehavior"), s("dim"));
        st.insert(
            s("Scraper"),
            s(batocera_or_es("ScreenScraper", "TheGamesDB")),
        );
        st.insert(s("GamelistViewStyle"), s("automatic"));
        st.insert(s("SaveGamelistsMode"), s("on exit"));

        b.insert(s("ScreenSaverControls"), true);
        st.insert(s("ScreenSaverGameInfo"), s("never"));
        b.insert(s("StretchVideoOnScreenSaver"), false);
        // Batocera: `default` (its power saver wakes every 40 ms in
        // standby, see `power_saver::get_timeout`)
        st.insert(
            s("PowerSaverMode"),
            s(batocera_or_es("default", "disabled")),
        );

        i.insert(s("ScreenSaverSwapMediaTimeout"), 10000);
        b.insert(s("SlideshowScreenSaverStretch"), false);
        st.insert(
            s("SlideshowScreenSaverBackgroundAudioFile"),
            super::paths::user_es() + "/slideshow/audio/slideshow_bg.wav",
        );
        b.insert(s("SlideshowScreenSaverCustomMediaSource"), false);
        st.insert(
            s("SlideshowScreenSaverMediaDir"),
            super::paths::user_es() + "/slideshow/media",
        );
        st.insert(s("SlideshowScreenSaverImageFilter"), s(".png,.jpg"));
        st.insert(s("SlideshowScreenSaverVideoFilter"), s(".mp4,.avi"));
        b.insert(s("SlideshowScreenSaverRecurse"), false);

        // This setting only applies to raspberry pi but set it for all platforms so
        // we don't get a warning if we encounter it on a different platform
        b.insert(s("VideoOmxPlayer"), false);
        if cfg!(feature = "omxplayer") {
            // _OMX_: we're defaulting to OMX Player for full screen video on the Pi
            b.insert(s("ScreenSaverOmxPlayer"), true);
            // use OMX Player defaults
            st.insert(
                s("SubtitleFont"),
                s("/usr/share/fonts/truetype/freefont/FreeSans.ttf"),
            );
            st.insert(
                s("SubtitleItalicFont"),
                s("/usr/share/fonts/truetype/freefont/FreeSansOblique.ttf"),
            );
            i.insert(s("SubtitleSize"), 55);
            st.insert(s("SubtitleAlignment"), s("left"));
        } else {
            b.insert(s("ScreenSaverOmxPlayer"), false);
        }

        i.insert(s("ScreenSaverSwapVideoTimeout"), 30000);

        b.insert(s("VideoAudio"), true);
        b.insert(s("ScreenSaverVideoMute"), false);
        st.insert(s("VlcScreenSaverResolution"), s("original"));
        // Audio out device for Video playback using OMX player.
        st.insert(s("OMXAudioDev"), s("both"));
        i.insert(s("RandomCollectionMaxGames"), 0); // 0 == no limit
        self.map_int_map
            .insert(s("RandomCollectionSystemsAuto"), BTreeMap::new());
        self.map_int_map
            .insert(s("RandomCollectionSystemsCustom"), BTreeMap::new());
        self.map_int_map
            .insert(s("RandomCollectionSystems"), BTreeMap::new());
        st.insert(s("RandomCollectionExclusionCollection"), s(""));
        st.insert(
            s("CollectionSystemsAuto"),
            s(batocera_or_es("all,favorites", "")),
        );
        st.insert(s("CollectionSystemsCustom"), s(""));
        st.insert(s("DefaultScreenSaverCollection"), s(""));
        b.insert(s("CollectionShowSystemInfo"), true);
        // Batocera's default on a Batocera installation (where it only
        // shows in the menu: with `SortSystems` empty Batocera's order
        // applies); ES's elsewhere, so that ES's system order is the
        // default there (owner's decision, 2026-11-11)
        b.insert(
            s("SortAllSystems"),
            batocera_or_es(super::installation::is_batocera(), false),
        );
        b.insert(s("UseCustomCollectionsSystem"), true);
        b.insert(s("BackgroundIndexing"), false);

        b.insert(s("CollectionsShowParenthesisData"), false);

        b.insert(s("LocalArt"), false);

        // Audio out device for volume control
        // #ifdef _RPI_ "HDMI" #else "Master": not a Raspberry Pi build
        st.insert(s("AudioDevice"), s("Master"));

        st.insert(s("AudioCard"), s("default"));
        st.insert(s("UIMode"), s("Full"));
        st.insert(
            s("UIMode_passkey"),
            s(batocera_or_es("aaaba", "uuddlrlrba")),
        );
        b.insert(s("ForceKiosk"), false);
        b.insert(s("ForceKid"), false);
        b.insert(s("ForceDisableFilters"), false);

        i.insert(s("WindowWidth"), 0);
        i.insert(s("WindowHeight"), 0);
        i.insert(s("ScreenWidth"), 0);
        i.insert(s("ScreenHeight"), 0);
        i.insert(s("ScreenOffsetX"), 0);
        i.insert(s("ScreenOffsetY"), 0);
        i.insert(s("ScreenRotate"), 0);
        i.insert(s("MonitorID"), 0);

        b.insert(s("UseFullscreenPaging"), false);

        b.insert(s("IgnoreLeadingArticles"), false);
        //No spaces!  Order is important!
        //"The A Squad" given [a,an,the] will sort as "A Squad", but given [the,a,an] will sort as "Squad"
        st.insert(s("LeadingArticles"), s("a,an,the"));

        // ---- MiSTerStation settings (not in ES) -------------------------
        // Renderer backend: "gl" (OpenGL/GLES, like ES) or "software" (CPU
        // rasterizer, for boards without GPU such as the DE10-Nano).
        st.insert(
            s("Renderer"),
            s(if cfg!(feature = "gl") {
                "gl"
            } else {
                "software"
            }),
        );
        // Display/input platform: "sdl", "desktop" (development window) or
        // "fbdev" (Linux framebuffer + evdev, MiSTer).
        st.insert(
            s("VideoDriver"),
            s(if cfg!(feature = "sdl") {
                "sdl"
            } else if cfg!(feature = "desktop") {
                "desktop"
            } else {
                "fbdev"
            }),
        );
        // Framebuffer device used by the "fbdev" video driver.
        st.insert(s("FbDevice"), s("/dev/fb0"));
        // ---- end of MiSTerStation settings ------------------------------
    }

    /// `saveMap`: one `<type name="" value="" />` per entry not on the
    /// "don't save" list. MiSTerStation: nor an added key left at its
    /// default (`is_default`). `format` writes the value into `value`, a
    /// buffer reused for every entry.
    fn save_map<V>(
        w: &mut Writer,
        value: &mut String,
        map: &BTreeMap<String, V>,
        type_: &str,
        format: impl Fn(&V, &mut String),
        is_default: impl Fn(AddedDefault, &V) -> bool,
    ) {
        for (name, v) in map {
            // key is on the "don't save" list, so don't save it
            if SETTINGS_DONT_SAVE.contains(&name.as_str()) {
                continue;
            }
            if added_unsaved(name, |d| is_default(d, v)) {
                continue;
            }

            value.clear();
            format(v, value);
            w.start_element(type_)
                .attribute("name", name)
                .attribute("value", value);
            w.end_element();
        }
    }

    /// The file `saveFile` writes (`doc.save_file`).
    ///
    /// MiSTerStation: written element by element with [`Writer`], which
    /// gives the bytes of the document ES builds without building it (ES
    /// makes a node and two attributes per setting: about 7 allocations
    /// each, 1,400 for a full file; here one buffer, plus one `String` per
    /// float). A test compares the two.
    pub fn to_xml(&self) -> String {
        let entries = self.bool_map.len()
            + self.int_map.len()
            + self.float_map.len()
            + self.string_map.len()
            + self
                .map_int_map
                .values()
                .map(|m| m.len() + 1)
                .sum::<usize>();
        // a line is about 45 bytes
        let mut w = Writer::with_capacity(64 * (entries + 1));
        let mut value = String::new();

        Self::save_map(
            &mut w,
            &mut value,
            &self.bool_map,
            "bool",
            |v, out| out.push_str(if *v { "true" } else { "false" }),
            |d, v| d == AddedDefault::Bool(*v),
        );
        Self::save_map(
            &mut w,
            &mut value,
            &self.int_map,
            "int",
            |v, out| push_int(out, *v),
            |d, v| d == AddedDefault::Int(*v),
        );
        Self::save_map(
            &mut w,
            &mut value,
            &self.float_map,
            "float",
            |v, out| out.push_str(&xml_writer::format_float(*v)),
            |d, v| d == AddedDefault::Float(*v),
        );

        // ES quirk: strings ignore the "don't save" list
        //saveMap<std::string, std::string>(doc, mStringMap, "string");
        for (name, value) in &self.string_map {
            // MiSTerStation: an added key left at its default is not saved
            if added_unsaved(name, |d| matches!(d, AddedDefault::String(s) if s == value)) {
                continue;
            }
            w.start_element("string")
                .attribute("name", name)
                .attribute("value", value);
            w.end_element();
        }

        self.save_maps(&mut w, &mut value, None);
        w.finish()
    }

    /// The `<map>` elements (ES's map loop); with `defaults`, a map at its
    /// default is left out.
    fn save_maps(&self, w: &mut Writer, value: &mut String, defaults: Option<&Settings>) {
        for (name, map) in &self.map_int_map {
            if defaults.is_some_and(|d| d.map_int_map.get(name) == Some(map)) {
                continue;
            }
            w.start_element("map").attribute("name", name);
            let datatype = "int";
            w.attribute("type", datatype);
            for (key, v) in map {
                // intMap is a <string, int> map
                value.clear();
                push_int(value, *v);
                w.start_element(datatype)
                    .attribute("name", key)
                    .attribute("value", value);
                w.end_element();
            }
            w.end_element();
        }
    }

    /// Whether Batocera's `saveFile` writes `name` holding `v` (its
    /// `saveMap` and string loop): not on its "don't save" list (nor ES's,
    /// nor the keys set from the command line), and not at Batocera's
    /// default: [`BATOCERA_ONLY_DEFAULTS`], then the added keys' defaults,
    /// then ES's (`defaults`); a key without default only when it is not
    /// the type's zero value (`is_zero`).
    ///
    /// A key whose default differs from Batocera's
    /// ([`BATOCERA_DIFFERING_DEFAULTS`]) is also written while it holds the
    /// value read from the file: Batocera wrote it there because it is not
    /// Batocera's default, even when it is ours.
    fn batocera_saves<V: PartialEq>(
        &self,
        name: &str,
        v: &V,
        defaults: &BTreeMap<String, V>,
        is_zero: bool,
        is_default: impl Fn(AddedDefault, &V) -> bool,
    ) -> bool {
        if SETTINGS_DONT_SAVE.contains(&name)
            || BATOCERA_DONT_SAVE.contains(&name)
            || ADDED_DONT_SAVE.contains(&name)
            || REMOVED_KEYS.contains(&name)
        {
            return false;
        }
        if ADDED_SAVED_AT_DEFAULT.contains(&name) || self.holds_file_value(name) {
            return true;
        }
        let at_default = match batocera_only_default(name).or_else(|| added_default(name)) {
            Some(d) => is_default(d, v),
            None => defaults.get(name).map_or(is_zero, |d| d == v),
        };
        !at_default
    }

    /// Whether `name`, a key of [`BATOCERA_DIFFERING_DEFAULTS`], was read
    /// from the settings file.
    fn holds_file_value(&self, name: &str) -> bool {
        BATOCERA_DIFFERING_DEFAULTS
            .iter()
            .position(|k| *k == name)
            .is_some_and(|i| self.differing_from_file & (1 << i) != 0)
    }

    /// The file Batocera's `saveFile` writes, on a Batocera installation,
    /// so that Batocera's own tools and its ES keep reading it: the
    /// settings in a `<config>` element, sorted by name within each type,
    /// only those Batocera would write ([`batocera_saves`](Self::batocera_saves)),
    /// and under Batocera's names where ES renamed a key
    /// (`process_backward_compatibility`, `SavedVSync`): Batocera reads its
    /// own names only.
    pub fn to_xml_batocera(&self) -> String {
        let mut defaults = Settings::default();
        defaults.set_defaults();

        let mut bools: Vec<(&str, bool)> = Vec::new();
        for (name, v) in &self.bool_map {
            if !self.batocera_saves(name, v, &defaults.bool_map, !*v, |d, v| {
                d == AddedDefault::Bool(*v)
            }) {
                continue;
            }
            let name = match name.as_str() {
                SAVED_VSYNC => "VSync",
                "SlideshowScreenSaverCustomMediaSource" => "SlideshowScreenSaverCustomImageSource",
                name => name,
            };
            bools.push((name, *v));
        }
        let mut ints: Vec<(&str, i32)> = Vec::new();
        for (name, v) in &self.int_map {
            if !self.batocera_saves(name, v, &defaults.int_map, *v == 0, |d, v| {
                d == AddedDefault::Int(*v)
            }) {
                continue;
            }
            let name = match name.as_str() {
                "ScreenSaverSwapMediaTimeout" => "ScreenSaverSwapImageTimeout",
                name => name,
            };
            ints.push((name, *v));
        }
        let mut floats: Vec<(&str, f32)> = Vec::new();
        for (name, v) in &self.float_map {
            if self.batocera_saves(name, v, &defaults.float_map, *v == 0.0, |d, v| {
                d == AddedDefault::Float(*v)
            }) {
                floats.push((name, *v));
            }
        }
        let mut strings: Vec<(&str, &str)> = Vec::new();
        for (name, v) in &self.string_map {
            if !self.batocera_saves(
                name,
                v,
                &defaults.string_map,
                v.is_empty(),
                |d, v| matches!(d, AddedDefault::String(s) if s == v),
            ) {
                continue;
            }
            match name.as_str() {
                // Batocera's switch: on (its default) or off
                "SaveGamelistsMode" if v == "never" => bools.push(("SaveGamelistsOnExit", false)),
                "SlideshowScreenSaverMediaDir" => strings.push(("SlideshowScreenSaverImageDir", v)),
                name => strings.push((name, v)),
            }
        }
        // `std::map` order (byte order)
        bools.sort_unstable_by_key(|(name, _)| *name);
        ints.sort_unstable_by_key(|(name, _)| *name);
        floats.sort_unstable_by_key(|(name, _)| *name);
        strings.sort_unstable_by_key(|(name, _)| *name);

        let entries = bools.len() + ints.len() + floats.len() + strings.len();
        let mut w = Writer::with_capacity(64 * (entries + 2));
        let mut value = String::new();
        // root element
        w.start_element("config");
        let write = |w: &mut Writer, type_: &str, name: &str, value: &str| {
            w.start_element(type_)
                .attribute("name", name)
                .attribute("value", value);
            w.end_element();
        };
        for (name, v) in bools {
            write(&mut w, "bool", name, if v { "true" } else { "false" });
        }
        for (name, v) in ints {
            value.clear();
            push_int(&mut value, v);
            write(&mut w, "int", name, &value);
        }
        for (name, v) in floats {
            write(&mut w, "float", name, &xml_writer::format_float(v));
        }
        for (name, v) in strings {
            write(&mut w, "string", name, v);
        }
        // Batocera has no maps: a map at its default is left out
        self.save_maps(&mut w, &mut value, Some(&defaults));
        w.end_element();
        w.finish()
    }

    /// The content `saveFile` writes: ES's form, Batocera's on a Batocera
    /// installation.
    fn file_content(&self) -> String {
        if super::installation::is_batocera() {
            self.to_xml_batocera()
        } else {
            self.to_xml()
        }
    }

    /// Remembers the content of the file before the values change for
    /// the first time since they were read from it (see [`FileState`]).
    fn before_change(&mut self) {
        if self.file_state == FileState::Loaded {
            self.file_state = FileState::Saved(content_hash(&self.file_content()));
        }
    }

    /// `saveFile` of the settings file without the event scripts: whether
    /// the file was written.
    ///
    /// Batocera writes the file only when a value changed since it was
    /// read or written (`mWasChanged`), where ES writes it at every call:
    /// here, as Batocera, nothing is written (nor logged) when the file
    /// would get the content it holds, which also covers a value changed
    /// and set back (UPDATE GAMELISTS turns `ParseGamelistOnly` off for
    /// the reload) and the menus' save functions storing the values they
    /// showed, run when a reload deletes the menus.
    fn save_file_if_changed(&mut self, path: &str) -> bool {
        if self.file_state == FileState::Loaded {
            return false;
        }
        let xml = self.file_content();
        let hash = content_hash(&xml);
        if self.file_state == FileState::Saved(hash) {
            return false;
        }
        if self.write_file(path, &xml) {
            self.file_state = FileState::Saved(hash);
        }
        true
    }

    /// `saveFile` without the event scripts, unconditionally.
    #[cfg(test)]
    fn save_file_to(&self, path: &str) {
        self.write_file(path, &self.file_content());
    }

    /// Whether one of the [`SECRET_SETTINGS`] is set (not empty).
    fn holds_secret(&self) -> bool {
        SECRET_SETTINGS
            .iter()
            .any(|key| self.string_map.get(*key).is_some_and(|v| !v.is_empty()))
    }

    /// Writes `xml` to `path`; whether it was written.
    fn write_file(&self, path: &str, xml: &str) -> bool {
        log::debug!("Settings::saveFile() : Saving Settings to file.");
        // ES bug fixed: pugixml truncates the file in place; written
        // atomically so a power cut keeps the previous file (as
        // `Document::save_file`).
        // (ES does not report a failed save)
        // Security fix (not in ES or Batocera): a file holding a password
        // or a token is readable by its owner only
        let written = if self.holds_secret() {
            file_system_util::write_file_atomic_private(path, xml.as_bytes())
        } else {
            file_system_util::write_file_atomic(path, xml.as_bytes())
        };
        match written {
            Ok(()) => true,
            Err(e) => {
                log::error!("Could not save the settings to \"{path}\": {e}");
                false
            }
        }
    }

    /// `loadFile` from `path`.
    /// Whether a file was read.
    fn load_file_from(&mut self, path: &str) -> bool {
        if !file_system_util::exists(path) {
            return false;
        }

        let mut doc = XmlDocument::new();
        let result = doc.load_file(path);
        if !result.ok() {
            log::error!(
                "Could not parse Settings file!\n   {}",
                result.description()
            );
            // ES bug fixed: the next save writes over the file with the
            // defaults: the user's settings are kept in `.bak`
            file_system_util::keep_unparseable_copy(path);
            return false;
        }

        // attribute(n).as_string()
        fn name(node: XmlNode<'_>) -> &str {
            node.attribute("name").map_or("", |a| a.value())
        }
        fn value(node: XmlNode<'_>) -> &str {
            node.attribute("value").map_or("", |a| a.value())
        }

        // Batocera: its es_settings.cfg wraps the settings in a <config>
        // element; ES's has them at the top level. Both are read (without
        // this, a Batocera file read as empty and was saved back with the
        // defaults only).
        let config = doc.child("config");
        let root = config.unwrap_or_else(|| doc.root());
        let mut from_file = 0;
        let mut mark = |name: &str| {
            if let Some(i) = BATOCERA_DIFFERING_DEFAULTS.iter().position(|k| *k == name) {
                from_file |= 1 << i;
            }
        };
        let mut file_vsync = None;
        for node in root.children_named("bool") {
            mark(name(node));
            let v = pugixml::as_bool(value(node));
            if name(node) == "VSync" {
                file_vsync = Some(v);
            }
            self.set_bool(name(node), v);
        }
        for node in root.children_named("int") {
            mark(name(node));
            self.set_int(name(node), pugixml::as_int(value(node)));
        }
        for node in root.children_named("float") {
            self.set_float(name(node), pugixml::as_float(value(node)));
        }
        for node in root.children_named("string") {
            mark(name(node));
            self.set_string(name(node), value(node));
        }
        self.differing_from_file |= from_file;

        // Batocera saves the VSYNC row as `VSync`, kept here as
        // `SavedVSync` (see `SAVED_VSYNC`; Batocera's form of the file
        // writes it back as `VSync`)
        if config.is_some()
            && let Some(vsync) = file_vsync
        {
            self.set_bool(SAVED_VSYNC, vsync);
        }

        for node in root.children_named("map") {
            let map_name = name(node);
            let map_type = node.attribute("type").map_or("", |a| a.value());
            if map_type == "int" {
                // only supporting int value maps currently
                let mut map = BTreeMap::new();
                for entry in node.children_named(map_type) {
                    map.insert(name(entry).to_owned(), pugixml::as_int(value(entry)));
                }
                self.set_map(map_name, &map);
            } else {
                log::warn!("Map: '{map_name}'. Unsupported data type '{map_type}'. Value ignored!");
            }
        }

        self.process_backward_compatibility();
        true
    }

    /// `setMap`.
    pub fn set_map(&mut self, key: &str, map: &BTreeMap<String, i32>) {
        self.map_int_map.insert(key.to_owned(), map.clone());
    }

    /// `getMap`: logs and returns an empty map for an unknown key.
    pub fn get_map(&self, key: &str) -> BTreeMap<String, i32> {
        match self.map_int_map.get(key) {
            Some(map) => map.clone(),
            None => {
                log::error!("Tried to use undefined setting {key}!");
                BTreeMap::new()
            }
        }
    }

    /// `renameSetting`.
    fn rename_setting<V>(map: &mut BTreeMap<String, V>, old_name: &str, new_name: &str) {
        if let Some(value) = map.remove(old_name) {
            map.insert(new_name.to_owned(), value);
        }
    }

    /// `processBackwardCompatibility`.
    fn process_backward_compatibility(&mut self) {
        {
            // SaveGamelistsOnExit -> SaveGamelistsMode
            if let Some(on_exit) = self.bool_map.remove("SaveGamelistsOnExit") {
                self.string_map.insert(
                    s("SaveGamelistsMode"),
                    s(if on_exit { "on exit" } else { "never" }),
                );
            }
        }

        {
            // ScreenSaverSlideShow Image -> Media
            Self::rename_setting(
                &mut self.int_map,
                "ScreenSaverSwapImageTimeout",
                "ScreenSaverSwapMediaTimeout",
            );
            Self::rename_setting(
                &mut self.bool_map,
                "SlideshowScreenSaverCustomImageSource",
                "SlideshowScreenSaverCustomMediaSource",
            );
            Self::rename_setting(
                &mut self.string_map,
                "SlideshowScreenSaverImageDir",
                "SlideshowScreenSaverMediaDir",
            );
        }
    }

    /// `SETTINGS_GETSET` getter: logs an unknown key, then (ES quirk)
    /// inserts and returns the default value, so the key is saved later.
    fn get<V: Clone + Default>(map: &mut BTreeMap<String, V>, name: &str) -> V {
        if let Some(v) = map.get(name) {
            return v.clone();
        }
        log::error!("Tried to use unset setting {name}!");
        map.entry(name.to_owned()).or_default().clone()
    }

    // MiSTerStation: an added key that is not set reads as its default
    // (`ADDED_DEFAULTS`), without being inserted or logged.
    pub fn get_bool(&mut self, name: &str) -> bool {
        if let Some(v) = self.lookup_bool(name) {
            return v;
        }
        Self::get(&mut self.bool_map, name)
    }
    pub fn get_int(&mut self, name: &str) -> i32 {
        if let Some(v) = self.lookup_int(name) {
            return v;
        }
        Self::get(&mut self.int_map, name)
    }
    pub fn get_float(&mut self, name: &str) -> f32 {
        if let Some(v) = self.lookup_float(name) {
            return v;
        }
        Self::get(&mut self.float_map, name)
    }
    pub fn get_string(&mut self, name: &str) -> String {
        if let Some(v) = self.lookup_string(name) {
            return v.to_owned();
        }
        Self::get(&mut self.string_map, name)
    }

    /// The value set for `name`, else its added default; `None` (nothing
    /// inserted, nothing logged) for a key that is neither. Not in ES.
    pub fn lookup_bool(&self, name: &str) -> Option<bool> {
        self.bool_map
            .get(name)
            .copied()
            .or_else(|| match added_default(name) {
                Some(AddedDefault::Bool(v)) => Some(v),
                _ => None,
            })
    }
    pub fn lookup_int(&self, name: &str) -> Option<i32> {
        self.int_map
            .get(name)
            .copied()
            .or_else(|| match added_default(name) {
                Some(AddedDefault::Int(v)) => Some(v),
                _ => None,
            })
    }
    pub fn lookup_float(&self, name: &str) -> Option<f32> {
        self.float_map
            .get(name)
            .copied()
            .or_else(|| match added_default(name) {
                Some(AddedDefault::Float(v)) => Some(v),
                _ => None,
            })
    }
    pub fn lookup_string(&self, name: &str) -> Option<&str> {
        self.string_map
            .get(name)
            .map(String::as_str)
            .or_else(|| match added_default(name) {
                Some(AddedDefault::String(v)) => Some(v),
                _ => None,
            })
    }

    /// Sets `name`, or removes it when `value` is `default`: for keys built
    /// at run time (`<system>.FavoritesFirst`, `global.<option>`...), which
    /// are then only stored, and saved, while they differ from their
    /// default (Batocera saves only non-default values). Not in ES.
    pub fn set_bool_unless_default(&mut self, name: &str, value: bool, default: bool) {
        if value == default {
            self.bool_map.remove(name);
        } else {
            self.set_bool(name, value);
        }
    }
    pub fn set_int_unless_default(&mut self, name: &str, value: i32, default: i32) {
        if value == default {
            self.int_map.remove(name);
        } else {
            self.set_int(name, value);
        }
    }
    pub fn set_string_unless_default(&mut self, name: &str, value: &str, default: &str) {
        if value == default {
            self.string_map.remove(name);
        } else {
            self.set_string(name, value);
        }
    }

    /// The string keys starting with `prefix`, in order. Not in ES.
    pub fn string_keys_starting_with(&self, prefix: &str) -> Vec<String> {
        self.string_map
            .range::<str, _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, _)| k.clone())
            .collect()
    }
    pub fn set_bool(&mut self, name: &str, value: bool) {
        self.bool_map.insert(name.to_owned(), value);
    }
    pub fn set_int(&mut self, name: &str, value: i32) {
        self.int_map.insert(name.to_owned(), value);
    }
    pub fn set_float(&mut self, name: &str, value: f32) {
        self.float_map.insert(name.to_owned(), value);
    }
    pub fn set_string(&mut self, name: &str, value: &str) {
        self.string_map.insert(name.to_owned(), value.to_owned());
    }
}

/// `Settings::sInstance`.
static INSTANCE: Mutex<Option<Settings>> = Mutex::new(None);

/// `Settings::getInstance()`, for the duration of `f`. Never call another
/// function of this module from `f`.
fn with<R>(f: impl FnOnce(&mut Settings) -> R) -> R {
    let mut instance: MutexGuard<'_, Option<Settings>> =
        INSTANCE.lock().unwrap_or_else(PoisonError::into_inner);
    f(instance.get_or_insert_with(Settings::new))
}

/// [`with`] for a change of the values: also invalidates every thread's
/// lookup cache (see [`GENERATION`]).
fn with_mut<R>(f: impl FnOnce(&mut Settings) -> R) -> R {
    with(|s| {
        s.before_change();
        let r = f(s);
        bump_generation();
        r
    })
}

// ---- Lookup cache (MiSTerStation, not in ES) -------------------------------
//
// ES reads several settings on every frame (`DebugImage` in every
// `ImageComponent::render`, `DebugText` in every `TextComponent::render`,
// `ShowHelpPrompts`, `DrawFramerate`, `ScreenSaverTime`...): each is a
// `std::map` lookup by string, here a mutex and a B-tree walk (about ten
// string comparisons), then a binary search of Batocera's added defaults
// for the keys left at their default. The getters answer from a small
// per-thread cache instead, validated by a generation number that every
// change of a value bumps: the value read is always the one the instance
// holds, so the semantics are ES's (an unset key is still logged and
// inserted, once, by the first read that misses).

/// The number of changes of the values so far, bumped under the instance
/// lock by every setter, `loadFile` and [`reset`]: a cached value read
/// under the lock at generation `g` is current while the generation is
/// still `g`. Starts at 1 (0 marks an empty cache entry). A reader on
/// another thread that synchronized with a setter (channel, join...) sees
/// at least the bumped value (coherence of the atomic), so `Relaxed`
/// suffices.
static GENERATION: AtomicU32 = AtomicU32::new(1);

/// The number of changes of the values so far ([`GENERATION`]): a value
/// computed from the settings at generation `g` is current while it is
/// still `g`.
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Relaxed)
}

/// Invalidates every thread's cache (called under the instance lock).
/// Skips 0 when the counter wraps (after 2^32 changes), which would make
/// the empty entries current.
fn bump_generation() {
    if GENERATION.fetch_add(1, Ordering::Relaxed) == u32::MAX {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Cache entries per thread (a power of two), probed `CACHE_WAYS` at a
/// time from the key's slot: 32 x 64 bytes of thread-local storage.
const CACHE_SLOTS: usize = 32;
const CACHE_WAYS: usize = 4;
/// Longer keys (none of ES's or Batocera's fixed keys) are not cached.
const CACHE_KEY_MAX: usize = 38;

/// The map a cached value comes from (one key can be in several).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum CacheKind {
    Bool,
    Int,
    Float,
}

/// A key's length and its first and last eight bytes (overlapping, or
/// zero-padded under eight bytes): equal words and lengths are equal keys
/// up to 16 bytes, which every per-frame key is, so they compare without
/// a `memcmp`; longer keys also compare their middle bytes.
#[derive(Clone, Copy)]
struct KeyWords {
    head: u64,
    tail: u64,
    len: usize,
}

impl KeyWords {
    fn of(key: &[u8]) -> Self {
        let len = key.len();
        let (head, tail) = if len >= 8 {
            let word = |at: usize| u64::from_le_bytes(key[at..at + 8].try_into().unwrap_or([0; 8]));
            (word(0), word(len - 8))
        } else {
            let w = key.iter().rev().fold(0u64, |w, &b| (w << 8) | u64::from(b));
            (w, w)
        };
        Self { head, tail, len }
    }

    /// The home slot: a hash of the words (collisions share the ways).
    fn slot(&self) -> usize {
        let h = (self.head ^ self.tail.rotate_left(29) ^ self.len as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (h >> (64 - CACHE_SLOTS.trailing_zeros())) as usize
    }

    /// Whether `stored` (a key whose words are `self`'s) is `key`.
    fn middle_matches(&self, stored: &[u8; CACHE_KEY_MAX], key: &[u8]) -> bool {
        self.len <= 16 || stored[8..self.len - 8] == key[8..self.len - 8]
    }
}

/// One cached value: the key (its words, and its bytes inline: no
/// allocation), the value's bits.
#[derive(Clone, Copy)]
struct CacheEntry {
    generation: u32,
    value: u32,
    head: u64,
    tail: u64,
    len: u8,
    kind: CacheKind,
    key: [u8; CACHE_KEY_MAX],
}

const EMPTY_ENTRY: CacheEntry = CacheEntry {
    generation: 0,
    value: 0,
    head: 0,
    tail: 0,
    len: 0,
    kind: CacheKind::Bool,
    key: [0; CACHE_KEY_MAX],
};

/// A thread's cache, with the way the next miss evicts when every way of
/// the slot is current.
struct LookupCache {
    entries: [CacheEntry; CACHE_SLOTS],
    victim: usize,
}

thread_local! {
    static CACHE: RefCell<LookupCache> = const {
        RefCell::new(LookupCache {
            entries: [EMPTY_ENTRY; CACHE_SLOTS],
            victim: 0,
        })
    };
}

/// The value of `name` in the map `kind`, from this thread's cache, else
/// `read` (under the instance lock) and cached.
fn cached(kind: CacheKind, name: &str, read: impl FnOnce(&mut Settings) -> u32) -> u32 {
    let key = name.as_bytes();
    if key.len() > CACHE_KEY_MAX {
        return with(read);
    }
    let words = KeyWords::of(key);
    let home = words.slot();
    let generation = GENERATION.load(Ordering::Relaxed);
    let hit = CACHE.with_borrow(|cache| {
        (0..CACHE_WAYS)
            .map(|way| &cache.entries[(home + way) % CACHE_SLOTS])
            .find(|e| {
                e.generation == generation
                    && e.kind == kind
                    && e.head == words.head
                    && e.tail == words.tail
                    && usize::from(e.len) == words.len
                    && words.middle_matches(&e.key, key)
            })
            .map(|e| e.value)
    });
    if let Some(value) = hit {
        return value;
    }

    // the generation is read under the lock: no change can come between
    // it and the value
    let (generation, value) = with(|s| (GENERATION.load(Ordering::Relaxed), read(s)));
    CACHE.with_borrow_mut(|cache| {
        let way = (0..CACHE_WAYS)
            .find(|&way| cache.entries[(home + way) % CACHE_SLOTS].generation != generation)
            .unwrap_or_else(|| {
                cache.victim = (cache.victim + 1) % CACHE_WAYS;
                cache.victim
            });
        let entry = &mut cache.entries[(home + way) % CACHE_SLOTS];
        *entry = CacheEntry {
            generation,
            value,
            head: words.head,
            tail: words.tail,
            len: key.len() as u8,
            kind,
            key: entry.key,
        };
        entry.key[..key.len()].copy_from_slice(key);
    });
    value
}

/// String values cached per thread (fully associative): 8 x 72 bytes
/// (56 on 32-bit targets), plus
/// the values' buffers.
const STRING_CACHE_SLOTS: usize = 8;

/// One cached string value; `generation` 0 marks an empty entry, or one
/// whose value is lent to a caller (see [`get_string_with`]).
struct StringEntry {
    generation: u32,
    len: u8,
    key: [u8; CACHE_KEY_MAX],
    value: String,
}

/// A thread's string cache, with the entry the next miss evicts when every
/// entry is current.
struct StringCache {
    entries: [StringEntry; STRING_CACHE_SLOTS],
    victim: usize,
}

thread_local! {
    static STRING_CACHE: RefCell<StringCache> = const {
        RefCell::new(StringCache {
            entries: [const {
                StringEntry {
                    generation: 0,
                    len: 0,
                    key: [0; CACHE_KEY_MAX],
                    value: String::new(),
                }
            }; STRING_CACHE_SLOTS],
            victim: 0,
        })
    };
}

/// `getString(name)` lent to `f` instead of copied (ES returns a copy):
/// for the callers that only look at the value, every frame for some
/// (`ScreenSaverBehavior`). Same semantics as [`get_string`]: an unset key
/// is logged and inserted. Not in ES.
///
/// The value comes from this thread's string cache (validated by
/// [`GENERATION`] like the other getters); it is taken out of its entry
/// while `f` runs, so `f` may read settings too.
pub fn get_string_with<R>(name: &str, f: impl FnOnce(&str) -> R) -> R {
    test_lock::assert_read("settings::get_string");
    if input_deps::recording() {
        return get_string_with_unrecorded(name, |v| {
            input_deps::note_setting(SettingGetter::String, name, "", || v.to_owned());
            f(v)
        });
    }
    get_string_with_unrecorded(name, f)
}

/// [`get_string_with`]'s lookup.
fn get_string_with_unrecorded<R>(name: &str, f: impl FnOnce(&str) -> R) -> R {
    let key = name.as_bytes();
    if key.len() > CACHE_KEY_MAX {
        return f(&with(|s| s.get_string(name)));
    }
    let generation = GENERATION.load(Ordering::Relaxed);
    let lent = STRING_CACHE.with_borrow_mut(|cache| {
        let i = cache.entries.iter().position(|e| {
            e.generation == generation
                && usize::from(e.len) == key.len()
                && e.key[..key.len()] == *key
        })?;
        let entry = &mut cache.entries[i];
        entry.generation = 0;
        Some((i, std::mem::take(&mut entry.value)))
    });
    let (slot, generation, value) = match lent {
        Some((i, value)) => (Some(i), generation, value),
        // the generation is read under the lock, with the value
        None => {
            let (generation, value) =
                with(|s| (GENERATION.load(Ordering::Relaxed), s.get_string(name)));
            (None, generation, value)
        }
    };
    let r = f(&value);
    STRING_CACHE.with_borrow_mut(|cache| {
        // back to its entry, unless a read made in `f` took it; else the
        // first entry not current, else the next victim
        let i = slot
            .filter(|&i| cache.entries[i].generation == 0)
            .or_else(|| {
                cache
                    .entries
                    .iter()
                    .position(|e| e.generation != GENERATION.load(Ordering::Relaxed))
            })
            .unwrap_or_else(|| {
                cache.victim = (cache.victim + 1) % STRING_CACHE_SLOTS;
                cache.victim
            });
        let entry = &mut cache.entries[i];
        entry.generation = generation;
        entry.len = key.len() as u8;
        entry.key[..key.len()].copy_from_slice(key);
        entry.value = value;
    });
    r
}

/// Drops the instance: the next use creates a new one (defaults, then the
/// settings file of the current home path), as at the start of a new
/// process. Not in ES; for the reference tests, which compare the loading
/// of `es_settings.cfg` with ES's.
#[doc(hidden)]
pub fn reset() {
    test_lock::assert_held("settings::reset");
    let mut instance = INSTANCE.lock().unwrap_or_else(PoisonError::into_inner);
    *instance = None;
    bump_generation();
}

/// `loadFile`: merges `es_settings.cfg` into the current values.
#[cfg(test)]
pub fn load_file() {
    test_lock::assert_held("settings::load_file");
    let path = settings_path();
    with_mut(|s| s.load_file_from(&path));
}

/// `saveFile`: writes `es_settings.cfg`, then fires the `config-changed`
/// and `settings-changed` events. As Batocera, neither happens when the
/// file already holds the values (see `Settings::save_file_if_changed`).
pub fn save_file() {
    let path = settings_path();
    let written = with(|s| s.save_file_if_changed(&path));
    // Batocera installation: batocera.conf too (Batocera saves it with
    // its menus' settings, `saveSystemConf`, which fires no event);
    // nothing elsewhere
    super::system_conf::save();

    if written {
        scripting::fire_event("config-changed", &[]);
        scripting::fire_event("settings-changed", &[]);
    }
}

pub fn get_bool(name: &str) -> bool {
    test_lock::assert_read("settings::get_bool");
    let v = cached(CacheKind::Bool, name, |s| u32::from(s.get_bool(name))) != 0;
    input_deps::note_setting(SettingGetter::Bool, name, "", || v.to_string());
    v
}
pub fn get_int(name: &str) -> i32 {
    test_lock::assert_read("settings::get_int");
    let v = cached(CacheKind::Int, name, |s| s.get_int(name) as u32) as i32;
    input_deps::note_setting(SettingGetter::Int, name, "", || v.to_string());
    v
}
pub fn get_float(name: &str) -> f32 {
    test_lock::assert_read("settings::get_float");
    let v = f32::from_bits(cached(CacheKind::Float, name, |s| {
        s.get_float(name).to_bits()
    }));
    input_deps::note_setting(SettingGetter::Float, name, "", || v.to_bits().to_string());
    v
}
pub fn get_string(name: &str) -> String {
    get_string_with(name, str::to_owned)
}
pub fn get_map(name: &str) -> BTreeMap<String, i32> {
    test_lock::assert_read("settings::get_map");
    with(|s| s.get_map(name))
}
pub fn set_bool(name: &str, value: bool) {
    test_lock::assert_held("settings::set_bool");
    with_mut(|s| s.set_bool(name, value));
}
pub fn set_int(name: &str, value: i32) {
    test_lock::assert_held("settings::set_int");
    with_mut(|s| s.set_int(name, value));
}
pub fn set_float(name: &str, value: f32) {
    test_lock::assert_held("settings::set_float");
    with_mut(|s| s.set_float(name, value));
}
pub fn set_string(name: &str, value: &str) {
    test_lock::assert_held("settings::set_string");
    with_mut(|s| s.set_string(name, value));
}
pub fn set_map(name: &str, map: &BTreeMap<String, i32>) {
    test_lock::assert_held("settings::set_map");
    with_mut(|s| s.set_map(name, map));
}

// ---- MiSTerStation additions (not in ES) ---------------------------------

/// The value of `name`, else its added default, else `default`; nothing is
/// inserted (unlike [`get_bool`]). For keys built at run time.
pub fn get_bool_or(name: &str, default: bool) -> bool {
    test_lock::assert_read("settings::get_bool_or");
    let v = with(|s| s.lookup_bool(name).unwrap_or(default));
    input_deps::note_setting(SettingGetter::BoolOr, name, &default.to_string(), || {
        v.to_string()
    });
    v
}
pub fn get_int_or(name: &str, default: i32) -> i32 {
    test_lock::assert_read("settings::get_int_or");
    let v = with(|s| s.lookup_int(name).unwrap_or(default));
    input_deps::note_setting(SettingGetter::IntOr, name, &default.to_string(), || {
        v.to_string()
    });
    v
}
pub fn get_float_or(name: &str, default: f32) -> f32 {
    test_lock::assert_read("settings::get_float_or");
    let v = with(|s| s.lookup_float(name).unwrap_or(default));
    input_deps::note_setting(
        SettingGetter::FloatOr,
        name,
        &default.to_bits().to_string(),
        || v.to_bits().to_string(),
    );
    v
}
pub fn get_string_or(name: &str, default: &str) -> String {
    test_lock::assert_read("settings::get_string_or");
    let v = with(|s| s.lookup_string(name).unwrap_or(default).to_owned());
    input_deps::note_setting(SettingGetter::StringOr, name, default, || v.clone());
    v
}

/// The value stored for the bool `name` (read from the settings file or
/// set), `None` when it is left at its default; nothing is inserted.
pub fn get_bool_stored(name: &str) -> Option<bool> {
    test_lock::assert_read("settings::get_bool_stored");
    let v = with(|s| s.bool_map.get(name).copied());
    input_deps::note_setting(SettingGetter::BoolStored, name, "", || format!("{v:?}"));
    v
}

/// Calls `f` with the string value of `name` (or its added default), or
/// `None`, without copying it.
pub fn with_string<R>(name: &str, f: impl FnOnce(Option<&str>) -> R) -> R {
    test_lock::assert_read("settings::with_string");
    with(|s| {
        let v = s.lookup_string(name);
        input_deps::note_setting(SettingGetter::WithString, name, "", || format!("{v:?}"));
        f(v)
    })
}

/// Sets `name`, or removes it when `value` is `default` (see
/// [`Settings::set_bool_unless_default`]).
pub fn set_bool_unless_default(name: &str, value: bool, default: bool) {
    test_lock::assert_held("settings::set_bool_unless_default");
    with_mut(|s| s.set_bool_unless_default(name, value, default));
}
pub fn set_int_unless_default(name: &str, value: i32, default: i32) {
    test_lock::assert_held("settings::set_int_unless_default");
    with_mut(|s| s.set_int_unless_default(name, value, default));
}
pub fn set_string_unless_default(name: &str, value: &str, default: &str) {
    test_lock::assert_held("settings::set_string_unless_default");
    with_mut(|s| s.set_string_unless_default(name, value, default));
}

/// The string keys starting with `prefix`, in order.
pub fn string_keys_starting_with(prefix: &str) -> Vec<String> {
    test_lock::assert_read("settings::string_keys_starting_with");
    with(|s| s.string_keys_starting_with(prefix))
}

/// Invalidates every thread's lookup cache: the installation changed
/// (`installation::set_batocera_for_test`), and with it the defaults of
/// [`OFF_BATOCERA_DEFAULTS`].
#[cfg(test)]
pub(crate) fn installation_changed_for_test() {
    bump_generation();
}

/// The instance, saved and restored by the test lock.
#[cfg(test)]
pub(crate) type TestState = Option<Settings>;

#[cfg(test)]
pub(crate) fn test_state() -> TestState {
    INSTANCE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg(test)]
pub(crate) fn restore_test_state(state: TestState) {
    let mut instance = INSTANCE.lock().unwrap_or_else(PoisonError::into_inner);
    *instance = state;
    bump_generation();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::xml_writer::Document;

    fn defaults() -> Settings {
        let mut s = Settings::default();
        s.set_defaults();
        s
    }

    /// The document ES's `saveFile` builds (`saveMap` and the string and
    /// map loops appending nodes), as `save_file_to` saved it before it
    /// used [`Writer`].
    fn dom_document(st: &Settings) -> Document {
        fn save_map<V>(
            doc: &mut Document,
            map: &BTreeMap<String, V>,
            type_: &str,
            format: impl Fn(&V) -> String,
            is_default: impl Fn(AddedDefault, &V) -> bool,
        ) {
            for (name, value) in map {
                if SETTINGS_DONT_SAVE.contains(&name.as_str()) {
                    continue;
                }
                if added_unsaved(name, |d| is_default(d, value)) {
                    continue;
                }
                doc.append_child(type_)
                    .append_attribute("name", name.as_str())
                    .append_attribute("value", format(value));
            }
        }

        let mut doc = Document::new();
        save_map(
            &mut doc,
            &st.bool_map,
            "bool",
            |v| xml_writer::format_bool(*v),
            |d, v| d == AddedDefault::Bool(*v),
        );
        save_map(
            &mut doc,
            &st.int_map,
            "int",
            |v| xml_writer::format_int(*v),
            |d, v| d == AddedDefault::Int(*v),
        );
        save_map(
            &mut doc,
            &st.float_map,
            "float",
            |v| xml_writer::format_float(*v),
            |d, v| d == AddedDefault::Float(*v),
        );
        for (name, value) in &st.string_map {
            if added_unsaved(name, |d| matches!(d, AddedDefault::String(s) if s == value)) {
                continue;
            }
            doc.append_child("string")
                .append_attribute("name", name.as_str())
                .append_attribute("value", value.as_str());
        }
        for (name, map) in &st.map_int_map {
            let node = doc.append_child("map");
            node.append_attribute("name", name.as_str());
            node.append_attribute("type", "int");
            for (key, value) in map {
                node.append_child("int")
                    .append_attribute("name", key.as_str())
                    .append_attribute("value", xml_writer::format_int(*value));
            }
        }
        doc
    }

    #[test]
    fn writer_output_matches_the_document() {
        let _home = file_system_util::test_home_lock();

        // empty
        let empty = Settings::default();
        assert_eq!(empty.to_xml(), dom_document(&empty).save());
        assert_eq!(empty.to_xml(), "<?xml version=\"1.0\"?>\n");

        // the defaults
        let mut st = defaults();
        assert_eq!(st.to_xml(), dom_document(&st).save());

        // every kind of value, escapes, extremes, empty and full maps
        st.set_bool("Debug", true); // on the "don't save" list
        st.set_bool("ZBool", false);
        st.set_int("Min", i32::MIN);
        st.set_int("Max", i32::MAX);
        st.set_int("Zero", 0);
        st.set_int("Neg", -42);
        for (i, f) in [0.1f32, -0.0, 1e30, -1e-30, f32::NAN, f32::INFINITY, 3.0]
            .into_iter()
            .enumerate()
        {
            st.set_float(&format!("F{i}"), f);
        }
        st.set_string("Escapes", "a & b < c > d \"e\" 'f'\t\n\r\u{1}é");
        st.set_string("Empty", "");
        st.set_string("Nul", "before\0after");
        st.set_string("", "no name");
        let mut m = BTreeMap::new();
        m.insert(s("snes"), 3);
        m.insert(s("n&s"), -1);
        m.insert(s(""), i32::MIN);
        st.set_map("RandomCollectionSystems", &m);
        st.set_map("Empty", &BTreeMap::new());
        let text = st.to_xml();
        assert_eq!(text, dom_document(&st).save());
        assert!(text.contains("<int name=\"Min\" value=\"-2147483648\" />\n"));
        assert!(text.contains("<map name=\"Empty\" type=\"int\" />\n"));

        // the file written is these bytes
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("es_settings.cfg");
        let path = path.to_str().unwrap();
        st.save_file_to(path);
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }

    #[test]
    fn default_values() {
        // `defaults()` reads the process-wide home path, which other tests
        // change under this lock.
        let _home = file_system_util::test_home_lock();
        let mut s = defaults();
        assert!(s.get_bool("ShowExit"));
        assert!(!s.get_bool("ParseGamelistOnly"));
        assert_eq!(s.get_int("ScreenSaverTime"), 5 * 60 * 1000);
        assert_eq!(
            s.get_int("MaxVRAM"),
            default_max_vram(total_system_memory_mb())
        );
        assert_eq!(s.get_string("Scraper"), "ScreenScraper");
        assert!(!s.get_bool("EnableSounds"));
        assert_eq!(s.get_string("CollectionSystemsAuto"), "all,favorites");
        assert_eq!(s.get_string("LeadingArticles"), "a,an,the");
        assert_eq!(s.get_string("AudioDevice"), "Master");
        assert_eq!(s.get_string("FbDevice"), "/dev/fb0");
        assert!(s.get_map("RandomCollectionSystems").is_empty());
        // ES: 46 bools, 16 ints, 24 strings, 3 maps outside the _RPI_ /
        // _OMX_ branches, plus the 3 MiSTerStation strings; _OMX_ (feature
        // `omxplayer`) adds 1 int and 3 strings
        let omx = usize::from(cfg!(feature = "omxplayer"));
        assert_eq!(s.bool_map.len(), 46);
        assert_eq!(s.int_map.len(), 16 + omx);
        assert_eq!(s.string_map.len(), 24 + 3 + 3 * omx);
        assert_eq!(s.map_int_map.len(), 3);
    }

    #[test]
    fn unset_keys_are_inserted() {
        // `defaults()` reads the process-wide home path, which other tests
        // change under this lock.
        let _home = file_system_util::test_home_lock();
        let mut s = defaults();
        assert!(!s.get_bool("NoSuchKey"));
        assert!(s.bool_map.contains_key("NoSuchKey"));
        assert!(s.get_map("NoSuchMap").is_empty());
        assert!(!s.map_int_map.contains_key("NoSuchMap"));
    }

    /// ES bug fixed: a file that cannot be parsed is copied to `.bak`
    /// before the next save writes the defaults over it.
    #[test]
    fn an_unparseable_file_is_kept_aside() {
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("es_settings.cfg");
        let path = path.to_str().unwrap();
        // a truncated tail
        let broken = "<bool name=\"ShowExit\" value=\"false\" />\n<string name=\"x\" value=\"y\"";
        std::fs::write(path, broken).unwrap();

        let mut s = defaults();
        s.load_file_from(path);
        s.save_file_to(path);

        assert_eq!(
            std::fs::read_to_string(format!("{path}.bak")).unwrap(),
            broken
        );
        assert_ne!(std::fs::read_to_string(path).unwrap(), broken);

        // a file that parses: no copy
        std::fs::remove_file(format!("{path}.bak")).unwrap();
        s.load_file_from(path);
        assert!(!std::path::Path::new(&format!("{path}.bak")).exists());
    }

    /// Security fix: a file holding a password or a token is written
    /// readable by its owner only; the others keep their mode.
    #[test]
    fn a_file_holding_a_secret_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("es_settings.cfg");
        let path = path.to_str().unwrap();
        let mode = || std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        std::fs::write(path, "").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();

        let mut s = defaults();
        s.save_file_to(path);
        assert_eq!(mode(), 0o644);
        for key in SECRET_SETTINGS {
            s.set_string(key, "secret");
            s.save_file_to(path);
            assert_eq!(mode(), 0o600, "{key}");
            s.set_string(key, "");
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        // no secret any more: the mode is the file's
        s.save_file_to(path);
        assert_eq!(mode(), 0o644);
    }

    #[test]
    fn saved_vsync_is_saved_when_off_unlike_vsync() {
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("es_settings.cfg");
        let path = path.to_str().unwrap();
        let mut s = defaults();
        assert!(s.get_bool(SAVED_VSYNC));
        s.save_file_to(path);
        assert!(!std::fs::read_to_string(path).unwrap().contains("VSync"));

        s.set_bool("VSync", false);
        s.set_bool(SAVED_VSYNC, false);
        s.save_file_to(path);
        let text = std::fs::read_to_string(path).unwrap();
        assert!(!text.contains("\"VSync\""), "{text}");
        assert!(text.contains("<bool name=\"SavedVSync\" value=\"false\" />"));
    }

    #[test]
    fn save_format_and_round_trip() {
        // `defaults()` reads the process-wide home path, which other tests
        // change under this lock.
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("es_settings.cfg")
            .to_str()
            .unwrap()
            .to_owned();

        let mut saved = defaults();
        saved.set_bool("Debug", true); // not saved
        saved.set_float("Ratio", 0.1);
        saved.set_string("ThemeSet", "carbon & \"co\"");
        let mut m = BTreeMap::new();
        m.insert(s("snes"), 3);
        m.insert(s("nes"), 0);
        saved.set_map("RandomCollectionSystems", &m);
        saved.save_file_to(&path);

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(
            "<?xml version=\"1.0\"?>\n<bool name=\"AsyncFileIO\" value=\"false\" />\n"
        ));
        assert!(!text.contains("\"Debug\""));
        assert!(!text.contains("\"ShowExit\""));
        assert!(!text.contains("\"WindowWidth\""));
        assert!(text.contains(&format!(
            "<int name=\"MaxVRAM\" value=\"{}\" />\n",
            default_max_vram(total_system_memory_mb())
        )));
        assert!(text.contains("<float name=\"Ratio\" value=\"0.100000001\" />\n"));
        assert!(
            text.contains("<string name=\"ThemeSet\" value=\"carbon &amp; &quot;co&quot;\" />\n")
        );
        assert!(text.contains(
            "<map name=\"RandomCollectionSystems\" type=\"int\">\n\t<int name=\"nes\" value=\"0\" />\n\
             \t<int name=\"snes\" value=\"3\" />\n</map>\n<map name=\"RandomCollectionSystemsAuto\" type=\"int\" />\n"
        ));
        // bools, then ints, floats, strings, maps
        let pos = |p: &str| text.find(p).unwrap();
        assert!(
            pos("<bool ") < pos("<int ")
                && pos("<int ") < pos("<float ")
                && pos("<float ") < pos("<string ")
        );
        assert!(pos("<string ") < pos("<map "));

        let mut loaded = defaults();
        loaded.load_file_from(&path);
        let mut expected = saved.clone();
        expected.set_bool("Debug", false);
        assert_eq!(loaded, expected);
    }

    #[test]
    fn load_backward_compatibility_and_bad_maps() {
        // `defaults()` reads the process-wide home path, which other tests
        // change under this lock.
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("es_settings.cfg")
            .to_str()
            .unwrap()
            .to_owned();
        std::fs::write(
            &path,
            "<?xml version=\"1.0\"?>\n<bool name=\"SaveGamelistsOnExit\" value=\"false\" />\n\
             <int name=\"ScreenSaverSwapImageTimeout\" value=\"0x10\" />\n\
             <bool name=\"SlideshowScreenSaverCustomImageSource\" value=\"yes\" />\n\
             <string name=\"SlideshowScreenSaverImageDir\" value=\"/media\" />\n\
             <map name=\"Odd\" type=\"string\"><string name=\"a\" value=\"b\" /></map>\n\
             <float name=\"F\" value=\"2.5\" />\n",
        )
        .unwrap();
        let mut s = defaults();
        s.load_file_from(&path);
        assert_eq!(s.get_string("SaveGamelistsMode"), "never");
        assert!(!s.bool_map.contains_key("SaveGamelistsOnExit"));
        assert_eq!(s.get_int("ScreenSaverSwapMediaTimeout"), 16);
        assert!(!s.int_map.contains_key("ScreenSaverSwapImageTimeout"));
        assert!(s.get_bool("SlideshowScreenSaverCustomMediaSource"));
        assert_eq!(s.get_string("SlideshowScreenSaverMediaDir"), "/media");
        assert!(!s.map_int_map.contains_key("Odd"));
        assert_eq!(s.get_float("F"), 2.5);

        // Batocera's file: the settings in a <config> element
        let batocera = dir.path().join("batocera.cfg").to_str().unwrap().to_owned();
        std::fs::write(
            &batocera,
            "<?xml version=\"1.0\"?>\n<config>\n\t<string name=\"ThemeSet\" value=\"NeoGeo\" />\n\
             \t<bool name=\"EnableSounds\" value=\"true\" />\n\
             \t<int name=\"MaxVRAM\" value=\"216\" />\n</config>\n",
        )
        .unwrap();
        let mut b = defaults();
        b.load_file_from(&batocera);
        assert_eq!(b.get_string("ThemeSet"), "NeoGeo");
        assert!(b.get_bool("EnableSounds"));
        assert_eq!(b.get_int("MaxVRAM"), 216);

        // written back in Batocera's form on a Batocera installation: in
        // <config>, only what differs from the defaults
        let mut c = defaults();
        c.set_int("ScreenSaverTime", 180000);
        c.set_string("ThemeSet", "NeoGeo");
        let sounds = c.get_bool("EnableSounds");
        c.set_bool("EnableSounds", sounds);
        c.set_bool("MiSTerStationTestOn", true);
        c.set_bool("MiSTerStationTestOff", false);
        c.set_string("MiSTerStationTestEmpty", "");
        c.set_bool("VSync", false);
        assert_eq!(
            c.to_xml_batocera(),
            "<?xml version=\"1.0\"?>\n<config>\n\
             \t<bool name=\"MiSTerStationTestOn\" value=\"true\" />\n\
             \t<int name=\"ScreenSaverTime\" value=\"180000\" />\n\
             \t<string name=\"ThemeSet\" value=\"NeoGeo\" />\n</config>\n"
        );
        // read back the same
        let path = dir.path().join("written.cfg").to_str().unwrap().to_owned();
        std::fs::write(&path, c.to_xml_batocera()).unwrap();
        let mut d = defaults();
        d.load_file_from(&path);
        assert_eq!(d.get_int("ScreenSaverTime"), 180000);
        assert_eq!(d.get_string("ThemeSet"), "NeoGeo");
        assert!(d.get_bool("MiSTerStationTestOn"));
        // ES's form elsewhere: no root element
        assert!(!c.to_xml().contains("<config>"));

        // unparsable file: nothing changes
        let bad = dir.path().join("bad.cfg").to_str().unwrap().to_owned();
        std::fs::write(&bad, "<bool name=\"x\"").unwrap();
        let mut s2 = defaults();
        s2.load_file_from(&bad);
        assert_eq!(s2, defaults());
    }

    /// A file Batocera wrote is written back byte for byte in Batocera's
    /// form: every value that is not Batocera's default survives, whatever
    /// its type (found on the cabinet: `CheckBiosesAtLaunch`,
    /// `HiddenSystemsShowGames`, `VideoLowersMusic`, `audio.display_titles`
    /// at `false` and `SortSystems` at `""` were dropped as if they were
    /// unknown keys at their zero value, and flipped back to Batocera's
    /// defaults at the next start).
    #[test]
    fn a_batocera_file_survives_a_load_and_save() {
        let _home = file_system_util::test_home_lock();
        // Batocera's form is written on a Batocera installation only
        crate::core::installation::set_batocera_for_test(true);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("es_settings.cfg");
        let path = path.to_str().unwrap();
        let max_vram = default_max_vram(total_system_memory_mb());
        let line = |t: &str, n: &str, v: &str| format!("\t<{t} name=\"{n}\" value=\"{v}\" />\n");
        let file = [
            "<?xml version=\"1.0\"?>\n<config>\n".to_owned(),
            // the cabinet's keys
            line("bool", "AllImagesAsync", "false"),
            line("bool", "CheckBiosesAtLaunch", "false"),
            line("bool", "HiddenSystemsShowGames", "false"),
            // our default, not Batocera's (true on the Pi)
            line("bool", "HideWindow", "false"),
            line("bool", "MiSTerStationUnknownOn", "true"),
            // ES renamed it (`SaveGamelistsMode`)
            line("bool", "SaveGamelistsOnExit", "false"),
            line("bool", "SlideshowScreenSaverCustomImageSource", "true"),
            line("bool", "VSync", "false"),
            line("bool", "VideoLowersMusic", "false"),
            line("bool", "audio.display_titles", "false"),
            line("int", "MaxVRAM", &max_vram.to_string()),
            line("int", "ScreenSaverSwapImageTimeout", "5000"),
            line("int", "SystemVolume", "0"),
            line("int", "audio.display_titles_time", "0"),
            line("float", "GunMoveTolerence", "0"),
            line("string", "INPUT P1", ""),
            line("string", "PowerSaverMode", "disabled"),
            line(
                "string",
                "SlideshowScreenSaverImageDir",
                "/userdata/screensaver",
            ),
            line("string", "SortSystems", ""),
            line("string", "ThemeSet", "es-theme-carbon"),
            "</config>\n".to_owned(),
        ]
        .concat();
        std::fs::write(path, &file).unwrap();

        let mut s = defaults();
        s.load_file_from(path);
        assert!(!s.get_bool("CheckBiosesAtLaunch"));
        assert!(!s.get_bool("HiddenSystemsShowGames"));
        assert!(!s.get_bool("VideoLowersMusic"));
        assert!(!s.get_bool("audio.display_titles"));
        assert_eq!(s.get_string("SortSystems"), "");
        assert!(!s.get_bool(SAVED_VSYNC));
        assert_eq!(s.get_int("ScreenSaverSwapMediaTimeout"), 5000);
        assert_eq!(s.get_string("SaveGamelistsMode"), "never");
        assert_eq!(s.to_xml_batocera(), file);

        // nothing read, nothing changed: nothing written, our defaults that
        // are not Batocera's included
        let empty = "<?xml version=\"1.0\"?>\n<config />\n";
        assert_eq!(defaults().to_xml_batocera(), empty);
        // a value set back to Batocera's default is no longer written
        for key in [
            "CheckBiosesAtLaunch",
            "HiddenSystemsShowGames",
            "VideoLowersMusic",
        ] {
            s.set_bool(key, true);
        }
        s.set_string("SortSystems", "manufacturer");
        s.set_string("SaveGamelistsMode", "on exit");
        s.set_bool(SAVED_VSYNC, true);
        let text = s.to_xml_batocera();
        for key in [
            "CheckBiosesAtLaunch",
            "HiddenSystemsShowGames",
            "VideoLowersMusic",
            "SortSystems",
            "SaveGamelistsOnExit",
            "SaveGamelistsMode",
            "VSync",
        ] {
            assert!(!text.contains(&format!("\"{key}\"")), "{key}: {text}");
        }
        // a mode Batocera does not have is kept under ES's key
        s.set_string("SaveGamelistsMode", "always");
        assert!(
            s.to_xml_batocera()
                .contains(&line("string", "SaveGamelistsMode", "always"))
        );
        // Batocera's "don't save" list
        let mut d = defaults();
        d.set_bool("SplashScreenProgress", false);
        d.set_bool("PackGamelists", true);
        assert_eq!(d.to_xml_batocera(), empty);
    }

    #[test]
    fn max_vram_follows_the_system_ram() {
        assert_eq!(default_max_vram(0), 128);
        assert_eq!(default_max_vram(512), 128);
        assert_eq!(default_max_vram(1024), 128);
        assert_eq!(default_max_vram(2048), 256);
        assert_eq!(default_max_vram(4096), 384);
        assert_eq!(default_max_vram(8192), 512);
    }

    #[test]
    fn added_defaults_are_sorted_and_new() {
        let _home = file_system_util::test_home_lock();
        for w in ADDED_DEFAULTS.windows(2) {
            assert!(w[0].0 < w[1].0, "{} must sort before {}", w[0].0, w[1].0);
        }
        for w in OFF_BATOCERA_DEFAULTS.windows(2) {
            assert!(w[0].0 < w[1].0, "{} must sort before {}", w[0].0, w[1].0);
        }
        for (name, _) in OFF_BATOCERA_DEFAULTS {
            assert!(ADDED_DEFAULTS.iter().any(|(k, _)| k == name), "{name}");
        }
        // the table holds Batocera's defaults
        crate::core::installation::set_batocera_for_test(true);
        let es = defaults();
        for (name, _) in ADDED_DEFAULTS {
            assert!(
                !es.bool_map.contains_key(*name)
                    && !es.int_map.contains_key(*name)
                    && !es.float_map.contains_key(*name)
                    && !es.string_map.contains_key(*name)
                    && !es.map_int_map.contains_key(*name),
                "{name} is an ES setting"
            );
            assert_eq!(
                added_default(name),
                Some(ADDED_DEFAULTS.iter().find(|(k, _)| k == name).unwrap().1)
            );
        }
        for name in ADDED_DONT_SAVE {
            assert!(added_default(name).is_some());
        }
        assert_eq!(added_default("NoSuchKey"), None);
        assert_eq!(added_default("ShowExit"), None);
    }

    #[test]
    fn added_keys_read_their_default_without_insertion() {
        let _home = file_system_util::test_home_lock();
        let mut s = defaults();
        let before = s.clone();
        assert!(s.get_bool("DrawClock"));
        assert!(s.get_bool("audio.bgmusic"));
        assert_eq!(s.get_int("MusicVolume"), 128);
        assert_eq!(s.get_float("GunMoveTolerence"), 2.5);
        assert_eq!(s.get_string("FolderViewMode"), "never");
        assert_eq!(s.get_string("INPUT P8NAME"), "DEFAULT");
        assert_eq!(s.get_string("INPUT P8GUID"), "");
        assert_eq!(s, before);
        // another type than the default's: ES's unset-key path
        assert_eq!(s.get_string("DrawClock"), "");
        assert!(s.string_map.contains_key("DrawClock"));
        // a value set wins
        s.set_bool("DrawClock", false);
        assert!(!s.get_bool("DrawClock"));
        assert_eq!(s.lookup_bool("DrawClock"), Some(false));
        assert_eq!(s.lookup_int("DrawClock"), None);
        assert_eq!(s.lookup_string("NoSuchKey"), None);
        assert_eq!(s.lookup_string("ShowBattery"), Some("text"));
    }

    #[test]
    fn added_keys_are_saved_only_when_changed() {
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let path = |n: &str| dir.path().join(n).to_str().unwrap().to_owned();

        // left alone, or set to their defaults: ES's own file
        let es = defaults();
        es.save_file_to(&path("es.cfg"));
        let mut same = defaults();
        same.set_bool("DrawClock", true);
        same.set_int("MusicVolume", 128);
        same.set_float("GunMoveTolerence", 2.5);
        same.set_string("FolderViewMode", "never");
        same.set_bool("ExitOnRebootRequired", true); // never saved
        same.set_string("AlternateSplashScreen", "/boot/splash.png"); // never saved
        same.save_file_to(&path("same.cfg"));
        let es_text = std::fs::read_to_string(path("es.cfg")).unwrap();
        assert_eq!(es_text, std::fs::read_to_string(path("same.cfg")).unwrap());
        for (name, _) in ADDED_DEFAULTS {
            assert!(!es_text.contains(&format!("\"{name}\"")));
        }

        // changed: saved like any setting, and loaded back
        let mut changed = defaults();
        changed.set_bool("DrawClock", false);
        changed.set_int("MusicVolume", 64);
        changed.set_float("GunMoveTolerence", 1.5);
        changed.set_string("FolderViewMode", "always");
        changed.set_string("snes.FavoritesFirst", "1");
        changed.save_file_to(&path("changed.cfg"));
        let text = std::fs::read_to_string(path("changed.cfg")).unwrap();
        assert!(text.contains("<bool name=\"DrawClock\" value=\"false\" />\n"));
        assert!(text.contains("<int name=\"MusicVolume\" value=\"64\" />\n"));
        assert!(text.contains("<float name=\"GunMoveTolerence\" value=\"1.5\" />\n"));
        assert!(text.contains("<string name=\"FolderViewMode\" value=\"always\" />\n"));
        assert!(text.contains("<string name=\"snes.FavoritesFirst\" value=\"1\" />\n"));
        let mut loaded = defaults();
        loaded.load_file_from(&path("changed.cfg"));
        assert!(!loaded.get_bool("DrawClock"));
        assert_eq!(loaded.get_int("MusicVolume"), 64);
        assert_eq!(loaded.get_float("GunMoveTolerence"), 1.5);
        assert_eq!(loaded.get_string("FolderViewMode"), "always");
    }

    #[test]
    fn async_images_is_saved_once_stored_even_at_its_default() {
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let path = |n: &str| dir.path().join(n).to_str().unwrap().to_owned();
        let line = "<bool name=\"AsyncImages\" value=\"true\" />\n";

        // left alone: not saved, read as Batocera's default
        let mut s = defaults();
        assert!(s.get_bool("AsyncImages"));
        assert_eq!(s.bool_map.get("AsyncImages"), None);
        s.save_file_to(&path("default.cfg"));
        assert!(
            !std::fs::read_to_string(path("default.cfg"))
                .unwrap()
                .contains("AsyncImages")
        );

        // stored at its default (turned on where ES's synchronous loading
        // is the default): saved, in both forms, and read back as stored
        s.set_bool("AsyncImages", true);
        s.save_file_to(&path("on.cfg"));
        assert!(
            std::fs::read_to_string(path("on.cfg"))
                .unwrap()
                .contains(line)
        );
        assert!(s.to_xml_batocera().contains(line));
        let mut loaded = defaults();
        loaded.load_file_from(&path("on.cfg"));
        assert_eq!(loaded.bool_map.get("AsyncImages"), Some(&true));
    }

    #[test]
    fn unless_default_setters_and_prefix_keys() {
        let _home = file_system_util::test_home_lock();
        let mut s = defaults();
        let before = s.clone();
        s.set_bool_unless_default("snes.ungroup", true, false);
        s.set_int_unless_default("snes.sort", 3, 0);
        s.set_string_unless_default("snes.FolderViewMode", "always", "");
        s.set_string_unless_default("snes[\"a.zip\"].core", "x", "");
        s.set_string_unless_default("nes.FolderViewMode", "always", "");
        assert_eq!(s.lookup_bool("snes.ungroup"), Some(true));
        assert_eq!(s.lookup_int("snes.sort"), Some(3));
        assert_eq!(
            s.string_keys_starting_with("snes"),
            vec!["snes.FolderViewMode", "snes[\"a.zip\"].core"]
        );
        assert_eq!(
            s.string_keys_starting_with("snes."),
            vec!["snes.FolderViewMode"]
        );
        assert!(s.string_keys_starting_with("zz").is_empty());
        s.set_bool_unless_default("snes.ungroup", false, false);
        s.set_int_unless_default("snes.sort", 0, 0);
        s.set_string_unless_default("snes.FolderViewMode", "", "");
        s.set_string_unless_default("snes[\"a.zip\"].core", "", "");
        s.set_string_unless_default("nes.FolderViewMode", "", "");
        assert_eq!(s, before);
    }

    /// The owner's decisions of 2026-11-11: Batocera's system sort and web
    /// API on a Batocera installation, ES's system order and no web API
    /// elsewhere; a saved value wins, a default is not written.
    #[test]
    fn some_defaults_depend_on_the_installation() {
        let _lock = test_lock::lock();
        // RetroPie / ES files, MiSTer
        let mut s = defaults();
        assert_eq!(s.get_string("SortSystems"), "");
        assert!(!s.get_bool("SortAllSystems"));
        assert!(!s.get_bool("WebApi"));
        // ES's file: nothing of them but ES's own `SortAllSystems`
        let text = s.to_xml();
        assert!(!text.contains("\"SortSystems\""), "{text}");
        assert!(!text.contains("\"WebApi\""), "{text}");
        assert!(text.contains("<bool name=\"SortAllSystems\" value=\"false\" />"));
        // set back to the default: not written either
        s.set_string("SortSystems", "");
        s.set_bool("WebApi", false);
        assert_eq!(s.to_xml(), text);
        // a value chosen is saved, and read back
        s.set_string("SortSystems", "manufacturer");
        s.set_bool("WebApi", true);
        let text = s.to_xml();
        assert!(text.contains("<string name=\"SortSystems\" value=\"manufacturer\" />"));
        assert!(text.contains("<bool name=\"WebApi\" value=\"true\" />"));

        // a Batocera installation
        crate::core::installation::set_batocera_for_test(true);
        let mut s = defaults();
        assert_eq!(s.get_string("SortSystems"), "manufacturer");
        assert!(s.get_bool("SortAllSystems"));
        assert!(s.get_bool("WebApi"));
        assert_eq!(s.to_xml_batocera(), "<?xml version=\"1.0\"?>\n<config />\n");
        // turned off, or ES's order chosen: saved
        s.set_string("SortSystems", "");
        s.set_bool("WebApi", false);
        let text = s.to_xml_batocera();
        assert!(
            text.contains("<string name=\"SortSystems\" value=\"\" />"),
            "{text}"
        );
        assert!(
            text.contains("<bool name=\"WebApi\" value=\"false\" />"),
            "{text}"
        );

        // the getters follow a change of installation (lookup cache)
        crate::core::installation::set_batocera_for_test(false);
        assert_eq!(get_string_or("SortSystems", "d"), "");
        assert!(!get_bool_or("WebApi", true));
        crate::core::installation::set_batocera_for_test(true);
        assert_eq!(get_string_or("SortSystems", "d"), "manufacturer");
        assert!(get_bool("WebApi"));
    }

    #[test]
    fn global_non_inserting_api() {
        let _home = file_system_util::test_home_lock();
        assert!(get_bool_or("MiSTerStationTest.dyn", true));
        assert_eq!(get_int_or("MiSTerStationTest.dyn", 5), 5);
        assert_eq!(get_float_or("MiSTerStationTest.dyn", 0.5), 0.5);
        assert_eq!(get_string_or("MiSTerStationTest.dyn", "d"), "d");
        // an added key reads as its default (ES's system order off a
        // Batocera installation)
        assert_eq!(get_string_or("SortSystems", "d"), "");
        assert!(with(|s| s.lookup_string("MiSTerStationTest.dyn").is_none()));
        set_string_unless_default("MiSTerStationTest.dyn", "v", "");
        assert_eq!(
            with_string("MiSTerStationTest.dyn", |v| v.map(str::len)),
            Some(1)
        );
        assert_eq!(
            string_keys_starting_with("MiSTerStationTest."),
            vec!["MiSTerStationTest.dyn"]
        );
        set_bool_unless_default("MiSTerStationTest.b", true, false);
        assert!(get_bool_or("MiSTerStationTest.b", false));
        set_int_unless_default("MiSTerStationTest.i", 0, 0);
        assert_eq!(get_int_or("MiSTerStationTest.i", 9), 9);
    }

    #[test]
    fn global_instance() {
        let _home = file_system_util::test_home_lock();
        set_int("MiSTerStationTestKey", 7);
        assert_eq!(get_int("MiSTerStationTestKey"), 7);
        set_string("MiSTerStationTestString", "x");
        assert_eq!(get_string("MiSTerStationTestString"), "x");
        set_map("MiSTerStationTestMap", &BTreeMap::from([(s("a"), 1)]));
        assert_eq!(get_map("MiSTerStationTestMap")[&s("a")], 1);
    }

    #[test]
    fn reset_recreates_the_instance_from_the_file() {
        let _home = file_system_util::test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".emulationstation")).unwrap();
        std::fs::write(
            dir.path().join(".emulationstation/es_settings.cfg"),
            "<int name=\"MaxVRAM\" value=\"42\" />",
        )
        .unwrap();
        set_int("MiSTerStationTestKey", 7);
        file_system_util::set_home_path(dir.path().to_str().unwrap());
        reset();
        assert_eq!(get_int("MaxVRAM"), 42);
        assert!(with(|s| !s.int_map.contains_key("MiSTerStationTestKey")));
    }

    /// A fresh instance from an empty home: ES's and Batocera's defaults.
    fn fresh_instance() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        file_system_util::set_home_path(dir.path().to_str().unwrap());
        reset();
        dir
    }

    /// The cached getters return what the instance holds, through every
    /// kind of change, and agree with the uncached lookups.
    #[test]
    fn cached_getters_follow_every_change() {
        let _home = file_system_util::test_home_lock();
        let _dir = fresh_instance();
        // read first, so the values below are cached before each change
        assert!(get_bool("ShowHelpPrompts"));
        assert!(get_bool("DrawClock")); // an added key, at its default
        assert_eq!(get_int("ScreenSaverTime"), 5 * 60 * 1000);
        assert_eq!(get_float("GunMoveTolerence"), 2.5);

        set_bool("ShowHelpPrompts", false);
        assert!(!get_bool("ShowHelpPrompts"));
        set_bool("DrawClock", false);
        assert!(!get_bool("DrawClock"));
        set_int("ScreenSaverTime", 7);
        assert_eq!(get_int("ScreenSaverTime"), 7);
        set_float("GunMoveTolerence", 1.5);
        assert_eq!(get_float("GunMoveTolerence"), 1.5);
        set_bool_unless_default("DrawClock", true, true);
        assert!(get_bool("DrawClock"));
        set_int_unless_default("ScreenSaverTime", 0, 0);
        // removed from the map: an unset key again, inserted at 0
        assert_eq!(get_int("ScreenSaverTime"), 0);

        // the same key in two maps is two entries
        set_bool("MiSTerStationTest.both", true);
        set_int("MiSTerStationTest.both", 3);
        assert!(get_bool("MiSTerStationTest.both"));
        assert_eq!(get_int("MiSTerStationTest.both"), 3);

        // a key that is set nowhere is logged and inserted by the first
        // read, as in ES, and reads false from the cache after that
        assert!(!get_bool("MiSTerStationTest.unset"));
        assert_eq!(
            with(|s| s.bool_map.get("MiSTerStationTest.unset").copied()),
            Some(false)
        );
        assert!(!get_bool("MiSTerStationTest.unset"));

        // `loadFile` and `reset` invalidate too
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".emulationstation")).unwrap();
        std::fs::write(
            dir.path().join(".emulationstation/es_settings.cfg"),
            "<int name=\"MaxVRAM\" value=\"42\" />",
        )
        .unwrap();
        file_system_util::set_home_path(dir.path().to_str().unwrap());
        set_int("MaxVRAM", 9);
        assert_eq!(get_int("MaxVRAM"), 9);
        load_file();
        assert_eq!(get_int("MaxVRAM"), 42);
        set_int("MaxVRAM", 9);
        assert_eq!(get_int("MaxVRAM"), 9);
        reset();
        assert_eq!(get_int("MaxVRAM"), 42);
        assert!(get_bool("ShowHelpPrompts"));

        // every cached read agrees with the instance
        for (key, _) in ADDED_DEFAULTS {
            let (b, i, f) = with(|s| (s.lookup_bool(key), s.lookup_int(key), s.lookup_float(key)));
            if let Some(b) = b {
                assert_eq!(get_bool(key), b, "{key}");
            }
            if let Some(i) = i {
                assert_eq!(get_int(key), i, "{key}");
            }
            if let Some(f) = f {
                assert_eq!(get_float(key), f, "{key}");
            }
        }
    }

    /// More keys than the cache holds, keys too long for it and keys built
    /// at run time all read right; the cache is a fixed size.
    #[test]
    fn cache_is_bounded_and_evicts() {
        let _home = file_system_util::test_home_lock();
        let keys: Vec<String> = (0..CACHE_SLOTS * 3)
            .map(|i| format!("MiSTerStationTest.k{i}"))
            .collect();
        for (i, key) in keys.iter().enumerate() {
            set_int(key, i as i32);
        }
        for _ in 0..2 {
            for (i, key) in keys.iter().enumerate() {
                assert_eq!(get_int(key), i as i32);
            }
        }
        let long = "MiSTerStationTest.a-key-longer-than-the-cache-holds";
        assert!(long.len() > CACHE_KEY_MAX);
        set_bool(long, true);
        assert!(get_bool(long));
        set_bool(long, false);
        assert!(!get_bool(long));
        // the entries and the victim index, padded to the entries' alignment
        assert_eq!(std::mem::size_of::<CacheEntry>(), 64);
        assert_eq!(
            std::mem::size_of::<LookupCache>(),
            CACHE_SLOTS * std::mem::size_of::<CacheEntry>() + 8
        );
    }

    /// Another thread's cache is invalidated by a change made here.
    #[test]
    fn cache_is_invalidated_across_threads() {
        let _home = file_system_util::test_home_lock();
        set_bool("MiSTerStationTest.shared", false);
        let (ask, asked) = std::sync::mpsc::channel::<()>();
        let (answer, answered) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            while asked.recv().is_ok() {
                answer.send(get_bool("MiSTerStationTest.shared")).unwrap();
            }
        });
        ask.send(()).unwrap();
        assert!(!answered.recv().unwrap());
        set_bool("MiSTerStationTest.shared", true);
        ask.send(()).unwrap();
        assert!(answered.recv().unwrap());
        drop(ask);
        reader.join().unwrap();
    }

    /// `get_string_with` lends what `get_string` returns, through changes,
    /// nested reads, evictions and keys too long for the cache.
    #[test]
    fn string_cache_lends_the_current_value() {
        let _home = file_system_util::test_home_lock();
        let _dir = fresh_instance();
        assert_eq!(get_string_with("ScreenSaverBehavior", str::len), 3);
        assert!(get_string_with("ScreenSaverBehavior", |v| v == "dim"));
        set_string("ScreenSaverBehavior", "slideshow");
        assert!(get_string_with("ScreenSaverBehavior", |v| v == "slideshow"));
        assert_eq!(get_string("ScreenSaverBehavior"), "slideshow");
        // an added key at its default, then changed
        assert_eq!(get_string("GameTransitionStyle"), "auto");
        set_string("GameTransitionStyle", "fade");
        assert_eq!(get_string("GameTransitionStyle"), "fade");
        // an unset key is logged and inserted once, as by `getString`
        assert_eq!(get_string("MiSTerStationTest.str"), "");
        assert_eq!(
            with(|s| s.string_map.get("MiSTerStationTest.str").cloned()),
            Some(String::new())
        );

        // reads (and writes) of settings inside `f`
        let nested = get_string_with("ScreenSaverBehavior", |outer| {
            let inner = get_string("ScreenSaverBehavior");
            let other = get_string_with("TransitionStyle", str::to_owned);
            set_string("MiSTerStationTest.str", "changed");
            (outer.to_owned(), inner, other)
        });
        assert_eq!(nested.0, "slideshow");
        assert_eq!(nested.1, "slideshow");
        assert_eq!(nested.2, with(|s| s.get_string("TransitionStyle")));
        assert_eq!(get_string("MiSTerStationTest.str"), "changed");
        assert_eq!(get_string("ScreenSaverBehavior"), "slideshow");

        let keys: Vec<String> = (0..STRING_CACHE_SLOTS * 3)
            .map(|i| format!("MiSTerStationTest.s{i}"))
            .collect();
        for (i, key) in keys.iter().enumerate() {
            set_string(key, &i.to_string());
        }
        for _ in 0..2 {
            for (i, key) in keys.iter().enumerate() {
                assert_eq!(get_string(key), i.to_string());
            }
        }
        let long = "MiSTerStationTest.a-key-longer-than-the-cache-holds";
        set_string(long, "v");
        assert_eq!(get_string(long), "v");
        reset();
        assert_eq!(get_string("ScreenSaverBehavior"), "dim");
    }

    /// The generation skips 0 when it wraps: an empty entry never reads as
    /// a cached value.
    #[test]
    fn generation_skips_zero_when_it_wraps() {
        let _home = file_system_util::test_home_lock();
        let _dir = fresh_instance();
        GENERATION.store(u32::MAX, Ordering::Relaxed);
        set_bool("MiSTerStationTest.wrap", true);
        assert_eq!(GENERATION.load(Ordering::Relaxed), 1);
        assert!(get_bool("MiSTerStationTest.wrap"));
        // "" against the empty entries (generation 0, empty key)
        assert!(!get_bool(""));
        assert_eq!(with(|s| s.bool_map.get("").copied()), Some(false));
        set_bool("", true);
        assert!(get_bool(""));
    }

    /// The cache's key comparison (words, then the middle bytes over 16
    /// bytes) is byte equality.
    #[test]
    fn key_words_compare_like_bytes() {
        let matches = |stored: &[u8], key: &[u8]| {
            let (s, k) = (KeyWords::of(stored), KeyWords::of(key));
            let mut inline = [0u8; CACHE_KEY_MAX];
            inline[..stored.len()].copy_from_slice(stored);
            s.head == k.head && s.tail == k.tail && s.len == k.len && k.middle_matches(&inline, key)
        };
        let keys: Vec<Vec<u8>> = [
            &b""[..],
            b"\0",
            b"a",
            b"a\0",
            b"Debug",
            b"DebugGri",
            b"DebugGrid",
            b"DebugText",
            b"DebugImage",
            b"ScreenSaverTime",
            b"SystemSleepTime",
            b"ShowHelpPrompts\0",
            b"ShowHelpPromptsX",
            b"INPUT P1GUID",
            b"INPUT P2GUID",
            b"audio.display_titles",
            b"audio.display_titles_time",
            b"MiSTerStationTest.k10",
            b"MiSTerStationTest.k11",
            b"MiSTerStationAest.k10",
            b"MiSTerStationTest.a-key-of-38-bytes!!",
            b"MiSTerStationTest.a-key-of-38-bytes!?",
        ]
        .iter()
        .map(|k| k.to_vec())
        .collect();
        for a in &keys {
            for b in &keys {
                assert_eq!(matches(a, b), a == b, "{a:?} {b:?}");
            }
        }
        // the middle bytes of a long key are compared
        let mut a = b"0123456789abcdefghijklmnopqrstuvwxyz".to_vec();
        for i in 0..a.len() {
            let mut b = a.clone();
            b[i] ^= 1;
            assert!(!matches(&a, &b), "{i}");
        }
        a.truncate(16);
        assert!(matches(&a, &a.clone()));
    }

    /// The home slot spreads ES's per-frame keys.
    #[test]
    fn cache_slots_of_per_frame_keys() {
        let keys = [
            "DebugImage",
            "DebugText",
            "DebugGrid",
            "ShowHelpPrompts",
            "DrawFramerate",
            "ScreenSaverTime",
            "SystemSleepTime",
        ];
        let mut slots: Vec<usize> = keys
            .iter()
            .map(|k| KeyWords::of(k.as_bytes()).slot())
            .collect();
        assert!(slots.iter().all(|&s| s < CACHE_SLOTS));
        slots.sort_unstable();
        slots.dedup();
        // at most two keys share a home slot (four ways each)
        assert!(slots.len() >= keys.len() - 2, "{slots:?}");
        assert_eq!(KeyWords::of(b"").slot(), KeyWords::of(b"").slot());
    }

    /// UPDATE GAMELISTS rewrote `es_settings.cfg` with the content it held
    /// (the reload deletes the menus, whose save functions store the
    /// values they showed, and turns `ParseGamelistOnly` off and back):
    /// as Batocera, the file is written only when its content changes.
    #[test]
    fn save_file_writes_only_a_changed_content() {
        let home = crate::test_support::TempHome::new();
        let file = home.es_dir().join("es_settings.cfg");
        std::fs::write(&file, "<int name=\"MaxVRAM\" value=\"42\" />\n").unwrap();
        reset();
        let modified = || std::fs::metadata(&file).unwrap().modified().unwrap();
        let inode = || std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&file).unwrap());
        let (before, ino) = (modified(), inode());

        // nothing changed since the file was read
        save_file();
        // set to the values it holds, or changed and set back
        set_int("MaxVRAM", 42);
        let parse = get_bool("ParseGamelistOnly");
        set_bool("ParseGamelistOnly", !parse);
        set_bool("ParseGamelistOnly", parse);
        save_file();
        assert_eq!((modified(), inode()), (before, ino));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "<int name=\"MaxVRAM\" value=\"42\" />\n"
        );

        // a change is written, once
        set_int("MaxVRAM", 64);
        save_file();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("<int name=\"MaxVRAM\" value=\"64\" />"));
        let ino = inode();
        save_file();
        assert_eq!(inode(), ino);
        // and set back, written again
        set_int("MaxVRAM", 42);
        save_file();
        assert_ne!(inode(), ino);
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("<int name=\"MaxVRAM\" value=\"42\" />")
        );
    }

    /// A key earlier versions saved (`MiSTerSystemMenus`) still loads, and
    /// the next save leaves it out.
    #[test]
    fn removed_keys_load_and_are_not_saved_again() {
        let home = crate::test_support::TempHome::new();
        let file = home.es_dir().join("es_settings.cfg");
        std::fs::write(
            &file,
            "<bool name=\"MiSTerSystemMenus\" value=\"true\" />\n\
             <int name=\"MaxVRAM\" value=\"42\" />\n",
        )
        .unwrap();
        reset();
        assert_eq!(get_int("MaxVRAM"), 42);
        assert!(added_default("MiSTerSystemMenus").is_none());
        set_int("MaxVRAM", 64);
        save_file();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("<int name=\"MaxVRAM\" value=\"64\" />"));
        assert!(!text.contains("MiSTerSystemMenus"), "{text}");
    }

    /// Without a settings file, or with one that cannot be parsed, the
    /// first save writes it, as ES's first `saveFile` creates the file.
    #[test]
    fn first_save_writes_a_missing_or_unparseable_file() {
        let home = crate::test_support::TempHome::new();
        let file = home.es_dir().join("es_settings.cfg");
        reset();
        save_file();
        assert!(file.exists());

        std::fs::write(&file, "<int name=\"MaxVRAM\" value=").unwrap();
        reset();
        save_file();
        assert!(std::fs::read_to_string(&file).unwrap().ends_with("\n"));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("value=\n"));
    }
}
