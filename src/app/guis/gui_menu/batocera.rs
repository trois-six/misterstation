//! The main menu of a Batocera installation (not in RetroPie ES).
//!
//! There, MiSTerStation takes Batocera's conventions
//! (`docs/porting/batocera-installation.md`): it behaves like Batocera's
//! EmulationStation. The main menu then has Batocera 43's entries, in its
//! order, and its submenus have Batocera's rows, re-implemented from the
//! behavior of Batocera's `GuiMenu` (`BATOCERA` build): GAME SETTINGS,
//! CONTROLLER & BLUETOOTH SETTINGS, USER INTERFACE SETTINGS, GAME
//! COLLECTION SETTINGS, SOUND SETTINGS, NETWORK SETTINGS, SCRAPER,
//! UPDATES & DOWNLOADS, SYSTEM SETTINGS, QUIT. The system actions go
//! through Batocera's own scripts ([`api_system`]) and `batocera.conf`
//! ([`system_conf`]), as Batocera's ES does them.
//!
//! Elsewhere (RetroPie / ES files, MiSTer) nothing here is used: the main
//! menu is ES's with Batocera's additions and the MiSTer menus.
//!
//! Cost: nothing until a menu opens; a menu runs the scripts Batocera's
//! runs when it opens and saves (audio outputs, video modes, storage...),
//! on the UI thread as Batocera does.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::super::gui_controllers_settings;
use super::super::gui_settings::{self, GuiSettings};
use super::super::gui_system_options;
use super::super::gui_theme_configuration;
use super::super::menu_stubs::MenuFlagsRef;
use super::*;
use crate::app::api_system::{self, NOT_CONNECTED, ScriptId};
use crate::app::custom_features;
use crate::core::components::menu_theme::menu_text;
use crate::core::components::system_status;

mod bezel;
mod bios;
mod disks;
mod hardware;
mod led;
pub(super) mod legacy;
mod network;
mod rendering;
mod store;
mod system;

pub(super) use system::add_brightness_rows;
mod update;
mod wifi_networks;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tools_tests;

pub(super) use network::open_network_settings;
pub(super) use system::open_system_settings;

/// The main menu's entries after RETROACHIEVEMENTS (Batocera's
/// `GuiMenu::GuiMenu`, `BATOCERA` build); QUIT is added after them.
pub(super) fn add_main_entries(gui: &mut GuiMenu, is_full_ui: bool) {
    if is_full_ui {
        gui.add_entry(tr("GAME SETTINGS"), true, open_games_settings, "iconGames");
        gui.add_entry(
            tr(gui_controllers_settings::BATOCERA_TITLE),
            true,
            gui_controllers_settings::open,
            "iconControllers",
        );
        gui.add_entry(
            tr("USER INTERFACE SETTINGS"),
            true,
            open_ui_settings,
            "iconUI",
        );
        gui.add_entry(
            tr("GAME COLLECTION SETTINGS"),
            true,
            open_collection_system_settings,
            "iconAdvanced",
        );
        gui.add_entry(tr("SOUND SETTINGS"), true, open_sound_settings, "iconSound");

        if api_system::is_scripting_supported(ScriptId::Wifi) {
            gui.add_entry(
                tr("NETWORK SETTINGS"),
                true,
                || open_network_settings(false),
                "iconNetwork",
            );
        }

        // Batocera's tabbed scraper screen (SCRAPE, OPTIONS, ACCOUNTS)
        gui.add_entry(
            tr("SCRAPER"),
            true,
            super::super::gui_scraper_start::open_batocera,
            "iconScraper",
        );

        // the theme downloader is always there, so is the entry
        gui.add_entry(
            tr("UPDATES & DOWNLOADS"),
            true,
            open_updates_settings,
            "iconUpdates",
        );

        super::add_romm_entry(gui);

        gui.add_entry(
            tr("SYSTEM SETTINGS"),
            true,
            open_system_settings,
            "iconSystem",
        );
    } else {
        gui.add_entry(
            tr("INFORMATION"),
            true,
            open_system_informations,
            "iconSystem",
        );
        gui.add_unlock_entry();
    }
}

/// `checkNetwork`: "YOU ARE NOT CONNECTED TO A NETWORK" without an
/// address.
pub(crate) fn check_network() -> bool {
    if api_system::get_ip_address() == NOT_CONNECTED {
        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
            tr("YOU ARE NOT CONNECTED TO A NETWORK"),
            tr("OK"),
            None,
            "",
            None,
            "",
            None,
        )));
        return false;
    }
    true
}

/// An option list of `(name, value)` with `current` selected (the first
/// entry when none matches: Batocera's `addRange` / `selectFirstItem`).
fn option_list(
    title: &str,
    values: &[(&str, &str)],
    current: &str,
) -> Rc<RefCell<OptionListComponent<String>>> {
    let list = OptionListComponent::<String>::new(title, false);
    list.borrow_mut().add_range(values, current);
    list
}

/// An option list bound to the `batocera.conf` key `key`, saved when the
/// menu closes.
fn add_conf_option_list(
    s: &mut GuiSettings,
    title: &str,
    description: &str,
    values: &[(&str, &str)],
    key: &str,
) {
    let key = key.to_owned();
    let list = option_list(title, values, &system_conf::get(&key));
    if description.is_empty() {
        s.add_with_label(title, list.clone());
    } else {
        s.add_with_description(title, description, Some(list.clone()), None, false, true);
    }
    s.add_save_func(move || {
        system_conf::set(&key, &list.borrow().get_selected());
    });
}

/// Batocera's `if (list->changed()) { set; saveConfig; ... }`: when the
/// menu closes, `list`'s choice goes to the `batocera.conf` key `key` and
/// `on_changed` runs (the reboot flags), if it differs from the choice
/// shown when the menu opened.
fn save_conf_on_change(
    s: &mut GuiSettings,
    list: Rc<RefCell<OptionListComponent<String>>>,
    key: String,
    on_changed: impl Fn() + 'static,
) {
    let initial = list.borrow().get_selected();
    s.add_save_func(move || {
        let selected = list.borrow().get_selected();
        if selected != initial {
            system_conf::set(&key, &selected);
            system_conf::save();
            on_changed();
        }
    });
}

