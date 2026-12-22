//! The second program: the card over a running game, or on another
//! screen, in a window of its own (the behavior of Batocera's
//! `ControlCenterApp`). `batocera-controlcenter` starts it, hidden, and
//! then sends it signals: `SIGUSR1` shows or hides the card, `SIGUSR2`
//! hides it, `SIGTERM` ends the program.
//!
//! The window is above the game's. On Wayland it is the whole screen,
//! transparent around the card; elsewhere it is as large as the card. The
//! compositor (labwc) finds it by its application id.
//!
//! While hidden it waits: it wakes for a signal, and for the graphs, read
//! every 30 s (Batocera's wakes 4 times per second).

use std::collections::BTreeMap;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use super::card::{self, GuiControlCenter, HIDDEN_SAMPLE_MS, Host, Setup};
use super::shell::{self, capture};
use super::{Options, api, default_xml, history};
use crate::app::es_main;
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::views::view_controller;
use crate::core::backend::sdl::overlay::{self, Overlay, OverlayWindow, Screens};
use crate::core::backend::{self, Event, RendererKind, VideoDriver};
use crate::core::gui_component::{self, ComponentId, GuiComponent};
use crate::core::renderer::{self, Geometry, Rect};
use crate::core::sys;
use crate::core::theme_data::ThemeData;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::XmlDocument;
use crate::core::{input_manager, paths, power_saver, settings, system_conf, window};

/// The window's application id, which labwc's rule places by.
const APPLICATION: &str = "es-controlcenter";
/// SDL's variables holding it (read from the environment only).
const APPLICATION_VARIABLES: [&str; 2] = ["SDL_VIDEO_WAYLAND_WMCLASS", "SDL_VIDEO_X11_WMCLASS"];
/// Exists while the card shows: `hotkeygen` hides the card before sending
/// the keys meant for the game.
const SHOWN_FILE: &str = "/var/run/batocera-controlcenter.shown";
/// Where the game shows between the bezels.
const BEZEL_FILE: &str = "/var/run/batocera-bezel.json";
/// Batocera's pause hotkey, a toggle.
const PAUSE: &str = "hotkeygen --send pause";

/// The pads are taken this long after the card shows, and tried again as
/// often while a button is held: the hotkeys must see it released.
const GRAB_DELAY: Duration = Duration::from_millis(100);
const GRAB_RETRY: Duration = Duration::from_millis(30);
/// One press may arrive twice, from the frontend and from the hotkeys.
const TOGGLE_DELAY: Duration = Duration::from_secs(1);
/// The longest wait: the window system's messages are read meanwhile.
const HIDDEN_WAIT_MS: i32 = 5000;
/// SDL itself looks at the pads every millisecond when it waits.
const SHOWN_WAIT_MS: i32 = 16;
/// A frame is drawn at least this often (pictures being loaded).
const REDRAW: Duration = Duration::from_millis(500);
const SHORT: Duration = Duration::from_secs(2);

static TOGGLE: AtomicBool = AtomicBool::new(false);
static HIDE: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);

fn catch_signals() {
    power_saver::enable_refresh_events();
    for (signal, flag) in [
        (libc::SIGUSR1, &TOGGLE),
        (libc::SIGUSR2, &HIDE),
        (libc::SIGTERM, &QUIT),
        (libc::SIGINT, &QUIT),
    ] {
        let catch = sys::signal::Catch {
            flag,
            wake: power_saver::refresh_eventfd(),
            thread: None,
        };
        if let Err(e) = sys::signal::catch(signal, catch) {
            log::error!("ControlCenter: signal {signal}: {e}");
        }
    }
}

/// Replaces this program by itself with `arguments`, in the same process
/// (`batocera-controlcenter` keeps its number). Returns only when it
/// cannot.
fn restart(arguments: &[String]) -> std::io::Error {
    log::logger().flush();
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(e) => return e,
    };
    let mut command = std::process::Command::new(program);
    if let Some((name, rest)) = arguments.split_first() {
        command.arg0(name).args(rest);
    }
    for variable in APPLICATION_VARIABLES {
        command.env(variable, APPLICATION);
    }
    command.exec()
}

/// The arguments of the program started again to show at once.
fn shown_arguments(argv: &[String]) -> Vec<String> {
    let keep = |a: &&String| *a != super::HIDDEN_OPTION;
    argv.iter().filter(keep).cloned().collect()
}

