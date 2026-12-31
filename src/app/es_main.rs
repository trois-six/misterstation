//! Port of `es-app/src/main.cpp`: command line, startup, main loop and
//! shutdown.
//!
//! Where ES relies on SDL, this file also does the platform layer's part
//! (see `core::backend`):
//!
//! * `Renderer::init` / `Renderer::deinit` inside `Window::init` /
//!   `Window::deinit` are [`PlatformState::open`] / [`PlatformState::close`]:
//!   the display and the event source are created from a
//!   [`VideoConfig`] built from the settings like `Renderer::createWindow`
//!   reads them ([`video_config_from_settings`]), plus MiSTerStation's
//!   `--video` / `--renderer` options (settings `VideoDriver` /
//!   `Renderer`);
//! * the event source goes to `InputManager::init` when ES initializes the
//!   input manager;
//! * `FileData::launchGame`'s `SDL_Quit` / window recreation is the
//!   [`LaunchPlatform`] registered here ([`SharedPlatform`]);
//! * `SDL_PushEvent(SDL_QUIT)` from `quitES` is polled with
//!   [`platform::take_pushed_quit_event`];
//! * on a MiSTer, the screen is taken from Main_MiSTer before the display is
//!   opened, given back for cores, and watched from the main loop
//!   ([`ScreenOwner`], `docs/MISTER.md`).

use std::cell::{Cell, OnceCell, RefCell};
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::app::collection_system_manager;
use crate::app::emulation_station::{MISTERSTATION_VERSION_STRING, PROGRAM_BUILT_STRING};
use crate::app::file_data::launch_platform::{self, LaunchPlatform};
use crate::app::file_data::{self, controllers};
use crate::app::gamelist;
use crate::app::guis::gui_favorite_music_selector;
use crate::app::guis::gui_startup_game;
use crate::app::mister;
use crate::app::scraper_cmd_line;
use crate::app::system_data::{self, SystemData};
use crate::app::system_screen_saver::{self, MusicHooks, SystemScreenSaver};
use crate::app::views::{folder_rotation, view_controller};
use crate::app::volume_control;
use crate::core::audio_manager;
use crate::core::backend::{
    self, Event, EventSource, Platform, RendererKind, VideoConfig, VideoDriver,
};
use crate::core::components::video_component;
use crate::core::frame_elision;
use crate::core::gui_component::{self, ComponentId};
use crate::core::guis::gui_detect_device::GuiDetectDevice;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::input_manager;
use crate::core::locale::tr;
use crate::core::log::{self as es_log, LogLevel};
use crate::core::mame_names;
use crate::core::platform;
use crate::core::power_saver;
use crate::core::renderer::{self, Swap};
use crate::core::settings;
use crate::core::system_conf;
use crate::core::text_to_speech;
use crate::core::theme_data::{self, ThemeEnvironment, environment};
use crate::core::utils::c_num::atoi;
use crate::core::utils::file_system_util;
use crate::core::video;
use crate::core::window;

// ---------------------------------------------------------------------------
// Command line

/// What `parseArgs` decides besides the settings: ES's global
/// `scrape_cmdline`, whether `--video` chose a video driver (MiSTer only
/// uses the framebuffer otherwise), and Batocera's boot video and startup
/// game options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CmdLine {
    /// `scrape_cmdline`.
    pub scrape: bool,
    /// `--video` was given a video driver.
    pub video_driver_given: bool,
    /// `gPlayVideo`: `--video <file>`, the boot video to play before
    /// exiting.
    pub play_video: String,
    /// `gPlayVideoDuration`: `--videoduration n`, the boot video stops after
    /// `n` tenths of a second of playback (0: at its end).
    pub play_video_duration: i32,
    /// `!enable_startup_game`: `--no-startup-game`.
    pub no_startup_game: bool,
    /// `--vsync` was given: the VSYNC menu row's saved value
    /// ([`settings::SAVED_VSYNC`]) is not applied.
    pub vsync_given: bool,
    /// `--screenoffset` was given: MiSTer's SCREEN OFFSET rows' saved
    /// values ([`settings::SAVED_SCREEN_OFFSET_X`]) are not applied.
    pub screen_offset_given: bool,
    /// `--screenrotate` was given: the SCREEN ROTATION row's saved value
    /// ([`settings::SAVED_SCREEN_ROTATE`]) is not applied, and the screen
    /// keeps the window's size (ES's quirk with that option).
    pub screen_rotate_given: bool,
    /// `--controlcenter` and its options: the program is Batocera's
    /// control center over a game, not the frontend.
    #[cfg(not(feature = "mister-system"))]
    pub control_center: crate::app::control_center::Options,
}

/// The control center's options in [`help_text`].
#[cfg(not(feature = "mister-system"))]
const CONTROL_CENTER_HELP: &str = "\nControl center (Batocera):\n\
     --controlcenter                show the control center over a game, in a\n\
     \x20                              window of its own, instead of the frontend\n\
     --controlcenter-hidden         with it: hidden until SIGUSR1\n\
     --controlcenter-xml PATH       the file describing it\n\
     --controlcenter-screen NAME    primary, secondary, an index or an output\n";
#[cfg(feature = "mister-system")]
const CONTROL_CENTER_HELP: &str = "";

/// The `--help` text: ES's, with MiSTerStation's options added, naming
/// MiSTerStation and its version where ES names itself (ES's documentation
/// link kept: its options are ES's).
pub fn help_text() -> String {
    format!(
        "MiSTerStation, a graphical front-end for ROM browsing.\n\
         Ported from EmulationStation, written by Alec \"Aloshi\" Lofquist.\n\
         Version {MISTERSTATION_VERSION_STRING}, built {PROGRAM_BUILT_STRING}\n\
         Command line arguments:\n\
         \nGeometry settings:\n\
         --resolution WIDTH HEIGHT      try and force a particular resolution\n\
         --screenrotate N               rotate a quarter turn clockwise for each N\n\
         --screensize WIDTH HEIGHT      for a canvas smaller than the full resolution,\n\
         \x20                              or if rotating into portrait mode\n\
         --screenoffset X Y             move the canvas by x,y pixels\n\
         --fullscreen-borderless        borderless fullscreen window\n\
         --windowed                     not fullscreen, should be used with --resolution\n\
         --monitor N                    monitor index (0-)\n\
         \nGame and settings visibility in MiSTerStation and behaviour of MiSTerStation:\n\
         --force-disable-filters        force the UI to ignore applied filters on\n\
         \x20                              gamelist (p)\n\
         --force-kid                    force the UI mode to be Kid\n\
         --force-kiosk                  force the UI mode to be Kiosk\n\
         --no-confirm-quit              omit confirm dialog on actions of quit menu\n\
         --no-exit                      don't show the exit option in the menu\n\
         --no-splash                    don't show the splash screen\n\
         \nGamelist related:\n\
         --gamelist-only                use gamelist.xml as trusted source and do not\n\
         \x20                              check any path entries of gamelist.xml (p)\n\
         --ignore-gamelist              do not read gamelist.xml files (useful for\n\
         \x20                              troubleshooting)\n\
         \nAdvanced settings:\n\
         --debug                        more logging, show console on Windows. Enables\n\
         \x20                              these keyboard shortcuts with left CTRL-key:\n\
         \x20                              +G: Toggle Gridlayout boundary boxes\n\
         \x20                              +I: Toggle image boundary box\n\
         \x20                              +R: Reload all UI views (theme, gamelist, system)\n\
         \x20                              +T: Toggle textcomponent boundary box\n\
         --draw-framerate               display the framerate (p)\n\
         --max-vram SIZE                maximum VRAM to use in MB before swapping,\n\
         \x20                              use 0 for unlimited (p)\n\
         --show-hidden-files            show also hidden files of filesystem, no effect\n\
         \x20                              if --gamelist-only is also set (p)\n\
         --vsync 1|0                    turn vsync on (1) or off (0) (default is on)\n\
         --anti-aliasing 0|2|4          MSAA anti-aliasing: disabled, 2x or 4x (p)\n\
         --fullscreen                   fullscreen window, not borderless\n\
         --splash-image PATH            image shown by the splash screen\n\
         --exit-on-reboot-required      quit instead of asking for a reboot\n\
         --no-startup-game              don't launch the game set to start at boot\n\
         --video FILE                   play a boot video, then exit (it stops when\n\
         \x20                              the frontend writes its ready flag)\n\
         --videoduration N              stop the boot video after N tenths of a\n\
         \x20                              second\n\
         \nMiSTerStation:\n\
         --video fbdev|sdl|desktop      display and input platform (p)\n\
         --renderer software|gl|gl-legacy|vulkan\n\
         \x20                              renderer backend (p)\n\
         {CONTROL_CENTER_HELP}\
         \nDiagnostics (over SSH; no screen taken, nothing written):\n\
         --version, -V                  print the version\n\
         --check-install                check what MiSTerStation needs to run\n\
         --list-systems                 the systems, their folders and cores\n\
         --audit                        load every system: games, images, problems\n\
         --report --system NAME         one system in detail\n\
         --dry-run-launch --system NAME [--game FILE]\n\
         \x20                              print what launching the game (the first\n\
         \x20                              one without FILE) would load\n\
         \nGeneric switches:\n\
         --help, -h                     summon a sentient, angry tuba\n\n\
         --home PATH                    directory to use as home folder for\n\
         \x20                              .emulationstation/es_settings.cfg, aso.\n\
         \x20                              Subfolder .emulationstation/ will be created.\n\
         \nScrape mode:\n\
         --scrape                       scrape using command line interface\n\n\
         Note: Switches marked (p) will be persisted in es_settings.cfg when any\n\
         setting is changed via MiSTerStation UI.\n\n\
         Please refer to the online documentation for additional information:\n\
         https://retropie.org.uk/docs/EmulationStation/\n"
    )
}

/// `--video` values (setting `VideoDriver`).
pub fn parse_video_driver(name: &str) -> Option<VideoDriver> {
    match name {
        "fbdev" => Some(VideoDriver::Fbdev),
        "sdl" => Some(VideoDriver::Sdl),
        "desktop" => Some(VideoDriver::Desktop),
        _ => None,
    }
}

/// `--renderer` values (setting `Renderer`).
pub fn parse_renderer(name: &str) -> Option<RendererKind> {
    match name {
        "software" => Some(RendererKind::Software),
        "gl" => Some(RendererKind::OpenGl),
        "gl-legacy" => Some(RendererKind::OpenGlLegacy),
        "vulkan" => Some(RendererKind::Vulkan),
        _ => None,
    }
}