/// SCREEN ROTATION: the `batocera.conf` key `key` (`display.rotate`,
/// `display.rotate2`...; empty is AUTO) in a list titled `title`, saved by
/// [`save_conf_on_change`].
fn add_rotation_row(
    s: &mut GuiSettings,
    title: &str,
    key: String,
    on_changed: impl Fn() + 'static,
) {
    let mut rotation = system_conf::get(&key);
    if rotation.is_empty() {
        rotation = "auto".to_owned();
    }
    let list = option_list(
        title,
        &[
            (tr("AUTO"), "auto"),
            (tr("0 DEGREES"), "0"),
            (tr("90 DEGREES"), "1"),
            (tr("180 DEGREES"), "2"),
            (tr("270 DEGREES"), "3"),
        ],
        &rotation,
    );
    s.add_with_label(tr("SCREEN ROTATION"), list.clone());
    save_conf_on_change(s, list, key, on_changed);
}

/// `AUTO` / `ON` / `OFF` (`auto`, `1`, `0`).
fn auto_on_off() -> [(&'static str, &'static str); 3] {
    [(tr("AUTO"), "auto"), (tr("ON"), "1"), (tr("OFF"), "0")]
}

/// `AUTO` / `ON` / `OFF` stored as `""`, `1`, `0`.
fn empty_on_off() -> [(&'static str, &'static str); 3] {
    [(tr("AUTO"), ""), (tr("ON"), "1"), (tr("OFF"), "0")]
}

/// Whether the options catalog declares the global option `name`
/// (`hasGlobalFeature`).
fn has_global_feature(name: &str) -> bool {
    custom_features::get().is_some_and(|c| c.has_global_feature(name))
}

// ---------------------------------------------------------------------------
// GAME SETTINGS
// ---------------------------------------------------------------------------

/// BIOS SETTINGS of GAME SETTINGS: the check, and the one before a launch.
pub(in super::super) fn add_bios_rows(s: &mut GuiSettings) {
    s.add_group(tr("BIOS SETTINGS"));
    s.add_entry(
        tr("MISSING BIOS CHECK"),
        true,
        Some(Rc::new(bios::show)),
        false,
        false,
    );
    s.add_switch(
        tr("CHECK BIOS FILES BEFORE RUNNING A GAME"),
        "",
        "CheckBiosesAtLaunch",
        true,
        None,
    );
}

/// `openGamesSettings`.
fn open_games_settings() {
    let mut s = GuiSettings::new(tr("GAME SETTINGS"));

    s.add_group(tr("TOOLS"));

    // Game List Update
    s.add_entry(
        tr("UPDATE GAMELISTS"),
        false,
        Some(Rc::new(|| update_game_lists(true))),
        false,
        false,
    );

    if crate::app::retro_achievements::is_active()
        && !settings::get_bool("RetroachievementsMenuitem")
    {
        s.add_entry(
            tr("RETROACHIEVEMENTS"),
            true,
            Some(Rc::new(|| {
                if check_network() {
                    super::super::gui_retro_achievements::show();
                }
            })),
            false,
            false,
        );
    }

    // RETROACHIEVEMENTS is always supported
    s.add_group(tr("ACCOUNTS"));

    // Retroachievements
    s.add_entry(
        tr("RETROACHIEVEMENT SETTINGS"),
        true,
        Some(Rc::new(super::super::gui_retro_achievements_settings::open)),
        false,
        false,
    );

    // Netplay
    if crate::app::file_data::netplay::is_activated()
        && api_system::is_scripting_supported(ScriptId::Netplay)
    {
        s.add_entry(
            tr("NETPLAY SETTINGS"),
            true,
            Some(Rc::new(super::super::gui_net_play_settings::open)),
            false,
            false,
        );
    }

    // Missing Bios
    if api_system::is_scripting_supported(ScriptId::BiosInformation) {
        add_bios_rows(&mut s);
    }

    // Custom config for systems
    s.add_group(tr("SAVESTATES"));

    // AUTO SAVE/LOAD
    let autosave = gui_component::make(SwitchComponent::new(false));
    autosave
        .borrow_mut()
        .set_state(system_conf::get("global.autosave") == "1");
    s.add_with_description(
        tr("AUTO SAVE/LOAD"),
        tr("Load latest savestate on game launch and savestate when exiting game."),
        Some(autosave.clone()),
        None,
        false,
        true,
    );
    s.add_save_func(move || {
        system_conf::set(
            "global.autosave",
            if autosave.borrow().get_state() {
                "1"
            } else {
                ""
            },
        );
    });

    // INCREMENTAL SAVESTATES (Batocera's descriptions are in the popup)
    add_conf_option_list(
        &mut s,
        tr("INCREMENTAL SAVESTATES"),
        "",
        // Don't use 1 -> 1 is YES, auto too
        &[
            (tr("INCREMENT PER SAVE"), ""),
            (tr("INCREMENT SLOT"), "0"),
            (tr("DO NOT INCREMENT"), "2"),
        ],
        "global.incrementalsavestates",
    );

    // SHOW SAVE STATES
    add_conf_option_list(
        &mut s,
        tr("SHOW SAVESTATE MANAGER"),
        tr("Display savestate manager before launching a game."),
        &[
            (tr("NO"), "auto"),
            (tr("ALWAYS"), "1"),
            (tr("IF NOT EMPTY"), "2"),
        ],
        "global.savestates",
    );

    s.add_group(tr("DEFAULT GLOBAL SETTINGS"));

    // Screen ratio choice
    if !has_global_feature("ratio") {
        let ratio = create_ratio_option_list("global");
        s.add_with_description(
            tr("GAME ASPECT RATIO"),
            tr("Force the game to render in this aspect ratio."),
            Some(ratio.clone()),
            None,
            false,
            true,
        );
        s.add_save_func(move || {
            system_conf::set("global.ratio", &ratio.borrow().get_selected());
        });
    }

    // video resolution mode
    if api_system::is_scripting_supported(ScriptId::Resolution) && !has_global_feature("videomode")
    {
        let video_mode = create_video_resolution_mode_option_list("global", "videomode", "");
        s.add_with_description(
            tr("VIDEO MODE"),
            tr("Sets the display's resolution. Does not affect the rendering resolution."),
            Some(video_mode.clone()),
            None,
            false,
            true,
        );
        s.add_save_func(move || {
            system_conf::set("global.videomode", &video_mode.borrow().get_selected());
        });
    }

    // smoothing
    if !has_global_feature("smooth") {
        add_conf_option_list(
            &mut s,
            tr("SMOOTH GAMES (BILINEAR FILTERING)"),
            "",
            &auto_on_off(),
            "global.smooth",
        );
    }

    // rewind
    if !has_global_feature("rewind") {
        add_conf_option_list(
            &mut s,
            tr("REWIND"),
            tr("Store past states to rewind to in realtime, if the core supports it."),
            &auto_on_off(),
            "global.rewind",
        );
    }

    // Integer scale
    if !has_global_feature("integerscale") {
        add_conf_option_list(
            &mut s,
            tr("INTEGER SCALING (PIXEL PERFECT)"),
            "",
            &auto_on_off(),
            "global.integerscale",
        );
    }

    // Shaders preset, Video Filters, decorations
    rendering::add_rendering_rows(&mut s);

    // latency reduction
    if !has_global_feature("runahead") {
        s.add_entry(
            tr("LATENCY REDUCTION"),
            true,
            Some(Rc::new(|| open_latency_reduction_configuration("global"))),
            false,
            false,
        );
    }

    //AI-enabled translations
    if !has_global_feature("ai_service_enabled") {
        s.add_entry(
            tr("AI GAME TRANSLATION"),
            true,
            Some(Rc::new(open_ai_game_translation)),
            false,
            false,
        );
    }

    // Load global custom features, AUTOCONFIGURE CONTROLLERS, then SYSTEM
    // SETTINGS > PER SYSTEM ADVANCED CONFIGURATION
    if custom_features::get().is_some() {
        gui_system_options::add_game_settings_options(&mut s);
    } else {
        s.remove_last_row_if_group();
    }

    window::push_gui(gui_component::make(s));
}

