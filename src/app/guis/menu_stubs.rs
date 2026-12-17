//! The menu hooks of features added by later waves (Batocera features of
//! waves 3 and 4, MiSTer system menus). Not part of RetroPie ES.
//!
//! The main menu (`gui_menu.rs`) already has a place, a label and an order
//! for every entry of these features; it asks the hooks below whether to
//! show them and what to run. Every hook starts **empty**, so the entry is
//! hidden and costs one function call when the menu is built. A feature
//! fills in its hooks here and never edits `gui_menu.rs`.
//!
//! Three kinds of hooks:
//!
//! * **Entry hooks** return `Option<MenuAction>`: `None` hides the entry;
//!   `Some(action)` shows it, and A runs `action` (which typically pushes
//!   the feature's GUI). Fill one in by returning `Some(my_module::open)`.
//! * **Row hooks** take the `GuiSettings` being built and add rows to it
//!   (switches, option lists, entries) at the place the menu reserved
//!   for them; empty by default. They may add a group header first
//!   (`s.add_group(...)`), and their save functions run with the menu's.
//!   A row needing a reload or a reboot when its value changes reports it
//!   through the [`MenuFlags`] it gets.
//! * **State hooks** answer questions the menu asks (is the scraper
//!   running?) and default to the answer that changes nothing.
//!
//! Each hook is its own function, in its own block, so features filling
//! in different hooks in parallel edit disjoint parts of this file.

use std::cell::Cell;
use std::rc::Rc;

use super::gui_settings::GuiSettings;
use crate::core::locale::{n_, tr};

/// What an entry runs when selected.
pub type MenuAction = fn();

/// An entry hook.
pub type EntryHook = fn() -> Option<MenuAction>;

/// What a menu does once it closes, set by its save functions (Batocera's
/// `reboot`, `exitreboot`, `reloadAll`, `reloadGames` menu variables).
#[derive(Default)]
pub struct MenuFlags {
    /// The change needs a restart: "REBOOT REQUIRED" toast.
    pub reboot: Cell<bool>,
    /// The change needs a restart, and `--exit-on-reboot-required` quits.
    pub exit_reboot: Cell<bool>,
    /// Rebuild every view (`ViewController::reloadAll`).
    pub reload_all: Cell<bool>,
    /// Reload the games from disk (`ViewController::reloadAllGames`).
    pub reload_games: Cell<bool>,
}

/// Shared [`MenuFlags`], captured by save functions.
pub type MenuFlagsRef = Rc<MenuFlags>;

// ---------------------------------------------------------------------------
// Main menu entries
// ---------------------------------------------------------------------------

/// RETROACHIEVEMENTS (main menu, first entry; RetroAchievements, wave 3j).
/// Batocera shows it when RetroAchievements is on with a user name.
pub fn retro_achievements() -> Option<MenuAction> {
    crate::app::retro_achievements::main_menu_entry()
        .then_some(super::gui_retro_achievements::show as MenuAction)
}

/// GAME SETTINGS (main menu, after UI SETTINGS: emulators, cores and their
/// options, wave 2f / options engine). Shown when the options catalog
/// (`es_features.cfg`) exists: without it there are no options
/// (decision E4) and the emulator choice is in EMULATOR SETTINGS.
pub fn game_settings() -> Option<MenuAction> {
    // always shown: it also holds the RetroAchievements account (Batocera
    // shows GAME SETTINGS everywhere)
    Some(open_game_settings as MenuAction)
}