/// `parseArgs(argc, argv)`: applies the options to the settings. Returns
/// false when the program must exit (help printed, or an invalid option
/// value; ES then exits with status 0 in both cases).
///
/// Unknown arguments are ignored, like in ES. The diagnostics
/// (`--version`, `--audit`...) never come here: see
/// [`crate::app::diagnostics`].
pub fn parse_args(
    argv: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    cmd: &mut CmdLine,
) -> bool {
    let argc = argv.len();
    file_system_util::set_exe_path(argv.first().map_or("", String::as_str));

    // We need to process --home before any call to Settings::getInstance(), because settings are loaded from homepath
    for i in 1..argc {
        if argv[i] == "--home" {
            if i >= argc - 1 {
                let _ = write!(err, "Invalid home path supplied.");
                return false;
            }

            file_system_util::set_home_path(&argv[i + 1]);
            break;
        }
    }

    // ES bug fixed: options whose value is missing at the very end of the
    // command line (`--vsync`, `--max-vram`) read `argv[argc]` (NULL) and
    // crash; a missing value reads as "" here.
    let value = |i: usize| argv.get(i).map_or("", String::as_str);

    let mut i = 1;
    while i < argc {
        let arg = argv[i].as_str();
        match arg {
            "--monitor" => {
                if i >= argc - 1 {
                    let _ = write!(err, "Invalid monitor supplied.");
                    return false;
                }

                let monitor = atoi(&argv[i + 1]);
                i += 1; // skip the argument value
                settings::set_int("MonitorID", monitor);
                // Batocera: games launched with ` -system ` get it
                crate::app::file_data::set_launch_monitor(monitor);
            }
            "--resolution" => {
                if i + 2 >= argc {
                    let _ = write!(err, "Invalid resolution supplied.");
                    return false;
                }

                let width = atoi(&argv[i + 1]);
                let height = atoi(&argv[i + 2]);
                i += 2; // skip the argument value
                settings::set_int("WindowWidth", width);
                settings::set_int("WindowHeight", height);
            }
            "--screensize" => {
                if i + 2 >= argc {
                    let _ = write!(err, "Invalid screensize supplied.");
                    return false;
                }

                let width = atoi(&argv[i + 1]);
                let height = atoi(&argv[i + 2]);
                i += 2; // skip the argument value
                settings::set_int("ScreenWidth", width);
                settings::set_int("ScreenHeight", height);
            }
            "--screenoffset" => {
                if i + 2 >= argc {
                    let _ = write!(err, "Invalid screenoffset supplied.");
                    return false;
                }

                let x = atoi(&argv[i + 1]);
                let y = atoi(&argv[i + 2]);
                i += 2; // skip the argument value
                settings::set_int("ScreenOffsetX", x);
                settings::set_int("ScreenOffsetY", y);
                cmd.screen_offset_given = true;
            }
            "--screenrotate" => {
                if i >= argc - 1 {
                    let _ = write!(err, "Invalid screenrotate supplied.");
                    return false;
                }

                let rotate = atoi(&argv[i + 1]);
                i += 1; // skip the argument value
                settings::set_int("ScreenRotate", rotate);
                cmd.screen_rotate_given = true;
            }
            // Batocera's control center (a program beside the frontend)
            #[cfg(not(feature = "mister-system"))]
            "--controlcenter" => cmd.control_center.enabled = true,
            #[cfg(not(feature = "mister-system"))]
            crate::app::control_center::HIDDEN_OPTION => cmd.control_center.hidden = true,
            #[cfg(not(feature = "mister-system"))]
            "--controlcenter-xml" if i < argc - 1 => {
                i += 1; // skip the argument value
                cmd.control_center.xml.clone_from(&argv[i]);
            }
            #[cfg(not(feature = "mister-system"))]
            "--controlcenter-screen" if i < argc - 1 => {
                i += 1; // skip the argument value
                cmd.control_center.screen.clone_from(&argv[i]);
            }
            "--gamelist-only" => settings::set_bool("ParseGamelistOnly", true),
            "--ignore-gamelist" => settings::set_bool("IgnoreGamelist", true),
            "--show-hidden-files" => settings::set_bool("ShowHiddenFiles", true),
            "--draw-framerate" => settings::set_bool("DrawFramerate", true),
            "--no-exit" => settings::set_bool("ShowExit", false),
            "--no-confirm-quit" => settings::set_bool("ConfirmQuit", false),
            "--no-splash" => settings::set_bool("SplashScreen", false),
            // Batocera's options
            "--exit-on-reboot-required" => settings::set_bool("ExitOnRebootRequired", true),
            "--no-startup-game" => cmd.no_startup_game = true,
            "--splash-image" => {
                if i >= argc - 1 {
                    let _ = write!(err, "Invalid splash image supplied.");
                    return false;
                }
                settings::set_string("AlternateSplashScreen", &argv[i + 1]);
                i += 1; // skip the argument value
            }
            "--fullscreen" => settings::set_bool("FullscreenBorderless", false),
            "--anti-aliasing" => {
                if i >= argc - 1 {
                    let _ = write!(err, "Invalid anti-aliasing supplied.");
                    return false;
                }
                let anti_aliasing = atoi(&argv[i + 1]);
                if ![0, 2, 4].contains(&anti_aliasing) {
                    let _ = write!(err, "Invalid anti-aliasing supplied.");
                    return false;
                }
                settings::set_int("AntiAliasing", anti_aliasing);
                i += 1; // skip the argument value
            }
            "--videoduration" => {
                // Batocera bug fixed: a missing value read argv[argc]
                cmd.play_video_duration = atoi(value(i + 1));
                i += 1; // skip the argument value
            }
            "--debug" => {
                settings::set_bool("Debug", true);
                settings::set_bool("HideConsole", false);
                es_log::set_reporting_level(LogLevel::Debug);
            }
            "--fullscreen-borderless" => settings::set_bool("FullscreenBorderless", true),
            "--windowed" => settings::set_bool("Windowed", true),
            "--vsync" => {
                let v = value(i + 1);
                let vsync = v == "on" || v == "1";
                settings::set_bool("VSync", vsync);
                cmd.vsync_given = true;
                i += 1; // skip vsync value
            }
            "--scrape" => cmd.scrape = true,
            "--max-vram" => {
                // ES quirk: the value is not skipped, so it is also read as
                // an argument by the next iteration.
                let max_vram = atoi(value(i + 1));
                settings::set_int("MaxVRAM", max_vram);
            }
            "--force-kiosk" => settings::set_bool("ForceKiosk", true),
            "--force-kid" => settings::set_bool("ForceKid", true),
            "--force-disable-filters" => settings::set_bool("ForceDisableFilters", true),
            // MiSTerStation's video driver, or Batocera's boot video: a
            // driver name chooses the driver, anything else is a video file
            "--video" => {
                if i >= argc - 1 {
                    let _ = write!(err, "Invalid video driver supplied.");
                    return false;
                }
                if parse_video_driver(&argv[i + 1]).is_some() {
                    settings::set_string("VideoDriver", &argv[i + 1]);
                    cmd.video_driver_given = true;
                } else {
                    cmd.play_video = argv[i + 1].clone();
                }
                i += 1; // skip the argument value
            }
            "--renderer" => {
                if i >= argc - 1 || parse_renderer(&argv[i + 1]).is_none() {
                    let _ = write!(err, "Invalid renderer supplied.");
                    return false;
                }
                settings::set_string("Renderer", &argv[i + 1]);
                i += 1; // skip the argument value
            }
            "--help" | "-h" => {
                let _ = out.write_all(help_text().as_bytes());
                let _ = out.flush();
                return false; //exit after printing help
            }
            _ => {}
        }
        i += 1;
    }

    true
}

/// `verifyHomeFolderExists()`: make sure the config directory exists.
pub fn verify_home_folder_exists(out: &mut dyn Write, err: &mut dyn Write) -> bool {
    // Batocera's configuration folder on a Batocera installation
    let config_dir = crate::core::paths::user_es();
    if !file_system_util::exists(&config_dir) {
        let _ = writeln!(out, "Creating config directory \"{config_dir}\"");
        file_system_util::create_directory(&config_dir);
        if !file_system_util::exists(&config_dir) {
            let _ = writeln!(err, "Config directory could not be created!");
            return false;
        }
    }

    true
}

/// The VSYNC menu row's value kept across restarts (Batocera saves
/// `VSync`; ES never saves it, it is the `--vsync` option): `VSync` takes
/// the saved value unless `--vsync` was given.
pub fn apply_saved_vsync(cmd: &CmdLine) {
    if !cmd.vsync_given {
        settings::set_bool("VSync", settings::get_bool(settings::SAVED_VSYNC));
    }
}

/// MiSTer's SCREEN ROTATION and SCREEN OFFSET rows (SYSTEM SETTINGS >
/// DISPLAY) kept across restarts (ES never saves `ScreenRotate` and
/// `ScreenOffsetX/Y`, its `--screenrotate` and `--screenoffset`): they
/// take the saved values unless the option was given. SCREEN ROTATION's
/// AUTO (the default, [`settings::SCREEN_ROTATE_AUTO`]) is resolved when
/// the display opens ([`auto_screen_rotate`]).
pub fn apply_saved_screen(cmd: &CmdLine) {
    let saved = settings::get_int(settings::SAVED_SCREEN_ROTATE);
    let auto = !cmd.screen_rotate_given && !(0..=3).contains(&saved);
    SCREEN_ROTATE_AUTO.with(|a| a.set(auto));
    if !cmd.screen_rotate_given && !auto {
        settings::set_int("ScreenRotate", saved);
    }
    if !cmd.screen_offset_given {
        settings::set_int(
            "ScreenOffsetX",
            settings::get_int(settings::SAVED_SCREEN_OFFSET_X),
        );
        settings::set_int(
            "ScreenOffsetY",
            settings::get_int(settings::SAVED_SCREEN_OFFSET_Y),
        );
    }
}

/// Whether SCREEN ROTATION is AUTO: the screen follows Main_MiSTer's
/// `osd_rotate` ([`auto_screen_rotate`]), resolved at each opening of the
/// display.
#[must_use]
pub fn screen_rotate_auto() -> bool {
    SCREEN_ROTATE_AUTO.with(Cell::get)
}

/// Sets whether SCREEN ROTATION is AUTO (tests).
#[cfg(test)]
pub fn set_screen_rotate_auto(auto: bool) {
    SCREEN_ROTATE_AUTO.with(|a| a.set(auto));
}

/// SCREEN ROTATION's AUTO: ES's `ScreenRotate` (quarter turns clockwise)
/// for Main_MiSTer's `osd_rotate` (`None`: no INI, outside MiSTer).
/// Main's `OsdGetRotation` turns its menu for a monitor turned: `1`
/// ("rotate right") draws it a quarter turn counterclockwise in the
/// framebuffer (its logo turned `imlib_image_orientate(3)`, laid out in
/// the bottom-left corner), ES's 3; `2` ("rotate left") clockwise, ES's
/// one. `3` (the arcade game's direction) is 0 on HDMI and for the menu
/// core (not an arcade core), like no value.
#[must_use]
pub fn auto_screen_rotate(osd_rotate: Option<u32>) -> i32 {
    match osd_rotate {
        Some(1) => 3,
        Some(2) => 1,
        _ => 0,
    }
}

/// Registers Batocera's game menu (`GuiGameOptions`) with the game lists:
/// pushed after the input that opens it (the view is handling it).
pub fn register_game_options() {
    use crate::app::guis::gui_game_options::GuiGameOptions;
    use crate::app::views::gamelist::hooks;
    hooks::set_game_options(Some(Rc::new(|game: &file_data::FileDataRef| {
        let game = game.clone();
        window::defer(move || {
            window::push_gui(gui_component::make(GuiGameOptions::new(&game)));
        });
    })));
}

/// Registers Batocera's save-state service (the picker, the X / L3
/// action, `md_savestate`) and its media viewers with the game lists: the
/// `cheevos` action opens the game's RetroAchievements
/// (`gui_game_achievements`), the `video`, `manual`, `map` and `medias`
/// actions the image and video viewers. Nothing is read until a game list
/// asks.
pub fn register_save_states_and_viewers() {
    use crate::app::views::gamelist::hooks::{self, MediaAction};
    crate::app::save_states::register();
    crate::app::guis::gui_image_viewer::register();
    let viewers = hooks::media_viewer();
    hooks::set_media_viewer(Some(Rc::new(
        move |game: &file_data::FileDataRef, action: MediaAction| match action {
            MediaAction::Cheevos => crate::app::guis::gui_game_achievements::show_for_game(game),
            _ => {
                if let Some(viewers) = &viewers {
                    viewers(game, action);
                }
            }
        },
    )));
}

/// The system volume to restore at startup: the `audio.volume` system
/// configuration key the menus and the right stick keep (Batocera's
/// `VolumeControl::init`), when it is set to a number.
pub fn saved_volume() -> Option<i32> {
    let volume = system_conf::get(crate::app::guis::gui_menu::VOLUME_KEY);
    volume.trim().parse::<i32>().ok().map(|v| v.clamp(0, 100))
}

/// Restores the system volume from `audio.volume` when it is set; nothing
/// (no mixer opened) otherwise.
fn restore_volume() {
    if let Some(volume) = saved_volume() {
        volume_control::set_volume(volume);
    }
}

/// The MiSTer boot tasks (saved settings, network shares; system menus
/// on): started on a thread before the systems load, their report handed
/// to the view controller once they are done (it reloads the game lists
/// when shares were mounted). Nothing runs when the system menus are off,
/// or on later starts since boot.
#[cfg(any(feature = "mister-system", test))]
mod boot_tasks {
    use std::cell::RefCell;
    use std::sync::Arc;

    use crate::app::mister::system::persist::BootReport;
    use crate::app::mister::system::services::Job;
    use crate::app::mister::system::worker::Waker;
    use crate::app::views::view_controller;
    use crate::core::window;

    thread_local! {
        /// The running boot tasks, until their report is taken.
        static JOB: RefCell<Option<Job<BootReport>>> = const { RefCell::new(None) };
    }

    /// A waker posting [`deliver`] to the UI thread, where it runs once
    /// the report is ready.
    pub(super) fn waker() -> Waker {
        let ui = window::ui_thread();
        Arc::new(move || ui.post(deliver))
    }

    /// Starts the boot tasks when the system menus are on.
    #[cfg(feature = "mister-system")]
    pub(super) fn start() {
        if !crate::app::mister::system::enabled() {
            return;
        }
        match crate::app::mister::system::persist::start_boot_tasks(Some(waker())) {
            Ok(job) => set_job(job),
            Err(e) => log::error!("MiSTer: cannot start the boot tasks: {e}"),
        }
    }

    pub(super) fn set_job(job: Option<Job<BootReport>>) {
        JOB.with(|j| *j.borrow_mut() = job);
    }

    /// Whether boot tasks run or their report waits to be taken.
    #[cfg(test)]
    pub(super) fn is_pending() -> bool {
        JOB.with(|j| j.borrow().is_some())
    }

    /// Takes the report of the finished boot tasks (on the UI thread) and
    /// hands it to the view controller.
    pub(super) fn deliver() {
        let report = JOB.with(|j| {
            let mut j = j.borrow_mut();
            let report = j.as_ref()?.take()?;
            *j = None;
            Some(report)
        });
        if let Some(report) = report {
            view_controller::on_boot_report(&report);
        }
    }
}

