//! The overlays Batocera's `Window` draws above the GUIs (P1-P5, M11):
//! the clock (`mClock`), the controller activity bar
//! (`mControllerActivity`), the network and battery indicator
//! (`mBatteryIndicator`), the volume box (`mVolumeInfo`), the brightness
//! box (`mBrightnessInfo`, upstream 7f5010e5), and the frame limit of
//! Batocera's main loop.
//!
//! Not an ES file; re-implemented from Batocera's behavior. The window
//! calls the hooks below ([`init`], [`on_theme_changed`], [`input`],
//! [`update`], [`render`], [`render_top`]); each starts with one
//! thread-local flag test, false when every overlay is off, so the window
//! then pays nothing else and draws exactly ES's screens.
//!
//! The settings (`DrawClock`, `ClockMode12`, `ShowControllerActivity`,
//! `ShowControllerBattery`, `ShowNetworkIndicator`, `ShowBattery`,
//! `VolumePopup`, `BrightnessPopup`, `FpsLimit`) are read by [`refresh`],
//! never per frame:
//! when the window initializes, when the theme changes, whenever the help
//! prompts are set (each GUI pushed or closed, so after every menu) and
//! by the menu rows that change them.
//!
//! Lean redesigns (same behavior, no thread, no timer of their own):
//!
//! * the clock text changes once a minute and the main loop is woken at
//!   the next minute (`power_saver::wake_in`), where Batocera rebuilds it
//!   every second;
//! * the network state (a default route) and the device battery (only
//!   while one was found) are read when the kernel reports a change, a
//!   netlink socket watched by the main loop's wait (`wait_fds`; see
//!   [`system_status::events`]), where Batocera's watcher thread polls them
//!   every 5 seconds. The battery is also read on the minute tick when a
//!   frame runs then anyway (drivers that do not report each level
//!   change). Without netlink (a socket that cannot be opened), both are
//!   read on the minute tick, which then wakes the main loop;
//! * the volume changes made outside MiSTerStation are watched the same
//!   way while the volume box is on
//!   (`volume_control::watch_changes`);
//! * the players' controllers are looked up when they change (the input
//!   manager's players generation and the gun count, two thread-local
//!   reads per frame; no allocation), their battery levels when the
//!   kernel reports a `power_supply` change (the same uevent socket as
//!   the device battery, open only while a shown controller reports a
//!   level) and on the minute tick seen by frames that run anyway, where
//!   Batocera reads them every frame;
//! * the volume box is shown when the volume control reports a change
//!   ([`volume_info_component::notify_volume_changed`]), where Batocera
//!   reads the mixer every 40 ms;
//! * the brightness box follows the kernel's uevents of the backlight
//!   device, where Batocera reads the backlight every 40 ms.
//!
//! The device battery, the controllers' batteries and the brightness box
//! share ONE uevent socket (`Overlays::uevents`): opened when the first of
//! them needs it, closed when none does; each datagram is read once and
//! goes to the one its kind is about (`power_supply` or `backlight`).
//!
//! [`volume_info_component::notify_volume_changed`]: super::volume_info_component::notify_volume_changed

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::clock_component::clock_text;
use super::controller_activity_component::{
    ControllerActivityComponent, IndicatorSettings, MAX_PLAYERS, PLAYER_PAD_TIME_MS, PadInfo,
    ShowBattery,
};
use super::fps_overlay;
use super::system_status::{self, BatteryInfo};
use super::text_component::TextComponent;
use super::video_component::get_ticks;
use super::volume_info_component::{self, LevelInfoComponent, VolumeInfoComponent};
use crate::core::gui_component::GuiComponent;
use crate::core::input_config::{Input, InputConfig};
use crate::core::input_manager::PlayerDeviceInfo;
use crate::core::math::Transform;
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, FONT_PATH_REGULAR, Font, font_size_medium, font_size_small,
};
use crate::core::settings;
use crate::core::theme_data::{self, ThemeData, theme_flags};
use crate::core::utils::time_util;

/// The clock's default color.
const CLOCK_COLOR: u32 = 0x777777FF;

/// The settings the overlays follow, read by [`refresh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OverlaySettings {
    /// `DrawClock`.
    pub clock: bool,
    /// `ClockMode12`.
    pub clock_12: bool,
    /// `ShowControllerActivity`, `ShowControllerBattery`,
    /// `ShowNetworkIndicator`, `ShowBattery`.
    pub indicators: IndicatorSettings,
    /// `VolumePopup`.
    pub volume_popup: bool,
    /// `BrightnessPopup` (upstream 7f5010e5), with a backlight to follow.
    pub brightness_popup: bool,
    /// `FpsLimit` (0: none).
    pub fps_limit: i32,
    /// Batocera's `fullScreenMenus()`: the clock and the battery indicator
    /// are hidden under a menu.
    pub full_screen_menus: bool,
    /// `isSmallScreen()`: the controller bar is hidden under a menu.
    pub small_screen: bool,
}

impl OverlaySettings {
    /// The current settings.
    pub fn read() -> Self {
        let small_screen = theme_data::environment().small_screen;
        // the menus' own rule: a small screen fills them only with a
        // `batocera` menu theme (RetroPie themes keep ES's menu sizes)
        let full_screen_menus = super::menu_theme::full_screen_menus();
        Self {
            clock: settings::get_bool("DrawClock"),
            clock_12: settings::get_bool("ClockMode12"),
            indicators: IndicatorSettings {
                controller_activity: settings::get_bool("ShowControllerActivity"),
                controller_battery: settings::get_bool("ShowControllerBattery"),
                network: settings::get_bool("ShowNetworkIndicator"),
                battery: ShowBattery::from_setting(&settings::get_string("ShowBattery")),
            },
            volume_popup: settings::get_bool("VolumePopup"),
            brightness_popup: settings::get_bool("BrightnessPopup") && backlight().is_some(),
            fps_limit: settings::get_int("FpsLimit").max(0),
            full_screen_menus,
            small_screen,
        }
    }

    /// Whether the battery indicator has something to show.
    fn battery_indicator(&self) -> bool {
        self.indicators.network || self.indicators.battery != ShowBattery::No
    }

    /// Whether any overlay is on.
    pub fn any(&self) -> bool {
        self.clock
            || self.indicators.controller_activity
            || self.battery_indicator()
            || self.volume_popup
            || self.brightness_popup
            || self.fps_limit > 0
    }
}