/// RetroArch's aspect ratios (Batocera's `LibretroRatio`), in the order
/// of their names (a `std::map`): name, value.
const RATIOS: &[(&str, &str)] = &[
    ("1/1", "1/1"),
    ("16/10", "16/10"),
    ("16/15", "16/15"),
    ("16/9", "16/9"),
    ("19/12", "19/12"),
    ("19/14", "19/14"),
    ("2/1", "2/1"),
    ("21/9", "21/9"),
    ("3/2", "3/2"),
    ("3/4", "3/4"),
    ("30/17", "30/17"),
    ("32/9", "32/9"),
    ("4/1", "4/1"),
    ("4/3", "4/3"),
    ("5/4", "5/4"),
    ("6/5", "6/5"),
    ("7/9", "7/9"),
    ("8/3", "8/3"),
    ("8/7", "8/7"),
    ("9/16", "9/16"),
    (n_("AUTO"), "auto"),
    (n_("Config"), "config"),
    (n_("Core provided"), "core"),
    (n_("Custom"), "custom"),
    (n_("Full"), "full"),
    (n_("Square pixel"), "squarepixel"),
];

/// `createRatioOptionList(window, configname)`.
fn create_ratio_option_list(config_name: &str) -> Rc<RefCell<OptionListComponent<String>>> {
    let mut current = system_conf::get(&format!("{config_name}.ratio"));
    if current.is_empty() {
        current = "auto".to_owned();
    }
    let values: Vec<(&str, &str)> = RATIOS.iter().map(|(n, v)| (tr(n), *v)).collect();
    option_list(tr("GAME ASPECT RATIO"), &values, &current)
}

/// `createVideoResolutionModeOptionList(window, configname,
/// configoptname, output)`: AUTO, then `batocera-resolution`'s modes
/// (`<mode>:<name>` lines); the stored mode when it is not one of them
/// selects AUTO, as in Batocera.
///
/// The modes are listed on another thread ([`fill_video_modes`]): the
/// menu opens at once, with AUTO and the stored mode until they come.
pub(super) fn create_video_resolution_mode_option_list(
    config_name: &str,
    option_name: &str,
    output: &str,
) -> Rc<RefCell<OptionListComponent<String>>> {
    let mut current = system_conf::get(&format!("{config_name}.{option_name}"));
    if current.is_empty() {
        current = "auto".to_owned();
    }
    let list = OptionListComponent::<String>::new(tr("VIDEO MODE"), false);
    fill_video_modes(&list, &current, output, false);
    list
}

/// Batocera's VIDEO MODE entries of `batocera-resolution listModes` lines:
/// `(name, mode)` of each `<mode>:<name>` line (the name is what follows
/// the first `:`, translated).
pub(crate) fn video_mode_entries(modes: &[String]) -> Vec<(String, String)> {
    modes
        .iter()
        .map(|line| {
            let (value, name) = line.split_once(':').unwrap_or((line, ""));
            (tr(name).to_owned(), value.to_owned())
        })
        .collect()
}

/// A VIDEO MODE list waiting for its modes, by request.
type PendingVideoModes = (u64, Weak<RefCell<OptionListComponent<String>>>);

thread_local! {
    /// The VIDEO MODE lists waiting for their modes.
    static VIDEO_MODE_LISTS: RefCell<Vec<PendingVideoModes>> =
        const { RefCell::new(Vec::new()) };
    static VIDEO_MODE_REQUEST: Cell<u64> = const { Cell::new(0) };
}

/// Fills a VIDEO MODE `list` (Batocera's `videomodes` lists and
/// `createVideoResolutionModeOptionList`): AUTO (`auto`) and `current`
/// at once, then, once `batocera-resolution [--screen <output>]
/// listModes` answered on another thread, AUTO and the modes. The
/// selection then is the one made meanwhile when offered, else AUTO;
/// with `keep_stored`, `current` stays offered when the modes lack it
/// (the system lists' fix, see `gui_system_options`).
///
/// Batocera 43.1 lists the modes before the menu opens, which waits for
/// the script (a few hundred ms on a Pi); the list is the same once
/// filled. Nothing runs until a menu with such a list opens.
pub(crate) fn fill_video_modes(
    list: &Rc<RefCell<OptionListComponent<String>>>,
    current: &str,
    output: &str,
    keep_stored: bool,
) {
    {
        let mut l = list.borrow_mut();
        l.clear();
        l.add(tr("AUTO"), "auto".to_owned(), current == "auto");
        if current != "auto" && !current.is_empty() {
            l.add(current, current.to_owned(), true);
        }
    }
    let request = VIDEO_MODE_REQUEST.with(|r| {
        r.set(r.get() + 1);
        r.get()
    });
    VIDEO_MODE_LISTS.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|(_, w)| w.strong_count() > 0);
        l.push((request, Rc::downgrade(list)));
    });
    let stored = keep_stored.then(|| current.to_owned());
    let ui = window::ui_thread();
    let output = output.to_owned();
    let job = api_system::runner::carry(move || {
        let modes = api_system::get_video_modes(&output);
        ui.post(move || video_modes_listed(request, &modes, stored.as_deref()));
    });
    if let Err(e) = api_system::runner::spawn("video-modes", job) {
        log::error!("Could not list the video modes: {e}");
        VIDEO_MODE_LISTS.with(|l| l.borrow_mut().retain(|(r, _)| *r != request));
    }
}