/// `loadSystemConfigFile(window, &errorString)`: returns true if everything
/// is OK; otherwise the message to show (ES's `errorString`, which is
/// always set when it fails).
pub fn load_system_config_file(window: bool) -> (bool, Option<&'static str>) {
    if !SystemData::load_config(window) {
        log::error!("Error while parsing systems configuration file!");
        return (
            false,
            Some(
                "IT LOOKS LIKE YOUR SYSTEMS CONFIGURATION FILE HAS NOT BEEN SET UP OR IS INVALID. YOU'LL NEED TO DO THIS BY HAND, UNFORTUNATELY.\n\n\
                 VISIT GITHUB.COM/TROIS-SIX/MISTERSTATION FOR MORE INFORMATION.",
            ),
        );
    }

    if system_data::with_system_vector(|v| v.is_empty()) {
        log::error!(
            "No systems found! Does at least one system have a game present? (check that extensions match!)\n(Also, make sure you've updated your es_systems.cfg for XML!)"
        );
        return (
            false,
            Some(
                "WE CAN'T FIND ANY SYSTEMS!\n\
                 CHECK THAT YOUR PATHS ARE CORRECT IN THE SYSTEMS CONFIGURATION FILE, \
                 AND YOUR GAME DIRECTORY HAS AT LEAST ONE GAME WITH THE CORRECT EXTENSION.\n\n\
                 VISIT GITHUB.COM/TROIS-SIX/MISTERSTATION FOR MORE INFORMATION.",
            ),
        );
    }

    (true, None)
}

/// `main`'s answer to a failed [`load_system_config_file`]: "we can't
/// handle es_systems.cfg file problems inside ES itself, so display the
/// error message then quit". Also what a reload of the systems that finds
/// none shows (ES bug fixed: the controller was left without a system
/// and the next input aborted the program).
pub fn push_config_error(error_msg: &str) {
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        error_msg,
        tr("QUIT"),
        Some(Rc::new(|| input_manager::push_event(Event::Quit))),
        "",
        None,
        "",
        None,
    )));
}

/// [`load_system_config_file`] for a reload of the systems: `false`
/// (the error shown, see [`push_config_error`]) when it fails.
pub fn reload_system_config_file() -> bool {
    let (config_ok, error_msg) = load_system_config_file(true);
    if !config_ok {
        window::close_splash_screen();
        push_config_error(error_msg.unwrap_or("WE CAN'T FIND ANY SYSTEMS!"));
    }
    config_ok
}

/// `onExit()`: called on exit, assuming we get far enough to have the log
/// initialized (`atexit(&onExit)`).
struct OnExit;

impl Drop for OnExit {
    fn drop(&mut self) {
        es_log::close();
    }
}

/// ES's `Window window; SystemScreenSaver screensaver(&window);` locals of
/// `main`, destroyed when [`run`] returns (from any return after they are
/// made), in ES's order: the screensaver (`~SystemScreenSaver`), then the
/// window's GUIs (`~Window`: "delete all our GUIs").
///
/// The thread-local window would otherwise keep both until the
/// thread-local destructors `std::process::exit` runs, where a video
/// screensaver stopping its audio reached thread-locals already destroyed
/// (an abort when quitting, or on `SIGTERM`, during the video
/// screensaver).
struct WindowLocals {
    screensaver: Option<Rc<RefCell<SystemScreenSaver>>>,
}

impl WindowLocals {
    fn new() -> Self {
        Self {
            screensaver: Some(SystemScreenSaver::new()),
        }
    }
}

impl Drop for WindowLocals {
    fn drop(&mut self) {
        // the window's reference, dropped outside the window's state
        drop(window::with(|w| w.screen_saver.take()));
        drop(self.screensaver.take());
        let remove_top = || match window::peek_gui_id() {
            Some(top) => {
                window::remove_gui(top);
                window::flush_deferred();
                true
            }
            None => false,
        };
        // the GUIs above the view controller (the bottom of the stack),
        // then the controller with its views, then anything left
        while window::get_gui_stack_size() > usize::from(view_controller::is_initialized())
            && remove_top()
        {}
        view_controller::deinit();
        window::flush_deferred();
        while remove_top() {}
    }
}

// ---------------------------------------------------------------------------
// Platform

/// The [`VideoConfig`] for `Renderer::createWindow`, from the settings ES
/// reads there (`MonitorID`, `WindowWidth/Height`, `ScreenWidth/Height`,
/// `ScreenOffsetX/Y`, `ScreenRotate`, `Windowed`, `FullscreenBorderless`),
/// `VSync` (`setSwapInterval`), `BackgroundJoystickInput`
/// (`InputManager::init`), and MiSTerStation's `VideoDriver`, `Renderer`
/// and `FbDevice`. On a MiSTer the framebuffer driver is used unless
/// `--video` chose another.
pub fn video_config_from_settings(
    on_mister: bool,
    video_driver_given: bool,
) -> Result<VideoConfig, String> {
    let driver_name = settings::get_string("VideoDriver");
    let driver = if on_mister && !video_driver_given {
        VideoDriver::Fbdev
    } else {
        parse_video_driver(&driver_name)
            .ok_or_else(|| format!("Unknown VideoDriver \"{driver_name}\""))?
    };
    let renderer_name = settings::get_string("Renderer");
    let renderer = parse_renderer(&renderer_name)
        .ok_or_else(|| format!("Unknown Renderer \"{renderer_name}\""))?;
    Ok(VideoConfig {
        driver,
        renderer,
        window_width: settings::get_int("WindowWidth"),
        window_height: settings::get_int("WindowHeight"),
        screen_width: settings::get_int("ScreenWidth"),
        screen_height: settings::get_int("ScreenHeight"),
        screen_offset_x: settings::get_int("ScreenOffsetX"),
        screen_offset_y: settings::get_int("ScreenOffsetY"),
        screen_rotate: settings::get_int("ScreenRotate"),
        windowed: settings::get_bool("Windowed"),
        fullscreen_borderless: settings::get_bool("FullscreenBorderless"),
        vsync: settings::get_bool("VSync"),
        monitor_id: settings::get_int("MonitorID"),
        fb_device: settings::get_string("FbDevice"),
        background_joystick_input: settings::get_bool("BackgroundJoystickInput"),
        turn_screen_size: false,
        #[cfg(all(feature = "sdl", not(feature = "mister-system")))]
        overlay: None,
    })
}

/// The MiSTer framebuffer size: `--resolution` / `WindowWidth` x
/// `WindowHeight` when both are set (the window is then the whole
/// framebuffer, as on a desktop), else the default integer-scaled size.
pub fn mister_resolution(config: &VideoConfig) -> mister::framebuffer::Resolution {
    if config.window_width > 0 && config.window_height > 0 {
        mister::framebuffer::Resolution::Fixed {
            width: config.window_width as u32,
            height: config.window_height as u32,
        }
    } else {
        mister::framebuffer::Resolution::default()
    }
}

/// What [`ScreenOwner::poll`] noticed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenChange {
    Unchanged,
    /// The user went to Main's menu: nothing is visible, no input arrives.
    Hidden,
    /// The screen is ours again (re-acquired, on this framebuffer device).
    Shown(String),
    /// A core was loaded from Main's menu.
    CoreRunning(String),
}

/// Who else may own the screen: Main_MiSTer on a MiSTer
/// ([`mister::framebuffer::FbOwner`]).
pub trait ScreenOwner {
    /// Gets the screen (F9, mode, console); returns the framebuffer device.
    fn acquire(&mut self) -> Result<String, String>;
    /// Cheap periodic check.
    fn poll(&mut self) -> Result<ScreenChange, String>;
    /// Before a core loads.
    fn release_for_core(&mut self);
    /// Before a terminal session on another VT (a MiSTer script): as
    /// before a core, then the console in Main's console mode.
    fn release_for_console(&mut self) {
        self.release_for_core();
    }
    /// Before a command that is not a core runs (the screen stays ours).
    fn before_command(&mut self) {}
    /// After that command, before the display opens again.
    fn after_command(&mut self) {}
    /// At exit: give the screen back to Main's menu.
    fn shutdown(&mut self);
    /// The size of the video mode the screen is shown in (MiSTer: the
    /// output the FPGA scaler magnifies the framebuffer to), when it
    /// differs from the render surface.
    fn output_size(&self) -> Option<(i32, i32)> {
        None
    }
    /// Main_MiSTer's `osd_rotate` (its INI as read at the last
    /// acquisition), for SCREEN ROTATION's AUTO; `None` without one.
    fn osd_rotate(&mut self) -> Option<u32> {
        None
    }
}

impl ScreenOwner for mister::framebuffer::FbOwner {
    fn acquire(&mut self) -> Result<String, String> {
        mister::framebuffer::FbOwner::acquire(self)
            .map(|g| g.device.to_string_lossy().into_owned())
            .map_err(|e| e.to_string())
    }

    fn poll(&mut self) -> Result<ScreenChange, String> {
        use mister::framebuffer::FbEvent;
        Ok(
            match mister::framebuffer::FbOwner::poll(self).map_err(|e| e.to_string())? {
                FbEvent::Unchanged => ScreenChange::Unchanged,
                FbEvent::Hidden => ScreenChange::Hidden,
                FbEvent::Shown(g) => ScreenChange::Shown(g.device.to_string_lossy().into_owned()),
                FbEvent::CoreRunning(core) => ScreenChange::CoreRunning(core),
            },
        )
    }

    fn release_for_core(&mut self) {
        mister::framebuffer::FbOwner::release_for_core(self);
    }

    fn release_for_console(&mut self) {
        mister::framebuffer::FbOwner::release_for_console(self);
    }

    fn before_command(&mut self) {
        mister::framebuffer::FbOwner::pause_pages(self);
    }

    fn after_command(&mut self) {
        mister::framebuffer::FbOwner::resume_pages(self);
    }

    fn shutdown(&mut self) {
        if let Err(e) = mister::framebuffer::FbOwner::shutdown(self, true) {
            log::error!("MiSTer: giving the screen back failed: {e}");
        }
    }

    /// The console mode Main set for the output (the output size divided
    /// by `fb_size`): Main reports no other output size.
    fn output_size(&self) -> Option<(i32, i32)> {
        self.geometry()
            .map(|g| (g.native_width as i32, g.native_height as i32))
    }

    fn osd_rotate(&mut self) -> Option<u32> {
        mister::framebuffer::FbOwner::osd_rotate(self)
    }
}

/// Creates the display and input platform for a configuration.
pub type PlatformFactory = Box<dyn FnMut(&VideoConfig) -> Result<Platform, String>>;

/// The display ES's `Renderer` creates, and the screen owner on a MiSTer.
pub struct PlatformState {
    pub config: VideoConfig,
    create: PlatformFactory,
    screen: Option<Box<dyn ScreenOwner>>,
    /// The open display's refresh rate in Hz (0: unknown).
    refresh_rate: i32,
    /// Degauss's folder rotation (not in ES): the window size of the
    /// display last opened, and the configuration's own screen size and
    /// rotation, kept at the first turn.
    window_size: (i32, i32),
    base_screen: Option<(i32, i32, i32)>,
    /// The screen size of the display last opened ((0, 0) before the
    /// first): a change sets [`SCREEN_RESIZED`].
    screen_size: (i32, i32),
    /// The rotation of the display last opened (`None` before the first):
    /// a turn makes a rotation preview's question ready.
    opened_rotate: Option<i32>,
    /// Alt+Return (upstream 9f961039): the window's own `windowed`,
    /// `fullscreen_borderless` and window size, kept while toggled.
    before_toggle: Option<(bool, bool, i32, i32)>,
}

impl PlatformState {
    pub fn new(
        config: VideoConfig,
        create: PlatformFactory,
        screen: Option<Box<dyn ScreenOwner>>,
    ) -> Self {
        if screen.is_some() {
            // the screen owner holds the console; the display backend
            // leaves it to it (MiSTer's two pages)
            mister::fb_pages::set_console_managed();
        }
        Self {
            config,
            create,
            screen,
            refresh_rate: 0,
            window_size: (0, 0),
            base_screen: None,
            screen_size: (0, 0),
            opened_rotate: None,
            before_toggle: None,
        }
    }

    /// Batocera's `Renderer::toggleFullScreen` (Alt+Return, upstream
    /// 9f961039), for the next [`reopen`](Self::reopen): a window becomes
    /// a borderless window as large as the desktop (SDL's
    /// `FULLSCREEN_DESKTOP`), a full screen a window of the same size; the
    /// next toggle gives the configuration back. SDL windows only (false
    /// elsewhere: the framebuffer, the development window).
    ///
    /// Batocera changes the window's mode in place and relies on its
    /// resizable window's `SDL_WINDOWEVENT_RESIZED` to lay the views out
    /// again; here the window is opened again at its new size and the
    /// views rebuilt for it, the same result.
    pub fn toggle_full_screen(&mut self) -> bool {
        if self.config.driver != VideoDriver::Sdl {
            return false;
        }
        let c = &mut self.config;
        if let Some((windowed, borderless, width, height)) = self.before_toggle.take() {
            (c.windowed, c.fullscreen_borderless) = (windowed, borderless);
            (c.window_width, c.window_height) = (width, height);
            return true;
        }
        self.before_toggle = Some((
            c.windowed,
            c.fullscreen_borderless,
            c.window_width,
            c.window_height,
        ));
        if c.windowed {
            (c.windowed, c.fullscreen_borderless) = (false, true);
            (c.window_width, c.window_height) = (0, 0);
        } else {
            (c.windowed, c.fullscreen_borderless) = (true, false);
        }
        true
    }

