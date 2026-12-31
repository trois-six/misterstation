//! Characterization tests of `main.cpp`: command line, platform
//! configuration, the launch platform and the main loop timing.

use std::cell::Cell;
use std::collections::VecDeque;

use super::*;
use crate::core::backend::{JoystickId, JoystickInfo};
use crate::core::renderer::{Backend, DrawCmd, Geometry};
use crate::core::utils::file_system_util::test_home_lock;

/// Settings the command line may change, restored on drop; also holds the
/// settings lock.
struct SettingsGuard {
    _lock: crate::core::test_lock::TestLock,
    ints: Vec<(&'static str, i32)>,
    bools: Vec<(&'static str, bool)>,
    strings: Vec<(&'static str, String)>,
    home: String,
}

const INTS: &[&str] = &[
    "MonitorID",
    "WindowWidth",
    "WindowHeight",
    "ScreenWidth",
    "ScreenHeight",
    "ScreenOffsetX",
    "ScreenOffsetY",
    "ScreenRotate",
    "MaxVRAM",
    "AntiAliasing",
];
const BOOLS: &[&str] = &[
    "ParseGamelistOnly",
    "IgnoreGamelist",
    "ShowHiddenFiles",
    "DrawFramerate",
    "ShowExit",
    "ConfirmQuit",
    "SplashScreen",
    "Debug",
    "HideConsole",
    "FullscreenBorderless",
    "Windowed",
    "VSync",
    "ForceKiosk",
    "ForceKid",
    "ForceDisableFilters",
    "BackgroundJoystickInput",
    "ExitOnRebootRequired",
];
const STRINGS: &[&str] = &[
    "VideoDriver",
    "Renderer",
    "FbDevice",
    "AlternateSplashScreen",
];

impl SettingsGuard {
    fn new() -> Self {
        let lock = test_home_lock();
        Self {
            _lock: lock,
            ints: INTS.iter().map(|k| (*k, settings::get_int(k))).collect(),
            bools: BOOLS.iter().map(|k| (*k, settings::get_bool(k))).collect(),
            strings: STRINGS
                .iter()
                .map(|k| (*k, settings::get_string(k)))
                .collect(),
            home: file_system_util::get_home_path(),
        }
    }
}

impl Drop for SettingsGuard {
    fn drop(&mut self) {
        for (k, v) in &self.ints {
            settings::set_int(k, *v);
        }
        for (k, v) in &self.bools {
            settings::set_bool(k, *v);
        }
        for (k, v) in &self.strings {
            settings::set_string(k, v);
        }
        file_system_util::set_home_path(&self.home);
        es_log::set_reporting_level(LogLevel::Info);
    }
}

fn args(list: &[&str]) -> Vec<String> {
    std::iter::once("emulationstation")
        .chain(list.iter().copied())
        .map(str::to_owned)
        .collect()
}

/// `parseArgs`: (continue?, stdout, stderr, cmd).
fn parse(list: &[&str]) -> (bool, String, String, CmdLine) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut cmd = CmdLine::default();
    let ok = parse_args(&args(list), &mut out, &mut err, &mut cmd);
    (
        ok,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
        cmd,
    )
}

#[test]
fn geometry_options_set_the_settings() {
    let _g = SettingsGuard::new();
    let (ok, out, err, _) = parse(&[
        "--resolution",
        "800",
        "600",
        "--screensize",
        "640",
        "480",
        "--screenoffset",
        "10",
        "-20",
        "--screenrotate",
        "3",
        "--monitor",
        "1",
        "--windowed",
        "--fullscreen-borderless",
    ]);
    assert!(ok && out.is_empty() && err.is_empty());
    assert_eq!(settings::get_int("WindowWidth"), 800);
    assert_eq!(settings::get_int("WindowHeight"), 600);
    assert_eq!(settings::get_int("ScreenWidth"), 640);
    assert_eq!(settings::get_int("ScreenHeight"), 480);
    assert_eq!(settings::get_int("ScreenOffsetX"), 10);
    assert_eq!(settings::get_int("ScreenOffsetY"), -20);
    assert_eq!(settings::get_int("ScreenRotate"), 3);
    assert_eq!(settings::get_int("MonitorID"), 1);
    // Batocera: the games' ` -monitor 1`
    assert_eq!(crate::app::file_data::launch_monitor(), 1);
    crate::app::file_data::set_launch_monitor(-1);
    assert!(settings::get_bool("Windowed"));
    assert!(settings::get_bool("FullscreenBorderless"));
}

#[test]
fn switches_set_the_settings() {
    let _g = SettingsGuard::new();
    let (ok, _, _, cmd) = parse(&[
        "--gamelist-only",
        "--ignore-gamelist",
        "--show-hidden-files",
        "--draw-framerate",
        "--no-exit",
        "--no-confirm-quit",
        "--no-splash",
        "--force-kiosk",
        "--force-kid",
        "--force-disable-filters",
        "--scrape",
        "--debug",
    ]);
    assert!(ok);
    assert!(cmd.scrape);
    for key in [
        "ParseGamelistOnly",
        "IgnoreGamelist",
        "ShowHiddenFiles",
        "DrawFramerate",
        "ForceKiosk",
        "ForceKid",
        "ForceDisableFilters",
        "Debug",
    ] {
        assert!(settings::get_bool(key), "{key}");
    }
    for key in ["ShowExit", "ConfirmQuit", "SplashScreen", "HideConsole"] {
        assert!(!settings::get_bool(key), "{key}");
    }
    assert_eq!(es_log::get_reporting_level(), LogLevel::Debug);
}

#[test]
fn vsync_and_max_vram_values() {
    let _g = SettingsGuard::new();
    for (value, expected) in [
        ("on", true),
        ("1", true),
        ("off", false),
        ("0", false),
        ("yes", false),
    ] {
        assert!(parse(&["--vsync", value]).0);
        assert_eq!(settings::get_bool("VSync"), expected, "{value}");
    }
    // the value is skipped
    assert!(parse(&["--vsync", "1", "--windowed"]).0);
    assert!(settings::get_bool("Windowed"));
    // ES crashes on a missing value; it reads as off here
    assert!(parse(&["--vsync"]).0);
    assert!(!settings::get_bool("VSync"));

    assert!(parse(&["--max-vram", "80"]).0);
    assert_eq!(settings::get_int("MaxVRAM"), 80);
    // ES quirk: the value is not skipped and is parsed again as an option
    settings::set_int("ScreenRotate", 0);
    assert!(parse(&["--max-vram", "--screenrotate", "2"]).0);
    assert_eq!(settings::get_int("MaxVRAM"), 0);
    assert_eq!(settings::get_int("ScreenRotate"), 2);
}

#[test]
fn missing_values_print_es_errors_and_stop() {
    let _g = SettingsGuard::new();
    for (list, msg) in [
        (&["--home"][..], "Invalid home path supplied."),
        (&["--monitor"][..], "Invalid monitor supplied."),
        (&["--resolution", "800"][..], "Invalid resolution supplied."),
        (&["--screensize", "1"][..], "Invalid screensize supplied."),
        (&["--screenoffset"][..], "Invalid screenoffset supplied."),
        (&["--screenrotate"][..], "Invalid screenrotate supplied."),
        (&["--video"][..], "Invalid video driver supplied."),
        (&["--renderer"][..], "Invalid renderer supplied."),
        (&["--renderer", "d3d"][..], "Invalid renderer supplied."),
    ] {
        let (ok, out, err, _) = parse(list);
        assert!(!ok, "{list:?}");
        assert!(out.is_empty());
        // no newline, like ES
        assert_eq!(err, msg);
    }
}

#[test]
fn home_is_processed_first() {
    let _g = SettingsGuard::new();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_str().unwrap();
    assert!(parse(&["--windowed", "--home", home]).0);
    assert_eq!(file_system_util::get_home_path(), home);
}

#[test]
fn help_prints_and_stops_unknown_options_are_ignored() {
    let _g = SettingsGuard::new();
    for flag in ["--help", "-h"] {
        let (ok, out, err, _) = parse(&["--windowed", flag, "--debug"]);
        assert!(!ok);
        assert!(err.is_empty());
        assert_eq!(out, help_text());
        // options after --help are not applied
        assert!(!settings::get_bool("Debug"));
    }
    let help = help_text();
    assert!(help.starts_with(&format!(
        "MiSTerStation, a graphical front-end for ROM browsing.\nPorted from EmulationStation, written by Alec \"Aloshi\" Lofquist.\nVersion {}, built ",
        crate::app::emulation_station::MISTERSTATION_VERSION_STRING
    )));
    assert!(help.contains(
        "\nGame and settings visibility in MiSTerStation and behaviour of MiSTerStation:\n"
    ));
    assert!(help.contains("setting is changed via MiSTerStation UI.\n"));
    assert!(help.contains(
        "--screensize WIDTH HEIGHT      for a canvas smaller than the full resolution,\n                               or if rotating into portrait mode\n"
    ));
    assert!(
        help.contains(
            "--help, -h                     summon a sentient, angry tuba\n\n--home PATH"
        )
    );
    assert!(help.contains("--video fbdev|sdl|desktop      display and input platform (p)\n"));
    assert!(help.ends_with("https://retropie.org.uk/docs/EmulationStation/\n"));
    for line in help.lines().filter(|l| l.starts_with(' ')) {
        assert_eq!(line.len() - line.trim_start().len(), 31, "{line:?}");
    }

    // ES has no --version: ignored like any unknown argument
    let (ok, out, err, _) = parse(&["--version", "whatever"]);
    assert!(ok && out.is_empty() && err.is_empty());
}

#[test]
fn video_and_renderer_options() {
    let _g = SettingsGuard::new();
    let (ok, _, _, cmd) = parse(&["--video", "fbdev", "--renderer", "gl-legacy"]);
    assert!(ok && cmd.video_driver_given);
    assert_eq!(settings::get_string("VideoDriver"), "fbdev");
    assert_eq!(settings::get_string("Renderer"), "gl-legacy");
    for (name, driver) in [
        ("fbdev", VideoDriver::Fbdev),
        ("sdl", VideoDriver::Sdl),
        ("desktop", VideoDriver::Desktop),
    ] {
        assert_eq!(parse_video_driver(name), Some(driver));
    }
    for (name, kind) in [
        ("software", RendererKind::Software),
        ("gl", RendererKind::OpenGl),
        ("gl-legacy", RendererKind::OpenGlLegacy),
        ("vulkan", RendererKind::Vulkan),
    ] {
        assert_eq!(parse_renderer(name), Some(kind));
    }
    assert_eq!(parse_renderer("GL"), None);
}

#[test]
fn video_is_a_driver_or_a_boot_video() {
    let _g = SettingsGuard::new();
    settings::set_string("VideoDriver", "sdl");
    let (ok, out, err, cmd) = parse(&["--video", "/boot/intro.mp4", "--videoduration", "35"]);
    assert!(ok && out.is_empty() && err.is_empty());
    assert!(!cmd.video_driver_given);
    assert_eq!(cmd.play_video, "/boot/intro.mp4");
    assert_eq!(cmd.play_video_duration, 35);
    assert_eq!(settings::get_string("VideoDriver"), "sdl");
    // a driver name is a driver
    let (ok, _, _, cmd) = parse(&["--video", "desktop"]);
    assert!(ok && cmd.video_driver_given && cmd.play_video.is_empty());
    // Batocera crashes on a missing duration; it reads as 0 here
    let (ok, _, _, cmd) = parse(&["--videoduration"]);
    assert!(ok);
    assert_eq!(cmd.play_video_duration, 0);
    // the duration value is skipped
    let (ok, _, _, cmd) = parse(&["--videoduration", "--no-startup-game"]);
    assert!(ok && !cmd.no_startup_game);
}

#[test]
fn batocera_options() {
    let _g = SettingsGuard::new();
    assert!(!settings::get_bool("ExitOnRebootRequired"));
    assert_eq!(settings::get_string("AlternateSplashScreen"), "");
    settings::set_bool("FullscreenBorderless", true);
    let (ok, out, err, cmd) = parse(&[
        "--exit-on-reboot-required",
        "--no-startup-game",
        "--splash-image",
        "/boot/splash.png",
        "--fullscreen",
        "--anti-aliasing",
        "4",
        "--no-confirm-quit",
        "--scrape",
    ]);
    assert!(ok && out.is_empty() && err.is_empty());
    assert!(cmd.no_startup_game && cmd.scrape);
    assert!(settings::get_bool("ExitOnRebootRequired"));
    assert_eq!(
        settings::get_string("AlternateSplashScreen"),
        "/boot/splash.png"
    );
    assert!(!settings::get_bool("FullscreenBorderless"));
    assert_eq!(settings::get_int("AntiAliasing"), 4);
    // ES's options Batocera removed are kept
    assert!(!settings::get_bool("ConfirmQuit"));
    settings::set_bool("ConfirmQuit", true);

    for value in ["0", "2"] {
        assert!(parse(&["--anti-aliasing", value]).0);
        assert_eq!(settings::get_int("AntiAliasing"), atoi(value));
    }
    for list in [
        &["--anti-aliasing"][..],
        &["--anti-aliasing", "3"][..],
        &["--anti-aliasing", "x"][..],
    ] {
        let (ok, out, err, _) = parse(list);
        // "x" reads as 0, which is valid
        if list.get(1) == Some(&"x") {
            assert!(ok, "{list:?}");
            continue;
        }
        assert!(!ok && out.is_empty(), "{list:?}");
        assert_eq!(err, "Invalid anti-aliasing supplied.");
    }
    let (ok, _, err, _) = parse(&["--splash-image"]);
    assert!(!ok);
    assert_eq!(err, "Invalid splash image supplied.");

    let help = help_text();
    for option in [
        "--anti-aliasing 0|2|4",
        "--fullscreen ",
        "--splash-image PATH",
        "--exit-on-reboot-required",
        "--no-startup-game",
        "--video FILE",
        "--videoduration N",
        "--no-confirm-quit",
        "--scrape",
    ] {
        assert!(help.contains(option), "{option}");
    }
}

/// Batocera's control center over a game; its options do not exist on
/// MiSTer.
#[test]
fn control_center_options() {
    let _g = SettingsGuard::new();
    let (ok, out, err, cmd) = parse(&[
        "--controlcenter",
        "--controlcenter-hidden",
        "--controlcenter-xml",
        "/x/controlcenter.xml",
        "--controlcenter-screen",
        "HDMI-A-1",
        "--no-exit",
    ]);
    assert!(ok && out.is_empty() && err.is_empty());
    assert!(!settings::get_bool("ShowExit"));
    #[cfg(not(feature = "mister-system"))]
    {
        let options = crate::app::control_center::Options {
            enabled: true,
            hidden: true,
            xml: "/x/controlcenter.xml".to_owned(),
            screen: "HDMI-A-1".to_owned(),
        };
        assert_eq!(cmd.control_center, options);
        // an option without its value is ignored
        let (ok, _, _, cmd) = parse(&["--controlcenter-xml"]);
        assert!(ok && cmd.control_center == crate::app::control_center::Options::default());
        assert!(help_text().contains("--controlcenter-screen NAME"));
    }
    #[cfg(feature = "mister-system")]
    {
        let _ = cmd;
        assert!(!help_text().contains("--controlcenter"));
    }
}

/// A scripted boot video: ticks advance by 10 ms per call of `ticks`.
#[derive(Default)]
struct FakeBootVideo {
    now: i32,
    frames: Vec<i32>,
    playing_from_frame: usize,
    quit_at_frame: Option<usize>,
    end_at_frame: Option<usize>,
    ready_at_frame: Option<usize>,
}

impl BootVideoHooks for FakeBootVideo {
    fn ticks(&mut self) -> i32 {
        self.now += 10;
        self.now
    }
    fn quit_requested(&mut self) -> bool {
        self.quit_at_frame == Some(self.frames.len())
    }
    fn is_playing(&mut self) -> bool {
        self.frames.len() >= self.playing_from_frame
    }
    fn video_ended(&mut self) -> bool {
        self.end_at_frame == Some(self.frames.len())
    }
    fn frame(&mut self, delta_time: i32) {
        self.frames.push(delta_time);
    }
    fn ready_flag_set(&mut self) -> bool {
        self.ready_at_frame.is_some_and(|f| self.frames.len() > f)
    }
}

#[test]
fn boot_video_stops_on_duration_ready_flag_end_or_quit() {
    // 1 tenth of a second of playback, counted from the first frame
    // playing, with the frame delta measured (Batocera never advanced it)
    let mut h = FakeBootVideo {
        playing_from_frame: 3,
        ..Default::default()
    };
    assert_eq!(boot_video_loop(&mut h, 1), BootVideoEnd::Duration);
    assert!(h.frames.iter().all(|&d| d == 10));
    // frames 3.. play: 10 ms each, stops once more than 100 ms played
    assert_eq!(h.frames.len(), 3 + 10);

    let mut h = FakeBootVideo {
        ready_at_frame: Some(4),
        ..Default::default()
    };
    assert_eq!(boot_video_loop(&mut h, 0), BootVideoEnd::Ready);
    assert_eq!(h.frames.len(), 5);

    let mut h = FakeBootVideo {
        end_at_frame: Some(2),
        ..Default::default()
    };
    assert_eq!(boot_video_loop(&mut h, 0), BootVideoEnd::Ended);
    assert_eq!(h.frames.len(), 2);

    let mut h = FakeBootVideo {
        quit_at_frame: Some(0),
        ..Default::default()
    };
    assert_eq!(boot_video_loop(&mut h, 50), BootVideoEnd::Quit);
    assert!(h.frames.is_empty());
}

#[test]
fn video_config_reads_the_settings_like_create_window() {
    let _g = SettingsGuard::new();
    assert!(
        parse(&[
            "--resolution",
            "1024",
            "768",
            "--screensize",
            "800",
            "600",
            "--screenoffset",
            "4",
            "5",
            "--screenrotate",
            "1",
            "--monitor",
            "2",
            "--windowed",
            "--vsync",
            "0",
            "--video",
            "sdl",
            "--renderer",
            "vulkan",
        ])
        .0
    );
    settings::set_bool("BackgroundJoystickInput", true);
    settings::set_string("FbDevice", "/dev/fb1");
    let c = video_config_from_settings(false, true).unwrap();
    assert_eq!(
        c,
        VideoConfig {
            driver: VideoDriver::Sdl,
            renderer: RendererKind::Vulkan,
            window_width: 1024,
            window_height: 768,
            screen_width: 800,
            screen_height: 600,
            screen_offset_x: 4,
            screen_offset_y: 5,
            screen_rotate: 1,
            windowed: true,
            fullscreen_borderless: false,
            vsync: false,
            monitor_id: 2,
            fb_device: "/dev/fb1".into(),
            background_joystick_input: true,
            turn_screen_size: false,
            #[cfg(all(feature = "sdl", not(feature = "mister-system")))]
            overlay: None,
        }
    );
    // MiSTer: the framebuffer unless --video asked for another platform
    assert_eq!(
        video_config_from_settings(true, false).unwrap().driver,
        VideoDriver::Fbdev
    );
    assert_eq!(
        video_config_from_settings(true, true).unwrap().driver,
        VideoDriver::Sdl
    );
    for (driver, renderer) in [
        ("fbdev", "software"),
        ("desktop", "gl"),
        ("sdl", "gl-legacy"),
    ] {
        settings::set_string("VideoDriver", driver);
        settings::set_string("Renderer", renderer);
        let c = video_config_from_settings(false, false).unwrap();
        assert_eq!(Some(c.driver), parse_video_driver(driver));
        assert_eq!(Some(c.renderer), parse_renderer(renderer));
    }
    settings::set_string("VideoDriver", "x11");
    assert_eq!(
        video_config_from_settings(false, false),
        Err("Unknown VideoDriver \"x11\"".to_owned())
    );
    settings::set_string("VideoDriver", "sdl");
    settings::set_string("Renderer", "d3d");
    assert!(video_config_from_settings(false, false).is_err());
}

#[test]
fn mister_resolution_follows_the_window_size() {
    let _g = SettingsGuard::new();
    settings::set_string("VideoDriver", "fbdev");
    settings::set_string("Renderer", "software");
    let mut c = video_config_from_settings(false, false).unwrap();
    c.window_width = 0;
    c.window_height = 0;
    assert_eq!(
        mister_resolution(&c),
        mister::framebuffer::Resolution::default()
    );
    c.window_width = 320;
    assert_eq!(
        mister_resolution(&c),
        mister::framebuffer::Resolution::default()
    );
    c.window_height = 240;
    assert_eq!(
        mister_resolution(&c),
        mister::framebuffer::Resolution::Fixed {
            width: 320,
            height: 240
        }
    );
}

#[test]
fn verify_home_creates_the_config_folder() {
    let _g = SettingsGuard::new();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    file_system_util::set_home_path(home.to_str().unwrap());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert!(verify_home_folder_exists(&mut out, &mut err));
    let config = format!("{}/.emulationstation", home.to_str().unwrap());
    assert_eq!(
        String::from_utf8(out).unwrap(),
        format!("Creating config directory \"{config}\"\n")
    );
    assert!(std::path::Path::new(&config).is_dir());
    let mut out = Vec::new();
    assert!(verify_home_folder_exists(&mut out, &mut err));
    assert!(out.is_empty() && err.is_empty());
}

#[test]
fn missing_systems_config_gives_es_message() {
    let _g = SettingsGuard::new();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_str().unwrap();
    std::fs::create_dir(format!("{home}/.emulationstation")).unwrap();
    file_system_util::set_home_path(home);
    if std::path::Path::new("/etc/emulationstation/es_systems.cfg").exists() {
        return;
    }
    let (ok, msg) = load_system_config_file(false);
    assert!(!ok);
    assert!(
        msg.unwrap()
            .starts_with("IT LOOKS LIKE YOUR SYSTEMS CONFIGURATION FILE HAS NOT BEEN SET UP")
    );
    // ES writes an example for next time
    assert!(std::path::Path::new(&format!("{home}/.emulationstation/es_systems.cfg")).exists());
}

// ---------------------------------------------------------------------------
// Launch platform

/// An event source recording its shutdown.
struct FakeEvents(Rc<Cell<bool>>);

impl EventSource for FakeEvents {
    fn poll_event(&mut self) -> Option<Event> {
        None
    }
    fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
        None
    }
    fn num_joysticks(&mut self) -> i32 {
        0
    }
    fn open_joystick(&mut self, _device_index: i32) -> Option<JoystickInfo> {
        None
    }
    fn close_joystick(&mut self, _id: JoystickId) {}
    fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
        0
    }
    fn mod_state(&mut self) -> u16 {
        0
    }
    fn set_text_input(&mut self, _enabled: bool) {}
    fn shutdown(&mut self) {
        self.0.set(true);
    }
}