/// The modes of request `request` came: its list (if still shown) offers
/// them.
fn video_modes_listed(request: u64, modes: &[String], stored: Option<&str>) {
    let list = VIDEO_MODE_LISTS.with(|l| {
        let mut l = l.borrow_mut();
        let at = l.iter().position(|(r, _)| *r == request)?;
        l.swap_remove(at).1.upgrade()
    });
    let Some(list) = list else {
        return;
    };
    let mut l = list.borrow_mut();
    let selected = l.get_selected();
    let entries = video_mode_entries(modes);
    l.clear();
    l.add(tr("AUTO"), "auto".to_owned(), selected == "auto");
    for (name, value) in &entries {
        l.add(name, value.clone(), *value == selected);
    }
    if let Some(stored) = stored
        && stored != "auto"
        && !stored.is_empty()
        && !entries.iter().any(|(_, v)| v == stored)
    {
        l.add(stored, stored.to_owned(), selected == stored);
    }
    if !l.has_selection() {
        l.select_first_item();
    }
}

/// A LATENCY REDUCTION row: title, description, option, choices.
type LatencyRow = (
    &'static str,
    &'static str,
    &'static str,
    Vec<(&'static str, &'static str)>,
);

/// `openLatencyReductionConfiguration(window, configName)`.
fn open_latency_reduction_configuration(config_name: &str) {
    let mut s = GuiSettings::new(tr("LATENCY REDUCTION"));

    let rows: [LatencyRow; 4] = [
        // run-ahead
        (
            tr("RUN-AHEAD FRAMES"),
            tr("High numbers can result in visible jitter."),
            "runahead",
            [
                (tr("AUTO"), ""),
                (tr("NONE"), "0"),
                ("1", "1"),
                ("2", "2"),
                ("3", "3"),
                ("4", "4"),
                ("5", "5"),
                ("6", "6"),
            ]
            .to_vec(),
        ),
        // second instance
        (
            tr("USE SECOND INSTANCE FOR RUN-AHEAD"),
            tr("Can prevent audio skips on button presses."),
            "secondinstance",
            empty_on_off().to_vec(),
        ),
        // auto frame delay
        (
            tr("AUTO FRAME DELAY"),
            tr(
                "Automatically decrease frame delay temporarily to prevent frame drops. Can introduce stuttering.",
            ),
            "video_frame_delay_auto",
            empty_on_off().to_vec(),
        ),
        // variable refresh rate (freesync, gsync, etc.)
        (
            tr("VARIABLE REFRESH RATE"),
            tr("Don't deviate from core requested timing. G-Sync, FreeSync, HDMI 2.1 VRR."),
            "vrr_runloop_enable",
            empty_on_off().to_vec(),
        ),
    ];
    for (title, description, option, values) in rows {
        let key = format!("{config_name}.{option}");
        let list = option_list(title, &values, &system_conf::get(&key));
        s.add_with_description(title, description, Some(list.clone()), None, false, true);
        s.add_save_func(move || {
            system_conf::set(&key, &list.borrow().get_selected());
        });
    }

    window::push_gui(gui_component::make(s));
}

/// The AI translation's target languages: popular languages in the
/// Batocera community first, then the two-letter codes in order.
const AI_LANGUAGES: &[(&str, &str)] = &[
    ("ENGLISH", "En"),
    ("FRANÇAIS", "Fr"),
    ("PORTUGUÊS", "Pt"),
    ("DEUTSCH", "De"),
    ("GREEK", "El"),
    ("ESPAÑOL", "Es"),
    ("CZECH", "Cs"),
    ("DANISH", "Da"),
    ("CROATIAN", "Hr"),
    ("HUNGARIAN", "Hu"),
    ("ITALIANO", "It"),
    ("JAPANESE", "Ja"),
    ("KOREAN", "Ko"),
    ("DUTCH", "Nl"),
    ("NORWEGIAN", "Nn"),
    ("POLISH", "Pl"),
    ("ROMANIAN", "Ro"),
    ("РУССКИЙ", "Ru"),
    ("SVENSKA", "Sv"),
    ("TÜRKÇE", "Tr"),
    ("简体中文", "Zh"),
];

/// GAME SETTINGS > AI GAME TRANSLATION.
fn open_ai_game_translation() {
    let mut s = GuiSettings::new(tr("AI GAME TRANSLATION"));

    // AI service enabled?
    let enabled = gui_component::make(SwitchComponent::new(false));
    let was_enabled = system_conf::get("global.ai_service_enabled") == "1";
    enabled.borrow_mut().set_state(was_enabled);
    s.add_with_label(tr("ENABLE AI TRANSLATION SERVICE"), enabled.clone());

    // Target language
    let mut current = system_conf::get("global.ai_target_lang");
    if current.is_empty() {
        current = "En".to_owned();
    }
    let lang = option_list(tr("TARGET LANGUAGE"), AI_LANGUAGES, &current);
    s.add_with_label(tr("TARGET LANGUAGE"), lang.clone());

    // Service  URL
    s.add_input_text_config_row(
        tr("AI TRANSLATION SERVICE URL"),
        "global.ai_service_url",
        false,
        false,
        None,
    );

    // Pause game for translation?
    let pause = gui_component::make(SwitchComponent::new(false));
    let was_paused = system_conf::get("global.ai_service_pause") == "1";
    pause.borrow_mut().set_state(was_paused);
    s.add_with_label(tr("PAUSE ON TRANSLATED SCREEN"), pause.clone());

    s.add_save_func(move || {
        let on_off = |b: bool| if b { "1" } else { "0" };
        if enabled.borrow().get_state() != was_enabled {
            system_conf::set(
                "global.ai_service_enabled",
                on_off(enabled.borrow().get_state()),
            );
        }
        let selected = lang.borrow().get_selected();
        if selected != current {
            system_conf::set("global.ai_target_lang", &selected);
        }
        if pause.borrow().get_state() != was_paused {
            system_conf::set(
                "global.ai_service_pause",
                on_off(pause.borrow().get_state()),
            );
        }
        system_conf::save();
    });

    window::push_gui(gui_component::make(s));
}

// ---------------------------------------------------------------------------
// USER INTERFACE SETTINGS
// ---------------------------------------------------------------------------