// Screens -----------------------------------------------------------------------

/// The outputs Batocera's tools know, in their order, and the ones chosen.
#[derive(Debug, Default)]
struct Outputs {
    all: Vec<String>,
    first: String,
    current: String,
    second: String,
}

impl Outputs {
    fn read() -> Self {
        let ask = |command| capture(command, shell::COMMAND_TIMEOUT).trim().to_owned();
        let all = ask("batocera-resolution listOutputs");
        Self {
            all: lines(&all),
            first: ask("batocera-settings-get-master global.videooutput"),
            current: ask("batocera-resolution currentOutput"),
            second: ask("batocera-settings-get-master global.videooutput2"),
        }
    }

    fn primary(&self) -> &str {
        let known = |o: &&String| self.all.contains(o);
        [&self.first, &self.current]
            .into_iter()
            .find(known)
            .or(self.all.first())
            .unwrap_or(&self.current)
    }

    /// As `emulationstation-standalone` chooses it; empty: none.
    fn secondary(&self) -> &str {
        let primary = self.primary();
        if self.all.contains(&self.second) && self.second != primary {
            return &self.second;
        }
        self.all.iter().find(|o| *o != primary).map_or("", |o| o)
    }
}

fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.map(str::to_owned).collect()
}

/// The screen `wanted` (`primary`, `secondary` or empty, an index, an
/// output) among the ones SDL names; `None`: not found.
fn find_screen(wanted: &str, names: &[String], outputs: &Outputs) -> Option<usize> {
    let wanted = match wanted {
        "primary" => outputs.primary(),
        "" | "secondary" => outputs.secondary(),
        other => other,
    };
    if wanted.is_empty() {
        return None;
    }
    if let Some(index) = wanted.parse().ok().filter(|&i| i < names.len()) {
        return Some(index);
    }
    // SDL names them "make model (output)" on Wayland, after the monitor on
    // X11: there the outputs come in the same order
    let is_it = |name: &String| name == wanted || output_of(name) == Some(wanted);
    names.iter().position(is_it).or_else(|| {
        let at = outputs.all.iter().position(|o| o == wanted);
        at.filter(|&i| i < names.len())
    })
}

/// The output in SDL's name of a Wayland screen.
fn output_of(name: &str) -> Option<&str> {
    let inside = name.rsplit_once('(')?.1.rsplit_once(')')?.0;
    (!inside.is_empty()).then_some(inside)
}

/// The screen to show on: `--controlcenter-screen`, else
/// `controlcenter.screen`, the second one by default.
fn select_screen(names: &[String], argument: &str) -> i32 {
    if names.len() <= 1 {
        return 0;
    }
    let mut wanted = argument.to_owned();
    if wanted.is_empty() {
        // (asked again: the card itself changes it)
        let set = capture("batocera-settings-get controlcenter.screen", SHORT);
        wanted = set.replace('"', "").trim().to_owned();
    }
    let found = find_screen(&wanted, names, &Outputs::read());
    if found.is_none() {
        log::warn!("ControlCenter: screen {wanted:?} not found, using the second one");
    }
    found.and_then(|i| i32::try_from(i).ok()).unwrap_or(1)
}

/// labwc places the window by a rule each time it shows: makes the rule
/// name the screen chosen.
fn set_labwc_output(name: &str) {
    let Some(output) = output_of(name) else {
        return;
    };
    let output = shell::quote(output);
    let command = format!(
        "pgrep -x labwc >/dev/null && LABWC_PID=$(pgrep -o -x labwc) \
         batocera-labwc-config --reconfigure --controlcenter {output}"
    );
    let _ = capture(&command, Duration::from_secs(5));
}

/// The size of the window on a screen of `bounds`.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn window_size(bounds: Rect, transparent: bool) -> (i32, i32) {
    if transparent {
        return (bounds.w, bounds.h);
    }
    let (w, h) = (bounds.w as f32, bounds.h as f32);
    (w.min(h * 4.0 / 3.0) as i32, (h * 0.82) as i32)
}

/// The part of the screen between the bezels, from `BEZEL_FILE`'s text;
/// empty when it is for another screen or takes most of it.
fn bezel_area(json: &str, (w, h): (i32, i32)) -> Rect {
    let document = Document::parse(json.as_bytes());
    let root = document.root();
    if !root.is_object() {
        return Rect::default();
    }
    let number = |key| match root.get(key) {
        Value::Int(i) => *i,
        _ => 0,
    };
    let area = Rect::new(number("x"), number("y"), number("width"), number("height"));
    let same = (number("screenWidth"), number("screenHeight")) == (w, h);
    if same && area.w >= w / 2 && area.h >= h / 2 {
        area
    } else {
        Rect::default()
    }
}