/// A display backend recording its drop (`destroyWindow`).
struct FakeBackend(Rc<Cell<u32>>);

impl Backend for FakeBackend {
    fn render(&mut self, _cmds: &[DrawCmd], _force: bool) {}
}

impl Drop for FakeBackend {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

type Log = Rc<RefCell<Vec<String>>>;

struct FakeScreen(Log);

impl ScreenOwner for FakeScreen {
    fn acquire(&mut self) -> Result<String, String> {
        self.0.borrow_mut().push("acquire".into());
        Ok("/dev/fb7".into())
    }
    fn poll(&mut self) -> Result<ScreenChange, String> {
        self.0.borrow_mut().push("poll".into());
        Ok(ScreenChange::Unchanged)
    }
    fn release_for_core(&mut self) {
        self.0.borrow_mut().push("release".into());
    }
    fn before_command(&mut self) {
        self.0.borrow_mut().push("before command".into());
    }
    fn after_command(&mut self) {
        self.0.borrow_mut().push("after command".into());
    }
    fn shutdown(&mut self) {
        self.0.borrow_mut().push("shutdown".into());
    }
}

fn test_config() -> VideoConfig {
    VideoConfig {
        driver: VideoDriver::Fbdev,
        renderer: RendererKind::Software,
        window_width: 0,
        window_height: 0,
        screen_width: 0,
        screen_height: 0,
        screen_offset_x: 0,
        screen_offset_y: 0,
        screen_rotate: 0,
        windowed: false,
        fullscreen_borderless: false,
        vsync: true,
        monitor_id: 0,
        fb_device: "/dev/fb0".into(),
        background_joystick_input: false,
        turn_screen_size: false,
        #[cfg(all(feature = "sdl", not(feature = "mister-system")))]
        overlay: None,
    }
}

/// A platform whose factory records the configurations it was given and
/// fails while `fail` is set.
fn fake_platform(
    screen: Option<Log>,
    dropped: Rc<Cell<u32>>,
    devices: Log,
    fail: Rc<Cell<bool>>,
) -> SharedPlatform {
    let factory: PlatformFactory = Box::new(move |c: &VideoConfig| {
        devices.borrow_mut().push(c.fb_device.clone());
        if fail.get() {
            return Err("Error opening /dev/fb7".into());
        }
        Ok(Platform {
            geometry: Geometry {
                window_width: 320,
                window_height: 240,
                screen_width: 320,
                screen_height: 240,
                ..Geometry::default()
            },
            backend: Box::new(FakeBackend(dropped.clone())),
            events: Box::new(FakeEvents(Rc::new(Cell::new(false)))),
            refresh_rate: 50,
        })
    });
    let screen = screen.map(|log| Box::new(FakeScreen(log)) as Box<dyn ScreenOwner>);
    SharedPlatform(Rc::new(RefCell::new(PlatformState::new(
        test_config(),
        factory,
        screen,
    ))))
}

#[test]
fn launch_platform_recreates_the_display() {
    let dropped = Rc::new(Cell::new(0));
    let devices: Log = Rc::default();
    let fail = Rc::new(Cell::new(false));
    let mut p = fake_platform(None, dropped.clone(), devices.clone(), fail.clone());

    let events = p.0.borrow_mut().open();
    assert!(events.is_some());
    assert!(renderer::with_backend(|b| b.is_some()));
    assert_eq!(renderer::get_screen_width(), 320);
    // the main loop is paced by the display's refresh rate
    assert_eq!(p.0.borrow().refresh_rate(), 50);
    assert_eq!(EsLoop::new(Some(p.0.clone())).frame_period(), 20);

    // launchGame: InputManager::deinit shut the source down, Window::deinit
    let shut = Rc::new(Cell::new(false));
    p.release(Some(Box::new(FakeEvents(shut.clone()))), false);
    assert_eq!(dropped.get(), 1, "the window is destroyed");
    assert!(renderer::with_backend(|b| b.is_none()));

    let events = p.reacquire(false);
    assert!(events.is_some());
    assert!(renderer::with_backend(|b| b.is_some()));
    assert_eq!(*devices.borrow(), ["/dev/fb0", "/dev/fb0"]);

    // the display cannot be opened again: no event source, no renderer
    p.release(events, false);
    fail.set(true);
    assert!(p.reacquire(false).is_none());
    assert!(renderer::with_backend(|b| b.is_none()));
    assert_eq!(dropped.get(), 2);
}

/// With a screen owner, the display backend leaves the console to it
/// (MiSTer's two pages); without one, it takes it itself.
#[test]
fn a_screen_owner_manages_the_console() {
    crate::app::mister::fb_pages::set_test_console_managed(Some(false));
    let _ = fake_platform(
        None,
        Rc::default(),
        Rc::default(),
        Rc::new(Cell::new(false)),
    );
    assert!(!crate::app::mister::fb_pages::console_managed());
    let _ = fake_platform(
        Some(Rc::default()),
        Rc::default(),
        Rc::default(),
        Rc::new(Cell::new(false)),
    );
    assert!(crate::app::mister::fb_pages::console_managed());
    crate::app::mister::fb_pages::set_test_console_managed(None);
}

#[test]
fn launch_platform_hands_the_screen_to_cores_on_mister() {
    let dropped = Rc::new(Cell::new(0));
    let devices: Log = Rc::default();
    let screen: Log = Rc::default();
    let mut p = fake_platform(
        Some(screen.clone()),
        dropped.clone(),
        devices.clone(),
        Rc::new(Cell::new(false)),
    );
    assert!(p.0.borrow().has_screen_owner());
    let events = p.0.borrow_mut().open();

    p.release(events, true);
    assert_eq!(*screen.borrow(), ["release"]);
    let events = p.reacquire(true);
    assert!(events.is_some());
    assert_eq!(*screen.borrow(), ["release", "acquire"]);
    // the display is reopened on the device the screen owner gave
    assert_eq!(*devices.borrow(), ["/dev/fb0", "/dev/fb7"]);

    // an emulator launch keeps the screen: the owner is only told (MiSTer's
    // two pages give way to one while the command runs), before the
    // display opens again
    p.release(events, false);
    assert_eq!(screen.borrow().last().unwrap(), "before command");
    let _ = p.reacquire(false);
    assert_eq!(
        *screen.borrow(),
        ["release", "acquire", "before command", "after command"]
    );
    assert_eq!(devices.borrow().len(), 3);

    // the display recreated after the screen was regained: no command
    // runs, the owner is not told of one
    screen.borrow_mut().clear();
    assert!(p.0.borrow_mut().reopen(false).is_some());
    assert!(screen.borrow().is_empty());
    assert!(p.0.borrow_mut().reopen(true).is_some());
    assert_eq!(*screen.borrow(), ["acquire"]);

    p.0.borrow_mut().close();
    p.0.borrow_mut().shutdown_screen();
    assert_eq!(screen.borrow().last().unwrap(), "shutdown");
}

// ---------------------------------------------------------------------------
// Main loop

/// Scripted [`MainLoopHooks`]: a clock advanced by the hooks, queued
/// events, and a log of what the loop did.
struct Script {
    now: i32,
    ps_state: bool,
    ps_mode: i32,
    ps_timeout: i32,
    /// Events per iteration: `None` = nothing this iteration.
    events: VecDeque<Option<Vec<Event>>>,
    current: VecDeque<Event>,
    sleeping: VecDeque<bool>,
    /// Time each frame takes.
    frame_cost: i32,
    /// Clock jumps applied before an iteration's events.
    jumps: VecDeque<i32>,
    steps: VecDeque<PlatformStep>,
    /// Time a `Resumed` step spent suspended.
    suspend_cost: i32,
    /// What each frame's swap does.
    swap: Swap,
    period: i32,
    log: Vec<String>,
}

impl Script {
    fn new() -> Self {
        Self {
            now: 1000,
            ps_state: false,
            ps_mode: -1,
            ps_timeout: -1,
            events: VecDeque::new(),
            current: VecDeque::new(),
            sleeping: VecDeque::new(),
            frame_cost: 16,
            jumps: VecDeque::new(),
            steps: VecDeque::new(),
            suspend_cost: 0,
            // the swap blocks like ES's: no pacing wait
            swap: Swap::Synced,
            period: 16,
            log: Vec::new(),
        }
    }