    /// Degauss's folder rotation (not in ES): the configuration turned
    /// `rotate` quarter turns clockwise for the next [`reopen`](Self::reopen);
    /// false when it is turned so already. Back to the configuration's own
    /// rotation, its own screen size; another rotation keeps a set
    /// `ScreenWidth`/`ScreenHeight`, else takes the window's size, swapped
    /// for a quarter turn (ES keeps the window's size, its quirk with
    /// `--screenrotate`, kept for that option).
    pub fn set_rotation(&mut self, rotate: i32) -> bool {
        let (bw, bh, br) = *self.base_screen.get_or_insert((
            self.config.screen_width,
            self.config.screen_height,
            self.config.screen_rotate,
        ));
        if self.config.screen_rotate == rotate {
            return false;
        }
        self.config.screen_rotate = rotate;
        (self.config.screen_width, self.config.screen_height) =
            if rotate == br || bw != 0 || bh != 0 {
                (bw, bh)
            } else if rotate % 2 == 1 {
                (self.window_size.1, self.window_size.0)
            } else {
                (0, 0)
            };
        true
    }

    /// MiSTer's DISPLAY rows: the configuration's own rotation and
    /// offsets become `placement` (rotation, offset x, offset y), a
    /// quarter turn turning the screen's size (as a folder's rotation
    /// does); a folder's rotation in effect is dropped, its base being the
    /// new rotation.
    fn apply_placement(&mut self, (rotate, offset_x, offset_y): (i32, i32, i32)) {
        if let Some((width, height, _)) = self.base_screen.take() {
            self.config.screen_width = width;
            self.config.screen_height = height;
        }
        self.config.screen_rotate = rotate;
        self.config.screen_offset_x = offset_x;
        self.config.screen_offset_y = offset_y;
        self.config.turn_screen_size = true;
    }

    /// SCREEN ROTATION's AUTO for the screen owner's INI (0 without one).
    fn auto_rotate(&mut self) -> i32 {
        let rotate = auto_screen_rotate(self.screen.as_mut().and_then(|s| s.osd_rotate()));
        if settings::get_int("ScreenRotate") != rotate {
            settings::set_int("ScreenRotate", rotate);
        }
        rotate
    }

    /// SCREEN ROTATION's AUTO at an opening: the configuration's own
    /// rotation follows Main's `osd_rotate` (read again at each
    /// acquisition), as a DISPLAY row's change would (a folder's rotation
    /// in effect dropped); unchanged, nothing.
    fn follow_auto_rotate(&mut self) {
        let rotate = self.auto_rotate();
        let own = self
            .base_screen
            .map_or(self.config.screen_rotate, |(_, _, r)| r);
        if rotate != own {
            log::info!("Screen rotation {rotate} (AUTO: MiSTer.ini's osd_rotate)");
            self.apply_placement((
                rotate,
                self.config.screen_offset_x,
                self.config.screen_offset_y,
            ));
        }
    }

    /// Whether a screen owner (MiSTer) is in use.
    pub fn has_screen_owner(&self) -> bool {
        self.screen.is_some()
    }

    /// Takes the screen from its other owner (MiSTer: F9 and our mode);
    /// errors are logged, the display is opened anyway.
    pub fn acquire_screen(&mut self) {
        if let Some(screen) = &mut self.screen {
            match screen.acquire() {
                Ok(device) => self.config.fb_device = device,
                Err(e) => log::error!("MiSTer: cannot take the screen: {e}"),
            }
        }
    }

    /// `Renderer::init`'s window creation: opens the display, installs the
    /// renderer backend and returns the event source for
    /// `InputManager::init` (`None`, logged, when the display cannot be
    /// opened: `Window::init` then fails like ES's).
    pub fn open(&mut self) -> Option<Box<dyn EventSource>> {
        if let Some((rotate, offset_x, offset_y)) = PLACEMENT_REQUEST.with(Cell::take) {
            let rotate = rotate.unwrap_or_else(|| self.auto_rotate());
            self.apply_placement((rotate, offset_x, offset_y));
        } else if screen_rotate_auto() {
            self.follow_auto_rotate();
        }
        match (self.create)(&self.config) {
            Ok(p) => {
                // a rotation preview (Degauss): the question once turned
                let rotate = self.config.screen_rotate;
                if let Some(before) = self.opened_rotate.replace(rotate) {
                    crate::app::guis::gui_rotation_preview::on_turned(before != rotate);
                }
                self.refresh_rate = p.refresh_rate;
                self.window_size = (p.geometry.window_width, p.geometry.window_height);
                let size = (p.geometry.screen_width, p.geometry.screen_height);
                if self.screen_size != (0, 0) && self.screen_size != size {
                    log::info!("Screen size changed to {}x{}", size.0, size.1);
                    SCREEN_RESIZED.with(|r| r.set(true));
                }
                self.screen_size = size;
                // Batocera: where the pointer is on the screen
                crate::core::mouse::set_geometry(p.geometry);
                renderer::init(p.geometry, p.backend);
                Some(p.events)
            }
            Err(e) => {
                log::error!("{e}");
                None
            }
        }
    }

    /// `Renderer::deinit` (`destroyWindow`, `SDL_Quit` once the event
    /// source is gone too).
    pub fn close(&mut self) {
        drop(renderer::deinit());
    }

    /// The display recreated (the screen regained): closed, the screen
    /// taken again first when `acquire`, opened. No command runs: the
    /// screen owner is not told of one (not [`SharedPlatform::release`]).
    pub fn reopen(&mut self, acquire: bool) -> Option<Box<dyn EventSource>> {
        self.close();
        if acquire {
            self.acquire_screen();
        }
        self.open()
    }

    /// The periodic check of the screen owner.
    fn poll_screen(&mut self) -> ScreenChange {
        let Some(screen) = &mut self.screen else {
            return ScreenChange::Unchanged;
        };
        match screen.poll() {
            Ok(ScreenChange::Shown(device)) => {
                self.config.fb_device = device.clone();
                ScreenChange::Shown(device)
            }
            Ok(change) => change,
            Err(e) => {
                log::error!("MiSTer: screen check failed: {e}");
                ScreenChange::Unchanged
            }
        }
    }

    /// The refresh rate of the display last opened, in Hz (0: unknown).
    pub fn refresh_rate(&self) -> i32 {
        self.refresh_rate
    }

    /// The output size of the screen owner (MiSTer), if any.
    pub fn output_size(&self) -> Option<(i32, i32)> {
        self.screen.as_ref().and_then(|s| s.output_size())
    }

    /// At exit, after the display was closed.
    pub fn shutdown_screen(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.shutdown();
        }
    }
}

thread_local! {
    /// MiSTer's DISPLAY rows changed the screen's rotation and offsets
    /// (rotation, `None` for AUTO; offset x, offset y): applied by the next
    /// [`PlatformState::open`], once the screen is taken again.
    static PLACEMENT_REQUEST: Cell<Option<(Option<i32>, i32, i32)>> = const { Cell::new(None) };
    /// SCREEN ROTATION is AUTO ([`screen_rotate_auto`]).
    static SCREEN_ROTATE_AUTO: Cell<bool> = const { Cell::new(false) };
    /// The display last opened has another screen size than the one
    /// before (a rotation, MiSTer's CRT output): the main loop rebuilds
    /// the views.
    static SCREEN_RESIZED: Cell<bool> = const { Cell::new(false) };
    /// Alt+Return was pressed ([`request_full_screen_toggle`]).
    static FULL_SCREEN_TOGGLE: Cell<bool> = const { Cell::new(false) };
}

/// Batocera's Alt+Return (upstream 9f961039): the main loop toggles the
/// window between windowed and full screen at its next step
/// ([`PlatformState::toggle_full_screen`]).
pub fn request_full_screen_toggle() {
    FULL_SCREEN_TOGGLE.with(|t| t.set(true));
}

/// Takes a pending Alt+Return (tests).
#[cfg(test)]
pub fn take_full_screen_toggle_for_test() -> bool {
    FULL_SCREEN_TOGGLE.with(Cell::take)
}

/// Asks for the screen's rotation (`None`: AUTO) and offsets of MiSTer's
/// SCREEN ROTATION and SCREEN OFFSET rows, applied when the screen is next
/// taken ([`PlatformState::open`]).
pub fn request_screen_placement(rotate: Option<i32>, offset_x: i32, offset_y: i32) {
    SCREEN_ROTATE_AUTO.with(|a| a.set(rotate.is_none()));
    PLACEMENT_REQUEST.with(|r| r.set(Some((rotate, offset_x, offset_y))));
}

/// Whether the screen size changed since the last call (the display
/// reopened at another size).
#[must_use]
pub fn take_screen_resized() -> bool {
    SCREEN_RESIZED.with(Cell::take)
}

/// Forgets a size change (the caller rebuilds the views itself).
fn clear_screen_resized() {
    SCREEN_RESIZED.with(|r| r.set(false));
}

/// The [`LaunchPlatform`] of `FileData::launchGame`, sharing the platform
/// state with the main loop.
#[derive(Clone)]
pub struct SharedPlatform(pub Rc<RefCell<PlatformState>>);

impl LaunchPlatform for SharedPlatform {
    fn release(&mut self, events: Option<Box<dyn EventSource>>, for_core: bool) {
        // InputManager::deinit shut the source down; Window::deinit ends
        // with Renderer::deinit (SDL_Quit once both are gone)
        drop(events);
        let mut state = self.0.borrow_mut();
        state.close();
        if let Some(screen) = &mut state.screen {
            if for_core {
                screen.release_for_core();
            } else {
                // MiSTer: one framebuffer page while a command runs (it
                // may switch the console back to text)
                screen.before_command();
            }
        }
    }

    fn release_console(&mut self, events: Option<Box<dyn EventSource>>) {
        drop(events);
        let mut state = self.0.borrow_mut();
        state.close();
        if let Some(screen) = &mut state.screen {
            screen.release_for_console();
        }
    }

    fn reacquire(&mut self, for_core: bool) -> Option<Box<dyn EventSource>> {
        let mut state = self.0.borrow_mut();
        if for_core {
            state.acquire_screen();
        } else if let Some(screen) = &mut state.screen {
            screen.after_command();
        }
        state.open()
    }
}

/// A `SIGTERM` came: the main loop quits like on `SDL_QUIT`.
///
/// ES gets `SIGTERM` as an `SDL_QUIT` event from SDL (its signal handlers,
/// installed with the event subsystem), and shuts down cleanly (gamelists
/// and settings saved, `es_log.txt` closed). The SDL backend still gets it
/// that way; the native backends (framebuffer, desktop window) have no SDL
/// to do it, so [`create_platform_state`] installs this handler for them,
/// at the point ES initializes SDL: on a MiSTer, `misterstation.sh --stop`
/// then also gives the screen back to Main's menu, and the measurement
/// harness stops the program the same way.
///
/// The handler also ends the main loop's wait for events, whichever thread
/// it runs on, through the power saver's refresh descriptor (the one the
/// native backends wait on with their devices). The backends report one
/// event per wake-up (and drain the descriptor), then
/// [`EsLoop::poll_event`] takes the request.
static TERM_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Whether a `SIGTERM` request is pending, without taking it: a wait
/// outside the main loop (a MiSTer script's session) ends on it, and the
/// main loop then quits.
pub fn term_requested() -> bool {
    TERM_REQUESTED.load(Ordering::SeqCst) || hung_up()
}

/// A `SIGHUP` came. As in a daemon it reloads: UPDATE GAMELISTS, at the
/// main loop's next turn, so after the game when one runs. When it says
/// that the terminal MiSTerStation was started from is gone, it quits like
/// `SIGTERM` instead. (ES has no handler: the signal ends it, and the
/// gamelist changes saved at exit are lost.)
static HANGUP: AtomicBool = AtomicBool::new(false);

/// Whether the program had a controlling terminal when it installed the
/// `SIGHUP` handler.
static STARTED_IN_TERMINAL: AtomicBool = AtomicBool::new(false);

/// Whether there is a controlling terminal: the kernel takes it away from
/// the whole session when it hangs up, before it sends `SIGHUP`.
fn has_terminal() -> bool {
    std::fs::File::open("/dev/tty").is_ok()
}

/// Whether the pending `SIGHUP`, if any, comes from the terminal closing.
fn hung_up() -> bool {
    HANGUP.load(Ordering::SeqCst) && STARTED_IN_TERMINAL.load(Ordering::SeqCst) && !has_terminal()
}