/// The overlays' state, created when one is turned on.
#[derive(Default)]
struct Overlays {
    settings: OverlaySettings,
    clock: Option<TextComponent>,
    /// The minute the clock shows (`now / 60`), `None` to set it now.
    clock_minute: Option<i64>,
    activity: Option<ControllerActivityComponent>,
    battery: Option<ControllerActivityComponent>,
    volume: Option<VolumeInfoComponent>,
    /// Volume changes are shown once a frame has run after `init` (the
    /// volume restored at startup is not shown, like Batocera's first
    /// reading).
    volume_armed: bool,
    /// The brightness box (upstream 7f5010e5), built on its first change.
    brightness: Option<LevelInfoComponent>,
    /// `mLevel` of the brightness box: the backlight's level last read
    /// (`-1`: none yet, or off).
    brightness_level: i32,
    /// How the backlight's changes are followed, while the brightness box
    /// is on ([`StatusSource::Shared`]: the shared uevent watch).
    brightness_source: StatusSource,
    /// The minute the network and battery were last read, `None` to read
    /// them (the battery too) now.
    status_minute: Option<i64>,
    /// A battery was found at the last reading.
    has_battery: bool,
    /// What reports the network changes, while the indicator shows it.
    network_source: StatusSource,
    /// What reports the `power_supply` changes: the device battery's
    /// while one is shown, the controllers' while one shown reports a
    /// level (`ShowControllerBattery`).
    battery_source: StatusSource,
    /// The kernel's uevent reports, one socket shared by the battery
    /// indicator, the controllers' batteries and the brightness box: open
    /// while one of them follows them (`battery_source` or
    /// `brightness_source` [`StatusSource::Shared`]), closed when none does.
    uevents: StatusSource,
    pads: [Option<PadInfo>; MAX_PLAYERS],
    /// The players' generation and the gun count the bar shows, `None` to
    /// look the players (and their battery levels) up at the next frame.
    pads_seen: Option<(u32, usize)>,
    /// `SDL_GetTicks()` when the frame started, for the frame limit.
    frame_start: u32,
}

/// How a state of the battery indicator follows its changes.
#[derive(Debug, Default)]
enum StatusSource {
    /// Not followed (not shown, or not read yet).
    #[default]
    Off,
    /// The kernel's reports, watched by the main loop's wait (held: dropping
    /// it closes them).
    #[cfg(target_os = "linux")]
    Watched(#[cfg_attr(not(test), allow(dead_code))] crate::core::wait_fds::Watch),
    /// The kernel's uevent reports, through the shared watch
    /// (`Overlays::uevents`).
    Shared,
    /// No report available: read on the minute tick.
    Polled,
}

impl StatusSource {
    fn is_polled(&self) -> bool {
        matches!(self, Self::Polled)
    }