    fn next_batch(&mut self) -> Option<Event> {
        self.now += self.jumps.pop_front().unwrap_or(0);
        let batch = self.events.pop_front().unwrap_or(Some(vec![Event::Quit]))?;
        self.current = batch.into();
        self.current.pop_front()
    }
}

impl MainLoopHooks for Script {
    fn ticks(&mut self) -> i32 {
        self.now
    }
    fn ps_state(&mut self) -> bool {
        self.ps_state
    }
    fn ps_mode(&mut self) -> i32 {
        self.ps_mode
    }
    fn ps_timeout(&mut self) -> i32 {
        self.ps_timeout
    }
    fn poll_event(&mut self) -> Option<Event> {
        if let Some(e) = self.current.pop_front() {
            return Some(e);
        }
        if self.log.last().is_some_and(|l| l.starts_with("parse")) {
            // the drain after a batch
            return None;
        }
        self.next_batch()
    }
    fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event> {
        self.log.push(format!("wait {timeout_ms}"));
        let e = self.next_batch();
        if e.is_none() {
            self.now += timeout_ms;
        }
        e
    }
    fn parse_event(&mut self, event: &Event) {
        self.log.push(format!("parse {event:?}"));
    }
    fn is_sleeping(&mut self) -> bool {
        self.sleeping.pop_front().unwrap_or(false)
    }
    fn delay(&mut self, ms: u32) {
        self.log.push(format!("delay {ms}"));
        self.now += ms as i32;
    }
    fn frame(&mut self, delta_time: i32) -> Swap {
        self.log.push(format!("frame {delta_time}"));
        self.now += self.frame_cost;
        self.swap
    }
    fn frame_period(&mut self) -> i32 {
        self.period
    }
    fn wait_input(&mut self, timeout_ms: i32) -> bool {
        self.log.push(format!("wait_input {timeout_ms}"));
        // like `wait_event_timeout`, but the event stays queued
        match self.next_batch() {
            Some(e) => {
                self.current.push_front(e);
                true
            }
            None => {
                self.now += timeout_ms;
                false
            }
        }
    }
    fn platform_step(&mut self) -> PlatformStep {
        let step = self.steps.pop_front().unwrap_or(PlatformStep::Continue);
        if step == PlatformStep::Resumed {
            self.now += self.suspend_cost;
        }
        step
    }
}

#[test]
fn loop_polls_renders_and_quits_after_the_frame() {
    let mut s = Script::new();
    s.events = VecDeque::from([
        None,
        Some(vec![
            Event::KeyDown {
                keycode: 13,
                repeat: false,
            },
            Event::Other,
        ]),
        None,
        Some(vec![Event::Quit, Event::KeyUp { keycode: 13 }]),
    ]);
    main_loop(&mut s);
    assert_eq!(
        s.log,
        [
            "frame 0",
            "parse KeyDown { keycode: 13, repeat: false }",
            "parse Other",
            "frame 16",
            "frame 16",
            // every queued event is parsed, then the frame still runs
            "parse Quit",
            "parse KeyUp { keycode: 13 }",
            "frame 16",
        ]
    );
}

#[test]
fn negative_delta_is_capped_and_sleep_skips_frames() {
    let mut s = Script::new();
    s.events = VecDeque::from([None, None, None, Some(vec![Event::Quit])]);
    s.jumps = VecDeque::from([0, -5000, 0, 0]);
    s.sleeping = VecDeque::from([false, false, true]);
    main_loop(&mut s);
    assert_eq!(
        s.log,
        [
            "frame 0",
            // the clock went back: deltaTime = 1000
            "frame 1000",
            // ES: a 1 ms delay; here a wait for the event that wakes the
            // window, at most a frame period
            "wait_input 16",
            // last time was reset before the wait
            "parse Quit",
            "frame 0",
        ]
    );

    // without an event, the sleeping loop wakes up once per frame period
    let mut s = Script::new();
    s.events = VecDeque::from([None, None, Some(vec![Event::Quit])]);
    s.sleeping = VecDeque::from([true]);
    main_loop(&mut s);
    assert_eq!(s.log, ["wait_input 16", "parse Quit", "frame 16"]);
}

#[test]
fn frames_that_do_not_wait_for_the_vertical_blank_are_paced() {
    for swap in [Swap::Unchanged, Swap::Presented] {
        let mut s = Script::new();
        s.swap = swap;
        s.frame_cost = 3;
        s.events = VecDeque::from([
            None, // 1000: poll
            None, // 1003: the wait times out at 1016
            None, // 1016: poll
            Some(vec![Event::KeyDown {
                keycode: 13,
                repeat: false,
            }]), // 1019: the wait ends early on input
            // 1019: the key is handled at once
            Some(vec![Event::Quit]), // 1035, after a full period
        ]);
        main_loop(&mut s);
        assert_eq!(
            s.log,
            [
                "frame 0",
                "wait_input 13",
                "frame 16",
                "wait_input 13",
                "parse KeyDown { keycode: 13, repeat: false }",
                "frame 3",
                // after an early frame the wait is a whole period: at most
                // two frames per period whatever the events
                "delay 13",
                "parse Quit",
                // the loop ends without waiting
                "frame 16",
            ],
            "{swap:?}"
        );
    }
}

#[test]
fn frames_synced_by_the_swap_or_longer_than_a_period_do_not_wait() {
    // the swap waited for the vertical blank, like ES's
    let mut s = Script::new();
    s.frame_cost = 3;
    s.events = VecDeque::from([None, None, Some(vec![Event::Quit])]);
    main_loop(&mut s);
    assert_eq!(s.log, ["frame 0", "frame 3", "parse Quit", "frame 3"]);

    // a frame that took its period (or longer) is followed by the next
    let mut s = Script::new();
    s.swap = Swap::Unchanged;
    s.frame_cost = 20;
    s.events = VecDeque::from([None, None, Some(vec![Event::Quit])]);
    main_loop(&mut s);
    assert_eq!(s.log, ["frame 0", "frame 20", "parse Quit", "frame 20"]);
}

#[test]
fn frame_period_from_the_refresh_rate() {
    // unknown: 60 Hz
    assert_eq!(frame_period_ms(0), 16);
    assert_eq!(frame_period_ms(-1), 16);
    assert_eq!(frame_period_ms(60), 16);
    assert_eq!(frame_period_ms(59), 16);
    assert_eq!(frame_period_ms(50), 20);
    assert_eq!(frame_period_ms(75), 13);
    assert_eq!(frame_period_ms(144), 6);
    assert_eq!(frame_period_ms(5000), 1);
}

#[test]
fn an_event_ending_the_pacing_wait_is_kept_for_the_next_poll() {
    let _guard = SettingsGuard::new();
    let mut l = EsLoop::new(None);
    // no event source: nothing comes
    assert!(!l.wait_input(1));
    assert_eq!(l.poll_event(), None);

    let key = Event::KeyDown {
        keycode: 13,
        repeat: false,
    };
    input_manager::push_event(key.clone());
    assert!(l.wait_input(1000));
    // the event stays held until it is taken
    assert!(l.wait_input(1000));
    assert_eq!(l.poll_event(), Some(key.clone()));
    assert_eq!(l.poll_event(), None);

    input_manager::push_event(key.clone());
    assert!(l.wait_input(1000));
    assert_eq!(l.wait_event_timeout(0), Some(key));
    assert_eq!(l.poll_event(), None);
}

#[test]
fn power_saver_standby_waits_with_the_timeout() {
    let mut s = Script::new();
    s.ps_state = true;
    s.ps_mode = 150;
    s.ps_timeout = 5000;
    s.frame_cost = 100;
    s.events = VecDeque::from([
        None,                     // 1000: not idle long enough, poll
        None,                     // 1100: poll
        None,                     // 1200: idle > 150 ms: wait, times out
        None,                     // 6300: the timeout reset the PS counter
        Some(vec![Event::Other]), // 6400: wait, ended by an event
        Some(vec![Event::Quit]),
    ]);
    main_loop(&mut s);
    assert_eq!(
        s.log,
        [
            "frame 0",
            "frame 100",
            "wait 5000",
            // a timeout counts as an event for the PS counter, not for the
            // frame time
            "frame 5100",
            "frame 100",
            "wait 5000",
            "parse Other",
            // continuing from the event
            "frame 0",
            "parse Quit",
            "frame 100",
        ]
    );
}

#[test]
fn platform_steps_quit_or_resume() {
    let mut s = Script::new();
    s.events = VecDeque::from([None, None]);
    s.suspend_cost = 3000;
    s.steps = VecDeque::from([
        PlatformStep::Continue,
        PlatformStep::Resumed,
        PlatformStep::Quit,
    ]);
    main_loop(&mut s);
    // the time spent suspended is not a frame time
    assert_eq!(s.log, ["frame 0", "frame 0"]);

    let mut s = Script::new();
    s.steps = VecDeque::from([PlatformStep::Quit]);
    main_loop(&mut s);
    assert!(s.log.is_empty());
}

#[test]
fn startup_game_decision() {
    let exists = |_: &str| true;
    assert_eq!(
        startup_game(false, "/r/g.nes", "emu /r/g.nes", exists),
        StartupGame::Command("emu /r/g.nes".to_owned())
    );
    assert_eq!(
        startup_game(false, "/r/g.nes", "mister:/home/bootgame.mgl", exists),
        StartupGame::Mister(PathBuf::from("/home/bootgame.mgl"))
    );
    // --no-startup-game, none set, the game is gone, no command
    assert_eq!(
        startup_game(true, "/r/g.nes", "emu", exists),
        StartupGame::None
    );
    assert_eq!(startup_game(false, "", "emu", exists), StartupGame::None);
    assert_eq!(
        startup_game(false, "/r/g.nes", "emu", |_| false),
        StartupGame::None
    );
    assert_eq!(
        startup_game(false, "/r/g.nes", "", exists),
        StartupGame::None
    );
}

#[test]
fn startup_game_runs_its_command() {
    let _guard = SettingsGuard::new();
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("g.nes");
    std::fs::write(&game, "").unwrap();
    let marker = dir.path().join("ran");
    system_conf::set(file_data::STARTUP_GAME_PATH_KEY, game.to_str().unwrap());
    system_conf::set(
        file_data::STARTUP_GAME_CMD_KEY,
        &format!("touch {}", marker.display()),
    );
    let mut cmd = CmdLine {
        no_startup_game: true,
        ..CmdLine::default()
    };
    launch_startup_game(&cmd);
    assert!(!marker.exists());
    cmd.no_startup_game = false;
    launch_startup_game(&cmd);
    assert!(marker.exists());
    file_data::clear_startup_game();
}

#[test]
fn theme_architecture() {
    assert_eq!(
        theme_arch_of(true, Some("x86_64"), Some("Raspberry Pi 4 Model B")),
        "mister"
    );
    // a Raspberry Pi: the name of Batocera's image for it, as Batocera's
    // `batocera.arch` holds
    assert_eq!(
        theme_arch_of(false, None, Some("Raspberry Pi 4 Model B Rev 1.4\0")),
        "bcm2711"
    );
    // a Batocera installation: its file, as it is
    assert_eq!(
        theme_arch_of(false, Some("rk3326"), Some("Raspberry Pi 4 Model B")),
        "rk3326"
    );
    let build = environment::default_arch();
    assert_eq!(theme_arch_of(false, Some(""), Some("Some board")), build);
    assert_eq!(theme_arch_of(false, None, None), build);
}

#[test]
fn theme_environment_follows_the_output_size() {
    let _guard = SettingsGuard::new();
    THEME_OUTPUT_SIZE.with(|s| s.set(Some((1280, 720))));
    install_theme_environment();
    let env = environment::environment();
    assert!(!env.small_screen);
    assert_eq!(env.arch, theme_arch());

    // a 15 kHz output is a tiny screen, whatever the render size
    THEME_OUTPUT_SIZE.with(|s| s.set(Some((320, 240))));
    install_theme_environment();
    assert!(environment::environment().small_screen);
    THEME_OUTPUT_SIZE.with(|s| s.set(None));
}

#[test]
fn vsync_menu_value_applies_unless_given_on_the_command_line() {
    let _guard = SettingsGuard::new();
    let saved = settings::get_bool(settings::SAVED_VSYNC);
    settings::set_bool(settings::SAVED_VSYNC, false);

    let (_, _, _, cmd) = parse(&[]);
    assert!(!cmd.vsync_given);
    settings::set_bool("VSync", true);
    apply_saved_vsync(&cmd);
    assert!(!settings::get_bool("VSync"));

    let (_, _, _, cmd) = parse(&["--vsync", "1"]);
    assert!(cmd.vsync_given);
    apply_saved_vsync(&cmd);
    assert!(settings::get_bool("VSync"));

    settings::set_bool(settings::SAVED_VSYNC, saved);
}

#[test]
fn screen_menu_values_apply_unless_given_on_the_command_line() {
    let _guard = SettingsGuard::new();
    let keys = [
        settings::SAVED_SCREEN_ROTATE,
        settings::SAVED_SCREEN_OFFSET_X,
        settings::SAVED_SCREEN_OFFSET_Y,
    ];
    for (key, v) in keys.iter().zip([1, 12, -7]) {
        settings::set_int(key, v);
    }

    let (_, _, _, cmd) = parse(&[]);
    assert!(!cmd.screen_rotate_given && !cmd.screen_offset_given);
    apply_saved_screen(&cmd);
    assert_eq!(settings::get_int("ScreenRotate"), 1);
    assert_eq!(settings::get_int("ScreenOffsetX"), 12);
    assert_eq!(settings::get_int("ScreenOffsetY"), -7);

    let (_, _, _, cmd) = parse(&["--screenrotate", "2", "--screenoffset", "3", "4"]);
    assert!(cmd.screen_rotate_given && cmd.screen_offset_given);
    apply_saved_screen(&cmd);
    assert_eq!(settings::get_int("ScreenRotate"), 2);
    assert_eq!(settings::get_int("ScreenOffsetX"), 3);
    assert_eq!(settings::get_int("ScreenOffsetY"), 4);

    // AUTO (the default) leaves `ScreenRotate` to the display's opening
    settings::set_int(settings::SAVED_SCREEN_ROTATE, settings::SCREEN_ROTATE_AUTO);
    settings::set_int("ScreenRotate", 0);
    let (_, _, _, cmd) = parse(&[]);
    apply_saved_screen(&cmd);
    assert!(screen_rotate_auto());
    assert_eq!(settings::get_int("ScreenRotate"), 0);
    // an explicit 0 is kept, the command line wins over AUTO
    settings::set_int(settings::SAVED_SCREEN_ROTATE, 0);
    apply_saved_screen(&cmd);
    assert!(!screen_rotate_auto());
    settings::set_int(settings::SAVED_SCREEN_ROTATE, settings::SCREEN_ROTATE_AUTO);
    let (_, _, _, cmd) = parse(&["--screenrotate", "1"]);
    apply_saved_screen(&cmd);
    assert!(!screen_rotate_auto());
    assert_eq!(settings::get_int("ScreenRotate"), 1);

    for key in keys {
        settings::set_int(key, 0);
    }
    settings::set_int(settings::SAVED_SCREEN_ROTATE, settings::SCREEN_ROTATE_AUTO);
    for key in ["ScreenRotate", "ScreenOffsetX", "ScreenOffsetY"] {
        settings::set_int(key, 0);
    }
}

/// SCREEN ROTATION's AUTO for Main's `osd_rotate`: `1` (rotate right)
/// turns ES's screen counterclockwise (3), `2` (rotate left) clockwise
/// (1); 0, 3 (the arcade game's direction, never the menu's) and no INI
/// leave it unturned.
#[test]
fn auto_rotation_of_main_s_osd_rotate() {
    assert_eq!(auto_screen_rotate(Some(1)), 3);
    assert_eq!(auto_screen_rotate(Some(2)), 1);
    assert_eq!(auto_screen_rotate(Some(0)), 0);
    assert_eq!(auto_screen_rotate(Some(3)), 0);
    assert_eq!(auto_screen_rotate(None), 0);
}

/// A screen owner whose INI says `osd_rotate`.
struct OsdScreen(Rc<Cell<Option<u32>>>);

impl ScreenOwner for OsdScreen {
    fn acquire(&mut self) -> Result<String, String> {
        Ok("/dev/fb0".into())
    }
    fn poll(&mut self) -> Result<ScreenChange, String> {
        Ok(ScreenChange::Unchanged)
    }
    fn release_for_core(&mut self) {}
    fn shutdown(&mut self) {}
    fn osd_rotate(&mut self) -> Option<u32> {
        self.0.get()
    }
}

/// SCREEN ROTATION's AUTO: each opening follows the screen owner's
/// `osd_rotate` (a quarter turn turning the screen's size), a folder's
/// rotation in effect kept while it does not change; the DISPLAY row's
/// AUTO and a rotation preview's question once turned.
#[test]
fn auto_rotation_follows_the_screen_owner() {
    let _guard = SettingsGuard::new();
    let factory: PlatformFactory = Box::new(|c: &VideoConfig| {
        let (w, h) = if c.screen_rotate % 2 == 1 && c.turn_screen_size {
            (240, 320)
        } else {
            (320, 240)
        };
        Ok(Platform {
            geometry: Geometry {
                window_width: 320,
                window_height: 240,
                screen_width: w,
                screen_height: h,
                screen_rotate: c.screen_rotate,
                ..Geometry::default()
            },
            backend: Box::new(FakeBackend(Rc::new(Cell::new(0)))),
            events: Box::new(FakeEvents(Rc::new(Cell::new(false)))),
            refresh_rate: 50,
        })
    });
    let osd = Rc::new(Cell::new(Some(1)));
    let screen: Box<dyn ScreenOwner> = Box::new(OsdScreen(osd.clone()));
    let mut state = PlatformState::new(test_config(), factory, Some(screen));
    clear_screen_resized();
    set_screen_rotate_auto(true);
    let _events = state.open();
    assert_eq!(state.config.screen_rotate, 3);
    assert!(state.config.turn_screen_size);
    assert_eq!(settings::get_int("ScreenRotate"), 3);
    // a folder's own rotation stays while osd_rotate does not change
    assert!(state.set_rotation(0));
    let _events = state.open();
    assert_eq!(state.config.screen_rotate, 0);
    // osd_rotate changed (read again at an acquisition): followed
    osd.set(Some(2));
    let _events = state.open();
    assert_eq!(state.config.screen_rotate, 1);
    assert!(state.base_screen.is_none());
    assert_eq!(settings::get_int("ScreenRotate"), 1);

    // the DISPLAY row's 180 degrees previewed, then AUTO again
    crate::app::guis::gui_rotation_preview::on_turned(false);
    let kept = Rc::new(Cell::new(false));
    let k = kept.clone();
    crate::app::guis::gui_rotation_preview::arm(move || k.set(true), || {});
    request_screen_placement(Some(2), 0, 0);
    assert!(!screen_rotate_auto());
    let _events = state.open();
    assert_eq!(state.config.screen_rotate, 2);
    // turned: the question is ready, not kept yet
    assert!(crate::app::guis::gui_rotation_preview::is_pending());
    assert!(!kept.get());
    crate::app::guis::gui_rotation_preview::show_ready();
    assert!(crate::app::guis::gui_rotation_preview::answer_shown(true));
    assert!(kept.get());
    // the display opened again at the same rotation: nothing to judge,
    // kept at once
    let k = kept.clone();
    k.set(false);
    crate::app::guis::gui_rotation_preview::arm(move || k.set(true), || {});
    let _events = state.open();
    assert!(kept.get());
    // AUTO asked for: resolved from the owner at once
    request_screen_placement(None, 4, 0);
    assert!(screen_rotate_auto());
    let _events = state.open();
    assert_eq!(
        (state.config.screen_rotate, state.config.screen_offset_x),
        (1, 4)
    );
    // no owner's INI: 0
    osd.set(None);
    let _events = state.open();
    assert_eq!(state.config.screen_rotate, 0);
    set_screen_rotate_auto(false);
    drop(state);
    renderer::deinit();
    clear_screen_resized();
}

#[test]
fn saved_volume_is_restored_only_when_set() {
    let _guard = SettingsGuard::new();
    let key = crate::app::guis::gui_menu::VOLUME_KEY;
    let before = system_conf::get(key);
    system_conf::set(key, "");
    assert_eq!(saved_volume(), None);
    system_conf::set(key, "42");
    assert_eq!(saved_volume(), Some(42));
    system_conf::set(key, "250");
    assert_eq!(saved_volume(), Some(100));
    system_conf::set(key, "loud");
    assert_eq!(saved_volume(), None);
    system_conf::set(key, &before);
}

#[test]
fn game_menu_is_registered_with_the_game_lists() {
    use crate::app::guis::gui_game_options::GuiGameOptions;
    use crate::app::views::gamelist::hooks;
    use crate::app::views::view_controller::test_util::{add_system, setup};

    let env = setup();
    let nes = add_system(&env, "nes", &["a.nes"]);
    let game = nes.get_root_folder().get_children()[0].clone();
    assert!(hooks::game_options().is_none());
    register_game_options();
    let open = hooks::game_options().unwrap();
    let stack = window::get_gui_stack_size();
    open(&game);
    // pushed after the input
    assert_eq!(window::get_gui_stack_size(), stack);
    window::flush_deferred();
    let top = window::peek_gui().unwrap();
    assert!(top.borrow().as_any().is::<GuiGameOptions>());
    window::remove_gui(top.borrow().id());
    window::flush_deferred();
    hooks::set_game_options(None);
}

#[test]
fn save_states_and_viewers_are_registered_with_the_game_lists() {
    use crate::app::views::gamelist::hooks::{self, MediaAction};
    use crate::app::views::view_controller::test_util::{add_system, setup};

    let env = setup();
    crate::app::save_states::reset();
    let nes = add_system(&env, "nes", &["a.nes"]);
    let game = nes.get_root_folder().get_children()[0].clone();
    assert!(hooks::save_states().is_none());
    assert!(hooks::media_viewer().is_none());

    register_save_states_and_viewers();
    assert!(hooks::save_states().is_some());
    let viewer = hooks::media_viewer().unwrap();

    // free when unused: no es_savestates.cfg, no save states; a game
    // without media opens nothing
    assert!(!hooks::save_states_enabled(&game));
    assert!(!hooks::has_save_states(&game));
    let stack = window::get_gui_stack_size();
    for action in [MediaAction::Video, MediaAction::Manual, MediaAction::Map] {
        viewer(&game, action);
    }
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), stack);

    hooks::set_save_states(None);
    hooks::set_media_viewer(None);
    crate::app::save_states::reset();
}