/// Batocera's `openGamesSettings`: TOOLS (UPDATE GAMELISTS), the catalog's
/// global options, then PER SYSTEM ADVANCED CONFIGURATION.
fn open_game_settings() {
    let mut s = GuiSettings::new(tr("GAME SETTINGS"));
    s.add_group(tr("TOOLS"));
    s.add_entry(
        tr("UPDATE GAMELISTS"),
        false,
        Some(Rc::new(|| super::gui_menu::update_game_lists(true))),
        false,
        false,
    );
    if crate::app::custom_features::get().is_some() {
        super::gui_system_options::add_game_settings_options(&mut s);
    }
    // RetroAchievements (H1-H3): the profile when it is not a main menu
    // entry, and the account settings
    if crate::app::retro_achievements::is_active()
        && !crate::core::settings::get_bool("RetroachievementsMenuitem")
    {
        s.add_entry(
            tr("RETROACHIEVEMENTS"),
            true,
            Some(Rc::new(super::gui_retro_achievements::show)),
            false,
            false,
        );
    }
    s.add_group(tr("ACCOUNTS"));
    s.add_entry(
        tr("RETROACHIEVEMENT SETTINGS"),
        true,
        Some(Rc::new(super::gui_retro_achievements_settings::open)),
        false,
        false,
    );
    // plain ES mode: Batocera's NETPLAY SETTINGS, when a system's command
    // starts RetroArch or holds `%NETPLAY%` (no `7zr` needed: the netplay
    // CRC of a `.7z` falls back to the archive's own without it)
    if crate::app::file_data::netplay::is_es_mode()
        && crate::app::file_data::netplay::is_activated()
    {
        s.add_entry(
            tr("NETPLAY SETTINGS"),
            true,
            Some(Rc::new(super::gui_net_play_settings::open)),
            false,
            false,
        );
    }
    crate::core::window::push_gui(crate::core::gui_component::make(s));
}

/// CONTROLLER SETTINGS (main menu, after CONFIGURE INPUT: players,
/// Bluetooth pairing, guns; input, wave 3f).
pub fn controllers_settings() -> Option<MenuAction> {
    Some(super::gui_controllers_settings::open)
}

/// UPDATES & DOWNLOADS (main menu, before QUIT: theme and content
/// downloads, wave 3l).
pub fn updates_and_downloads() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::updates::open_downloads);
    }
    // Batocera always offers the theme downloader
    Some(super::gui_theme_installer::open_updates_and_downloads)
}

/// INFORMATION (main menu of the Kid and Kiosk modes, and SYSTEM SETTINGS
/// > INFORMATION): the system information screen (wave 4).
pub fn system_information() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::info::open);
    }
    None
}

// ---------------------------------------------------------------------------
// Rows added to existing menus
// ---------------------------------------------------------------------------

/// SCRAPER: Batocera's scraper rows (sources, media, regions, accounts),
/// after ES's rows and before SCRAPE NOW (scrapers, waves 3a and 3c).
pub fn scraper_settings_rows(s: &mut GuiSettings, _flags: &MenuFlagsRef) {
    super::gui_scraper_start::add_scraper_settings_rows(s);
}

/// SOUND SETTINGS: music volume, frontend music, song titles... after
/// ES's rows (music, wave 3d).
pub fn sound_settings_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    super::gui_favorite_music_selector::add_sound_settings_rows(s, flags);
}

/// UI SETTINGS: clock, battery, overlays (overlays, wave 3e). Batocera's
/// SHOW CLOCK and SHOW BATTERY STATUS (UI SETTINGS, the latter only with a
/// battery), with the rows Batocera keeps elsewhere and the port has no
/// menu for: SHOW CLOCK IN 12-HOUR FORMAT (Batocera's SYSTEM SETTINGS),
/// SHOW NETWORK INDICATOR (its NETWORK SETTINGS) and SHOW OVERLAY WHEN
/// VOLUME CHANGES (its SOUND SETTINGS). The window follows them as soon
/// as the menu closes.
pub fn ui_display_rows(s: &mut GuiSettings, _flags: &MenuFlagsRef) {
    use crate::core::components::{system_status, window_overlays};
    let apply: Option<Rc<dyn Fn()>> = Some(Rc::new(window_overlays::refresh));
    s.add_switch(tr("SHOW CLOCK"), "", "DrawClock", true, apply.clone());
    s.add_switch(
        tr("SHOW CLOCK IN 12-HOUR FORMAT"),
        "",
        "ClockMode12",
        true,
        apply.clone(),
    );
    if system_status::battery().has_battery {
        s.add_option_list(
            tr("SHOW BATTERY STATUS"),
            "",
            &[
                (tr("NO"), ""),
                (tr("ICON"), "icon"),
                (tr("ICON AND TEXT"), "text"),
            ],
            "ShowBattery",
            true,
            apply.clone(),
        );
    }
    s.add_switch(
        tr("SHOW NETWORK INDICATOR"),
        "",
        "ShowNetworkIndicator",
        true,
        apply.clone(),
    );
    s.add_switch(
        tr("SHOW OVERLAY WHEN VOLUME CHANGES"),
        "",
        "VolumePopup",
        true,
        apply,
    );
}