/// `openUISettings`.
fn open_ui_settings() {
    let mut s = GuiSettings::new(tr("USER INTERFACE SETTINGS"));
    let flags = MenuFlagsRef::default();
    let reload_menu = Rc::new(std::cell::Cell::new(false));
    let reload_collections = Rc::new(std::cell::Cell::new(false));

    // theme set
    let theme_sets = ThemeData::get_theme_sets();
    let system = ext::current_system();

    s.add_group(tr("APPEARANCE"));

    if let Some(system) = system.as_ref().filter(|_| !theme_sets.is_empty()) {
        let current = settings::get_string("ThemeSet");
        let selected_set = if theme_sets.contains_key(&current) {
            current
        } else {
            theme_sets.keys().next().cloned().unwrap_or_default()
        };

        let mut theme_list: Vec<&String> = theme_sets.keys().collect();
        theme_list.sort_by_key(|a| a.to_lowercase());

        let theme_set = OptionListComponent::<String>::new(tr("THEME SET"), false);
        for name in theme_list {
            theme_set
                .borrow_mut()
                .add(name, name.clone(), *name == selected_set);
        }
        s.add_with_label(tr("THEME SET"), theme_set.clone());
        let list = theme_set.clone();
        let (f, menu, collections) = (
            flags.clone(),
            reload_menu.clone(),
            reload_collections.clone(),
        );
        s.add_save_func(move || {
            let old_theme = settings::get_string("ThemeSet");
            let selected = list.borrow().get_selected();
            if old_theme == selected {
                return;
            }
            gui_theme_configuration::save_subset_settings(&old_theme);
            settings::set_string("ThemeSet", &selected);
            // theme changed without setting options, forcing options to
            // avoid crash/blank theme
            gui_theme_configuration::reset_theme_choices();
            gui_theme_configuration::load_subset_settings(&selected);
            collections.set(true);
            f.reload_all.set(true);
            menu.set(true);
            scripting::fire_event("theme-changed", &[&selected, &old_theme]);
        });

        let theme = system.get_theme();
        if theme.has_subsets() || theme.has_view("grid") {
            s.add_sub_menu(tr("THEME CONFIGURATION"), move || {
                gui_theme_configuration::open_theme_configuration(Some(
                    &theme_set.borrow().get_selected(),
                ));
            });
        } else {
            // GameList view style only, acts like Retropie for simple themes
            let styles = gui_theme_configuration::gamelist_view_styles(Some(&theme));
            let mut view_preference = settings::get_string("GamelistViewStyle");
            if !theme.has_view(&view_preference) {
                view_preference = "automatic".to_owned();
            }
            let gamelist_style =
                OptionListComponent::<String>::new(tr("GAMELIST VIEW STYLE"), false);
            for (value, name) in &styles {
                gamelist_style
                    .borrow_mut()
                    .add(name, value.clone(), view_preference == *value);
            }
            s.add_with_label(tr("GAMELIST VIEW STYLE"), gamelist_style.clone());
            let (f, menu) = (flags.clone(), reload_menu.clone());
            s.add_save_func(move || {
                let selected = gamelist_style.borrow().get_selected();
                if settings::get_string("GamelistViewStyle") != selected {
                    settings::set_string("GamelistViewStyle", &selected);
                    f.reload_all.set(true);
                    menu.set(true);
                }
            });
        }
    }

    s.add_group(tr("DISPLAY OPTIONS"));
    s.add_entry(
        tr("SCREENSAVER SETTINGS"),
        true,
        Some(Rc::new(open_screensaver_options)),
        false,
        false,
    );
    s.add_option_list(
        tr("LIST TRANSITION"),
        "",
        &[
            (tr("auto"), "auto"),
            (tr("fade"), "fade"),
            (tr("slide"), "slide"),
            (tr("fade & slide"), "fade & slide"),
            (tr("instant"), "instant"),
        ],
        "TransitionStyle",
        true,
        None,
    );
    s.add_option_list(
        tr("GAME LAUNCH TRANSITION"),
        "",
        &[
            (tr("auto"), "auto"),
            (tr("fade"), "fade"),
            (tr("fast fade"), "fast fade"),
            (tr("slide"), "slide"),
            (tr("fast slide"), "fast slide"),
            (tr("instant"), "instant"),
        ],
        "GameTransitionStyle",
        true,
        None,
    );

    s.add_switch(
        tr("GAME MEDIAS DURING FAST SCROLLING"),
        "",
        "ScrollLoadMedias",
        true,
        None,
    );
    // Degauss: the sideways scrolling speed of the texts
    super::add_text_scroll_speed_row(&mut s);
    super::add_artwork_aspect_row(&mut s, &flags);
    s.add_sub_menu(tr("HOLD SHORTCUTS"), super::open_hold_shortcuts);

    let overlays: Option<Rc<dyn Fn()>> =
        Some(Rc::new(crate::core::components::window_overlays::refresh));
    s.add_switch(tr("SHOW CLOCK"), "", "DrawClock", true, overlays.clone());
    s.add_switch(
        tr("ON-SCREEN HELP"),
        "",
        "ShowHelpPrompts",
        true,
        Some(reload_all_on_change(&flags)),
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
            overlays,
        );
    }

    add_gamelist_option_groups(&mut s, &flags, &reload_collections, false);

    // onFinalize: the collections, the views, then the main menu rebuilt
    s.add_save_func(move || {
        if reload_collections.take() {
            ext::update_systems_list();
        }
        if flags.reload_all.take() {
            ext::reload_all(false);
        }
        if reload_menu.take() {
            window::defer(reopen_main_menu);
        }
    });

    window::push_gui(gui_component::make(s));
}

/// A row's `onChanged` setting Batocera's `reloadAll` menu variable.
fn reload_all_on_change(flags: &MenuFlagsRef) -> Rc<dyn Fn()> {
    let f = flags.clone();
    Rc::new(move || f.reload_all.set(true))
}