#[test]
fn boot_report_reaches_the_ui_thread_once() {
    use crate::app::mister::system::persist::BootReport;
    use crate::app::mister::system::services::Job;

    let _guard = SettingsGuard::new();
    // drain what other code posted
    while window::take_posted().is_some() {}

    let job = Job::spawn("boot-test", Some(boot_tasks::waker()), BootReport::default).unwrap();
    boot_tasks::set_job(Some(job));
    assert!(boot_tasks::is_pending());

    // the waker posts the delivery to the UI thread
    let mut taken = None;
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            taken = window::take_posted();
            taken.is_some()
        }),
        "never woken"
    );
    let mut posted = taken.unwrap();
    assert!(boot_tasks::is_pending());
    window::process_posted_functions(&mut posted);
    // taken (no share mounted: nothing to reload)
    assert!(!boot_tasks::is_pending());
    window::flush_deferred();

    // a second delivery finds nothing
    boot_tasks::deliver();
    assert!(!boot_tasks::is_pending());
}

// ---------------------------------------------------------------------------
// Batocera's background music

/// A home with `~/.emulationstation/music/song.wav` (unless `with_song` is
/// off), the fake audio device and background music on; stops the music
/// and unregisters the hooks on drop.
struct MusicHome {
    _lock: crate::core::test_lock::TestLock,
    _home: tempfile::TempDir,
}