/// OTHER SETTINGS, video options: FPS LIMIT, framerate details
/// (overlays, wave 3e). SHOW FRAMERATE is ES's own row (OTHER SETTINGS);
/// Batocera's details are in its text.
pub fn video_options_rows(s: &mut GuiSettings, _flags: &MenuFlagsRef) {
    use crate::core::components::option_list_component::OptionListComponent;
    use crate::core::settings;

    let current = settings::get_int("FpsLimit");
    let fps_limit = OptionListComponent::<i32>::new(tr("FPS LIMIT"), false);
    {
        let mut list = fps_limit.borrow_mut();
        const LIMITS: [i32; 9] = [25, 30, 50, 60, 75, 90, 100, 120, 144];
        list.add(tr("NO"), 0, current <= 0);
        for limit in LIMITS {
            list.add(&limit.to_string(), limit, current == limit);
        }
        if current > 0 && !LIMITS.contains(&current) {
            // a value set by hand stays selectable
            list.add(&current.to_string(), current, true);
        }
    }
    s.add_with_label(tr("FPS LIMIT"), fps_limit.clone());
    s.add_save_func(move || {
        let selected = fps_limit.borrow().get_selected();
        if settings::get_int("FpsLimit") != selected {
            settings::set_int("FpsLimit", selected);
            crate::core::components::window_overlays::refresh();
        }
    });
}

/// OTHER SETTINGS, user interface: controls (first joystick only, right
/// stick volume, gun tolerance; input, wave 3f).
pub fn input_options_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    super::gui_controllers_settings::add_input_options_rows(s, flags);
}

/// OTHER SETTINGS, tools: ENABLE PUBLIC WEB API ACCESS (web API, wave
/// 3k). Batocera's change needs a reboot (`flags.reboot` and
/// `flags.exit_reboot`).
pub fn web_api_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    crate::app::services::menu::add_settings_rows(s, flags);
}

/// OTHER SETTINGS, tools: FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS
/// (hasher run, RetroAchievements, wave 3j).
pub fn find_achievement_games() -> Option<MenuAction> {
    Some(crate::app::retro_achievements::find_all_games)
}

/// OTHER SETTINGS, user interface: screensaver and video options not in
/// the screensaver menus (wave 3g).
pub fn screensaver_video_rows(_s: &mut GuiSettings, _flags: &MenuFlagsRef) {}

/// OTHER SETTINGS, tools: scripting (wave 3h) has no menu entry; this
/// hook exists so a later script manager needs no menu edit.
pub fn scripting_rows(_s: &mut GuiSettings, _flags: &MenuFlagsRef) {}

/// GAME SETTINGS > SAVE STATES rows and the save state manager (save
/// states, wave 3i), shown in OTHER SETTINGS until GAME SETTINGS exists.
pub fn save_states_rows(s: &mut GuiSettings, _flags: &MenuFlagsRef) {
    crate::app::save_states::add_menu_rows(s);
}

/// OTHER SETTINGS, user interface: SCREEN READER (TEXT TO SPEECH)
/// (accessibility, wave 4e; Batocera's SYSTEM SETTINGS row). Shown even
/// without espeak, which is only looked for when the reader is turned on
/// (a message then says what to install); Batocera hides the row when its
/// build has no speech library.
pub fn accessibility_rows(s: &mut GuiSettings, _flags: &MenuFlagsRef) {
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::{gui_component, text_to_speech};
    let tts = gui_component::make(SwitchComponent::new(false));
    tts.borrow_mut().set_state(text_to_speech::is_enabled());
    s.add_with_label(tr("SCREEN READER (TEXT TO SPEECH)"), tts.clone());
    s.add_save_func(move || {
        let state = tts.borrow().get_state();
        if text_to_speech::is_enabled() != state {
            text_to_speech::set_from_user(state);
        }
    });
}

// ---------------------------------------------------------------------------
// QUICK ACCESS menu (SELECT on the system view)
// ---------------------------------------------------------------------------

/// QUICK ACCESS: SKIP TO THE NEXT SONG and the favorite playlist entries
/// while a song plays (music, wave 3d). `close` closes the quick access
/// menu; Batocera reopens it after a song change.
pub fn quick_access_music_rows(s: &mut GuiSettings, close: Rc<dyn Fn()>) {
    super::gui_favorite_music_selector::add_quick_access_rows(s, close);
}