// Theme ---------------------------------------------------------------------------

/// What `es_settings.cfg` says of the theme: when the frontend changes it,
/// the fonts and pictures are loaded again from the start.
fn theme_settings() -> String {
    let path = paths::user_es() + "/es_settings.cfg";
    let mut document = XmlDocument::new();
    if !document.load_file(&path).ok() {
        return String::new();
    }
    let root = document.root();
    let root = root.child("config").unwrap_or(root);
    let mut values = String::new();
    for node in root.children() {
        let get = |name| node.attribute(name).map_or("", |a| a.value());
        let name = get("name");
        if name.starts_with("Theme") || name.starts_with("subset.") {
            values.extend([name, "=", get("value"), "\n"]);
        }
    }
    values
}

/// Loads the frontend's theme as for a system named `controlcenter`;
/// without one the menus' own colors show.
fn load_theme() {
    es_main::install_theme_environment();
    let mut path = ThemeData::get_theme_from_current_set("controlcenter");
    if path.is_empty() {
        return;
    }
    if !file_system_util::exists(&path) {
        let set = Path::new(&path).parent().and_then(Path::parent);
        path = set.map_or(String::new(), |set| {
            set.join("theme.xml").to_string_lossy().into_owned()
        });
        if !file_system_util::exists(&path) {
            return;
        }
    }
    let system = |values: &[(&str, &str)], map: &mut BTreeMap<String, String>| {
        for (name, value) in values {
            map.insert((*name).to_owned(), (*value).to_owned());
        }
    };
    let mut data = BTreeMap::new();
    let names = [
        ("system.name", "controlcenter"),
        ("system.theme", "controlcenter"),
        ("system.fullName", ""),
    ];
    system(&names, &mut data);
    let mut theme = ThemeData::new();
    let more = |map: &mut BTreeMap<String, String>| {
        let values = [
            ("global.cheevos", "false"),
            ("global.netplay", "false"),
            ("system.collection", "false"),
            ("system.cheevos", "false"),
            ("system.netplay", "false"),
            ("system.savestates", "false"),
            ("system.showSystemName", "false"),
            ("system.sortedBy", ""),
        ];
        system(&values, map);
    };
    match theme.load_system_file(&data, &more, &path) {
        Ok(()) => view_controller::on_theme_changed(&Rc::new(theme)),
        Err(e) => log::error!("ControlCenter: theme {path}: {}", e.what()),
    }
}

/// The settings of the frontend that a card alone must not follow (never
/// saved).
fn apply_settings() {
    for (name, value) in [
        ("ShowHelpPrompts", true),
        ("DrawClock", false),
        ("ShowControllerActivity", false),
        ("VolumePopup", false),
        ("BrightnessPopup", false),
        // labwc may keep the focus on another screen while the card holds
        // the pads
        ("BackgroundJoystickInput", true),
    ] {
        settings::set_bool(name, value);
    }
    settings::set_string("ShowBattery", "");
    settings::set_int("ScreenSaverTime", 0);
}

// Pads ----------------------------------------------------------------------------

/// The pads taken from the game and the frontend while the card shows.
///
/// A device is taken by an open file, so it is SDL's own that must take
/// it: each is reached through a second descriptor of the same file.
#[derive(Default)]
struct Pads(Vec<OwnedFd>);