impl MusicHome {
    fn new(with_song: bool) -> Self {
        use crate::core::audio::wave::test_util::{s16, wav};
        let lock = audio_manager::tests::setup();
        let home = tempfile::tempdir().unwrap();
        file_system_util::set_home_path(home.path().to_str().unwrap());
        let dir = home.path().join(".emulationstation/music");
        std::fs::create_dir_all(&dir).unwrap();
        if with_song {
            // 130000 stereo frames: about 32 device chunks
            let data = wav(1, 2, 44100, 16, 4, &s16(&vec![1000; 260_000]));
            std::fs::write(dir.join("song.wav"), data).unwrap();
        }
        settings::set_bool("audio.bgmusic", true);
        settings::set_bool("audio.persystem", false);
        settings::set_bool("audio.useFavoriteMusic", false);
        settings::set_bool("audio.display_titles", false);
        settings::set_int("MusicVolume", 100);
        audio_manager::resume_music();
        Self {
            _lock: lock,
            _home: home,
        }
    }

    fn opens() -> u32 {
        *audio_manager::tests::FAKE_OPENS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for MusicHome {
    fn drop(&mut self) {
        system_screen_saver::set_music_hooks(None);
        video::set_playing_listener(None);
        audio_manager::deinit();
        audio_manager::resume_music();
        while window::take_posted().is_some() {}
    }
}

#[test]
fn the_music_starts_with_the_view_and_after_a_core() {
    let _home = MusicHome::new(true);
    // no system shown: a random song
    gui_favorite_music_selector::play_music_for_current_view(false);
    assert!(audio_manager::is_song_playing());

    // a core loaded from Main's menu released the audio
    audio_manager::deinit();
    assert!(!audio_manager::is_song_playing());
    assert!(!audio_manager::is_initialized());
    resume_music_after_game();
    assert!(audio_manager::is_initialized());
    assert!(audio_manager::is_song_playing());
}

/// `run`'s window locals destroy the screensaver (and the window's GUIs)
/// when they go out of scope, as ES's locals of `main`, not in the
/// thread-local destructors of `exit` (where a video screensaver stopping
/// its audio aborted on thread-locals already destroyed).
#[test]
fn the_window_locals_destroy_the_screensaver_before_exit() {
    let _home = MusicHome::new(false);
    settings::set_string("ScreenSaverBehavior", "dim");
    let locals = WindowLocals::new();
    let screensaver = Rc::downgrade(locals.screensaver.as_ref().unwrap());
    window::start_screen_saver(None);
    assert!(window::with(|w| w.screen_saver.is_some()));

    drop(locals);
    assert!(
        screensaver.upgrade().is_none(),
        "destroyed, not kept by the window"
    );
    assert!(window::with(|w| w.screen_saver.is_none()));
    assert_eq!(window::peek_gui_id(), None);
}

#[test]
fn the_screensaver_stops_and_restores_the_music() {
    let _home = MusicHome::new(true);
    settings::set_bool("StopMusicOnScreenSaver", true);
    settings::set_string("ScreenSaverBehavior", "dim");
    let _screensaver = SystemScreenSaver::new();
    install_music_hooks();
    audio_manager::play_random_music(true);
    assert!(audio_manager::is_song_playing());

    window::start_screen_saver(None);
    assert!(!audio_manager::is_song_playing());
    assert!(!audio_manager::is_initialized());
    assert!(window::cancel_screen_saver());
    assert!(audio_manager::is_initialized());
    assert!(audio_manager::is_song_playing());

    // without background music: initialized again, nothing plays
    window::start_screen_saver(None);
    settings::set_bool("audio.bgmusic", false);
    let opens = MusicHome::opens();
    assert!(window::cancel_screen_saver());
    assert!(audio_manager::is_initialized());
    assert!(!audio_manager::is_song_playing());
    assert_eq!(MusicHome::opens(), opens);

    // StopMusicOnScreenSaver off: the music goes on
    settings::set_bool("audio.bgmusic", true);
    settings::set_bool("StopMusicOnScreenSaver", false);
    audio_manager::play_random_music(true);
    window::start_screen_saver(None);
    assert!(audio_manager::is_song_playing());
    assert!(window::cancel_screen_saver());
    // drop it under the test lock, not with the window at thread exit
    window::with(|w| w.screen_saver = None);
}

#[test]
fn videos_with_sound_lower_the_music() {
    let _home = MusicHome::new(true);
    settings::set_bool("VideoAudio", true);
    settings::set_bool("VideoLowersMusic", true);
    install_music_hooks();
    audio_manager::play_random_music(true);
    let mut last = 0;
    video::notify_playing(true);
    for _ in 0..15 {
        last = audio_manager::tests::run_callback(16384)[0];
    }
    // 5 % of the maximum volume (128)
    assert_eq!(last, 1000 * 6 / 128);
    video::notify_playing(false);
    for _ in 0..15 {
        last = audio_manager::tests::run_callback(16384)[0];
    }
    assert_eq!(last, 1000);
}

#[test]
fn no_song_or_no_background_music_opens_no_device() {
    let home = MusicHome::new(false);
    let opens = MusicHome::opens();
    gui_favorite_music_selector::play_music_for_current_view(false);
    resume_music_after_game();
    assert!(!audio_manager::is_song_playing());
    assert_eq!(MusicHome::opens(), opens);
    assert_eq!(
        audio_manager::get_audio_status(),
        crate::core::audio::AudioStatus::Stopped
    );
    drop(home);

    let _home = MusicHome::new(true);
    settings::set_bool("audio.bgmusic", false);
    let opens = MusicHome::opens();
    gui_favorite_music_selector::play_music_for_current_view(false);
    resume_music_after_game();
    assert!(!audio_manager::is_song_playing());
    assert_eq!(MusicHome::opens(), opens);
}

/// A `SIGTERM` (what the handler does, run directly) is taken once, and
/// its wake-up, which ends the backends' wait for events, is drained with
/// it.
#[cfg(target_os = "linux")]
#[test]
fn term_signal_is_a_quit_request_that_wakes_the_wait() {
    let _lock = crate::core::test_lock::lock();
    // no refresh pushed meanwhile by the threads other tests left running
    // (pushed only while the power saver is on, Batocera's default mode)
    settings::set_string("PowerSaverMode", "disabled");
    power_saver::init();
    install_term_signal_handler();
    let fd = power_saver::refresh_eventfd().unwrap();
    let readable = || crate::core::sys::poll_in(fd, 0).unwrap();
    // a refresh event left by another test, with its wake-up (the test
    // lock restores the pending flag and the descriptor with it)
    while power_saver::take_refresh_event() {}
    while power_saver::take_refresh_wake() {}
    assert!(!take_term_request());
    assert!(!readable());

    crate::core::sys::signal::simulate(libc::SIGTERM);
    assert!(readable(), "the wait for events ends");
    assert!(EsLoop::quit_requested());
    assert!(!readable(), "the wake-up is drained");
    assert!(!take_term_request());
}

/// A `SIGHUP` reloads the game lists once, without quitting nor ending
/// the wait for a game's end; when the terminal closed, it quits.
#[cfg(target_os = "linux")]
#[test]
fn hangup_signal_reloads_or_quits_when_the_terminal_closed() {
    let _lock = crate::core::test_lock::lock();
    settings::set_string("PowerSaverMode", "disabled");
    power_saver::init();
    power_saver::enable_refresh_events();
    let fd = power_saver::refresh_eventfd().unwrap();
    let readable = || crate::core::sys::poll_in(fd, 0).unwrap();
    while power_saver::take_refresh_event() {}
    while power_saver::take_refresh_wake() {}
    install_hangup_signal_handler();
    let _ = mister::framebuffer::take_reclaim_request();
    let _ = take_term_request();

    // not started from a terminal, as from MiSTer's Scripts menu
    STARTED_IN_TERMINAL.store(false, Ordering::SeqCst);
    assert!(!take_reload_request());
    crate::core::sys::signal::simulate(libc::SIGHUP);
    assert!(readable(), "the wait for events ends");
    assert!(reload_requested(), "the wait for a game goes on");
    assert!(!term_requested() && !take_term_request());
    // MiSTerStation asked for meanwhile: the wait for the game ends
    mister::framebuffer::request_reclaim();
    assert!(!reload_requested());
    assert!(mister::framebuffer::take_reclaim_request());
    assert!(take_reload_request());
    assert!(!readable(), "the wake-up is drained");
    assert!(!take_reload_request() && !reload_requested());

    // started from a terminal: still there it reloads, gone it quits
    STARTED_IN_TERMINAL.store(true, Ordering::SeqCst);
    crate::core::sys::signal::simulate(libc::SIGHUP);
    if has_terminal() {
        assert!(!take_term_request() && take_reload_request());
    } else {
        assert!(!reload_requested() && !take_reload_request());
        assert!(term_requested() && take_term_request());
        assert!(!take_term_request());
    }
    STARTED_IN_TERMINAL.store(false, Ordering::SeqCst);
}

#[test]
fn startup_language_follows_the_installation() {
    let home = crate::test_support::TempHome::new();
    settings::reset();
    let env = |vars: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            vars.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        }
    };
    // ES: the Language setting, whatever the environment
    settings::set_string("Language", "de_DE");
    assert_eq!(startup_language(env(&[("LANG", "fr_FR.UTF-8")])), "de_DE");
    // Batocera: the environment its launcher sets, else batocera.conf
    crate::core::installation::set_batocera_for_test(true);
    std::fs::write(home.path().join("batocera.conf"), "system.language=it_IT\n").unwrap();
    assert_eq!(startup_language(env(&[])), "it_IT");
    assert_eq!(
        startup_language(env(&[("LANG", "es_ES.UTF-8"), ("LC_ALL", "fr_FR.UTF-8")])),
        "fr_FR"
    );
    assert_eq!(startup_language(env(&[("LANG", "pt_BR.UTF-8@x")])), "pt_BR");
    assert_eq!(startup_language(env(&[("LC_ALL", ""), ("LANG", "C")])), "");
    assert_eq!(startup_language(env(&[("LC_MESSAGES", "POSIX")])), "");
}