/// Whether the only signal pending is a `SIGHUP` that reloads the game
/// lists: a wait for the end of a game goes on.
pub fn reload_requested() -> bool {
    HANGUP.load(Ordering::SeqCst) && !term_requested() && !mister::framebuffer::reclaim_requested()
}

/// Takes the `SIGHUP` that reloads the game lists, if one came, and drains
/// its wake-up as [`take_term_request`] does.
fn take_reload_request() -> bool {
    if hung_up() || !HANGUP.swap(false, Ordering::SeqCst) {
        return false;
    }
    drain_signal_wake();
    true
}

/// Installs the `SIGHUP` handler, with every backend (SDL and the console
/// keyboard's emergency cleanup leave a signal that has one alone). A
/// `SIGHUP` ignored by `nohup` stays ignored.
fn install_hangup_signal_handler() {
    if crate::core::sys::signal::is_ignored(libc::SIGHUP) {
        return;
    }
    STARTED_IN_TERMINAL.store(has_terminal(), Ordering::SeqCst);
    let catch = crate::core::sys::signal::Catch {
        flag: &HANGUP,
        wake: signal_wake(),
        thread: None,
    };
    if let Err(e) = crate::core::sys::signal::catch(libc::SIGHUP, catch) {
        log::error!("sigaction SIGHUP: {e}");
    }
}

/// The descriptor a signal handler writes to so that the main loop's wait
/// ends (none with SDL, which waits on its own events: the signal is seen
/// when the wait ends).
fn signal_wake() -> Option<&'static crate::core::sys::EventFd> {
    #[cfg(target_os = "linux")]
    return power_saver::refresh_eventfd();
    #[cfg(not(target_os = "linux"))]
    None
}

/// Drains the wake-up of a signal handler.
fn drain_signal_wake() {
    if let Some(fd) = signal_wake() {
        let _ = fd.take();
    }
}

/// Takes the `SIGTERM` request, if one came, and drains the wake-up the
/// handler wrote if no backend did (a refresh event pushed meanwhile is
/// still taken by `power_saver::take_refresh_event`, which its flag
/// drives).
fn take_term_request() -> bool {
    // the terminal closed: the same, once
    let closed = hung_up();
    if closed {
        HANGUP.store(false, Ordering::SeqCst);
    }
    if !TERM_REQUESTED.swap(false, Ordering::SeqCst) && !closed {
        return false;
    }
    drain_signal_wake();
    true
}

/// Installs the `SIGTERM` handler (without `SA_RESTART`), with the wake-up
/// descriptor it writes to (one file descriptor, no thread). The handler
/// (`core::sys::signal`) is async-signal-safe: the wake-up first, then
/// the flag, so that whoever sees the flag drains it.
fn install_term_signal_handler() {
    power_saver::enable_refresh_events();
    let catch = crate::core::sys::signal::Catch {
        flag: &TERM_REQUESTED,
        wake: signal_wake(),
        thread: None,
    };
    if let Err(e) = crate::core::sys::signal::catch(libc::SIGTERM, catch) {
        log::error!("sigaction SIGTERM: {e}");
    }
}

/// Builds the platform state: the configuration, and on a MiSTer (with the
/// framebuffer driver) the screen taken from Main_MiSTer.
fn create_platform_state(cmd: &CmdLine) -> Result<PlatformState, String> {
    let on_mister = mister::framebuffer::is_mister();
    if on_mister {
        // a disc archive's unpack cut by a power loss: its hidden folder
        // (one failed `open` when there is none)
        mister::unpack::cleanup_after_crash(&mister::unpack::journal_path());
        // a game extracted in RAM that a crash left (one failed `lstat`
        // when there is none)
        mister::unpack::ram::clean(std::path::Path::new(mister::unpack::ram::ROOT));
        // MiSTer Linux has no `shutdown` command
        platform::set_power_commands(platform::PowerCommands {
            shutdown: mister::power::shutdown,
            restart: mister::power::reboot,
        });
    }
    let mut config = video_config_from_settings(on_mister, cmd.video_driver_given)?;
    // MiSTer's SCREEN ROTATION turns the screen's size with it; ES's
    // `--screenrotate` keeps the window's (its quirk)
    config.turn_screen_size = !cmd.screen_rotate_given;
    // SIGTERM is a quit event, as with SDL (which handles it itself)
    if config.driver != VideoDriver::Sdl {
        install_term_signal_handler();
    }
    install_hangup_signal_handler();
    let mut screen: Option<Box<dyn ScreenOwner>> = None;
    if on_mister && config.driver == VideoDriver::Fbdev {
        let fb_config = mister::framebuffer::FbConfig {
            resolution: mister_resolution(&config),
            device: config.fb_device.clone().into(),
            menu_core: Some(mister::menu_core::install_path()),
            // the page flips are vertical-blank synced
            two_pages: config.vsync,
            ..Default::default()
        };
        match mister::framebuffer::FbOwner::new(fb_config) {
            Ok(owner) => {
                if let Err(e) = mister::framebuffer::install_reclaim_signal_handler() {
                    log::error!("MiSTer: {e}");
                }
                screen = Some(Box::new(owner));
            }
            Err(e) => log::warn!("MiSTer: drawing without owning the screen: {e}"),
        }
    }
    let mut state = PlatformState::new(config, Box::new(backend::create), screen);
    state.acquire_screen();
    Ok(state)
}

// ---------------------------------------------------------------------------
// Batocera: startup game

/// What [`launch_startup_game`] runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupGame {
    None,
    /// A shell command; `%CONTROLLERSCONFIG%` is expanded when it runs.
    Command(String),
    /// A MiSTer `load_core` target (the game's MGL or MRA).
    Mister(PathBuf),
}

/// Batocera's `launchStartupGame()` decision: nothing with
/// `--no-startup-game`, without a startup game (`global.bootgame.path`) or
/// when its file is gone (`exists`), else its stored command.
pub fn startup_game(
    no_startup_game: bool,
    path: &str,
    command: &str,
    exists: impl FnOnce(&str) -> bool,
) -> StartupGame {
    if no_startup_game || path.is_empty() || !exists(path) || command.is_empty() {
        return StartupGame::None;
    }

    match command.strip_prefix(file_data::MISTER_STARTUP_PREFIX) {
        Some(target) => StartupGame::Mister(PathBuf::from(target)),
        None => StartupGame::Command(command.to_owned()),
    }
}

/// The UI language at startup (`fr_FR`): `system.language` (the `Language`
/// setting).
///
/// On a Batocera installation, Batocera's: its Linux build takes the UI
/// language from the environment through gettext (`EsLocale::init` and
/// `setlocale(LC_MESSAGES, "")`), which Batocera's launcher
/// (`emulationstation-standalone`) sets from `batocera.conf`'s
/// `system.language` (`LC_ALL` and `LANG`); so the first of `LC_ALL`,
/// `LC_MESSAGES` and `LANG` that names a language (not `C` / `POSIX`),
/// without its encoding and modifier (`fr_FR.UTF-8` → `fr_FR`), else
/// `batocera.conf`'s `system.language` (a start outside the launcher).
/// `env` reads an environment variable.
pub fn startup_language(env: impl Fn(&str) -> Option<String>) -> String {
    if crate::core::installation::is_batocera() {
        for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            let Some(value) = env(name).filter(|v| !v.is_empty()) else {
                continue;
            };
            let language = value.split(['.', '@']).next().unwrap_or("");
            if language.is_empty() || language == "C" || language == "POSIX" {
                // gettext's untranslated locale: English
                return String::new();
            }
            return language.to_owned();
        }
    }
    crate::core::system_conf::get("system.language")
}

/// [`startup_game`] of the settings.
fn configured_startup_game(cmd: &CmdLine) -> StartupGame {
    startup_game(
        cmd.no_startup_game,
        &system_conf::get(file_data::STARTUP_GAME_PATH_KEY),
        &system_conf::get(file_data::STARTUP_GAME_CMD_KEY),
        file_system_util::exists,
    )
}

/// Degauss's prompt (ASK BEFORE THE STARTUP GAME, off by default): the
/// startup game [`launch_startup_game`] left for the interface to announce
/// (see [`gui_startup_game`]).
fn ask_startup_game(cmd: &CmdLine) {
    if settings::get_bool(gui_startup_game::SETTING)
        && configured_startup_game(cmd) != StartupGame::None
    {
        gui_startup_game::ask(&system_conf::get(file_data::STARTUP_GAME_PATH_KEY));
    }
}