/// The GAMELIST OPTIONS and ICONS groups of Batocera's USER INTERFACE
/// SETTINGS: the global values of the rows VIEW CUSTOMIZATION overrides per
/// system, in Batocera's order and wording, each saved under Batocera's key
/// when it changes, the views reloaded then (with SHOW FILENAMES INSTEAD,
/// the collections too: `reload_collections`, acted on by the caller before
/// the views).
///
/// `es_menu`: ES's UI SETTINGS outside a Batocera installation (RetroPie /
/// ES files, MiSTer), which keeps ES's own SHOW HIDDEN FILES (OTHER
/// SETTINGS) and IGNORE ARTICLES (NAME SORT ONLY) rows: Batocera's two
/// rows of the same settings are left out there. With a RetroPie theme
/// there, SHOW TAGS ICONS shows what applies (tags are opt-in with a
/// RetroPie theme, so an unset `ShowTags`, Batocera's BEFORE NAME, reads
/// NO) and its BEFORE NAME stores `0` (before the name for Batocera too),
/// as VIEW CUSTOMIZATION's row does.
pub(super) fn add_gamelist_option_groups(
    s: &mut GuiSettings,
    flags: &MenuFlagsRef,
    reload_collections: &Rc<Cell<bool>>,
    es_menu: bool,
) {
    s.add_group(tr("GAMELIST OPTIONS"));
    s.add_switch(
        tr("SHOW FAVORITES ON TOP"),
        "",
        "FavoritesFirst",
        true,
        Some(reload_all_on_change(flags)),
    );
    if !es_menu {
        s.add_switch(
            tr("SHOW HIDDEN FILES"),
            "",
            "ShowHiddenFiles",
            true,
            Some(reload_all_on_change(flags)),
        );
    }
    s.add_option_list(
        tr("SHOW FOLDERS"),
        "",
        &[
            (tr("always"), "always"),
            (tr("never"), "never"),
            (tr("having multiple games"), "having multiple games"),
        ],
        "FolderViewMode",
        true,
        Some(reload_all_on_change(flags)),
    );
    s.add_switch(
        tr("SHOW FOLDERS FIRST"),
        "",
        "ShowFoldersFirst",
        true,
        Some(reload_all_on_change(flags)),
    );
    s.add_switch(
        tr("SHOW '..' PARENT FOLDER"),
        "",
        "ShowParentFolder",
        true,
        Some(reload_all_on_change(flags)),
    );
    // Degauss (off by default)
    s.add_switch(
        tr("FOLDER ARTWORK FROM A SINGLE GAME"),
        tr("A folder without an image shows its games' artwork when they have only one."),
        "FolderArtworkFromGame",
        true,
        Some(reload_all_on_change(flags)),
    );
    add_name_display_row(s, flags);
    let (f, collections) = (flags.clone(), reload_collections.clone());
    s.add_switch(
        tr("SHOW FILENAMES INSTEAD"),
        "",
        "ShowFilenames",
        true,
        Some(Rc::new(move || {
            collections.set(true);
            f.reload_all.set(true);
        })),
    );
    if !es_menu {
        s.add_switch(
            tr("IGNORE LEADING ARTICLES WHEN SORTING"),
            tr("Ignore 'The' and 'A' if at the start."),
            "IgnoreLeadingArticles",
            true,
            Some(reload_all_on_change(flags)),
        );
    }
    // MiSTerStation (Degauss parity, MiSTer mode): what the scan lists;
    // the games are reloaded when the menu closes (ES's menu, whose
    // finalizer acts on `reload_games`)
    if es_menu && crate::app::mister::framebuffer::is_mister() {
        add_mister_library_rows(s, flags);
    }

    add_icon_group(s, flags, es_menu);
}

/// Degauss's GAME NAME DISPLAY (`name_tags`): the tags of the names in the
/// game lists; a folder may have its own choice (`folder_options`).
fn add_name_display_row(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    use crate::app::views::gamelist::name_tags::{self, NameTags};
    // (the default is stored empty)
    let choices = NameTags::choices().map(|(label, v)| (label, if v == "full" { "" } else { v }));
    s.add_option_list(
        tr("GAME NAME DISPLAY"),
        tr("The (...) and [...] tags shown in the names of the game lists."),
        &choices,
        name_tags::SETTING,
        true,
        Some(reload_all_on_change(flags)),
    );
}

/// The MiSTer rows of [`add_gamelist_option_groups`] (Degauss's Library
/// options): SHOW MULTI-GAME ZIPS AS FOLDERS (`mister::zip_library`) and
/// HIDE ARCADE GAMES WITHOUT ROMS (`mister::arcade_roms`), both off by
/// default.
fn add_mister_library_rows(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    use crate::app::mister::{arcade_roms, zip_library};
    for (label, help, key) in [
        (
            n_("SHOW MULTI-GAME ZIPS AS FOLDERS"),
            n_("A zip holding several games opens as a folder of them."),
            zip_library::SETTING,
        ),
        (
            n_("HIDE ARCADE GAMES WITHOUT ROMS"),
            n_("Hides the arcade games whose ROM zips are missing."),
            arcade_roms::SETTING,
        ),
    ] {
        let f = flags.clone();
        s.add_switch(
            tr(label),
            tr(help),
            key,
            true,
            Some(Rc::new(move || f.reload_games.set(true))),
        );
    }
}

/// The ICONS group of [`add_gamelist_option_groups`].
fn add_icon_group(s: &mut GuiSettings, flags: &MenuFlagsRef, es_menu: bool) {
    s.add_group(tr("ICONS"));
    let tags = settings::get_string("ShowTags");
    if es_menu && !ext::current_theme().is_some_and(|t| t.is_batocera()) {
        let shown = if matches!(tags.as_str(), "" | "auto") {
            "2"
        } else {
            tags.as_str()
        };
        add_shown_option_list(
            s,
            tr("SHOW TAGS ICONS"),
            &[
                (tr("BEFORE NAME"), "0"),
                (tr("AFTER NAME"), "1"),
                (tr("NO"), "2"),
            ],
            "ShowTags",
            shown,
            flags,
        );
    } else {
        add_shown_option_list(
            s,
            tr("SHOW TAGS ICONS"),
            &[
                (tr("BEFORE NAME"), "auto"),
                (tr("AFTER NAME"), "1"),
                (tr("NO"), "2"),
            ],
            "ShowTags",
            &tags,
            flags,
        );
    }
    add_shown_option_list(
        s,
        tr("SHOW REGION FLAG"),
        &[
            (tr("NO"), "auto"),
            (tr("BEFORE NAME"), "1"),
            (tr("AFTER NAME"), "2"),
        ],
        "ShowFlags",
        &settings::get_string("ShowFlags"),
        flags,
    );
    for (label, key) in [
        (n_("SHOW SAVESTATE ICON"), "ShowSaveStates"),
        (n_("SHOW MANUAL ICON"), "ShowManualIcon"),
        (n_("SHOW MULTIPLE VERSIONS ICON"), "ShowVersionsIcon"),
        (n_("SHOW RETROACHIEVEMENTS ICON"), "ShowCheevosIcon"),
        (n_("SHOW GUN ICON"), "ShowGunIconOnGames"),
        (n_("SHOW WHEEL ICON"), "ShowWheelIconOnGames"),
        (n_("SHOW TRACKBALL ICON"), "ShowTrackballIconOnGames"),
        (n_("SHOW SPINNER ICON"), "ShowSpinnerIconOnGames"),
    ] {
        s.add_switch(tr(label), "", key, true, Some(reload_all_on_change(flags)));
    }
}