impl Pads {
    /// Takes every pad SDL reads; false when one must wait, a button held.
    fn grab(&mut self) -> bool {
        let pads: Vec<String> = input_manager::joysticks()
            .into_iter()
            .map(|j| j.path)
            .collect();
        self.release();
        let Ok(files) = std::fs::read_dir("/proc/self/fd") else {
            return true;
        };
        let pid = rustix::process::getpid();
        let me = match rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()) {
            Ok(me) => me,
            Err(e) => {
                log::warn!("ControlCenter: the pads are not taken: {e}");
                return true;
            }
        };
        let mut done = true;
        for file in files.flatten() {
            let target = std::fs::read_link(file.path()).unwrap_or_default();
            let number = file.file_name().to_string_lossy().parse::<i32>();
            let (Some(target), Ok(number)) = (target.to_str(), number) else {
                continue;
            };
            if !pads.iter().any(|p| p == target) {
                continue;
            }
            let flags = rustix::process::PidfdGetfdFlags::empty();
            let Ok(fd) = rustix::process::pidfd_getfd(&me, number, flags) else {
                continue;
            };
            let mut keys = [0; 96];
            let held = sys::input::get_key(&fd, &mut keys).is_ok() && keys.iter().any(|&k| k != 0);
            if held {
                done = false;
                continue;
            }
            match sys::input::grab(&fd, true) {
                Ok(()) => log::info!("ControlCenter: grabbed {target}"),
                // (taken already)
                Err(e) if e.raw_os_error() == Some(libc::EBUSY) => {}
                Err(e) => log::warn!("ControlCenter: could not grab {target}: {e}"),
            }
            self.0.push(fd);
        }
        done
    }

    fn release(&mut self) {
        for fd in self.0.drain(..) {
            // (fails for a pad unplugged)
            let _ = sys::input::grab(&fd, false);
        }
    }
}

// The program ---------------------------------------------------------------------

fn modified(path: &str) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn is_game_running() -> bool {
    shell::api_get(api(), "/runningGame", &mut String::new()).0 == 200
}

/// A new card on the window's stack.
#[allow(clippy::cast_precision_loss)]
fn push_card(xml: &str, transparent: bool, screen: Rect) -> ComponentId {
    let card = GuiControlCenter::new(&Setup {
        host: Host::Window,
        xml,
        fit_content: transparent,
        output_height: screen.h as f32,
        api: api(),
        history: Some(history::File::system()),
    });
    let id = card.id();
    window::push_gui(gui_component::make(card));
    id
}

struct Program<'a> {
    argv: &'a [String],
    options: &'a Options,
    xml: String,
    xml_time: Option<SystemTime>,
    theme: String,
    screens: Screens,
    screen: i32,
    bounds: Rect,
    transparent: bool,
    window: OverlayWindow,
    size: (i32, i32),
    card: ComponentId,
    pads: Pads,
    /// When the pads are taken.
    grab_at: Option<Instant>,
    shown: bool,
    focused: bool,
    paused_game: bool,
    toggled_at: Option<Instant>,
    drawn_at: Option<Instant>,
}