/// Runs the startup game (LAUNCH THIS GAME AT STARTUP), before the display
/// is created (Batocera: "before Window Create for linux"); returns when
/// it ends. On a MiSTer the core is loaded before MiSTerStation takes the
/// screen, and the UI starts once the user is back on the menu core.
///
/// Free when unused: one settings lookup.
fn launch_startup_game(cmd: &CmdLine) {
    let game = configured_startup_game(cmd);

    // Degauss's prompt (off by default): asked once the interface shows
    if game != StartupGame::None && settings::get_bool(gui_startup_game::SETTING) {
        return;
    }

    match game {
        StartupGame::None => {}
        StartupGame::Command(command) => {
            // the controllers are known only if the input layer already
            // lists them (see `file_data::controllers`)
            // (Batocera's text, with backslashes added where it would not
            // hold, or the launch refused)
            let command = if command.contains(file_data::CONTROLLERS_PLACEHOLDER) {
                let pads = controllers::configure_emulators("/tmp");
                let expansion = file_data::expand_startup_command(&command, &pads);
                if let Some(refused) = &expansion.refused {
                    log::error!(
                        "The startup game is not launched: its %{}% value cannot stand where \
                         its command puts it ({}): {command}",
                        refused.placeholder,
                        refused.why
                    );
                }
                expansion.command
            } else {
                command
            };
            if command.is_empty() {
                return;
            }
            log::info!("Launching the startup game: {command}");
            platform::run_system_command(&command);
        }
        StartupGame::Mister(target) => {
            if !mister::framebuffer::is_mister() {
                log::warn!("The startup game is a MiSTer game: not launched");
                return;
            }
            log::info!("Launching the startup game: {}", target.display());
            if let Err(e) = mister::launcher::launch_startup_game(&target) {
                log::error!("MiSTer: the startup game failed: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Batocera: theme environment

thread_local! {
    /// The architecture themes see (`ifArch`), computed once.
    static THEME_ARCH: OnceCell<String> = const { OnceCell::new() };
    /// The output size of the screen (MiSTer), when not the render size.
    static THEME_OUTPUT_SIZE: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}

/// Batocera's architecture file (`getArchString()`).
const BATOCERA_ARCH_FILE: &str = "/usr/share/batocera/batocera.arch";

/// The architecture name of a board (`getArchString()`): `mister` on a
/// MiSTer (no Batocera image exists for it: like Batocera's boards whose
/// name a theme's `ifArch` lists don't name, it gets the lighter variants
/// written for every board but the PCs and the strongest ARM ones), the
/// content of Batocera's `batocera.arch` when there is one (`batocera_arch`,
/// a Batocera installation, as Batocera reads it: untrimmed), the
/// Batocera image name of the Raspberry Pi model of `device_tree_model`
/// (`/proc/device-tree/model`), else the build's (`default_arch`).
pub fn theme_arch_of(
    on_mister: bool,
    batocera_arch: Option<&str>,
    device_tree_model: Option<&str>,
) -> String {
    if on_mister {
        return "mister".to_owned();
    }
    if let Some(arch) = batocera_arch.filter(|a| !a.is_empty()) {
        return arch.to_owned();
    }
    let arch = device_tree_model
        .map(environment::arch_from_device_tree_model)
        .unwrap_or("");
    if arch.is_empty() {
        environment::default_arch().to_owned()
    } else {
        arch.to_owned()
    }
}

/// [`theme_arch_of`] this machine, computed once: `batocera.arch` is read
/// outside MiSTer mode (one small read, or a failed open), and
/// `/proc/device-tree/model` only on ARM builds without it.
fn theme_arch() -> String {
    THEME_ARCH.with(|arch| {
        arch.get_or_init(|| {
            let on_mister = mister::framebuffer::is_mister();
            let batocera_arch = if on_mister {
                None
            } else {
                std::fs::read(BATOCERA_ARCH_FILE)
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            };
            if let Some(arch) = batocera_arch.as_deref().filter(|a| !a.is_empty()) {
                return theme_arch_of(on_mister, Some(arch), None);
            }
            let model = if !on_mister && cfg!(any(target_arch = "arm", target_arch = "aarch64")) {
                std::fs::read("/proc/device-tree/model")
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            } else {
                None
            };
            theme_arch_of(on_mister, None, model.as_deref())
        })
        .clone()
    })
}

/// Installs the environment of the `batocera` theme dialect
/// (`docs/porting/batocera-theme.md`) for the next theme loads, from the
/// current settings, the render size and the output size: call it before
/// the system themes load, at startup and on every theme reload
/// (`ViewController::reloadAll`, a theme or language change).
pub fn install_theme_environment() {
    let (width, height) = (renderer::get_screen_width(), renderer::get_screen_height());
    let (output_width, output_height) =
        THEME_OUTPUT_SIZE.with(Cell::get).unwrap_or((width, height));
    let mut env =
        ThemeEnvironment::from_settings(&theme_arch(), width, height, output_width, output_height);
    // MiSTer mode: `auto` also detects the Batocera themes whose Batocera
    // parts ES ignores
    env.dialect = env.dialect.on_mister(mister::framebuffer::is_mister());
    theme_data::set_environment(env);
}

// ---------------------------------------------------------------------------
// Main loop

/// What the platform step at the top of each loop iteration asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformStep {
    Continue,
    /// Leave the main loop (like `SDL_QUIT`).
    Quit,
    /// The UI was suspended (MiSTer screen hidden, core running): continue
    /// as after sleeping.
    Resumed,
}

/// What `main`'s loop calls: SDL, `PowerSaver`, the window. The real
/// implementation is [`EsLoop`]; tests drive [`main_loop`] with fakes.
pub trait MainLoopHooks {
    /// `SDL_GetTicks()` cast to `int`.
    fn ticks(&mut self) -> i32;
    /// `PowerSaver::getState()`.
    fn ps_state(&mut self) -> bool;
    /// `PowerSaver::getMode()`.
    fn ps_mode(&mut self) -> i32;
    /// `PowerSaver::getTimeout()`.
    fn ps_timeout(&mut self) -> i32;
    /// `SDL_PollEvent`.
    fn poll_event(&mut self) -> Option<Event>;
    /// `SDL_WaitEventTimeout`.
    fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event>;
    /// `InputManager::getInstance()->parseEvent(event, &window)`.
    fn parse_event(&mut self, event: &Event);
    /// `window.isSleeping()`.
    fn is_sleeping(&mut self) -> bool;
    /// `SDL_Delay`.
    fn delay(&mut self, ms: u32);
    /// `window.update(deltaTime)`, `window.render()`,
    /// `Renderer::swapBuffers()`, `Log::flush()`; returns what the swap
    /// did.
    fn frame(&mut self, delta_time: i32) -> Swap;
    /// MiSTerStation's platform work (MiSTer screen ownership).
    fn platform_step(&mut self) -> PlatformStep {
        PlatformStep::Continue
    }
    /// The shortest time between two frames: the display's refresh period
    /// in whole milliseconds ([`frame_period_ms`]).
    fn frame_period(&mut self) -> i32 {
        frame_period_ms(0)
    }
    /// Waits up to `timeout_ms` for an event without taking it (the next
    /// [`poll_event`](Self::poll_event) or
    /// [`wait_event_timeout`](Self::wait_event_timeout) returns it);
    /// returns whether one came.
    fn wait_input(&mut self, timeout_ms: i32) -> bool;
}

/// The refresh rate assumed when the display does not tell (Hz).
pub const DEFAULT_REFRESH_RATE: i32 = 60;

/// The frame period of a display refreshing `refresh_rate` times per
/// second (0 or less: [`DEFAULT_REFRESH_RATE`]), in milliseconds rounded
/// down, at least 1: a little shorter than the real period, so that a loop
/// paced by it never falls behind the display.
pub fn frame_period_ms(refresh_rate: i32) -> i32 {
    let rate = if refresh_rate > 0 {
        refresh_rate
    } else {
        DEFAULT_REFRESH_RATE
    };
    (1000 / rate).max(1)
}

/// MiSTerStation's frame pacing, after a frame that started at
/// `frame_start` (ticks). ES's loop is paced by its swap, which blocks
/// until the vertical blank with `VSync`; the software renderer shows
/// nothing when nothing changed (and a window or a framebuffer without
/// `FBIO_WAITFORVSYNC` never waits), so without this the loop would spin
/// on every static screen. A frame whose swap did not wait for the
/// vertical blank is followed by a wait until one frame period after its
/// start, ended early by an event so that input is handled at once. Only
/// one wait in a row ends early: the frame after an early one waits its
/// whole period, so a stream of events (a noisy analog stick) runs at most
/// two frames per period. Returns whether the next wait may end early.
fn pace(h: &mut dyn MainLoopHooks, swap: Swap, frame_start: i32, input_wake: bool) -> bool {
    if swap == Swap::Synced {
        // the swap waited for the vertical blank, like ES's
        return true;
    }
    let left = h.frame_period() - h.ticks().wrapping_sub(frame_start);
    if left <= 0 {
        return true;
    }
    if input_wake {
        !h.wait_input(left)
    } else {
        h.delay(left.unsigned_abs());
        true
    }
}

/// The `while(running)` loop of ES's `main`.
pub fn main_loop(h: &mut dyn MainLoopHooks) {
    let mut last_time = h.ticks();
    let mut ps_time = h.ticks();

    let mut running = true;
    // MiSTerStation: the next pacing wait may end on an event (see `pace`)
    let mut input_wake = true;

    while running {
        match h.platform_step() {
            PlatformStep::Continue => {}
            PlatformStep::Quit => break,
            PlatformStep::Resumed => {
                last_time = h.ticks();
                ps_time = h.ticks();
            }
        }

        let ps_standby = h.ps_state() && h.ticks() - ps_time > h.ps_mode();

        let first = if ps_standby {
            // MiSTerStation: the screen rests (the power saver waits for an
            // event): the library index may be built meanwhile
            crate::app::library_index::ui_rests();
            let timeout = h.ps_timeout();
            h.wait_event_timeout(timeout)
        } else {
            h.poll_event()
        };
        if let Some(mut event) = first {
            loop {
                h.parse_event(&event);

                if event == Event::Quit {
                    running = false;
                }
                match h.poll_event() {
                    Some(next) => event = next,
                    None => break,
                }
            }

            // triggered if exiting from SDL_WaitEvent due to event
            if ps_standby {
                // show as if continuing from last event
                last_time = h.ticks();
            }

            // reset counter
            ps_time = h.ticks();
        } else if ps_standby {
            // If exitting SDL_WaitEventTimeout due to timeout. Trail considering
            // timeout as an event
            ps_time = h.ticks();
        }

        if h.is_sleeping() {
            last_time = h.ticks();
            // ES: SDL_Delay(1); this doesn't need to be accurate, we're just
            // giving up our CPU time until something wakes us up. Here the
            // wait ends on the event that wakes the window, or after a frame
            // period (not 1000 wake-ups per second).
            let period = h.frame_period();
            h.wait_input(period);
            crate::app::library_index::ui_idle(true);
            continue;
        }

        let cur_time = h.ticks();
        let mut delta_time = cur_time.wrapping_sub(last_time);
        last_time = cur_time;

        // cap deltaTime if it ever goes negative
        if delta_time < 0 {
            delta_time = 1000;
        }

        let swap = h.frame(delta_time);
        if running {
            input_wake = pace(h, swap, cur_time, input_wake);
        }
    }
}

/// How often the MiSTer screen owner is checked.
const SCREEN_POLL_INTERVAL_MS: i32 = 1000;
/// The longest a wait for events goes without looking at the signals and
/// the screen owner on a MiSTer.
const SCREEN_WAIT_SLICE_MS: i32 = 250;

/// The real [`MainLoopHooks`].
pub struct EsLoop {
    platform: Option<Rc<RefCell<PlatformState>>>,
    last_screen_poll: i32,
    pending: Option<ScreenChange>,
    /// A `SIGUSR1` noticed during a wait.
    reclaim: bool,
    /// The event that ended a [`MainLoopHooks::wait_input`], returned by
    /// the next poll or wait.
    held: Option<Event>,
}

impl EsLoop {
    /// Alt+Return (upstream 9f961039): the window opened again in the other
    /// mode, the views rebuilt when its size changed; whether it was.
    fn toggle_full_screen(&self) -> bool {
        if FULL_SCREEN_TOGGLE.with(Cell::take)
            && let Some(platform) = self.platform.clone()
            && platform.borrow_mut().toggle_full_screen()
        {
            log::info!("Toggling full screen");
            Self::recreate(&platform, false);
            if take_screen_resized() {
                rebuild_for_new_screen_size();
            }
            return true;
        }
        false
    }

    pub fn new(platform: Option<Rc<RefCell<PlatformState>>>) -> Self {
        Self {
            platform,
            last_screen_poll: video_component::get_ticks() as i32,
            pending: None,
            reclaim: false,
            held: None,
        }
    }

    fn screen_platform(&self) -> Option<Rc<RefCell<PlatformState>>> {
        self.platform
            .clone()
            .filter(|p| p.borrow().has_screen_owner())
    }

    /// The pushed `SDL_QUIT` of `quitES`, or a `SIGTERM`.
    fn quit_requested() -> bool {
        platform::take_pushed_quit_event() || take_term_request()
    }

    /// Polls the screen owner when due; a change is kept for
    /// [`MainLoopHooks::platform_step`].
    fn poll_screen_if_due(&mut self, platform: &Rc<RefCell<PlatformState>>) -> bool {
        let now = video_component::get_ticks() as i32;
        if self.pending.is_none()
            && now.wrapping_sub(self.last_screen_poll) >= SCREEN_POLL_INTERVAL_MS
        {
            self.last_screen_poll = now;
            let change = platform.borrow_mut().poll_screen();
            if change != ScreenChange::Unchanged {
                self.pending = Some(change);
            }
        }
        self.pending.is_some()
    }

    /// Recreates the display (screen regained): like a game launch without
    /// the game.
    fn recreate(platform: &Rc<RefCell<PlatformState>>, acquire: bool) {
        let events = input_manager::deinit();
        window::deinit();
        drop(events);
        let events = platform.borrow_mut().reopen(acquire);
        window::init();
        if let Some(events) = events {
            input_manager::init(events);
        }
        window::normalize_next_update();
    }

    /// A core runs (loaded from Main's menu): release everything like
    /// `launchGame`, sleep until the menu core is back, then take the
    /// screen again.
    fn suspend_for_core(platform: &Rc<RefCell<PlatformState>>, core: &str) {
        log::info!("MiSTer: core \"{core}\" loaded from the menu, waiting for the menu core");
        audio_manager::deinit();
        volume_control::deinit();
        let events = input_manager::deinit();
        window::deinit();
        let mut shared = SharedPlatform(platform.clone());
        shared.release(events, true);

        if let Err(e) = mister::launcher::wait_until_menu() {
            log::error!("MiSTer: waiting for the menu core failed: {e}");
        }

        let events = shared.reacquire(true);
        window::init();
        if let Some(events) = events {
            input_manager::init(events);
        }
        volume_control::init();
        window::normalize_next_update();
        // Batocera: the music again after the game
        resume_music_after_game();
    }

    /// Handles a screen change; returns the step for the main loop.
    fn handle_screen_change(
        &mut self,
        platform: &Rc<RefCell<PlatformState>>,
        change: ScreenChange,
    ) -> PlatformStep {
        match change {
            ScreenChange::Unchanged => PlatformStep::Continue,
            ScreenChange::Shown(_) => {
                Self::recreate(platform, false);
                PlatformStep::Resumed
            }
            ScreenChange::CoreRunning(core) => {
                Self::suspend_for_core(platform, &core);
                PlatformStep::Resumed
            }
            ScreenChange::Hidden => {
                // Main's menu is on screen and holds the input: draw
                // nothing until the screen comes back.
                log::info!("MiSTer: screen hidden");
                loop {
                    std::thread::sleep(Duration::from_millis(SCREEN_WAIT_SLICE_MS as u64));
                    if take_term_request() {
                        return PlatformStep::Quit;
                    }
                    if mister::framebuffer::take_reclaim_request() {
                        Self::recreate(platform, true);
                        return PlatformStep::Resumed;
                    }
                    if self.poll_screen_if_due(platform) {
                        match self.pending.take() {
                            Some(ScreenChange::Hidden) | Some(ScreenChange::Unchanged) | None => {}
                            Some(other) => return self.handle_screen_change(platform, other),
                        }
                    }
                }
            }
        }
    }
}

impl MainLoopHooks for EsLoop {
    fn ticks(&mut self) -> i32 {
        video_component::get_ticks() as i32
    }

    fn ps_state(&mut self) -> bool {
        power_saver::get_state()
    }

    fn ps_mode(&mut self) -> i32 {
        power_saver::get_mode().value()
    }

    fn ps_timeout(&mut self) -> i32 {
        power_saver::get_timeout()
    }

    fn poll_event(&mut self) -> Option<Event> {
        if let Some(event) = self.held.take() {
            return Some(event);
        }
        // a SIGTERM first: until it is taken, its wake-up makes the
        // backends report an event on every poll
        if take_term_request() {
            return Some(Event::Quit);
        }
        input_manager::poll_event().or_else(|| Self::quit_requested().then_some(Event::Quit))
    }

    fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event> {
        if let Some(event) = self.held.take() {
            return Some(event);
        }
        // idle: the background scripts that ended are reaped (no zombie
        // until the next scripted event)
        crate::core::scripting::reap_children();
        if Self::quit_requested() {
            return Some(Event::Quit);
        }
        let Some(platform) = self.screen_platform() else {
            return input_manager::wait_event_timeout(timeout_ms);
        };
        // MiSTer: wait in slices, so that the signals and the screen owner
        // are looked at; a wait ended by them counts as a timeout.
        let start = video_component::get_ticks() as i32;
        loop {
            let slice = if timeout_ms < 0 {
                SCREEN_WAIT_SLICE_MS
            } else {
                let left = timeout_ms - (video_component::get_ticks() as i32).wrapping_sub(start);
                if left <= 0 {
                    return None;
                }
                left.min(SCREEN_WAIT_SLICE_MS)
            };
            if let Some(event) = input_manager::wait_event_timeout(slice) {
                return Some(event);
            }
            if Self::quit_requested() {
                return Some(Event::Quit);
            }
            if mister::framebuffer::take_reclaim_request() {
                // handled by platform_step
                self.reclaim = true;
                return None;
            }
            if self.poll_screen_if_due(&platform) {
                return None;
            }
        }
    }

    fn parse_event(&mut self, event: &Event) {
        // Batocera: HOTKEY + the control center button on player 1's pad
        if crate::core::installation::is_batocera()
            && crate::app::guis::gui_controllers_settings::batocera::control_center_event(event)
        {
            return;
        }
        input_manager::parse_event(event);
    }

    fn is_sleeping(&mut self) -> bool {
        window::is_sleeping()
    }

    fn delay(&mut self, ms: u32) {
        std::thread::sleep(Duration::from_millis(u64::from(ms)));
    }

    fn frame(&mut self, delta_time: i32) -> Swap {
        // A pushed refresh event has done its job (ending a wait) once a
        // frame runs: this update takes what was posted (and a volume
        // change, which has no posted work to drain it), so the wake
        // descriptor is drained here, before the update; a push after this
        // point wakes the next wait.
        power_saver::take_refresh_event();

        #[cfg(feature = "perf-stats")]
        let timer = crate::core::perf_stats::phase_start();
        window::update(delta_time);
        #[cfg(feature = "perf-stats")]
        crate::core::perf_stats::phase_end(timer, crate::core::perf_stats::Phase::Update);

        // MiSTerStation: a frame that cannot change the screen is neither
        // drawn nor swapped (see `frame_elision`); the update above ran
        let now = video_component::get_ticks();
        if window::render_due() {
            frame_elision::request();
        }
        if !frame_elision::should_render(now) {
            es_log::flush();
            // MiSTerStation: the library index is built once the screen
            // rests
            crate::app::library_index::ui_idle(true);
            return Swap::Unchanged;
        }
        #[cfg(feature = "perf-stats")]
        let timer = crate::core::perf_stats::phase_start();
        window::render();
        #[cfg(feature = "perf-stats")]
        crate::core::perf_stats::phase_end(timer, crate::core::perf_stats::Phase::Render);
        let swap = renderer::swap_buffers();
        frame_elision::rendered(now, swap != Swap::Unchanged);
        // (a frame drawn that changed nothing on the display rests too)
        crate::app::library_index::ui_idle(swap == Swap::Unchanged);
        // MiSTerStation: a frame drawn that changed nothing (an animation
        // between two of its steps) ends on the display's next refresh
        // when the display paces its frames on them (MiSTer's menu core),
        // as ES's swap with `VSync` does, so that the next frame starts on
        // one (`renderer::wait_refresh`)
        let swap = if swap == Swap::Unchanged && renderer::wait_refresh() {
            Swap::Synced
        } else {
            swap
        };

        es_log::flush();
        swap
    }

    fn frame_period(&mut self) -> i32 {
        frame_period_ms(
            self.platform
                .as_ref()
                .map_or(0, |p| p.borrow().refresh_rate()),
        )
    }

    fn wait_input(&mut self, timeout_ms: i32) -> bool {
        if self.held.is_none() {
            self.held = self.wait_event_timeout(timeout_ms);
        }
        self.held.is_some()
    }

    fn platform_step(&mut self) -> PlatformStep {
        if take_reload_request() {
            crate::app::guis::gui_menu::update_game_lists_on_signal();
        }
        // the screen came back at another size (MiSTer's SCREEN ROTATION
        // or CRT OUTPUT): the menus laid out for the old size closed, the
        // views rebuilt for the new one
        if take_screen_resized() {
            rebuild_for_new_screen_size();
        }
        // a rotation preview's question, once the views fit the new size
        crate::app::guis::gui_rotation_preview::show_ready();
        if self.toggle_full_screen() {
            return PlatformStep::Resumed;
        }
        // Degauss's folder rotation: the display opened again turned, the
        // views rebuilt for it, the folder kept open
        if let Some(rotate) = folder_rotation::take_request()
            && let Some(platform) = self.platform.clone()
            && platform.borrow_mut().set_rotation(rotate)
        {
            log::info!("Screen rotation {rotate} (folder option)");
            let open = view_controller::get().open_folder();
            Self::recreate(&platform, false);
            // (rebuilt here, the folder kept open)
            clear_screen_resized();
            folder_rotation::rebuild_views(open);
            return PlatformStep::Resumed;
        }
        let Some(platform) = self.screen_platform() else {
            return PlatformStep::Continue;
        };
        if take_term_request() {
            return PlatformStep::Quit;
        }
        if std::mem::take(&mut self.reclaim) || mister::framebuffer::take_reclaim_request() {
            Self::recreate(&platform, true);
            return PlatformStep::Resumed;
        }
        self.poll_screen_if_due(&platform);
        match self.pending.take() {
            Some(change) => self.handle_screen_change(&platform, change),
            None => PlatformStep::Continue,
        }
    }
}

/// After the screen came back at another size: the GUIs above the view
/// controller (menus laid out for the old size) closed, the views rebuilt
/// with their themes for the new size (Batocera restarts or reboots after
/// such a change).
fn rebuild_for_new_screen_size() {
    if !view_controller::is_initialized() {
        return;
    }
    crate::app::guis::gui_settings::delete_guis_above_view_controller();
    window::flush_deferred();
    view_controller::get().reload_all(true);
}

// ---------------------------------------------------------------------------
// Boot video (Batocera's `--video`, not in ES)

/// What the boot video loop calls; the real implementation is
/// [`BootVideo`], tests drive [`boot_video_loop`] with fakes.
pub trait BootVideoHooks {
    /// `SDL_GetTicks()` cast to `int`.
    fn ticks(&mut self) -> i32;
    /// Drains the pending events: whether one was `SDL_QUIT`.
    fn quit_requested(&mut self) -> bool;
    /// `vid.isPlaying()`.
    fn is_playing(&mut self) -> bool;
    /// The video reached its end (`setOnVideoEnded`).
    fn video_ended(&mut self) -> bool;
    /// `vid.update(deltaTime)`, `vid.render(identity)`,
    /// `Renderer::swapBuffers()`.
    fn frame(&mut self, delta_time: i32);
    /// `ApiSystem::isReadyFlagSet()`.
    fn ready_flag_set(&mut self) -> bool;
}

/// Why the boot video stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootVideoEnd {
    /// A quit event.
    Quit,
    /// The end of the video.
    Ended,
    /// `--videoduration` elapsed.
    Duration,
    /// The frontend wrote its ready flag.
    Ready,
}

/// `playVideo`'s loop: plays until the video ends, `duration` tenths of a
/// second of playback have elapsed (`duration > 0`), the ready flag
/// appears, or a quit event arrives.
pub fn boot_video_loop(h: &mut dyn BootVideoHooks, duration: i32) -> BootVideoEnd {
    let mut last_time = h.ticks();
    let mut total_time: i32 = 0;

    loop {
        if h.quit_requested() {
            return BootVideoEnd::Quit;
        }
        if h.video_ended() {
            return BootVideoEnd::Ended;
        }

        let cur_time = h.ticks();
        let delta_time = cur_time.wrapping_sub(last_time);
        // Batocera bug fixed: `lastTime` was never advanced, so each frame
        // counted the whole time since the start (the playback time grew
        // quadratically and `--videoduration` stopped far too early).
        last_time = cur_time;

        if h.is_playing() {
            total_time = total_time.saturating_add(delta_time);

            if duration > 0 && total_time > duration.saturating_mul(100) {
                return BootVideoEnd::Duration;
            }
        }

        h.frame(delta_time);

        if h.ready_flag_set() {
            return BootVideoEnd::Ready;
        }
    }
}

/// The shortest frame of the boot video: Batocera relies on the vsync of
/// `swapBuffers`; the software renderer has none, so the loop sleeps to
/// stay near 60 frames per second instead of spinning a core.
const BOOT_VIDEO_FRAME_MS: u64 = 16;

/// The real [`BootVideoHooks`].
pub struct BootVideo {
    events: Option<Box<dyn EventSource>>,
    video: Rc<RefCell<crate::core::components::video_component::VideoComponent>>,
    frame_start: std::time::Instant,
    /// Set by the video's end callback (`setOnVideoEnded`).
    ended: Rc<std::cell::Cell<bool>>,
}

impl BootVideoHooks for BootVideo {
    fn ticks(&mut self) -> i32 {
        video_component::get_ticks() as i32
    }

    fn quit_requested(&mut self) -> bool {
        let mut quit = take_term_request();
        if let Some(events) = &mut self.events {
            while let Some(event) = events.poll_event() {
                quit |= event == Event::Quit;
            }
        }
        quit
    }

    fn is_playing(&mut self) -> bool {
        self.video.borrow().is_playing()
    }

    fn video_ended(&mut self) -> bool {
        self.ended.get()
    }

    fn frame(&mut self, delta_time: i32) {
        {
            use crate::core::gui_component::GuiComponent;
            let mut video = self.video.borrow_mut();
            video.update(delta_time);
            video.render(&crate::core::math::Transform::IDENTITY);
        }
        renderer::swap_buffers();

        let elapsed = self.frame_start.elapsed();
        let frame = Duration::from_millis(BOOT_VIDEO_FRAME_MS);
        if elapsed < frame {
            std::thread::sleep(frame - elapsed);
        }
        self.frame_start = std::time::Instant::now();
    }

    fn ready_flag_set(&mut self) -> bool {
        platform::is_ready_flag_set()
    }
}

/// `playVideo()`: plays `--video`'s file full screen, then returns (the
/// program then exits).
fn play_video(cmd: &CmdLine) {
    use crate::core::gui_component::GuiComponent;

    platform::set_ready_flag(false);
    // (Settings "AlwaysOnTop": a Windows window flag, not applicable)

    let state = match create_platform_state(cmd) {
        Ok(state) => Rc::new(RefCell::new(state)),
        Err(e) => {
            log::error!("{e}");
            return;
        }
    };
    let events = state.borrow_mut().open();
    if events.is_none() || !window::init() {
        log::error!("Window failed to initialize!");
        state.borrow_mut().close();
        state.borrow_mut().shutdown_screen();
        return;
    }

    settings::set_bool("VideoAudio", true);

    let video = video::create_video_component(video::VideoUse::GameList);
    let ended = Rc::new(std::cell::Cell::new(false));
    {
        let mut vid = video.borrow_mut();
        vid.set_video(&cmd.play_video);
        // the players report the end of the file: stop there, not loop
        let flag = ended.clone();
        vid.set_on_video_ended(Some(Box::new(move || {
            flag.set(true);
            false
        })));
        vid.set_origin(0.5, 0.5);
        let width = renderer::get_screen_width() as f32;
        let height = renderer::get_screen_height() as f32;
        vid.set_position(width / 2.0, height / 2.0, 0.0);
        vid.set_max_size(width, height);
        // (window.pushGui(&vid): the loop drives the video directly)
        // libVLC draws the subtitle file beside the video (Batocera's
        // `splash.srt`); the FFmpeg player looks for it as libVLC does
        vid.set_sidecar_detection(true);
        vid.on_show();
        vid.top_window(true);
    }

    let mut hooks = BootVideo {
        events,
        video,
        frame_start: std::time::Instant::now(),
        ended,
    };
    // MiSTerStation: a build without a video player returns at once
    // instead of drawing black frames until the ready flag
    if hooks.video.borrow().plays_videos() {
        let end = boot_video_loop(&mut hooks, cmd.play_video_duration);
        log::info!("Boot video stopped: {end:?}");
    } else {
        log::warn!("Boot video not played: this build has no video player");
    }

    let BootVideo { events, video, .. } = hooks;
    drop(video);
    window::deinit();
    state.borrow_mut().close();
    drop(events);
    state.borrow_mut().shutdown_screen();
    video::deinit();
}

// ---------------------------------------------------------------------------
// main

/// `main(argc, argv)`.
pub fn main() -> i32 {
    let argv: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // MiSTerStation: the automatic check for updates' child process
    if let Some(code) = crate::app::update_check::process::child_main(&argv) {
        return code;
    }
    if let Some(code) = crate::app::diagnostics::main(&argv) {
        return code;
    }
    // measurement harness only (scripts/profile-screens.sh)
    // (it stops the program with SIGTERM: see `TERM_REQUESTED`)
    #[cfg(feature = "perf-stats")]
    crate::core::perf_stats::init();
    run(&argv)
}

/// MiSTer mode: the first Sinden light gun plugged in offers the Sinden
/// cores database (a function pointer the gun scan calls), and its
/// driver's program, when missing, is downloaded once per plug before the
/// Sinden is disabled.
fn set_mister_sinden_hooks() {
    #[cfg(feature = "mister-system")]
    if crate::app::mister::system::enabled() {
        crate::core::gun_manager::set_on_sinden_added(Some(
            crate::app::guis::mister::sinden_cores::on_sinden_added,
        ));
        crate::core::sinden::set_provision(Some(
            crate::app::mister::system::sinden_provision::PROVISION,
        ));
    }
}

/// The id of the GUI `ViewController::init` put at the bottom of the
/// window stack (ES's `window.pushGui(ViewController::get())`).
fn view_controller_gui(stack_before: usize) -> Option<ComponentId> {
    let stack = window::gui_stack();
    if stack.len() > stack_before {
        stack.get(stack_before).map(|g| g.borrow().id())
    } else {
        log::error!("ViewController::init did not put the view controller on the window");
        None
    }
}

/// `main`, with the arguments.
/// Batocera's background music around the screensaver
/// (`StopMusicOnScreenSaver`, tested by the screensaver) and the videos
/// with sound (lowered with `VideoLowersMusic`). Registered once at
/// startup; each call returns at once without `audio.bgmusic` or a song.
fn install_music_hooks() {
    system_screen_saver::set_music_hooks(Some(MusicHooks {
        stop: audio_manager::deinit,
        restore: restore_music_after_screen_saver,
    }));
    video::set_playing_listener(Some(audio_manager::set_video_playing));
}

/// Batocera's `SystemScreenSaver::stopScreenSaver`: `AudioManager::init`,
/// then the playlist of the view shown.
fn restore_music_after_screen_saver() {
    audio_manager::resume_music();
    if settings::get_bool("audio.bgmusic") {
        gui_favorite_music_selector::play_music_for_current_view(true);
    }
}

/// The end of `FileData::launchGame` for a MiSTer core loaded from Main's
/// menu (no game, so no system): the music of the view shown again.
fn resume_music_after_game() {
    audio_manager::resume_music();
    gui_favorite_music_selector::play_music_for_current_view(true);
}

pub fn run(argv: &[String]) -> i32 {
    // std::locale::global(std::locale("C")): Rust's formatting does not
    // depend on the locale.

    let mut cmd = CmdLine::default();
    if !parse_args(
        argv,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
        &mut cmd,
    ) {
        return 0;
    }
    apply_saved_vsync(&cmd);
    apply_saved_screen(&cmd);

    // (Windows console handling and FreeImage_Initialise: not applicable)

    //if ~/.emulationstation doesn't exist and cannot be created, bail
    if !verify_home_folder_exists(&mut std::io::stdout(), &mut std::io::stderr()) {
        return 1;
    }

    // Batocera's boot video mode: play, then exit (before the log starts,
    // like Batocera, so the frontend's es_log.txt is not truncated)
    if !cmd.play_video.is_empty() {
        play_video(&cmd);
        return 0;
    }

    //start the logger
    #[cfg(not(feature = "mister-system"))]
    if cmd.control_center.enabled {
        es_log::set_name("es_controlcenter");
    }
    es_log::init();
    es_log::open();
    // a panic aborts release builds: its reason goes to the log first
    es_log::install_panic_hook();
    // Batocera's `Log::init`: the LOG LEVEL setting (`--debug` wins)
    crate::app::guis::gui_menu::apply_log_level();
    // MiSTerStation's name and version where ES logs its own
    log::info!("MiSTerStation - v{MISTERSTATION_VERSION_STRING}, built {PROGRAM_BUILT_STRING}");
    // Batocera: the UI language's catalog, nothing in English
    crate::core::locale::set_language(&startup_language(|name| std::env::var(name).ok()));

    //always close the log on exit
    let _on_exit = OnExit;

    // Batocera's control center: no systems, no games, no services
    #[cfg(not(feature = "mister-system"))]
    if cmd.control_center.enabled {
        return crate::app::control_center::run(argv, &cmd.control_center);
    }

    // Batocera: run boot game, before Window Create for linux
    if !cmd.scrape {
        launch_startup_game(&cmd);
    }

    // Window window; (the thread-local window)
    let _window = WindowLocals::new();
    install_music_hooks();
    power_saver::init();
    let stack_before = window::get_gui_stack_size();
    view_controller::init();
    collection_system_manager::init();
    // ES: MameNames::init(). MiSTerStation: the names are read on their
    // first lookup instead (`mame_names`' functions create the instance
    // like `getInstance`), which only an arcade or Neo Geo game makes,
    // while its system loads: without such a system they are never read
    // (73 M instructions, 1 MB). The "Parsing XML file" log lines move
    // there.
    // Batocera's filters, bindings and theme elements of the arcade and
    // controller tables and of the achievements (looked up when first
    // asked, once per game)
    crate::app::file_filter_index::set_game_trait_provider(Some(file_data::FileData::game_trait));
    // Batocera's game menu: a long A (X with GameOptionsAtNorth) in
    // the game lists
    register_game_options();
    // Batocera's save states and media viewers: the game lists' services,
    // two pointers until a game list uses them
    register_save_states_and_viewers();
    set_mister_sinden_hooks();
    // window.pushGui(ViewController::get()): the window holds the
    // controller's forwarding GUI, which `view_controller::init` pushes
    let view_controller_id = view_controller_gui(stack_before);

    let splash_screen = settings::get_bool("SplashScreen");

    let mut platform_state: Option<Rc<RefCell<PlatformState>>> = None;
    let mut events: Option<Box<dyn EventSource>> = None;
    if !cmd.scrape {
        // Window::init -> Renderer::init -> createWindow
        match create_platform_state(&cmd) {
            Ok(state) => {
                let state = Rc::new(RefCell::new(state));
                events = state.borrow_mut().open();
                launch_platform::set(Box::new(SharedPlatform(state.clone())));
                platform_state = Some(state);
            }
            Err(e) => log::error!("{e}"),
        }
        THEME_OUTPUT_SIZE.with(|s| {
            s.set(
                platform_state
                    .as_ref()
                    .and_then(|p| p.borrow().output_size()),
            );
        });
        // the window's default fonts (the loading screen's text) already
        // take Batocera's default font and `FontScale` on a Batocera
        // installation (installed again below for the themes)
        install_theme_environment();
        if !window::init() {
            log::error!("Window failed to initialize!");
            return 1;
        }

        if splash_screen {
            let progress_text = "Loading system config...";
            window::render_loading_screen(progress_text, -1.0, 255);
        }

        // Batocera: the system volume the menus saved
        restore_volume();

        // MiSTer: saved system settings and network shares, while the
        // systems load
        #[cfg(feature = "mister-system")]
        boot_tasks::start();
    }

    // Batocera's `start` event, before the systems load
    crate::core::scripting::fire_event("start", &[]);

    // Batocera's theme dialect reads the board, the screen and the settings
    // (before any system theme loads)
    install_theme_environment();

    // ES bug fixed: in scrape mode the loading screen is still asked for when
    // SplashScreen is on, and ES throws on the missing fonts; it is drawn
    // without its text here (and the renderer has no display).
    let (config_ok, error_msg) = load_system_config_file(splash_screen);
    if !config_ok {
        // something went terribly wrong
        let Some(error_msg) = error_msg else {
            log::error!("Unknown error occured while parsing system config file.");
            if !cmd.scrape {
                drop(renderer::deinit());
            }
            return 1;
        };

        // we can't handle es_systems.cfg file problems inside ES itself, so display the error message then quit
        push_config_error(error_msg);
    }
    let error_msg = if config_ok { None } else { error_msg };
    if config_ok && !cmd.scrape {
        // Batocera: the first system's theme styles the menus and the
        // screen
        view_controller::apply_ui_theme();
    }

    //run the command line scraper then quit
    if cmd.scrape {
        return scraper_cmd_line::run_scraper_cmdline();
    }

    // preload what we can right away instead of waiting for the user to select it
    // this makes for no delays when accessing content, but a longer startup time
    view_controller::get().preload();

    if splash_screen {
        window::render_loading_screen("Done.", -1.0, 255);
    }

    // InputManager::getInstance()->init(): the event source of the display
    if let Some(events) = events.take() {
        input_manager::init(events);
    }

    // Batocera: the screen reader, when `TTS` is on (one settings
    // read otherwise)
    if settings::get_bool("TTS") && !text_to_speech::enable(true, false) {
        log::warn!("TTS: the screen reader is on but cannot start");
    }

    //choose which GUI to open depending on if an input configuration already exists
    if error_msg.is_none() {
        if file_system_util::exists(&input_manager::get_config_path())
            && input_manager::get_num_configured_devices() > 0
        {
            view_controller::get().go_to_start_at_startup();
            ask_startup_game(&cmd);
        } else {
            window::push_gui(gui_component::make(GuiDetectDevice::new(
                true,
                Some(Rc::new(|| view_controller::get().go_to_start())),
            )));
        }
    }

    // Batocera: the music of the view shown
    gui_favorite_music_selector::play_music_for_current_view(false);

    // Batocera: create a flag in the temporary directory to signal the
    // READY state (boot scripts; a boot video stops on it)
    platform::set_ready_flag(true);

    // Batocera's web API: one listener thread, only while it is enabled
    crate::app::services::start();
    // MiSTer: Batocera's game drive prompts (the mount table and the
    // block device arrivals watched by the main loop's wait)
    #[cfg(feature = "mister-system")]
    crate::app::guis::mister::game_drives::start();
    // MiSTer: PHYSICAL DISCS (off by default: nothing then; on, the disc
    // changes come with the game drives' uevents)
    #[cfg(feature = "mister-system")]
    crate::app::guis::mister::physical_discs::start();
    // RetroAchievements: hashes new games only when INDEX NEW GAMES AT
    // STARTUP is on
    crate::app::retro_achievements::index_at_startup();
    // Batocera's automatic check for updates: a timer for the first
    // check while it is on, nothing otherwise
    crate::app::update_check::start();
    // RomM: one silent look at the library once a server is paired,
    // nothing otherwise
    crate::app::romm::service::start_up();

    main_loop(&mut EsLoop::new(platform_state.clone()));

    crate::app::services::stop();
    crate::app::update_check::stop();
    crate::app::romm::service::cancel();
    crate::app::romm::queue::cancel_all();
    #[cfg(feature = "mister-system")]
    crate::app::guis::mister::game_drives::stop();
    #[cfg(feature = "mister-system")]
    crate::app::guis::mister::physical_discs::stop();
    // a Sinden's job waiting for the clock stops
    #[cfg(feature = "mister-system")]
    crate::app::mister::system::sinden_provision::cancel();
    text_to_speech::shutdown();

    while let Some(top) = window::peek_gui_id() {
        if Some(top) == view_controller_id {
            break;
        }
        window::remove_gui(top);
        window::flush_deferred();
    }
    // a Wi-Fi menu closed just before quitting finishes saving the daemon's
    // configuration
    #[cfg(feature = "mister-system")]
    crate::app::mister::system::wpa::wait_closed();

    // Batocera's `ViewController::saveState`: the system shown, for START
    // ON SYSTEM: LAST SYSTEM (before the systems are deleted)
    view_controller::save_state();

    let events = input_manager::deinit();
    // the Sinden driver (a child process) stopped and reaped, logged
    // while the log is open
    crate::core::sinden::shutdown();
    window::deinit();
    // Window::deinit ends with Renderer::deinit
    match &platform_state {
        Some(state) => state.borrow_mut().close(),
        None => drop(renderer::deinit()),
    }
    drop(events);
    launch_platform::clear();
    if let Some(state) = &platform_state {
        state.borrow_mut().shutdown_screen();
    }

    // Join the VLC cleanup worker and release the VLC instance. Must happen after
    // window.deinit() so all VideoVlcComponents are destroyed and their final
    // stopVideo() cleanup tasks are already posted to the queue.
    video::deinit();

    mame_names::deinit();
    collection_system_manager::deinit();
    // MiSTerStation: no library index build starts while the program ends
    // (the systems saved now are indexed after the next start)
    crate::app::library_index::pause();
    gamelist::wait_for_gamelist_writes();
    SystemData::delete_systems();
    // ES's pending futures also block at exit: "on exit" saves queued by
    // deleteSystems are joined here
    gamelist::wait_for_gamelist_writes();

    // (FreeImage_DeInitialise: not applicable)

    platform::process_quit_mode();

    // (ProfileDump: ES's USE_PROFILING probes are not ported, see the
    // core utils porting notes)

    log::info!("MiSTerStation cleanly shutting down.");

    0
}

#[cfg(test)]
mod tests;