    fn is_watched(&self) -> bool {
        !matches!(self, Self::Off | Self::Polled)
    }
}

/// The change reports a battery indicator state can follow.
#[derive(Debug, Clone, Copy)]
enum StatusKind {
    Network,
    /// The uevents: the batteries and the backlight (one shared socket).
    Uevent,
}

/// Opens the kernel's change reports for `kind` (`Polled` when they
/// cannot be opened).
#[cfg(target_os = "linux")]
fn watch_status(kind: StatusKind) -> StatusSource {
    use crate::core::wait_fds::{self, Filter, OnReady};
    use system_status::events;
    let (open, filter, on_ready, what): (fn() -> std::io::Result<_>, Filter, OnReady, &str) =
        match kind {
            StatusKind::Network => (
                events::route_socket,
                events::route_filter,
                on_network_change,
                "network",
            ),
            StatusKind::Uevent => (
                events::uevent_socket,
                events::uevent_filter,
                on_uevent,
                "battery and backlight",
            ),
        };
    // (the tests' fake reports)
    #[cfg(test)]
    let (open, filter): (fn() -> std::io::Result<_>, Filter) = {
        let _ = (open, filter);
        match kind {
            StatusKind::Network => (test_source::open, test_source::filter),
            StatusKind::Uevent => (test_source::open, test_source::uevent_filter),
        }
    };
    match open() {
        Ok(fd) => StatusSource::Watched(wait_fds::watch(fd, filter, on_ready)),
        Err(e) => {
            log::warn!("No {what} change reports ({e}): read once a minute");
            StatusSource::Polled
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn watch_status(_kind: StatusKind) -> StatusSource {
    StatusSource::Polled
}

/// The network changed (the callback of its watch, at the start of a
/// frame).
#[cfg(target_os = "linux")]
fn on_network_change(failed: bool) {
    with(|o| {
        if failed {
            o.network_source = StatusSource::Polled;
        }
        if o.settings.indicators.network
            && let Some(battery) = &mut o.battery
        {
            battery.set_network_connected(network_connected(true));
        }
    });
}

/// The shared uevent watch's callback (at the start of a frame): each
/// kind of change seen goes to what follows it. A `power_supply` device:
/// the device battery and the controllers' levels read again. A
/// backlight: read again, shown when it differs. Failed reports: the
/// batteries are read once a minute instead; the brightness box, which is
/// never polled, stays hidden.
#[cfg(target_os = "linux")]
fn on_uevent(failed: bool) {
    use system_status::events::{BACKLIGHT, POWER_SUPPLY};
    let kinds = system_status::events::take_uevent_kinds();
    with(|o| {
        if failed {
            o.uevents = StatusSource::Polled;
            for source in [&mut o.battery_source, &mut o.brightness_source] {
                if matches!(source, StatusSource::Shared) {
                    *source = StatusSource::Polled;
                }
            }
        }
        if (failed || kinds & POWER_SUPPLY != 0) && !matches!(o.battery_source, StatusSource::Off) {
            on_battery_change(o);
        }
        if !failed && kinds & BACKLIGHT != 0 && o.brightness_source.is_watched() {
            follow_brightness(o);
        }
    });
}

/// A `power_supply` device changed: the device battery and the
/// controllers' levels are read again.
fn on_battery_change(o: &mut Overlays) {
    if o.settings.indicators.battery != ShowBattery::No
        && let Some(battery) = &mut o.battery
    {
        // (gone: not read again until the next first reading)
        let info = device_battery(true);
        o.has_battery = info.has_battery;
        battery.set_battery_info(info);
    }
    if pad_levels_shown(o) {
        refresh_pads(o, true);
    }
    follow_batteries(o, true);
}

/// The shared uevent reports for one more follower: opened when none was
/// open (`Shared`), `Polled` when they cannot be.
fn follow_uevents(o: &mut Overlays) -> StatusSource {
    if matches!(o.uevents, StatusSource::Off) {
        o.uevents = watch_status(StatusKind::Uevent);
    }
    if o.uevents.is_watched() {
        StatusSource::Shared
    } else {
        StatusSource::Polled
    }
}

/// Closes the shared uevent reports when nothing follows them any more (a
/// failed opening is forgotten then: the next follower tries again).
fn release_uevents(o: &mut Overlays) {
    if !matches!(o.battery_source, StatusSource::Shared)
        && !matches!(o.brightness_source, StatusSource::Shared)
    {
        o.uevents = StatusSource::Off;
    }
}

/// Batocera's `LevelInfoComponent::update` for the backlight, run when the
/// kernel reports a change (Batocera reads the backlight every 40 ms):
/// a level that differs from the last one is shown, unless it is the first
/// reading; a backlight off (`-1`) hides the box.
fn follow_brightness(o: &mut Overlays) {
    let level = backlight_level();
    if level == o.brightness_level {
        return;
    }
    let first = o.brightness_level < 0;
    o.brightness_level = level;
    if level < 0 {
        if let Some(b) = &mut o.brightness {
            b.hide();
        }
        return;
    }
    if !first {
        o.brightness
            .get_or_insert_with(LevelInfoComponent::brightness)
            .show(level);
    }
}

thread_local! {
    /// Any overlay on (or the volume box showing): the one test the window
    /// pays per hook.
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static STATE: RefCell<Option<Box<Overlays>>> = const { RefCell::new(None) };
    /// The theme the overlays are styled with (kept while they are off).
    static THEME: RefCell<Option<Rc<ThemeData>>> = const { RefCell::new(None) };
    /// The volume changes made outside are watched (the volume box is on).
    static VOLUME_WATCHED: Cell<bool> = const { Cell::new(false) };
}

/// Watches the volume changes made outside MiSTerStation while the volume
/// box is on (`volume_control::watch_changes`, on changes only).
fn watch_volume(on: bool) {
    let changed = VOLUME_WATCHED.with(|w| w.replace(on)) != on;
    // (the tests do not open the system's mixer)
    #[cfg(not(test))]
    if changed {
        crate::app::volume_control::watch_changes(on);
    }
    #[cfg(test)]
    let _ = changed;
}

fn with<R>(f: impl FnOnce(&mut Overlays) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_deref_mut().map(f))
}

/// Whether any overlay is on.
pub fn is_active() -> bool {
    ACTIVE.with(Cell::get)
}

/// `Window::init`: the settings again, the volume box hidden and
/// disarmed (Batocera's `mVolumeInfo->reset()`), the controllers looked
/// up again.
pub fn init() {
    refresh();
    with(|o| {
        if let Some(volume) = &mut o.volume {
            volume.hide();
        }
        o.volume_armed = false;
        // Batocera's `mBrightnessInfo->reset()`: the level read again,
        // not shown
        if let Some(brightness) = &mut o.brightness {
            brightness.hide();
        }
        if o.brightness_source.is_watched() {
            o.brightness_level = backlight_level();
        }
        o.pads_seen = None;
        o.status_minute = None;
        // change reports that could not be opened: tried again
        for source in [&mut o.network_source, &mut o.battery_source] {
            if source.is_polled() {
                *source = StatusSource::Off;
            }
        }
        release_uevents(o);
    });
}

/// `Window::onThemeChanged`: the overlays are rebuilt with the new theme
/// (Batocera re-applies the `screen` view's `clock`, `controllerActivity`
/// and `batteryIndicator` elements and makes a new volume box for the new
/// menu theme).
pub fn on_theme_changed(theme: Option<&Rc<ThemeData>>) {
    THEME.with(|t| *t.borrow_mut() = theme.cloned());
    with(|o| {
        o.clock = None;
        o.activity = None;
        o.battery = None;
        o.volume = None;
        o.brightness = None;
    });
    refresh();
}

/// Reads the overlay settings again and builds or drops the overlays to
/// match. Cheap (a few settings lookups); see the module docs for when it
/// runs.
pub fn refresh() {
    let new = OverlaySettings::read();
    if !new.any() {
        // everything off: no state at all (a volume box showing is dropped,
        // as Batocera stops drawing it with `VolumePopup` off)
        drop(STATE.with(|s| s.borrow_mut().take()));
        ACTIVE.with(|a| a.set(false));
        watch_volume(false);
        return;
    }

    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let o = s.get_or_insert_with(|| Box::new(Overlays::default()));
        let old = o.settings;
        o.settings = new;

        if !new.clock {
            o.clock = None;
        } else if old.clock_12 != new.clock_12 {
            o.clock_minute = None;
        }

        if !new.indicators.controller_activity {
            o.activity = None;
        }
        if !new.battery_indicator() {
            o.battery = None;
        }
        // the change reports follow what is shown
        if !new.indicators.network || !new.battery_indicator() {
            o.network_source = StatusSource::Off;
        }
        // an indicator turned on: read its state at once
        if (new.indicators.network && !old.indicators.network)
            || (new.indicators.battery != ShowBattery::No
                && old.indicators.battery == ShowBattery::No)
        {
            o.status_minute = None;
        }
        if new.indicators.controller_battery != old.indicators.controller_battery {
            o.pads_seen = None;
        }
        for indicator in [&mut o.activity, &mut o.battery].into_iter().flatten() {
            indicator.set_settings(new.indicators);
        }
        // the power_supply reports: closed when nothing shown needs them
        follow_batteries(o, false);

        if !new.volume_popup {
            o.volume = None;
        }
        if !new.brightness_popup {
            o.brightness = None;
            o.brightness_source = StatusSource::Off;
            o.brightness_level = -1;
            release_uevents(o);
        } else if matches!(o.brightness_source, StatusSource::Off) {
            o.brightness_source = follow_uevents(o);
            o.brightness_level = backlight_level();
        }
    });
    ACTIVE.with(|a| a.set(true));
    watch_volume(new.volume_popup);
}

/// Builds the overlays turned on and not built yet (on the first frame
/// after a change, so the screen size and fonts are final).
fn build(o: &mut Overlays) {
    let theme = THEME.with(|t| t.borrow().clone());
    if o.settings.clock && o.clock.is_none() {
        o.clock = Some(make_clock(theme.as_ref()));
        o.clock_minute = None;
    }
    if o.settings.indicators.controller_activity && o.activity.is_none() {
        let mut activity = ControllerActivityComponent::new();
        if let Some(theme) = &theme {
            activity.apply_theme(
                theme,
                "screen",
                "controllerActivity",
                theme_flags::ALL ^ theme_flags::TEXT,
            );
        }
        activity.set_settings(o.settings.indicators);
        activity.set_pads(&o.pads);
        o.activity = Some(activity);
        o.pads_seen = None;
    }
    if o.settings.battery_indicator() && o.battery.is_none() {
        let mut battery = ControllerActivityComponent::battery_indicator();
        if let Some(theme) = &theme {
            battery.apply_theme(theme, "screen", "batteryIndicator", theme_flags::ALL);
        }
        battery.set_settings(o.settings.indicators);
        o.battery = Some(battery);
        o.status_minute = None;
    }
}

/// `mClock` as Batocera's `Window::init` and `onThemeChanged` set it up:
/// the small font in grey at the bottom right, or the help bar's color
/// and font of the theme's system view, then the theme's `screen` view
/// `clock` text element.
fn make_clock(theme: Option<&Rc<ThemeData>>) -> TextComponent {
    let mut font = Font::get(font_size_small() as i32, FONT_PATH_REGULAR);
    let mut color = CLOCK_COLOR;
    if let Some(theme) = theme
        && theme.get_element("screen", "clock", "text").is_none()
        && let Some(elem) = theme.get_element("system", "help", "helpsystem")
    {
        // if clock element does not exist in screen view -> <view name="screen"><text name="clock">
        // skin it from system.helpsystem -> <view name="system"><helpsystem name="help"> )
        if elem.has("textColor") {
            color = elem.get_uint("textColor");
        }
        if elem.has("fontPath") || elem.has("fontSize") {
            let medium = Font::get(font_size_medium() as i32, FONT_PATH_REGULAR);
            if let Some(f) = Font::get_from_theme(elem, theme_flags::ALL, Some(&medium)) {
                font = f;
            }
        }
    }

    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    let height = font.get_height(DEFAULT_LINE_SPACING);
    let mut clock = TextComponent::with_text("", font, color, Alignment::Right);
    clock.set_vertical_alignment(Alignment::Top);
    clock.set_origin(0.0, 0.0);
    clock.set_position(sw * 0.94, sh * 0.9965 - height, 0.0);
    clock.set_size(sw * 0.05, 0.0);
    if let Some(theme) = theme {
        clock.apply_theme(
            theme,
            "screen",
            "clock",
            theme_flags::ALL ^ theme_flags::TEXT,
        );
    }
    clock
}

/// Looks up the players' controllers (and their battery levels when
/// `levels`, else the levels already known are kept), then follows the
/// `power_supply` reports when one shown reports a level. No allocation.
fn refresh_pads(o: &mut Overlays, levels: bool) {
    let mut players = [None; MAX_PLAYERS];
    let generation = copy_players(&mut players);
    let show_levels = o.settings.indicators.controller_battery;
    let mut pads = [None; MAX_PLAYERS];
    for (slot, player) in pads.iter_mut().zip(players.iter()) {
        let Some(player) = player else { continue };
        if player.index < 0 || player.index >= MAX_PLAYERS as i32 {
            continue;
        }
        let known = o
            .pads
            .iter()
            .flatten()
            .find(|p| p.device_id == player.device_id)
            .map(|p| p.battery_level);
        let battery_level = match known {
            Some(level) if !levels => level,
            _ if show_levels => pad_battery_level(player.device_id).unwrap_or(-1),
            _ => -1,
        };
        *slot = Some(PadInfo {
            device_id: player.device_id,
            is_wheel: player.is_wheel,
            battery_level,
        });
    }
    o.pads = pads;
    let guns = crate::core::gun_manager::gun_count();
    o.pads_seen = Some((generation, guns));
    if let Some(activity) = &mut o.activity {
        activity.set_pads(&o.pads);
        activity.set_guns(guns);
    }
    follow_batteries(o, true);
}

/// Whether the controller bar shows battery levels.
fn pad_levels_shown(o: &Overlays) -> bool {
    o.activity.is_some() && o.settings.indicators.controller_battery
}

/// Opens (when `open`) or closes the `power_supply` reports to match what
/// is shown: the device battery while one was found, the controllers'
/// levels while one shown reports a level or charges (its level shows as
/// soon as the charger is unplugged; review W2-9).
fn follow_batteries(o: &mut Overlays, open: bool) {
    use crate::core::input_manager::sysfs::BATTERY_CHARGING;
    let device =
        o.battery.is_some() && o.settings.indicators.battery != ShowBattery::No && o.has_battery;
    let pads = pad_levels_shown(o)
        && o.pads
            .iter()
            .flatten()
            .any(|p| p.battery_level >= 0 || p.battery_level == BATTERY_CHARGING);
    if !device && !pads {
        o.battery_source = StatusSource::Off;
        release_uevents(o);
    } else if open && matches!(o.battery_source, StatusSource::Off) {
        o.battery_source = follow_uevents(o);
    }
}

/// The players' controllers (see
/// `input_manager::copy_last_known_players`) and their generation.
fn copy_players(out: &mut [Option<PlayerDeviceInfo>; MAX_PLAYERS]) -> u32 {
    #[cfg(test)]
    if let Some(generation) = TEST_PADS.with(|t| {
        let t = t.borrow();
        let (generation, pads) = t.as_ref()?;
        out.fill(None);
        for (slot, pad) in out.iter_mut().zip(pads) {
            *slot = pad.map(|(player, _)| player);
        }
        Some(*generation)
    }) {
        return generation;
    }
    crate::core::input_manager::copy_last_known_players(out)
}

/// The players' generation (see `input_manager::players_generation`).
fn players_generation() -> u32 {
    #[cfg(test)]
    if let Some(generation) = TEST_PADS.with(|t| t.borrow().as_ref().map(|(g, _)| *g)) {
        return generation;
    }
    crate::core::input_manager::players_generation()
}

/// A controller's battery level (one sysfs read).
fn pad_battery_level(device_id: i32) -> Option<i32> {
    #[cfg(test)]
    if let Some(level) = TEST_PADS.with(|t| {
        let t = t.borrow();
        let (_, pads) = t.as_ref()?;
        TEST_READS.with(|r| r.set((r.get().0, r.get().1, r.get().2 + 1)));
        let pad = pads
            .iter()
            .flatten()
            .find(|(p, _)| p.device_id == device_id);
        Some(pad.map_or(-1, |(_, level)| *level))
    }) {
        return (level != -1).then_some(level);
    }
    crate::core::input_manager::joystick_battery_level(device_id)
}

/// Reads the network and battery states (the first reading, then the
/// minute tick): the network only while its changes are not watched, the
/// battery while one was found. Without a battery at the `first` reading,
/// the battery is not read again until the next first reading (`init`, a
/// theme change, the option turned on). Then opens the change reports of
/// what is shown.
fn refresh_status(o: &mut Overlays, first: bool) {
    let indicators = o.settings.indicators;
    if let Some(battery) = &mut o.battery {
        if indicators.network && (first || !o.network_source.is_watched()) {
            battery.set_network_connected(network_connected(false));
        }
        if indicators.battery != ShowBattery::No && (first || o.has_battery) {
            let info = device_battery(false);
            o.has_battery = info.has_battery;
            battery.set_battery_info(info);
        }

        if indicators.network && matches!(o.network_source, StatusSource::Off) {
            o.network_source = watch_status(StatusKind::Network);
        }
    }
    follow_batteries(o, true);
}

#[cfg(test)]
thread_local! {
    /// The network and battery states the tests see (none by default, so
    /// that frames do not depend on the machine running them).
    static TEST_STATUS: Cell<(bool, BatteryInfo)> = Cell::new((false, BatteryInfo::default()));
    /// How many times the tests' network, battery and controller battery
    /// states were read.
    static TEST_READS: Cell<(u32, u32, u32)> = const { Cell::new((0, 0, 0)) };
    /// The players the tests see (`None`: the input manager's): their
    /// generation, and each one's controller and battery level (-1: none).
    #[allow(clippy::type_complexity)]
    static TEST_PADS: RefCell<Option<(u32, Vec<Option<(PlayerDeviceInfo, i32)>>)>> =
        const { RefCell::new(None) };
    /// The backlight the tests see (none by default).
    static TEST_BACKLIGHT: RefCell<Option<(std::path::PathBuf, i32)>> =
        const { RefCell::new(None) };
}

/// Sets the network and battery states the tests see.
#[cfg(test)]
pub fn set_test_status(connected: bool, battery: BatteryInfo) {
    TEST_STATUS.with(|s| s.set((connected, battery)));
}

/// The backlight the brightness box follows (upstream 7f5010e5): looked
/// up once per run (backlights do not come and go while the frontend
/// runs); in tests, the one [`set_test_backlight`] gave.
fn backlight() -> Option<(std::path::PathBuf, i32)> {
    #[cfg(test)]
    {
        TEST_BACKLIGHT.with(|b| b.borrow().clone())
    }
    #[cfg(not(test))]
    {
        thread_local! {
            static FOUND: std::cell::OnceCell<Option<(std::path::PathBuf, i32)>> =
                const { std::cell::OnceCell::new() };
        }
        FOUND.with(|f| {
            f.get_or_init(|| system_status::first_backlight("/sys/class/backlight"))
                .clone()
        })
    }
}

/// The backlight's level (one small sysfs read), `-1` without one.
fn backlight_level() -> i32 {
    backlight().map_or(-1, |(path, max)| system_status::backlight_level(&path, max))
}

/// Sets the backlight the tests see.
#[cfg(test)]
pub fn set_test_backlight(backlight: Option<(std::path::PathBuf, i32)>) {
    TEST_BACKLIGHT.with(|b| *b.borrow_mut() = backlight);
}

/// The network state; `now`: a change was reported (not the cached one).
fn network_connected(now: bool) -> bool {
    #[cfg(test)]
    {
        let _ = now;
        TEST_READS.with(|r| r.set((r.get().0 + 1, r.get().1, r.get().2)));
        TEST_STATUS.with(Cell::get).0
    }
    #[cfg(not(test))]
    if now {
        system_status::network_connected_now()
    } else {
        system_status::network_connected()
    }
}

/// The battery state; `now`: a change was reported (not the cached one).
fn device_battery(now: bool) -> BatteryInfo {
    #[cfg(test)]
    {
        let _ = now;
        TEST_READS.with(|r| r.set((r.get().0, r.get().1 + 1, r.get().2)));
        TEST_STATUS.with(Cell::get).1
    }
    #[cfg(not(test))]
    if now {
        system_status::battery_now()
    } else {
        system_status::battery()
    }
}

/// The tests' change reports: an `eventfd` the test writes 1 (a change) or
/// 3 (a failure) to.
#[cfg(all(test, target_os = "linux"))]
mod test_source {
    use crate::core::sys::{EventFd, eventfd};
    use crate::core::wait_fds::Seen;
    use std::os::fd::{BorrowedFd, OwnedFd};