impl Program<'_> {
    fn with_card<R>(&self, f: impl FnOnce(&mut GuiControlCenter) -> R) -> Option<R> {
        let mut result = None;
        card::with_card(self.card, |card| result = Some(f(card)));
        result
    }

    #[allow(clippy::cast_precision_loss)]
    fn fit_card(&self) {
        let (mut w, mut h) = self.size;
        if self.transparent {
            // (labwc may size the window for another screen)
            (w, h) = (w.min(self.bounds.w), h.min(self.bounds.h));
        }
        self.with_card(|card| card.set_size(w as f32, h as f32));
    }

    fn reload_card(&mut self) {
        window::remove_gui(self.card);
        window::flush_deferred();
        self.card = push_card(&self.xml, self.transparent, self.bounds);
        self.fit_card();
    }

    fn open_card(&mut self) {
        self.window.show();
        let json = std::fs::read_to_string(BEZEL_FILE).unwrap_or_default();
        let area = bezel_area(&json, self.size);
        self.with_card(|card| {
            card.set_area(area);
            card.open();
        });
        self.shown = true;
        self.focused = false;
        self.drawn_at = None;
        self.grab_at = Some(Instant::now() + GRAB_DELAY);
        if let Err(e) = std::fs::write(SHOWN_FILE, "") {
            log::warn!("ControlCenter: {SHOWN_FILE}: {e}");
        }
        // (asked again: the card itself changes it)
        let pauses = capture("batocera-settings-get controlcenter.pause", SHORT);
        if pauses.trim() == "1" && is_game_running() {
            let _ = capture(PAUSE, SHORT);
            self.paused_game = true;
        }
    }

    fn show(&mut self) {
        // a new theme or screen: everything is loaded again
        let screen = select_screen(&self.screens.names(), &self.options.screen);
        if screen != self.screen || theme_settings() != self.theme {
            self.restart_shown();
        }
        let time = modified(&self.xml);
        if time != self.xml_time {
            self.xml_time = time;
            self.reload_card();
        }
        // what was pressed while it was hidden is not for it
        while input_manager::poll_event().is_some() {}
        self.open_card();
    }

    fn hide(&mut self) {
        self.pads.release();
        self.grab_at = None;
        self.window.hide();
        self.shown = false;
        let _ = std::fs::remove_file(SHOWN_FILE);

        let mut commands = Vec::new();
        if std::mem::take(&mut self.paused_game) {
            commands.push(PAUSE.to_owned());
        }
        let waiting = self.with_card(GuiControlCenter::take_close_actions);
        commands.extend(waiting.filter(|c| !c.is_empty()));
        if !commands.is_empty() {
            // the game must have the focus again: keys sent now would come
            // here
            shell::spawn_detached(&format!("sleep 0.3; {}", commands.join("; ")));
        }
        if self.with_card(GuiControlCenter::take_rescreen) == Some(true) {
            self.restart_shown();
        }
    }

    fn restart_shown(&self) {
        log::info!("ControlCenter: starting again");
        let e = restart(&shown_arguments(self.argv));
        log::error!("ControlCenter: not started again: {e}");
    }

    fn take_event(&mut self, event: &Event) {
        match event {
            Event::Quit => QUIT.store(true, Ordering::SeqCst),
            Event::JoyDeviceAdded { .. } | Event::JoyDeviceRemoved { .. } => {
                input_manager::parse_event(event);
                self.pads.release();
                self.grab_at = self.shown.then(|| Instant::now() + GRAB_DELAY);
            }
            _ if self.shown => {
                input_manager::parse_event(event);
            }
            _ => {}
        }
    }

    /// The focus and the size of the window, as they are now.
    fn follow_window(&mut self) {
        let focused = self.window.has_focus();
        if focused != self.focused {
            self.focused = focused;
            if !focused {
                // another window opened over the card: the pads are its
                self.pads.release();
                self.grab_at = None;
            } else if self.pads.0.is_empty() {
                self.grab_at = Some(Instant::now() + GRAB_DELAY);
            }
        }
        let size = self.window.size();
        if size != self.size && size.0 > 0 && size.1 > 0 {
            log::debug!("ControlCenter: window size {}x{}", size.0, size.1);
            self.size = size;
            renderer::resize(Geometry {
                window_width: size.0,
                window_height: size.1,
                screen_width: size.0,
                screen_height: size.1,
                ..Geometry::default()
            });
            self.fit_card();
        }
    }

    fn take_signals(&mut self) {
        if TOGGLE.swap(false, Ordering::SeqCst) {
            let now = Instant::now();
            if self
                .toggled_at
                .is_none_or(|at| now.duration_since(at) > TOGGLE_DELAY)
            {
                self.toggled_at = Some(now);
                if !self.shown {
                    self.show();
                } else if self.window.has_focus() {
                    self.with_card(GuiControlCenter::close);
                } else {
                    // a game started since covers it
                    self.window.raise();
                    self.grab_at = Some(now + GRAB_DELAY);
                    self.drawn_at = None;
                }
            }
        }
        if HIDE.swap(false, Ordering::SeqCst) && self.shown {
            self.with_card(GuiControlCenter::close);
        }
    }

    fn wait(&mut self) {
        let animating = self.with_card(|card| card.is_animating()) == Some(true);
        if self.shown && animating {
            // (the frame's end waits for the screen)
            if let Some(event) = input_manager::wait_event_timeout(4) {
                self.take_event(&event);
            }
        } else {
            let next = self.with_card(|card| card.next_reading_ms()).flatten();
            let most = if self.shown {
                SHOWN_WAIT_MS
            } else {
                HIDDEN_WAIT_MS
            };
            let ms = next.unwrap_or(HIDDEN_SAMPLE_MS).min(most);
            if let Some(wake) = power_saver::refresh_eventfd() {
                let _ = sys::poll_in(wake, ms);
                // (a signal leaves nothing else to take it)
                let _ = wake.take();
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        power_saver::take_refresh_event();
        while let Some(event) = input_manager::poll_event() {
            self.take_event(&event);
        }
    }

    fn draw(&mut self) {
        let dirty = self.with_card(GuiControlCenter::take_dirty) == Some(true);
        let above = window::peek_gui_id() != Some(self.card);
        let old = self.drawn_at.is_none_or(|at| at.elapsed() >= REDRAW);
        if dirty || above || old {
            window::render();
            renderer::swap_buffers();
            self.drawn_at = Some(Instant::now());
        }
    }

    fn run(&mut self) {
        let mut last = Instant::now();
        while !QUIT.load(Ordering::SeqCst) {
            self.wait();
            self.take_signals();
            if self.shown && self.with_card(|card| card.is_closed()) != Some(false) {
                self.hide();
            }
            let delta = i32::try_from(last.elapsed().as_millis()).unwrap_or(i32::MAX);
            last = Instant::now();
            if self.shown {
                self.follow_window();
                if self.grab_at.is_some_and(|at| at <= last) {
                    let done = self.pads.grab();
                    self.grab_at = (!done).then(|| last + GRAB_RETRY);
                }
            }
            window::update(delta);
            window::flush_deferred();
            if self.shown {
                self.draw();
            }
        }
        self.pads.release();
        let _ = std::fs::remove_file(SHOWN_FILE);
        if self.paused_game {
            let _ = capture(PAUSE, SHORT);
        }
    }
}

/// `runControlCenter`: runs until `SIGTERM`; the program's exit code.
#[must_use]
pub fn run(argv: &[String], options: &Options) -> i32 {
    let xml = if options.xml.is_empty() {
        default_xml().unwrap_or_default()
    } else {
        &options.xml
    };
    if !file_system_util::exists(xml) {
        log::error!("ControlCenter: no controlcenter.xml found");
        return 1;
    }
    catch_signals();
    // SDL takes the application id from the environment, which only a new
    // program can have
    if std::env::var(APPLICATION_VARIABLES[0]).as_deref() != Ok(APPLICATION) {
        let e = restart(argv);
        log::warn!("ControlCenter: the window has the frontend's name: {e}");
    }
    let started = Instant::now();
    match open(argv, options, xml) {
        Ok(mut program) => {
            let state = if options.hidden { ", hidden" } else { "" };
            let ms = started.elapsed().as_millis();
            log::info!("ControlCenter: ready in {ms}ms{state}");
            program.run();
        }
        Err(e) => {
            log::error!("ControlCenter: {e}");
            return 1;
        }
    }
    while let Some(id) = window::peek_gui_id() {
        window::remove_gui(id);
        window::flush_deferred();
    }
    let events = input_manager::deinit();
    window::deinit();
    drop(renderer::deinit());
    drop(events);
    0
}

fn open<'a>(argv: &'a [String], options: &'a Options, xml: &str) -> Result<Program<'a>, String> {
    let screens = Screens::open()?;
    let names = screens.names();
    let mut screen = select_screen(&names, &options.screen);
    let bounds = match screens.bounds(screen) {
        Some(bounds) => bounds,
        None => {
            screen = 0;
            screens.bounds(0).ok_or("no screen")?
        }
    };
    apply_settings();
    let mut config = es_main::video_config_from_settings(false, false)?;
    config.driver = VideoDriver::Sdl;
    // controlcenter.window: auto, overlay or card
    let mode = system_conf::get("controlcenter.window");
    let wanted = mode == "overlay" || (mode != "card" && screens.is_wayland());
    let transparent = wanted && config.renderer == RendererKind::OpenGl;
    let index = usize::try_from(screen).unwrap_or(0);
    let name = names.get(index).map_or("?", String::as_str);
    if screens.is_wayland() && names.len() > 1 {
        set_labwc_output(name);
    }
    log::info!(
        "ControlCenter: display {screen} ({name}) {}x{}+{}+{} {}",
        bounds.w,
        bounds.h,
        bounds.x,
        bounds.y,
        if transparent { "overlay" } else { "card" }
    );
    (config.window_width, config.window_height) = window_size(bounds, transparent);
    (config.screen_width, config.screen_height) = (0, 0);
    (config.screen_offset_x, config.screen_offset_y) = (0, 0);
    config.screen_rotate = 0;
    config.windowed = true;
    config.monitor_id = screen;
    config.background_joystick_input = true;
    config.overlay = Some(Overlay {
        transparent,
        screen,
        bounds,
    });

    let platform = backend::create(&config)?;
    let window = overlay::take_window().ok_or("no window")?;
    let geometry = platform.geometry;
    renderer::init(geometry, platform.backend);
    es_main::install_theme_environment();
    if !window::init() {
        return Err("window failed to initialize".to_owned());
    }
    input_manager::init(platform.events);
    load_theme();

    let mut program = Program {
        argv,
        options,
        xml: xml.to_owned(),
        xml_time: modified(xml),
        theme: theme_settings(),
        screens,
        screen,
        bounds,
        transparent,
        window,
        size: (geometry.window_width, geometry.window_height),
        card: push_card(xml, transparent, bounds),
        pads: Pads::default(),
        grab_at: None,
        shown: false,
        focused: false,
        paused_game: false,
        toggled_at: None,
        drawn_at: None,
    };
    program.fit_card();
    if !options.hidden {
        program.open_card();
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs(all: &[&str], first: &str, second: &str) -> Outputs {
        Outputs {
            all: all.iter().map(|&o| o.to_owned()).collect(),
            first: first.to_owned(),
            current: "eDP-1".to_owned(),
            second: second.to_owned(),
        }
    }

    #[test]
    fn the_second_output_is_chosen_as_the_launcher_does() {
        let o = outputs(&["HDMI-A-1", "eDP-1", "DP-1"], "", "DP-1");
        assert_eq!((o.primary(), o.secondary()), ("eDP-1", "DP-1"));
        let o = outputs(&["HDMI-A-1", "eDP-1"], "HDMI-A-1", "HDMI-A-1");
        assert_eq!((o.primary(), o.secondary()), ("HDMI-A-1", "eDP-1"));
        let o = outputs(&["DP-2"], "gone", "gone");
        assert_eq!((o.primary(), o.secondary()), ("DP-2", ""));
    }

    #[test]
    fn a_screen_is_found_by_role_index_or_output() {
        let names = ["ACME One (eDP-1)", "Monitor (X) (HDMI-A-1)"].map(str::to_owned);
        let o = outputs(&["eDP-1", "HDMI-A-1"], "", "");
        let find = |wanted| find_screen(wanted, &names, &o);
        assert_eq!(find("primary"), Some(0));
        assert_eq!(find(""), Some(1));
        assert_eq!(find("secondary"), Some(1));
        assert_eq!(find("0"), Some(0));
        assert_eq!(find("7"), None);
        assert_eq!(find("eDP-1"), Some(0));
        assert_eq!(find("DP-9"), None);
        // X11's names: by the outputs' order
        let names = ["Samsung", "LG"].map(str::to_owned);
        assert_eq!(find_screen("HDMI-A-1", &names, &o), Some(1));
        assert_eq!(output_of("LG"), None);
        assert_eq!(output_of("LG ()"), None);
    }

    #[test]
    fn a_card_window_leaves_the_bottom_of_the_screen() {
        let screen = Rect::new(0, 0, 1920, 1080);
        assert_eq!(window_size(screen, true), (1920, 1080));
        assert_eq!(window_size(screen, false), (1440, 885));
        assert_eq!(window_size(Rect::new(0, 0, 720, 720), false), (720, 590));
    }

    #[test]
    fn the_bezels_of_this_screen_only() {
        let json = r#"{"screenWidth":1920,"screenHeight":1080,"x":240,"y":0,
            "width":1440,"height":1080}"#;
        let area = Rect::new(240, 0, 1440, 1080);
        assert_eq!(bezel_area(json, (1920, 1080)), area);
        assert!(bezel_area(json, (1280, 720)).is_empty());
        assert!(bezel_area("", (1920, 1080)).is_empty());
        assert!(bezel_area("[1]", (1920, 1080)).is_empty());
        let small = json.replace("1440", "200");
        assert!(bezel_area(&small, (1920, 1080)).is_empty());
    }

    #[test]
    fn started_again_it_shows() {
        let argv = [
            "es",
            "--controlcenter",
            "--controlcenter-hidden",
            "--home",
            "/x",
        ];
        let argv = argv.map(str::to_owned);
        assert_eq!(
            shown_arguments(&argv),
            ["es", "--controlcenter", "--home", "/x"]
        );
    }

    #[test]
    fn the_theme_settings_are_followed() {
        let home = crate::test_support::TempHome::new();
        assert_eq!(theme_settings(), "");
        let text = r#"<?xml version="1.0"?><config>
            <string name="ThemeSet" value="carbon"/><bool name="Other" value="true"/>
            <string name="subset.colors" value="dark"/></config>"#;
        std::fs::write(home.es_dir().join("es_settings.cfg"), text).unwrap();
        assert_eq!(theme_settings(), "ThemeSet=carbon\nsubset.colors=dark\n");
    }
}