/// MiSTer's DISPLAY rows: the placement asked for is applied at the next
/// opening (a folder's rotation in effect dropped, a quarter turn turning
/// the screen's size), and a new screen size is reported once.
#[test]
fn a_screen_placement_applies_at_the_next_opening() {
    let factory: PlatformFactory = Box::new(|c: &VideoConfig| {
        let (w, h) = if c.screen_rotate % 2 == 1 && c.turn_screen_size {
            (240, 320)
        } else {
            (320, 240)
        };
        Ok(Platform {
            geometry: Geometry {
                window_width: 320,
                window_height: 240,
                screen_width: w,
                screen_height: h,
                screen_rotate: c.screen_rotate,
                ..Geometry::default()
            },
            backend: Box::new(FakeBackend(Rc::new(Cell::new(0)))),
            events: Box::new(FakeEvents(Rc::new(Cell::new(false)))),
            refresh_rate: 50,
        })
    });
    let mut state = PlatformState::new(test_config(), factory, None);
    clear_screen_resized();
    let _events = state.open();
    // the first opening is no change
    assert!(!take_screen_resized());
    // a folder's own rotation in effect, then the rows' placement
    assert!(state.set_rotation(1));
    request_screen_placement(Some(3), 10, -5);
    let _events = state.open();
    let c = &state.config;
    assert_eq!(
        (c.screen_rotate, c.screen_offset_x, c.screen_offset_y),
        (3, 10, -5)
    );
    assert!(c.turn_screen_size);
    assert_eq!((c.screen_width, c.screen_height), (0, 0));
    assert!(state.base_screen.is_none());
    assert!(take_screen_resized());
    assert!(!take_screen_resized());
    // the same size again: nothing to rebuild
    let _events = state.open();
    assert!(!take_screen_resized());
    drop(state);
    renderer::deinit();
    // no view controller (tests): nothing to rebuild
    rebuild_for_new_screen_size();
}