    pub fn open() -> std::io::Result<OwnedFd> {
        EventFd::new().map(OwnedFd::from)
    }

    pub fn filter(fd: BorrowedFd<'_>) -> Seen {
        match eventfd::take(fd) {
            Some(3) => Seen::Failed,
            Some(_) => Seen::Changed,
            None => Seen::Nothing,
        }
    }

    /// The shared uevent watch's: 1 is a `power_supply` change, 2 a
    /// backlight change, 3 a failure.
    pub fn uevent_filter(fd: BorrowedFd<'_>) -> Seen {
        match eventfd::take(fd) {
            Some(3) => Seen::Failed,
            Some(kinds) => {
                crate::core::components::system_status::events::note_uevent_kinds(
                    u8::try_from(kinds).unwrap_or(u8::MAX),
                );
                Seen::Changed
            }
            None => Seen::Nothing,
        }
    }
}

/// `Window::input`: the controller bar sees every input (it never
/// consumes one).
pub fn input(config: &InputConfig, input: Input) {
    if !is_active() {
        return;
    }
    with(|o| {
        let Some(activity) = &mut o.activity else {
            return;
        };
        let device = config.get_device_id();
        if device >= 0
            && !activity.has_pad(device)
            && o.pads_seen
                .is_none_or(|(generation, _)| generation != players_generation())
        {
            // a player's controller the bar has not seen yet (plugged in
            // since the last frame)
            refresh_pads(o, false);
        }
        let Some(activity) = &mut o.activity else {
            return;
        };
        activity.input(config, input);
        if activity.is_animating() {
            // turn it off again without a timer
            power_saver::wake_in(PLAYER_PAD_TIME_MS);
        }
    });
}

/// `Window::update`'s overlay part, at the start of the frame.
pub fn update(delta_time: i32) {
    if !is_active() {
        return;
    }
    // the change reports the main loop's wait got (network, battery,
    // volume): every watched descriptor belongs to an overlay
    #[cfg(target_os = "linux")]
    crate::core::wait_fds::dispatch();
    with(|o| {
        if o.settings.fps_limit > 0 {
            o.frame_start = get_ticks();
        }
        build(o);

        // the volume box
        if let Some(volume) = volume_info_component::take_pending_volume()
            && o.volume_armed
            && o.settings.volume_popup
        {
            o.volume
                .get_or_insert_with(VolumeInfoComponent::new)
                .show(volume);
        }
        o.volume_armed = true;
        if let Some(v) = &mut o.volume {
            v.update(delta_time);
        }
        if let Some(b) = &mut o.brightness {
            b.update(delta_time);
        }

        // the minute tick: clock text, network and batteries (seen by the
        // frames that run anyway; the main loop is woken for it only for
        // the clock, or states without change reports)
        if o.clock.is_some() || o.battery.is_some() || o.activity.is_some() {
            let now = time_util::now();
            let minute = now.div_euclid(60);
            if let Some(clock) = &mut o.clock
                && o.clock_minute != Some(minute)
            {
                o.clock_minute = Some(minute);
                let text = clock_text(now, o.settings.clock_12);
                if !text.is_empty() {
                    clock.set_text(&text);
                }
            }
            if o.status_minute != Some(minute) {
                let first = o.status_minute.is_none();
                refresh_status(o, first);
                if pad_levels_shown(o) && !first {
                    // the controllers' battery levels (drivers that do not
                    // report each level change)
                    refresh_pads(o, true);
                }
                o.status_minute = Some(minute);
            }
            let wants_minute = o.clock.is_some()
                || (o.battery.is_some() && o.network_source.is_polled())
                || o.battery_source.is_polled();
            if wants_minute {
                power_saver::wake_in(((60 - now.rem_euclid(60)) * 1000) as i32);
            }
        }

        // the controllers, when the players or the guns changed (two
        // thread-local reads per frame; with their levels when asked)
        if o.activity.is_some() {
            let seen = (players_generation(), crate::core::gun_manager::gun_count());
            match o.pads_seen {
                None => refresh_pads(o, true),
                Some(shown) if shown != seen => refresh_pads(o, false),
                Some(_) => {}
            }
            if let Some(activity) = &mut o.activity {
                activity.update(delta_time);
            }
        }
    });
}

/// `Window::render`'s clock, controller bar and battery indicator, drawn
/// after the help prompts. `gui_count` is the size of the GUI stack.
pub fn render(transform: &Transform, gui_count: usize) {
    if !is_active() {
        return;
    }
    with(|o| {
        let menu_open = gui_count >= 2;
        if (!menu_open || !o.settings.full_screen_menus)
            && let Some(clock) = &mut o.clock
        {
            clock.render(transform);
        }
        if (!menu_open || !o.settings.small_screen)
            && let Some(activity) = &mut o.activity
        {
            activity.render(transform);
        }
        if (!menu_open || !o.settings.full_screen_menus)
            && let Some(battery) = &mut o.battery
        {
            battery.render(transform);
        }
        renderer::set_matrix(transform);
    });
}

/// `Window::render`'s volume box (above the screensaver and the `screen`
/// extras).
pub fn render_top(transform: &Transform) {
    if !is_active() {
        return;
    }
    with(|o| {
        if let Some(volume) = &mut o.volume {
            volume.render(transform);
        }
        if let Some(brightness) = &mut o.brightness {
            brightness.render(transform);
        }
    });
}

/// Batocera's frame limit (`FpsLimit`), at the end of the frame: the wait
/// before the buffers are swapped.
pub fn end_frame() {
    if !is_active() {
        return;
    }
    let wait = with(|o| {
        let process = get_ticks().wrapping_sub(o.frame_start) as i32;
        fps_overlay::frame_wait(o.settings.fps_limit, process)
    })
    .flatten();
    if let Some(ms) = wait {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
    }
}

/// The clock's text (tests and diagnostics).
#[cfg(test)]
pub fn clock_shown() -> Option<String> {
    with(|o| o.clock.as_ref().map(|c| c.text().to_owned())).flatten()
}

/// Whether the volume box is showing.
#[cfg(test)]
pub fn volume_showing() -> bool {
    with(|o| o.volume.as_ref().is_some_and(|v| v.is_showing())).unwrap_or(false)
}

/// Drops every overlay and the theme (tests).
#[cfg(test)]
pub fn reset() {
    drop(STATE.with(|s| s.borrow_mut().take()));
    THEME.with(|t| t.borrow_mut().take());
    ACTIVE.with(|a| a.set(false));
    VOLUME_WATCHED.with(|w| w.set(false));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;

    const KEYS: &[&str] = &[
        "DrawClock",
        "ClockMode12",
        "ShowControllerActivity",
        "ShowControllerBattery",
        "ShowNetworkIndicator",
        "ShowBattery",
        "VolumePopup",
        "BrightnessPopup",
        "FpsLimit",
    ];

    fn all_off() {
        settings::set_bool("DrawClock", false);
        settings::set_bool("ShowControllerActivity", false);
        settings::set_bool("ShowNetworkIndicator", false);
        settings::set_string("ShowBattery", "");
        settings::set_bool("VolumePopup", false);
        settings::set_int("FpsLimit", 0);
    }

    fn restore() {
        settings::set_bool("DrawClock", true);
        settings::set_bool("ClockMode12", false);
        settings::set_bool("ShowControllerActivity", true);
        settings::set_bool("ShowControllerBattery", true);
        settings::set_bool("ShowNetworkIndicator", true);
        settings::set_string("ShowBattery", "text");
        settings::set_bool("VolumePopup", true);
        settings::set_bool("BrightnessPopup", true);
        settings::set_int("FpsLimit", 0);
        reset();
    }

    #[test]
    fn batocera_defaults_turn_the_overlays_on() {
        let _lock = test_util::settings_lock();
        let _ = KEYS;
        restore();
        let s = OverlaySettings::read();
        assert!(s.clock && !s.clock_12);
        assert!(s.indicators.controller_activity && s.indicators.controller_battery);
        assert!(s.indicators.network);
        assert_eq!(s.indicators.battery, ShowBattery::Text);
        assert!(s.volume_popup);
        assert_eq!(s.fps_limit, 0);
        assert!(s.any());
    }

    #[test]
    fn all_off_costs_one_flag_and_draws_nothing() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        all_off();
        on_theme_changed(None);
        assert!(!is_active());
        assert!(STATE.with(|s| s.borrow().is_none()));
        update(16);
        render(&Transform::IDENTITY, 1);
        render_top(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
        // a volume change is not shown either
        volume_info_component::notify_volume_changed(20);
        update(16);
        assert!(!volume_showing());
        let _ = volume_info_component::take_pending_volume();
        restore();
    }

    #[test]
    fn clock_shows_the_time_at_the_bottom_right() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        all_off();
        settings::set_bool("DrawClock", true);
        on_theme_changed(None);
        assert!(is_active());
        update(16);
        let text = clock_shown().expect("clock built");
        assert_eq!(text.len(), 5, "{text}");
        assert_eq!(&text[2..3], ":");
        render(&Transform::IDENTITY, 1);
        let frame = rec.frame();
        assert!(!frame.is_empty());
        let x = frame[0].verts[0].pos.x;
        assert!(x > 1280.0 * 0.9, "{x}");

        // hidden under a menu only with full-screen menus
        render(&Transform::IDENTITY, 2);
        assert!(!rec.frame().is_empty());
        settings::set_string("FullScreenMenu", "true");
        refresh();
        render(&Transform::IDENTITY, 2);
        assert!(rec.frame().is_empty());
        settings::set_string("FullScreenMenu", "");

        settings::set_bool("ClockMode12", true);
        refresh();
        update(16);
        assert!(clock_shown().unwrap().ends_with('M'));
        restore();
    }