/// QUICK ACCESS: VIEW USER MANUAL (media viewers, wave 3i), shown when the
/// manual exists.
pub fn user_manual() -> Option<MenuAction> {
    super::gui_image_viewer::user_manual()
}

// ---------------------------------------------------------------------------
// State hooks
// ---------------------------------------------------------------------------

/// Whether the background scraper runs (`ThreadedScraper::isRunning`,
/// wave 3c).
pub fn scraper_is_running() -> bool {
    crate::app::scrapers::threaded_scraper::is_running()
}

/// Stops the background scraper (`ThreadedScraper::stop`, wave 3c).
pub fn stop_scraper() {
    crate::app::scrapers::threaded_scraper::stop();
}

// ---------------------------------------------------------------------------
// MiSTer system menus (SYSTEM SETTINGS, wave 4; feature `mister-system`)
// ---------------------------------------------------------------------------
//
// SYSTEM SETTINGS is shown in MiSTer mode (`mister::system::enabled()`,
// no setting to turn it off) when at least one of these entries is filled
// in. The backends are in `src/app/mister/system/`.

/// SYSTEM SETTINGS > NETWORK SETTINGS (Ethernet, Wi-Fi, shares).
pub fn mister_network() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::network::open);
    }
    None
}

/// RETROACHIEVEMENT SETTINGS > `MAIN_MISTER` WITH RETROACHIEVEMENTS
/// (odelot's Main and cores, installed only when asked).
#[must_use]
pub fn mister_retroachievements_main() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::retro_achievements_main::open);
    }
    None
}

/// SYSTEM SETTINGS > BLUETOOTH (pairing, devices).
pub fn mister_bluetooth() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::bluetooth::open);
    }
    None
}

/// SYSTEM SETTINGS > CONTROLLERS (Main_MiSTer's mappings, player order).
pub fn mister_controllers() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::controllers::open);
    }
    None
}

/// SYSTEM SETTINGS > SERVICES (SSH, FTP, Samba...).
pub fn mister_services() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::services::open);
    }
    None
}

/// SYSTEM SETTINGS > SECURITY (password, SSH host keys, anonymous FTP).
pub fn mister_security() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::security::open);
    }
    None
}

/// SYSTEM SETTINGS > STORAGE (SD card, USB drives, network shares).
pub fn mister_storage() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::storage::open);
    }
    None
}

/// SYSTEM SETTINGS > VIDEO & AUDIO (MiSTer.ini video and audio options).
pub fn mister_video_audio() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::ini_settings::open);
    }
    None
}

/// SYSTEM SETTINGS > DISPLAY (screen rotation and offsets, CRT output).
#[must_use]
pub fn mister_display() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::display::open);
    }
    None
}

/// SYSTEM SETTINGS > DATE & TIME (time zone, clock, NTP).
pub fn mister_date_time() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::date_time::open);
    }
    None
}

/// SYSTEM SETTINGS > UPDATES (cores, MRAs, Main_MiSTer, Linux image).
pub fn mister_updates() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::updates::open);
    }
    None
}

/// SYSTEM SETTINGS > SCRIPTS (MiSTer scripts run on tty2, as from Main's
/// System menu > Scripts).
#[must_use]
pub fn mister_scripts() -> Option<MenuAction> {
    #[cfg(any(feature = "mister-system", test))]
    if crate::app::mister::system::enabled() {
        return Some(super::mister::scripts::open);
    }
    None
}

/// The SYSTEM SETTINGS entries, in menu order: label and hook. The system
/// information entry ([`system_information`]) comes first.
pub const MISTER_SYSTEM_ENTRIES: &[(&str, EntryHook)] = &[
    (n_("NETWORK SETTINGS"), mister_network),
    (n_("BLUETOOTH"), mister_bluetooth),
    (n_("CONTROLLERS"), mister_controllers),
    (n_("SERVICES"), mister_services),
    (n_("SECURITY"), mister_security),
    (n_("STORAGE"), mister_storage),
    (n_("VIDEO & AUDIO"), mister_video_audio),
    (n_("DISPLAY"), mister_display),
    (n_("DATE & TIME"), mister_date_time),
    (n_("UPDATES"), mister_updates),
    (n_("SCRIPTS"), mister_scripts),
];