/// Degauss's folder rotation: the configuration turned for the next
/// opening, the window's size swapped for a quarter turn, the own
/// configuration back with its rotation.
#[test]
fn folder_rotation_turns_the_configuration() {
    let dropped = Rc::new(Cell::new(0));
    let devices: Log = Rc::default();
    let fail = Rc::new(Cell::new(false));
    let p = fake_platform(None, dropped, devices, fail);
    let mut state = p.0.borrow_mut();
    let _events = state.open();
    assert_eq!(state.window_size, (320, 240));
    let own = (state.config.screen_width, state.config.screen_height);
    assert_eq!(state.config.screen_rotate, 0);
    // already so
    assert!(!state.set_rotation(0));
    // a quarter turn: the window's size swapped
    assert!(state.set_rotation(1));
    assert_eq!(
        (
            state.config.screen_width,
            state.config.screen_height,
            state.config.screen_rotate
        ),
        (240, 320, 1)
    );
    assert!(state.set_rotation(3));
    assert_eq!(
        (state.config.screen_width, state.config.screen_height),
        (240, 320)
    );
    // back: the configuration's own
    assert!(state.set_rotation(0));
    assert_eq!((state.config.screen_width, state.config.screen_height), own);
    assert_eq!(state.config.screen_rotate, 0);
    // a set screen size is kept
    state.config.screen_width = 200;
    state.config.screen_height = 100;
    state.base_screen = None;
    assert!(state.set_rotation(1));
    assert_eq!(
        (state.config.screen_width, state.config.screen_height),
        (200, 100)
    );
    drop(state);
    renderer::deinit();
}