/// An option list of the string setting `key`, showing `current`, whose
/// views reload when it changes.
///
/// Batocera bug fixed: `ShowTags` and `ShowFlags` default to `""`, which
/// none of the choices is: Batocera showed the first one and stored it at
/// the first close, reloading every view though nothing changed; only a
/// choice different from the one shown is stored here.
fn add_shown_option_list(
    s: &mut GuiSettings,
    title: &str,
    values: &[(&str, &str)],
    key: &'static str,
    current: &str,
    flags: &MenuFlagsRef,
) {
    let list = option_list(title, values, current);
    let shown = list.borrow().get_selected();
    s.add_with_label(title, list.clone());
    let f = flags.clone();
    s.add_save_func(move || {
        let selected = list.borrow().get_selected();
        if selected != shown {
            settings::set_string(key, &selected);
            f.reload_all.set(true);
        }
    });
}

// ---------------------------------------------------------------------------
// SOUND SETTINGS
// ---------------------------------------------------------------------------

/// `openSoundSettings`.
fn open_sound_settings() {
    let mut s = GuiSettings::new(tr("SOUND SETTINGS"));

    // Batocera shows the VOLUME group when its mixer is found; the mixer
    // here is ES's, whose volume row is always shown
    {
        s.add_group(tr("VOLUME"));

        // volume
        let volume = gui_component::make(SliderComponent::new(0.0, 100.0, 1.0, "%"));
        volume
            .borrow_mut()
            .set_value(volume_control::get_volume() as f32);
        let live_volume = LiveSlider::new(volume.clone(), |value| {
            ext::set_volume(math::round(value) as i32);
        });
        s.add_with_label(tr("SYSTEM VOLUME"), gui_component::make(live_volume));
        s.add_save_func(move || {
            let value = math::round(volume.borrow().get_value()) as i32;
            ext::set_volume(value);
            system_conf::set(VOLUME_KEY, &value.to_string());
        });

        // Music Volume
        super::super::gui_favorite_music_selector::add_music_volume_row(&mut s);

        s.add_switch(
            tr("SHOW OVERLAY WHEN VOLUME CHANGES"),
            "",
            "VolumePopup",
            true,
            None,
        );
    }

    // MUSIC
    super::super::gui_favorite_music_selector::add_music_rows(&mut s);

    s.add_group(tr("SOUNDS"));

    s.add_switch(
        tr("ENABLE NAVIGATION SOUNDS"),
        "",
        "EnableSounds",
        true,
        Some(Rc::new(|| {
            if settings::get_bool("EnableSounds") {
                power_saver::leave_instant_mode();
            }
        })),
    );

    s.add_switch(
        tr("ENABLE VIDEO PREVIEW AUDIO"),
        "",
        "VideoAudio",
        true,
        None,
    );

    window::push_gui(gui_component::make(s));
}

// ---------------------------------------------------------------------------
// UPDATES & DOWNLOADS
// ---------------------------------------------------------------------------

/// `openUpdatesSettings`.
fn open_updates_settings() {
    let mut s = GuiSettings::new(tr("UPDATES & DOWNLOADS"));

    s.add_group(tr("DOWNLOADS"));

    if api_system::is_scripting_supported(ScriptId::BatoceraStore) {
        s.add_entry(
            tr("CONTENT DOWNLOADER"),
            true,
            Some(Rc::new(|| {
                if check_network() {
                    store::open();
                }
            })),
            false,
            false,
        );
    }

    // Themes installer/browser
    s.add_entry(
        tr("THEMES"),
        true,
        Some(Rc::new(|| {
            if check_network() {
                super::super::gui_theme_installer::open();
            }
        })),
        false,
        false,
    );

    // integration with theBezelProject
    if api_system::is_scripting_supported(ScriptId::Decorations)
        && api_system::is_scripting_supported(ScriptId::TheBezelProject)
    {
        s.add_entry(
            tr("THE BEZEL PROJECT"),
            true,
            Some(Rc::new(|| {
                if check_network() {
                    bezel::open();
                }
            })),
            false,
            false,
        );
    }

    if api_system::is_scripting_supported(ScriptId::Upgrade) {
        add_software_updates(&mut s);
    }

    window::push_gui(gui_component::make(s));
}

/// `openUpdatesSettings`' SOFTWARE UPDATES group (Batocera's `upgrade`
/// script present).
fn add_software_updates(s: &mut GuiSettings) {
    s.add_group(tr("SOFTWARE UPDATES"));

    // Enable updates
    s.add_switch(
        tr("CHECK FOR UPDATES"),
        "",
        crate::app::update_check::SETTING,
        false,
        Some(Rc::new(crate::app::update_check::setting_changed)),
    );

    let mut updates_type = system_conf::get("updates.type");
    if updates_type != BETA_NAME {
        updates_type = "stable".to_owned();
    }
    let list = option_list(
        tr("UPDATE TYPE"),
        &[("stable", "stable"), (BETA_NAME, BETA_NAME)],
        &updates_type,
    );
    // Batocera saves the choice at once
    list.borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(|name: &String| {
            if system_conf::set("updates.type", name) {
                system_conf::save();
            }
        })));
    s.add_with_label(tr("UPDATE TYPE"), list);

    // Start update
    s.add_entry(
        if update::state() == update::UpdateState::UpdateReady {
            tr("APPLY UPDATE")
        } else {
            tr("START UPDATE")
        },
        true,
        Some(Rc::new(|| match update::state() {
            update::UpdateState::UpdateReady => {
                quit_es(QuitMode::Restart);
            }
            update::UpdateState::UpdaterRunning => {
                window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                    "UPDATER IS ALREADY RUNNING",
                ))));
            }
            update::UpdateState::NoUpdate => {
                if check_network() {
                    update::open();
                }
            }
        })),
        false,
        false,
    );

    // Start manual update
    if api_system::can_local_update() {
        s.add_entry(
            tr("START LOCAL MEDIA UPDATE"),
            false,
            Some(Rc::new(update::open_local)),
            false,
            false,
        );
    }
}

/// Batocera's beta channel.
const BETA_NAME: &str = "butterfly";

// ---------------------------------------------------------------------------
// INFORMATION
// ---------------------------------------------------------------------------