    #[test]
    fn a_retropie_theme_lends_its_help_color_to_the_clock() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        let theme = test_util::theme(
            r#"<view name="system"><helpsystem name="help"><textColor>123456FF</textColor></helpsystem></view>"#,
        );
        let color_of = |mut clock: TextComponent| {
            clock.set_text("12:34");
            clock.render(&Transform::IDENTITY);
            let frame = rec.frame();
            frame.iter().find(|c| c.texture.is_some()).unwrap().verts[0].col
        };
        assert_eq!(color_of(make_clock(Some(&theme))), 0x123456FF);
        assert_eq!(color_of(make_clock(None)), CLOCK_COLOR);
    }

    #[test]
    fn volume_changes_show_the_box_except_the_first_frame() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        all_off();
        settings::set_bool("VolumePopup", true);
        on_theme_changed(None);
        init();
        // a change before the first frame (the volume restored at startup)
        volume_info_component::notify_volume_changed(40);
        update(16);
        assert!(!volume_showing());

        volume_info_component::notify_volume_changed(45);
        update(16);
        assert!(volume_showing());
        render_top(&Transform::IDENTITY);
        assert!(!rec.frame().is_empty());
        assert!(!power_saver::get_state());

        update(volume_info_component::VISIBLE_TIME + volume_info_component::FADE_TIME + 1);
        assert!(!volume_showing());

        // turned off while showing: hidden at once
        volume_info_component::notify_volume_changed(50);
        update(16);
        assert!(volume_showing());
        settings::set_bool("VolumePopup", false);
        refresh();
        assert!(!volume_showing());
        assert!(!is_active());
        restore();
    }

    /// Upstream 7f5010e5: the brightness box shows a change the kernel
    /// reports, not the first reading; nothing without a backlight.
    #[cfg(target_os = "linux")]
    #[test]
    fn brightness_changes_show_the_brightness_box() {
        use crate::core::wait_fds;

        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        crate::core::power_saver::set_refresh_hook(None);
        let post = |value: u64| {
            with(|o| match &o.uevents {
                StatusSource::Watched(w) => {
                    assert_eq!(rustix::io::write(w.fd(), &value.to_ne_bytes()), Ok(8));
                }
                other => panic!("not watched: {other:?}"),
            })
            .unwrap();
            let mut pollfds = Vec::new();
            wait_fds::add_to_poll_set(&mut pollfds);
            let _ = crate::core::sys::poll(&mut pollfds, 1000);
            wait_fds::take_poll_results(&pollfds);
        };
        let showing = || {
            with(|o| {
                o.brightness
                    .as_ref()
                    .is_some_and(LevelInfoComponent::is_showing)
            })
            .unwrap_or(false)
        };

        all_off();
        settings::set_bool("BrightnessPopup", true);
        // no backlight: off, nothing opened
        set_test_backlight(None);
        on_theme_changed(None);
        assert!(!is_active());

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("brightness");
        std::fs::write(&file, "100").unwrap();
        set_test_backlight(Some((file.clone(), 200)));
        on_theme_changed(None);
        assert!(is_active());
        assert!(with(|o| o.brightness_source.is_watched()).unwrap());
        // the first reading is not shown
        assert_eq!(with(|o| o.brightness_level).unwrap(), 50);
        update(16);
        assert!(!showing());

        std::fs::write(&file, "150").unwrap();
        post(2);
        update(16);
        assert!(showing());
        render_top(&Transform::IDENTITY);
        assert!(!rec.frame().is_empty());
        let label = with(|o| o.brightness.as_ref().unwrap().label_text()).unwrap();
        assert_eq!(label, "75%");

        // the screen turned off: hidden
        std::fs::write(&file, "0").unwrap();
        post(2);
        update(16);
        assert!(!showing());

        // turned off: the reports closed
        settings::set_bool("BrightnessPopup", false);
        refresh();
        assert_eq!(wait_fds::add_to_poll_set(&mut Vec::new()), 0);
        set_test_backlight(None);
        restore();
    }

    /// The device battery, the controllers' batteries and the brightness
    /// box follow ONE uevent socket: opened with the first of them, each
    /// report going only to the kind it is about, closed with the last.
    #[cfg(target_os = "linux")]
    #[test]
    fn batteries_and_backlight_share_one_uevent_socket() {
        use crate::core::wait_fds;

        let _lock = test_util::settings_lock();
        let _rec = test_util::Recorder::install(1280, 720);
        crate::core::power_saver::set_refresh_hook(None);
        let reads = || TEST_READS.with(Cell::get);
        let post = |value: u64| {
            with(|o| match &o.uevents {
                StatusSource::Watched(w) => {
                    assert_eq!(rustix::io::write(w.fd(), &value.to_ne_bytes()), Ok(8));
                }
                other => panic!("not watched: {other:?}"),
            })
            .unwrap();
            let mut pollfds = Vec::new();
            wait_fds::add_to_poll_set(&mut pollfds);
            let _ = crate::core::sys::poll(&mut pollfds, 1000);
            wait_fds::take_poll_results(&pollfds);
        };
        let watches = || wait_fds::add_to_poll_set(&mut Vec::new());

        all_off();
        set_test_status(
            false,
            BatteryInfo {
                has_battery: true,
                level: 50,
                is_charging: false,
            },
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("brightness");
        std::fs::write(&file, "100").unwrap();
        set_test_backlight(Some((file.clone(), 200)));
        settings::set_string("ShowBattery", "text");
        settings::set_bool("BrightnessPopup", true);
        on_theme_changed(None);
        update(16);
        assert!(
            with(|o| matches!(o.battery_source, StatusSource::Shared)
                && matches!(o.brightness_source, StatusSource::Shared))
            .unwrap()
        );
        assert_eq!(watches(), 1, "one socket for both");

        // a backlight report: the battery is not read again
        let before = reads();
        std::fs::write(&file, "150").unwrap();
        post(2);
        update(16);
        // (at most the minute tick's reading)
        assert!(reads().1 <= before.1 + 1);
        assert_eq!(with(|o| o.brightness_level).unwrap(), 75);
        // a power_supply report: the backlight is not read again
        std::fs::write(&file, "50").unwrap();
        post(1);
        update(16);
        assert!(reads().1 > before.1);
        assert_eq!(with(|o| o.brightness_level).unwrap(), 75);

        // the brightness box off: still open for the battery
        settings::set_bool("BrightnessPopup", false);
        refresh();
        assert_eq!(watches(), 1);
        // the battery off too: closed
        settings::set_string("ShowBattery", "");
        refresh();
        assert_eq!(watches(), 0);
        assert!(with(|o| matches!(o.uevents, StatusSource::Off)).unwrap_or(true));

        // a failure: the battery read once a minute, the box hidden
        settings::set_string("ShowBattery", "text");
        settings::set_bool("BrightnessPopup", true);
        refresh();
        update(16);
        assert_eq!(watches(), 1);
        post(3);
        update(16);
        assert!(with(|o| o.battery_source.is_polled() && o.brightness_source.is_polled()).unwrap());
        assert_eq!(watches(), 0);
        set_test_backlight(None);
        set_test_status(false, BatteryInfo::default());
        restore();
    }

    #[test]
    fn frame_limit_waits_after_the_frame() {
        let _lock = test_util::settings_lock();
        let _rec = test_util::Recorder::install(1280, 720);
        all_off();
        settings::set_int("FpsLimit", 25);
        on_theme_changed(None);
        assert!(is_active());
        let start = std::time::Instant::now();
        update(16);
        end_frame();
        assert!(start.elapsed() >= std::time::Duration::from_millis(30));
        restore();
    }

    #[test]
    fn indicators_follow_their_settings() {
        let _lock = test_util::settings_lock();
        let _rec = test_util::Recorder::install(1280, 720);
        all_off();
        settings::set_bool("ShowControllerActivity", true);
        on_theme_changed(None);
        update(16);
        assert!(with(|o| o.activity.is_some()).unwrap());
        assert!(with(|o| o.battery.is_none()).unwrap());

        settings::set_bool("ShowNetworkIndicator", true);
        refresh();
        update(16);
        assert!(with(|o| o.battery.is_some()).unwrap());
        // disconnected (the tests' default): nothing drawn
        render(&Transform::IDENTITY, 1);
        assert!(_rec.frame().is_empty());

        // connected, with a battery: the icons at the top right, read at
        // the first frame after the option was turned on
        set_test_status(
            true,
            BatteryInfo {
                has_battery: true,
                level: 80,
                is_charging: false,
            },
        );
        settings::set_string("ShowBattery", "icon");
        refresh();
        update(16);
        // the icons load in the background: a few frames at most
        let mut frame = Vec::new();
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            render(&Transform::IDENTITY, 1);
            frame = _rec.frame();
            frame.len() == 2
        });

        assert_eq!(frame.len(), 2, "network and battery icons");
        assert!(frame.iter().all(|c| c.texture.is_some()));
        assert!(frame[0].verts[0].pos.y < 720.0 * 0.1);
        set_test_status(false, BatteryInfo::default());

        settings::set_bool("ShowControllerActivity", false);
        settings::set_bool("ShowNetworkIndicator", false);
        settings::set_string("ShowBattery", "");
        refresh();
        assert!(!is_active());
        restore();
    }

    /// The network and battery follow the kernel's change reports, watched
    /// by the main loop's wait, opened only while shown.
    #[cfg(target_os = "linux")]
    #[test]
    fn indicators_follow_the_change_reports() {
        use crate::core::wait_fds;

        let _lock = test_util::settings_lock();
        let _rec = test_util::Recorder::install(1280, 720);
        crate::core::power_saver::set_refresh_hook(None);
        let reads = || TEST_READS.with(Cell::get);
        let post = |source: fn(&Overlays) -> &StatusSource, value: u64| {
            with(|o| match source(o) {
                StatusSource::Watched(w) => {
                    assert_eq!(rustix::io::write(w.fd(), &value.to_ne_bytes()), Ok(8));
                }
                other => panic!("not watched: {other:?}"),
            })
            .unwrap();
        };
        // one wait of the evdev backend
        let wait = || {
            let mut pollfds = Vec::new();
            let added = wait_fds::add_to_poll_set(&mut pollfds);
            let _ = crate::core::sys::poll(&mut pollfds, 1000);
            (added, wait_fds::take_poll_results(&pollfds))
        };

        all_off();
        set_test_status(
            false,
            BatteryInfo {
                has_battery: true,
                level: 50,
                is_charging: false,
            },
        );
        settings::set_bool("ShowNetworkIndicator", true);
        settings::set_string("ShowBattery", "text");
        on_theme_changed(None);
        update(16);
        assert!(with(|o| o.network_source.is_watched() && o.battery_source.is_watched()).unwrap());
        let start = reads();

        // the network changed: read at the next frame, the battery not
        post(|o| &o.network_source, 1);
        assert_eq!(wait(), (2, true));
        update(16);
        let after = reads();
        assert_eq!(after.0, start.0 + 1);
        assert!(after.1 <= start.1 + 1, "the battery only on a minute tick");
        post(|o| &o.uevents, 1);
        assert_eq!(wait(), (2, true));
        update(16);
        assert!(reads().1 > after.1);

        // a report that fails: read once a minute instead, nothing polled
        post(|o| &o.network_source, 3);
        assert_eq!(wait(), (2, true));
        update(16);
        assert!(with(|o| o.network_source.is_polled()).unwrap());
        assert_eq!(wait_fds::add_to_poll_set(&mut Vec::new()), 1);

        // no battery: its reports are closed
        set_test_status(false, BatteryInfo::default());
        post(|o| &o.uevents, 1);
        assert_eq!(wait(), (1, true));
        update(16);
        assert!(with(|o| matches!(o.battery_source, StatusSource::Off)).unwrap());
        assert_eq!(wait_fds::add_to_poll_set(&mut Vec::new()), 0);
        // init tries the network's reports again
        init();
        update(16);
        assert!(with(|o| o.network_source.is_watched()).unwrap());

        // turned off: closed
        settings::set_bool("ShowNetworkIndicator", false);
        settings::set_string("ShowBattery", "");
        refresh();
        assert_eq!(wait_fds::add_to_poll_set(&mut Vec::new()), 0);
        restore();
    }

    /// The controller bar follows the players when they change (no
    /// polling), and their battery levels through the `power_supply`
    /// reports, opened only while a shown controller reports a level.
    #[cfg(target_os = "linux")]
    #[test]
    fn controller_batteries_follow_the_change_reports() {
        use crate::core::wait_fds;

        let _lock = test_util::settings_lock();
        let _rec = test_util::Recorder::install(1280, 720);
        crate::core::power_saver::set_refresh_hook(None);
        let pad_reads = || TEST_READS.with(Cell::get).2;
        let pad = |device_id, level| {
            Some((
                PlayerDeviceInfo {
                    index: 0,
                    device_id,
                    is_wheel: false,
                },
                level,
            ))
        };
        let set_pads =
            |generation, pads| TEST_PADS.with(|t| *t.borrow_mut() = Some((generation, pads)));
        let levels = || with(|o| o.pads.map(|p| p.map(|p| p.battery_level))).unwrap();
        let report = || {
            with(|o| match &o.uevents {
                StatusSource::Watched(w) => {
                    assert_eq!(rustix::io::write(w.fd(), &1u64.to_ne_bytes()), Ok(8));
                }
                other => panic!("not watched: {other:?}"),
            })
            .unwrap();
            let mut pollfds = Vec::new();
            let added = wait_fds::add_to_poll_set(&mut pollfds);
            let _ = crate::core::sys::poll(&mut pollfds, 1000);
            assert!(wait_fds::take_poll_results(&pollfds));
            added
        };

        // (not across a minute tick, which reads the levels too)
        let second = time_util::now().rem_euclid(60);
        if second >= 58 {
            std::thread::sleep(std::time::Duration::from_secs((61 - second) as u64));
        }
        all_off();
        set_pads(1, vec![pad(7, 60)]);
        settings::set_bool("ShowControllerActivity", true);
        settings::set_bool("ShowControllerBattery", true);
        on_theme_changed(None);
        let start = pad_reads();
        update(16);
        // looked up with its level at the first frame, the reports opened
        assert_eq!(pad_reads(), start + 1);
        assert_eq!(levels()[0], Some(60));
        assert!(with(|o| o.battery_source.is_watched()).unwrap());
        // nothing changed: nothing read
        update(16);
        update(16);
        assert_eq!(pad_reads(), start + 1);

        // a power_supply change: the level read again at the next frame
        set_pads(1, vec![pad(7, 55)]);
        assert_eq!(report(), 1);
        update(16);
        assert_eq!(pad_reads(), start + 2);
        assert_eq!(levels()[0], Some(55));

        // a new player: looked up at the next frame (its level read, the
        // known one kept)
        set_pads(2, vec![pad(7, 50), pad(8, -1)]);
        update(16);
        assert_eq!(pad_reads(), start + 3);
        assert_eq!(levels()[..2], [Some(55), Some(-1)]);

        // charging: no level shown, the reports kept (the charger
        // unplugged is a report too, review W2-9)
        let charging = crate::core::input_manager::sysfs::BATTERY_CHARGING;
        set_pads(3, vec![pad(7, charging), pad(8, -1)]);
        assert_eq!(report(), 1);
        update(16);
        assert_eq!(levels()[0], Some(charging));
        assert!(with(|o| o.battery_source.is_watched()).unwrap());
        set_pads(3, vec![pad(7, 45), pad(8, -1)]);
        assert_eq!(report(), 1);
        update(16);
        assert_eq!(levels()[0], Some(45));

        // no level left: the reports are closed
        set_pads(4, vec![pad(8, -1)]);
        update(16);
        assert!(with(|o| matches!(o.battery_source, StatusSource::Off)).unwrap());
        assert_eq!(wait_fds::add_to_poll_set(&mut Vec::new()), 0);

        // a level again, then the option turned off: closed, not read
        set_pads(5, vec![pad(7, 40)]);
        update(16);
        assert!(with(|o| o.battery_source.is_watched()).unwrap());
        settings::set_bool("ShowControllerBattery", false);
        refresh();
        assert!(with(|o| matches!(o.battery_source, StatusSource::Off)).unwrap());
        let reads = pad_reads();
        update(16);
        assert_eq!(pad_reads(), reads);
        assert_eq!(levels()[0], Some(-1));

        TEST_PADS.with(|t| t.borrow_mut().take());
        restore();
    }

    /// The UI SETTINGS and OTHER SETTINGS rows (`menu_stubs`).
    #[test]
    fn menu_rows_set_the_overlays() {
        use crate::app::guis::gui_settings::GuiSettings;
        use crate::app::guis::gui_settings::test_util::{Env, labels, options};
        use crate::app::guis::menu_stubs::{self, MenuFlags};
        use crate::core::components::switch_component::SwitchComponent;

        let _env = Env::new();
        restore();
        let flags = Rc::new(MenuFlags::default());

        let mut s = GuiSettings::new("UI SETTINGS");
        menu_stubs::ui_display_rows(&mut s, &flags);
        let mut expected = vec!["SHOW CLOCK", "SHOW CLOCK IN 12-HOUR FORMAT"];
        if system_status::battery().has_battery {
            expected.push("SHOW BATTERY STATUS");
        }
        expected.extend(["SHOW NETWORK INDICATOR", "SHOW OVERLAY WHEN VOLUME CHANGES"]);
        assert_eq!(labels(s.menu()), expected);

        // SHOW CLOCK off: saved and applied when the menu closes
        on_theme_changed(None);
        update(16);
        assert!(clock_shown().is_some());
        let switch = crate::app::guis::gui_settings::test_util::row_component(s.menu(), 0);
        switch
            .borrow_mut()
            .as_any_mut()
            .downcast_mut::<SwitchComponent>()
            .unwrap()
            .set_state(false);
        s.save();
        assert!(!settings::get_bool("DrawClock"));
        assert!(clock_shown().is_none());

        let mut s = GuiSettings::new("OTHER SETTINGS");
        settings::set_int("FpsLimit", 45);
        menu_stubs::video_options_rows(&mut s, &flags);
        assert_eq!(labels(s.menu()), ["FPS LIMIT"]);
        let (names, selected) = options::<i32>(s.menu(), 0);
        assert_eq!(
            names,
            [
                "NO", "25", "30", "50", "60", "75", "90", "100", "120", "144", "45"
            ]
        );
        assert_eq!(selected, [45]);
        restore();
    }
}