/// Batocera's Alt+Return (upstream 9f961039): an SDL window toggled to a
/// borderless desktop-sized window and back to its own configuration; a
/// full screen toggled to a window; nothing on the framebuffer.
#[test]
fn alt_return_toggles_an_sdl_window() {
    let factory = || -> PlatformFactory { Box::new(|_: &VideoConfig| Err("unused".into())) };
    let mut state = PlatformState::new(test_config(), factory(), None);
    assert!(!state.toggle_full_screen());

    let mut config = test_config();
    config.driver = VideoDriver::Sdl;
    config.windowed = true;
    (config.window_width, config.window_height) = (800, 600);
    let mut state = PlatformState::new(config.clone(), factory(), None);
    assert!(state.toggle_full_screen());
    let c = &state.config;
    assert_eq!(
        (
            c.windowed,
            c.fullscreen_borderless,
            c.window_width,
            c.window_height
        ),
        (false, true, 0, 0)
    );
    assert!(state.toggle_full_screen());
    assert_eq!(state.config, config);

    config.windowed = false;
    let mut state = PlatformState::new(config.clone(), factory(), None);
    assert!(state.toggle_full_screen());
    assert!(state.config.windowed && !state.config.fullscreen_borderless);
    assert!(state.toggle_full_screen());
    assert_eq!(state.config, config);
}