/// `openSystemInformations`: Batocera's `GuiSystemInformation`.
pub(super) fn open_system_informations() {
    let mut s = GuiSettings::new(tr("INFORMATION"));
    let root = crate::core::paths::get().root.clone();

    let warning = free_space_gb(&root).is_some_and(|gb| gb < 2);
    let warn_color = |c: u32| if warning { 0xFF0000FF } else { c };
    let color = menu_theme().text_color;

    s.add_group(tr("INFORMATION"));

    s.add_with_label(
        tr("VERSION"),
        menu_text(&api_system::get_version(false), Alignment::start()),
    );
    s.add_with_label(
        tr("USER DISK USAGE"),
        colored_text(&free_space_info(&root), warn_color(color)),
    );
    s.add_with_label(
        tr("SYSTEM DISK USAGE"),
        menu_text(&free_space_info("/boot"), Alignment::start()),
    );

    let mut media: Vec<String> = std::fs::read_dir("/media")
        .map(|d| {
            d.flatten()
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    media.sort();
    for entry in media {
        if entry != "/media/SHARE" && entry != "/media/BATOCERA" {
            s.add_with_label(
                &format!("{} {entry}", tr("DISK USAGE")),
                colored_text(&free_space_info(&entry), warn_color(color)),
            );
        }
    }

    let infos = api_system::get_system_informations();
    if !infos.is_empty() {
        s.add_group(tr("SYSTEM"));
        for info in &infos {
            if let Some((label, value)) = system_information_row(info) {
                s.add_with_label(tr(&label), menu_text(&value, Alignment::start()));
            }
        }
    }

    s.add_group(tr("VIDEO DRIVER"));
    for (label, value) in renderer::get_driver_information() {
        s.add_with_label(tr(&label), menu_text(&value, Alignment::start()));
    }

    window::push_gui(gui_component::make(s));
}

/// A `batocera-info` line as a row: the label before the first `:`, the
/// rest (Batocera quirk kept: its parts joined with `:` except on a
/// `NETWORK IP ADDRESS` line starting the line, joined with a space).
fn system_information_row(info: &str) -> Option<(String, String)> {
    let tokens: Vec<&str> = info.split(':').filter(|t| !t.is_empty()).collect();
    if tokens.len() < 2 {
        return None;
    }
    let separator = if tokens[0].starts_with("NETWORK IP ADDRESS") {
        " "
    } else {
        ":"
    };
    Some((tokens[0].to_owned(), tokens[1..].join(separator)))
}

fn colored_text(text: &str, color: u32) -> Rc<RefCell<TextComponent>> {
    gui_component::make(TextComponent::with_text(
        text,
        menu_theme().text_font(),
        color,
        Alignment::start(),
    ))
}

/// `getFreeSpaceGB(mountpoint)`.
fn free_space_gb(mountpoint: &str) -> Option<u64> {
    let (_, free, block) = statvfs(mountpoint)?;
    Some(free * block / (1024 * 1024 * 1024))
}

/// Total blocks, free blocks and block size of `path`.
fn statvfs(path: &str) -> Option<(u64, u64, u64)> {
    let st = rustix::fs::statvfs(path).ok()?;
    Some((st.f_blocks, st.f_bfree, st.f_bsize))
}

/// `getFreeSpaceInfo(mountpoint)`: `<used>/<total> (<percent>%)`.
fn free_space_info(mountpoint: &str) -> String {
    let Some((blocks, free, size)) = statvfs(mountpoint) else {
        return String::new();
    };
    let total = blocks * size;
    let free = free * size;
    let used = total - free;
    if total == 0 {
        return "N/A".to_owned();
    }
    format!(
        "{}/{} ({}%)",
        mega_bytes_to_string(used / (1024 * 1024)),
        mega_bytes_to_string(total / (1024 * 1024)),
        used * 100 / total
    )
}

/// `megaBytesToString(size)`: `12.34 GB`.
///
/// Batocera bug fixed: a size of 1024 TB or more read past its unit list;
/// it stays in TB.
pub(crate) fn mega_bytes_to_string(mut size: u64) -> String {
    const SIZES: [&str; 3] = ["MB", "GB", "TB"];
    let mut div = 0;
    let mut rem = 0;
    while size >= 1024 && div < SIZES.len() - 1 {
        rem = size % 1024;
        div += 1;
        size /= 1024;
    }
    format!("{:.2} {}", size as f64 + rem as f64 / 1024.0, SIZES[div])
}

// ---------------------------------------------------------------------------
// QUIT
// ---------------------------------------------------------------------------

/// SUSPEND SYSTEM (Batocera's quit menu; plain ES mode's too): "REALLY
/// SUSPEND ?", then the menu closes and the system suspends.
pub(super) fn add_suspend_row(s: &mut GuiSettings) {
    let id = s.id();
    s.add_entry(
        tr("SUSPEND SYSTEM"),
        false,
        Some(Rc::new(move || {
            window::push_gui(gui_component::make(GuiMsgBox::yes_no(
                tr("REALLY SUSPEND ?"),
                move || {
                    gui_settings::delete_gui(id);
                    api_system::suspend();
                },
            )));
        })),
        false,
        false,
    );
}

/// The quit rows of Batocera's `openQuitMenu_static` (no RESTART or QUIT
/// of the frontend on Linux; every action asks first).
pub(super) fn add_quit_rows(s: &mut GuiSettings) {
    let msg_box = |question: &'static str, func: fn()| -> Option<Rc<dyn Fn()>> {
        Some(Rc::new(move || confirm(question, func)))
    };

    s.add_entry(
        tr("RESTART SYSTEM"),
        false,
        msg_box(tr("REALLY RESTART?"), reboot_sys_fx),
        false,
        false,
    );

    if api_system::is_scripting_supported(ScriptId::Suspend) {
        add_suspend_row(s);
    }

    s.add_entry(
        tr("SHUTDOWN SYSTEM"),
        false,
        msg_box(tr("REALLY SHUTDOWN?"), shutdown_sys_fx),
        false,
        false,
    );

    s.add_with_description(
        tr("FAST SHUTDOWN SYSTEM"),
        tr("Shutdown without saving metadata."),
        None,
        msg_box(
            tr("REALLY SHUTDOWN WITHOUT SAVING METADATA?"),
            fast_shutdown_sys_fx,
        ),
        false,
        false,
    );
}

/// QUICK ACCESS: ENABLE / DISABLE PLANE MODE, with `batocera-planemode`.
pub(super) fn add_plane_mode_row(s: &mut GuiSettings, close: Rc<dyn Fn()>) {
    if !api_system::is_scripting_supported(ScriptId::WritePlaneMode) {
        return;
    }
    let plane_mode = api_system::is_plane_mode();
    s.add_entry(
        if plane_mode {
            tr("DISABLE PLANE MODE")
        } else {
            tr("ENABLE PLANE MODE")
        },
        false,
        Some(Rc::new(move || {
            api_system::set_plane_mode(!plane_mode);
            close();
        })),
        false,
        false,
    );
}
