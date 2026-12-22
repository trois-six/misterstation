//! Light guns (Batocera's `GunManager`, I12, and the Sinden border of
//! `Window::renderSindenBorders`, I13). Not part of RetroPie ES.
//!
//! A light gun is an input device udev marks `ID_INPUT_GUN=1` (Batocera's
//! udev rules; `ID_INPUT_GUN_NEED_BORDERS=1` for a Sinden, which finds the
//! screen by a white border) with absolute X and Y axes. Without those
//! rules (MiSTer Linux, a PC), a device of a gun Batocera's rules or
//! Main_MiSTer's quirks know, by its USB ids or name, is a gun
//! (`sysfs::gun_node`, `input_manager::light_guns`), one gun per USB
//! device whatever its number of event nodes. For each gun:
//!
//! * its d-pad (`BTN_5`..`BTN_8`), start (`BTN_MIDDLE`) and select
//!   (`BTN_1`) are ES inputs of the fixed gun configuration
//!   ([`DEVICE_GUN`]); the trigger (`BTN_LEFT`) and the second button
//!   (`BTN_RIGHT`) are the mouse's buttons 1 and 3 (confirm and back), as
//!   SDL reports them for Batocera;
//! * a raw Sinden is read from its mouse and its joystick nodes: its
//!   driver forces the joystick mode (the only one MiSTerStation
//!   supports), but the gun reports on its mouse until the driver set it
//!   up, and a system's driver (a desktop) may keep the mouse mode, the
//!   pointer then coming from the mouse node; in joystick mode its buttons
//!   1 to 10 take the same roles (trigger confirm, the off screen trigger,
//!   pump and left side buttons back, front right Start, rear right
//!   Select, the d-pad), sent by the gun manager on every platform;
//! * `GunMenuNavigation` ([`MENU_NAVIGATION`], on by default, the owner's
//!   decision) off: the guns neither move the pointer nor send inputs;
//! * the guns are numbered by their sysfs path, the names of
//!   `global.lightgun1` to `4` first ([`ORDER_KEYS`], [`renumber_guns`]);
//! * a crosshair (`:/gun.png`) is drawn where it aims, tinted per gun when
//!   there are several (the gun's own color when it has one), hidden 5 s after its last move or button;
//! * `KEY_CONFIG` (the Sinden's calibration) shows "CALIBRATING GUN";
//! * "connected" / "disconnected" toasts (`ShowGunsNotifications`).
//!
//! # Cost (lean redesign)
//!
//! Batocera keeps a libudev monitor and polls it every frame, and reads
//! each gun's position with two `ioctl`s per frame. Here:
//!
//! * no gun: nothing is kept (no fd, no thread). The scan
//!   ([`rescan`]) lists `/sys/class/input` and reads udev's database entry
//!   of each event node (small files in RAM, well under 1 ms) and, where
//!   Batocera's gun rules are missing (MiSTer Linux), the input device of
//!   the nodes udev does not mark a gun (`sysfs::gun_node`: its `uevent`,
//!   one more small read each, none on a Batocera installation; for a
//!   gun's nodes, their USB device too), at [`init`] (start, return from
//!   a game) and on each joystick hotplug;
//! * guns present: one thread blocked in `poll` on their event nodes reads
//!   their events and hands them to the UI thread (one wake per burst,
//!   coalesced); a last wake 5 s after the last event hides the
//!   crosshairs. Positions come from the `ABS_X` / `ABS_Y` events.
//!
//! A gun plugged while no joystick is plugged or removed is found at the
//! next scan; the event source can call [`rescan`] on any `/dev/input`
//! change to find it at once (see the porting notes).
//!
//! The window draws [`render_borders`] (before the help prompts) and
//! [`render_overlays`] (last). A gun moving by more than `GunMoveTolerence`
//! moves the mouse pointer (hovering, the pointer not shown), and its
//! trigger clicks where it aims (`core::mouse`, I8); in a menu a shot that hits
//! no element confirms the selected row (owner's decision, `mouse::gun_menu_shot`).

use std::cell::RefCell;
use std::os::fd::{AsFd, OwnedFd};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::components::text_component::TextComponent;
use super::gui_component::GuiComponent;
use super::input_config::{DEVICE_GUN, Input, InputType};
use super::input_manager;
use super::input_manager::{light_guns, sysfs};
use super::math::{Transform, Vec2};
use super::renderer::{self, Vertex};
use super::resources::font::{Alignment, Font, font_size_medium};
use super::resources::texture_resource::TextureResource;
use super::settings;
use super::system_conf;
use super::window;
use crate::core::locale::tr;
use crate::core::sys::input::{self, InputEvent};
use crate::core::sys::{self, EventFd};

/// Linux input codes (`linux/input-event-codes.h`).
pub mod codes {
    pub const EV_KEY: u16 = 0x01;
    pub const EV_ABS: u16 = 0x03;
    pub const ABS_X: u16 = 0x00;
    pub const ABS_Y: u16 = 0x01;
    pub const KEY_CONFIG: u16 = 171;
    pub const BTN_1: u16 = 0x101;
    pub const BTN_5: u16 = 0x105;
    pub const BTN_6: u16 = 0x106;
    pub const BTN_7: u16 = 0x107;
    pub const BTN_8: u16 = 0x108;
    pub const BTN_LEFT: u16 = 0x110;
    pub const BTN_RIGHT: u16 = 0x111;
    pub const BTN_MIDDLE: u16 = 0x112;
}
use codes::*;

/// A crosshair is hidden this long after the gun's last event
/// (`Gun::isLastTickElapsed`).
pub const CROSSHAIR_TIMEOUT: Duration = Duration::from_millis(5000);

/// `_gunAimColors`: the crosshair colors when there are several guns.
const GUN_AIM_COLORS: [u32; 6] = [
    0xFFFFFF00, 0xFFFF00FF, 0xFF00FFFF, 0xFF0000FF, 0xFFFF0000, 0xFF00FF00,
];

/// One `struct input_event` of a gun (type, code, value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// The range of an absolute axis (`struct input_absinfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxisRange {
    pub minimum: i32,
    pub maximum: i32,
}

impl AxisRange {
    /// `(value - minimum) / (maximum - minimum)`.
    fn normalize(&self, value: i32) -> f32 {
        let span = self.maximum - self.minimum;
        if span == 0 {
            return 0.0;
        }
        (value - self.minimum) as f32 / span as f32
    }
}

/// `GunData`: the buttons and the aimed position of a gun.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GunData {
    /// Normalized position (0 to 1), -1 before the first report.
    pub x: f32,
    pub y: f32,
    pub l_button: bool,
    pub r_button: bool,
    pub m_button: bool,
    pub start: bool,
    pub select: bool,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    /// A Sinden in joystick mode: its trigger, mouse button 1 (confirm)
    /// where it aims, sent by the gun manager on every platform (SDL
    /// reports a gun's mouse buttons only).
    pub joy_ok: bool,
    /// A Sinden in joystick mode: its back buttons (off screen trigger and
    /// pump, front left, rear left), mouse button 3 (back).
    pub joy_back: bool,
}

/// What a burst of events asked about calibration (`readGunEvents`'s
/// return value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Calibration {
    Start,
    Stop,
}

/// One event node a gun is read from, with its axes' ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GunInput {
    /// `/dev/input/eventN`.
    pub devnode: String,
    pub x_range: AxisRange,
    pub y_range: AxisRange,
}

/// `Gun`.
#[derive(Debug, Clone)]
pub struct Gun {
    pub index: usize,
    pub name: String,
    /// The gun's own crosshair color ([`gun_color`]), 0 for none.
    pub color: u32,
    /// Its sysfs path, which orders the guns.
    pub syspath: String,
    /// `/dev/input/eventN`: the gun's first node, which names it.
    pub devnode: String,
    /// A Sinden: draw the white border it needs.
    pub need_borders: bool,
    pub data: GunData,
    /// The nodes read, `devnode` first: one, but a raw Sinden's mouse and
    /// joystick nodes (whichever mode the driver set, the gun reports on
    /// one of them).
    inputs: Vec<GunInput>,
    /// The joystick buttons of a Sinden in joystick mode held, bit `n` for
    /// button `n + 1` ([`light_guns::SINDEN_JOYSTICK_BUTTONS`]).
    joy_held: u16,
    last_tick: Option<Instant>,
    is_calibrating: bool,
}

/// What a Sinden's joystick-mode button does in the menus (the trigger
/// confirms; the off screen trigger, the pump and the left side buttons go
/// back; front right is Start and rear right Select, as in Main_MiSTer's
/// menu map; the d-pad moves), with Sinden's default `JoystickModeButton*`
/// table, which MiSTerStation never changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JoyRole {
    Ok,
    Back,
    Start,
    Select,
    Up,
    Down,
    Left,
    Right,
}

const fn joy_role(button: light_guns::SindenButton) -> JoyRole {
    use light_guns::SindenButton as B;
    match button {
        B::Trigger => JoyRole::Ok,
        B::TriggerOffscreen | B::FrontLeft | B::RearLeft => JoyRole::Back,
        B::FrontRight => JoyRole::Start,
        B::RearRight => JoyRole::Select,
        B::Up => JoyRole::Up,
        B::Down => JoyRole::Down,
        B::Left => JoyRole::Left,
        B::Right => JoyRole::Right,
    }
}

impl Gun {
    /// `readGunEvents` and `updateGunPosition`: applies a burst of events
    /// of the gun's first node (the tests).
    #[cfg(test)]
    pub fn apply(&mut self, events: &[RawEvent], now: Instant) -> Option<Calibration> {
        let ranges = self.inputs.first().map(|i| (i.x_range, i.y_range));
        self.apply_ranged(events, ranges, now)
    }

    /// [`Self::apply`] for the events of the gun's node `devnode`.
    pub fn apply_from(
        &mut self,
        devnode: &str,
        events: &[RawEvent],
        now: Instant,
    ) -> Option<Calibration> {
        let ranges = self
            .inputs
            .iter()
            .find(|i| i.devnode == devnode)
            .map(|i| (i.x_range, i.y_range));
        self.apply_ranged(events, ranges, now)
    }

    /// Whether `devnode` is one of the gun's nodes.
    #[must_use]
    pub fn reads(&self, devnode: &str) -> bool {
        self.inputs.iter().any(|i| i.devnode == devnode)
    }

    /// The gun's nodes, `devnode` first (the tests).
    #[cfg(test)]
    #[must_use]
    pub fn inputs(&self) -> &[GunInput] {
        &self.inputs
    }

    /// A Sinden's joystick-mode button pressed or released: the held
    /// buttons, then the roles they give.
    fn apply_joystick_button(&mut self, button: light_guns::SindenButton, code: u16, down: bool) {
        let Some(index) = light_guns::SINDEN_JOYSTICK_BUTTONS
            .iter()
            .position(|&(c, _)| c == code)
        else {
            return;
        };
        let bit = 1u16 << index;
        if down {
            self.joy_held |= bit;
        } else {
            self.joy_held &= !bit;
        }
        let role = joy_role(button);
        // a role held while any of its buttons is
        let held = light_guns::SINDEN_JOYSTICK_BUTTONS
            .iter()
            .enumerate()
            .any(|(i, &(_, b))| self.joy_held & (1 << i) != 0 && joy_role(b) == role);
        let d = &mut self.data;
        let field = match role {
            JoyRole::Ok => &mut d.joy_ok,
            JoyRole::Back => &mut d.joy_back,
            JoyRole::Start => &mut d.start,
            JoyRole::Select => &mut d.select,
            JoyRole::Up => &mut d.dpad_up,
            JoyRole::Down => &mut d.dpad_down,
            JoyRole::Left => &mut d.dpad_left,
            JoyRole::Right => &mut d.dpad_right,
        };
        *field = held;
    }

    fn apply_ranged(
        &mut self,
        events: &[RawEvent],
        ranges: Option<(AxisRange, AxisRange)>,
        now: Instant,
    ) -> Option<Calibration> {
        let mut calibration = None;
        for ev in events {
            match ev.kind {
                EV_KEY => {
                    self.last_tick = Some(now);
                    let down = ev.value != 0;
                    // a Sinden (the gun needing the border) in joystick mode
                    if self.need_borders
                        && let Some(button) = light_guns::sinden_joystick_button(ev.code)
                    {
                        self.apply_joystick_button(button, ev.code, down);
                        continue;
                    }
                    match ev.code {
                        KEY_CONFIG => {
                            // starting / stopping calibration
                            self.is_calibrating = ev.value == 1;
                            calibration = Some(if self.is_calibrating {
                                Calibration::Start
                            } else {
                                Calibration::Stop
                            });
                        }
                        BTN_LEFT => self.data.l_button = down,
                        BTN_RIGHT => self.data.r_button = down,
                        BTN_MIDDLE => self.data.start = down,
                        BTN_1 => self.data.select = down,
                        BTN_5 => self.data.dpad_up = down,
                        BTN_6 => self.data.dpad_down = down,
                        BTN_7 => self.data.dpad_left = down,
                        BTN_8 => self.data.dpad_right = down,
                        _ => {}
                    }
                }
                EV_ABS if ev.code == ABS_X || ev.code == ABS_Y => {
                    let Some((x_range, y_range)) = ranges else {
                        continue;
                    };
                    let (pos, range) = if ev.code == ABS_X {
                        (&mut self.data.x, x_range)
                    } else {
                        (&mut self.data.y, y_range)
                    };
                    let value = range.normalize(ev.value);
                    if value != *pos {
                        *pos = value;
                        self.last_tick = Some(now);
                    }
                }
                _ => {}
            }
        }
        calibration
    }

    /// `isLastTickElapsed`: no event for 5 s (never while calibrating).
    pub fn is_last_tick_elapsed(&self, now: Instant) -> bool {
        if self.is_calibrating {
            return false;
        }
        self.last_tick
            .is_none_or(|t| now.duration_since(t) > CROSSHAIR_TIMEOUT)
    }

    /// `x()` / `y()`: the position in screen pixels.
    pub fn screen_pos(&self) -> Vec2 {
        Vec2::new(
            self.data.x * renderer::get_screen_width() as f32,
            self.data.y * renderer::get_screen_height() as f32,
        )
    }
}

/// An open gun device: what `udev_addGun` reads with `ioctl`s.
pub struct OpenedGun {
    pub fd: OwnedFd,
    pub name: String,
    pub x_range: AxisRange,
    pub y_range: AxisRange,
    pub x: i32,
    pub y: i32,
}

/// Opens a gun's event node (tests replace it).
type Opener = fn(&str) -> Option<OpenedGun>;

/// The reader thread and what it shares with the UI thread.
struct Reader {
    /// Ends the thread's wait (it holds a clone).
    stop: Arc<EventFd>,
    /// Returns the descriptors it still reads when stopped.
    handle: Option<std::thread::JoinHandle<Vec<(String, OwnedFd)>>>,
}

impl Reader {
    /// Stops the thread; the descriptors it was reading.
    fn stop_and_take(mut self) -> Vec<(String, OwnedFd)> {
        self.stop.signal();
        self.handle
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.signal();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Events the reader collected for the UI thread: per gun device node,
/// its events, or `None` when the device went away.
type Inbox = Arc<Mutex<Vec<(String, Option<Vec<RawEvent>>)>>>;

#[derive(Default)]
struct State {
    initialized: bool,
    guns: Vec<Gun>,
    reader: Option<Reader>,
    calibrating: bool,
    calibration_text: Option<TextComponent>,
    aim_texture: Option<Rc<TextureResource>>,
    /// `controllers.guns.bordersmode`, read at the scan and when the
    /// menu changes it (Batocera reads it every frame).
    borders_mode: String,
    /// `GunMenuNavigation`: the guns move the pointer and send inputs
    /// (read with the border mode).
    menu_navigation: bool,
    /// The border in use ([`render_borders`]).
    border: Option<BorderCache>,
    #[cfg(test)]
    opener: Option<Opener>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Tests: opens guns with `opener` instead of the device nodes.
#[cfg(test)]
pub(crate) fn set_test_opener(opener: Option<Opener>) {
    with(|s| s.opener = opener);
}

/// `GunManager()`: the guns present now, without toasts.
pub fn init() {
    with(|s| s.initialized = true);
    reload_settings();
    scan(false);
}

/// `~GunManager`: closes the guns (game launch, exit).
pub fn deinit() {
    let reader = with(|s| {
        s.initialized = false;
        s.guns.clear();
        s.calibrating = false;
        s.calibration_text = None;
        s.reader.take()
    });
    drop(reader);
}

/// Scans again (a joystick was added or removed, or the event source saw
/// `/dev/input` change): new guns are opened, gone ones closed, with
/// toasts.
pub fn rescan() {
    if with(|s| s.initialized) {
        scan(true);
    }
}

thread_local! {
    /// Called when a scan finds a new Sinden (see [`set_on_sinden_added`]).
    static ON_SINDEN_ADDED: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

/// Sets what runs (on the UI thread, during the scan: defer GUI work) each
/// time a scan finds a new gun needing the Sinden border, the guns present
/// at startup included: MiSTer mode's offer of the Sinden cores
/// (`guis::mister::sinden_cores`). `None` by default: nothing runs.
pub fn set_on_sinden_added(hook: Option<fn()>) {
    ON_SINDEN_ADDED.with(|h| h.set(hook));
}

thread_local! {
    static RESCAN_REQUESTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Asks for a [`rescan`] at the next event the input manager parses: for
/// an event source that sees `/dev/input` change while it is borrowed
/// (its `inotify` watch), so the scan runs outside it.
pub fn request_rescan() {
    RESCAN_REQUESTED.with(|r| r.set(true));
}

/// Runs a requested [`rescan`] (one thread-local read otherwise).
pub fn rescan_if_requested() {
    if RESCAN_REQUESTED.with(|r| r.replace(false)) {
        rescan();
    }
}

/// Reads the settings the drawing and the inputs use (the Sinden border
/// mode, `GunMenuNavigation`); called by the menu that changes them.
pub fn reload_settings() {
    let mode = system_conf::get("controllers.guns.bordersmode");
    let navigation = settings::get_bool(MENU_NAVIGATION);
    with(|s| {
        s.borders_mode = mode;
        s.menu_navigation = navigation;
    });
}

/// The setting letting the light guns navigate the menus (on by default):
/// off, a gun neither moves the pointer nor sends inputs, its crosshair
/// still drawn (`DrawGunCrosshair`). Not Batocera's: the owner's decision
/// (see the porting notes).
pub const MENU_NAVIGATION: &str = "GunMenuNavigation";

/// Whether the guns navigate the menus ([`MENU_NAVIGATION`], as last read
/// by [`reload_settings`]).
#[must_use]
pub fn menu_navigation() -> bool {
    with(|s| s.menu_navigation)
}

/// The guns (Batocera's `getGuns`).
#[cfg(test)]
pub fn guns() -> Vec<Gun> {
    with(|s| s.guns.clone())
}

/// How many guns there are (`getGuns().size()` without copying them: the
/// controller activity bar reads it every frame).
pub fn gun_count() -> usize {
    with(|s| s.guns.len())
}

/// Whether a gun needs the Sinden border.
pub fn has_sinden() -> bool {
    with(|s| s.guns.iter().any(|g| g.need_borders))
}

/// The guns Main_MiSTer sets up as light guns
/// (`sysfs::main_gun`: its quirks), in gun order, each USB id once: what
/// it is and the ids Main names a gun's input maps after (a Sinden is in
/// joystick mode, the only mode MiSTerStation supports: its driver forces
/// it). Read at the call (one small read per gun), only for a light gun
/// game launched on a MiSTer; nothing is kept.
#[must_use]
pub fn main_guns() -> Vec<sysfs::MainGun> {
    let nodes: Vec<String> = with(|s| s.guns.iter().map(|g| g.devnode.clone()).collect());
    let mut guns: Vec<sysfs::MainGun> = Vec::with_capacity(nodes.len());
    for gun in nodes.iter().filter_map(|node| sysfs::main_gun(node)) {
        if !guns.iter().any(|g| g.ids == gun.ids) {
            guns.push(gun);
        }
    }
    guns
}

/// The USB ports (`1-1.2`) of the guns Main_MiSTer sets up as light guns,
/// in gun order, when an order is chosen ([`ORDER_KEYS`]); empty otherwise.
/// An empty port: a gun without a USB device. Read as [`main_guns`].
#[must_use]
pub fn ordered_gun_ports() -> Vec<String> {
    if ORDER_KEYS
        .iter()
        .all(|key| system_conf::get(key).is_empty())
    {
        return Vec::new();
    }
    let nodes: Vec<String> = with(|s| s.guns.iter().map(|g| g.devnode.clone()).collect());
    nodes
        .iter()
        .filter(|node| sysfs::main_gun(node).is_some())
        .map(|node| {
            sysfs::usb_device(node)
                .and_then(|usb| Some(usb.file_name()?.to_string_lossy().into_owned()))
                .unwrap_or_default()
        })
        .collect()
}

/// A gun a scan found: its event nodes (the one naming it first) and
/// whether it needs the border.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FoundGun {
    nodes: Vec<String>,
    need_borders: bool,
    /// The USB device of a Sinden whose driver MiSTerStation runs: the gun
    /// is listed only while the driver serves it
    /// ([`crate::core::sinden::serves`]).
    driven: Option<std::path::PathBuf>,
}

/// What a scan found: the guns and the USB devices of the Sinden guns
/// (whose driver runs while they are plugged).
#[derive(Default)]
struct Found {
    guns: Vec<FoundGun>,
    sindens: Vec<std::path::PathBuf>,
}

/// A node of a gun known by its ids or name, or of a Sinden udev marks
/// outside Batocera, grouped with the other nodes of its USB device.
struct DeviceNode {
    number: u32,
    devnode: String,
    usb: std::path::PathBuf,
    /// udev marks it a gun.
    marked: bool,
    /// It can be the gun (absolute X and Y, not a disabled node).
    aims: bool,
    need_borders: bool,
}

/// `udev_initial_gunsList` / `updateGuns`' hotplug part: the event nodes
/// udev marks as guns and, without Batocera's udev rules, the guns
/// recognised by their USB ids or names, as Main_MiSTer and Batocera's
/// rules do (`sysfs::gun_node`). A raw gun is several event nodes
/// (keyboard, mouse, joystick) of one USB device: it is one gun, udev's
/// node if it marks one, else its first node (by event number) that aims
/// (absolute X and Y axes, not a node Batocera disables). A raw Sinden is
/// read from every node that aims (its mouse and its joystick: the driver
/// sets which one reports, see the porting notes).
fn candidates() -> Found {
    let mut found = Found::default();
    let Ok(entries) = std::fs::read_dir(sysfs::class_input_dir()) else {
        return found;
    };
    let mut device_nodes: Vec<DeviceNode> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with("event") {
            continue;
        }
        let devnode = format!("/dev/input/{name}");
        // ID_INPUT_GUN and ID_INPUT_MOUSE for some tests
        let Some(node) = sysfs::gun_node(&devnode) else {
            continue;
        };
        let (marked, aims) = match node {
            sysfs::GunNode::Udev { .. } => (true, true),
            sysfs::GunNode::Known(found) => (false, found.aims),
        };
        // a gun's USB device: the raw nodes found by their ids or names,
        // and a node udev marks needing the border outside Batocera (whose
        // marked gun is a virtual device merging the raw nodes)
        let usb = match node {
            sysfs::GunNode::Known(_) => sysfs::usb_device(&devnode),
            sysfs::GunNode::Udev { need_borders: true }
                if !crate::core::installation::is_batocera() =>
            {
                sysfs::usb_device(&devnode)
            }
            sysfs::GunNode::Udev { .. } => None,
        };
        if marked || (usb.is_none() && aims) {
            found.guns.push(FoundGun {
                nodes: vec![devnode.clone()],
                need_borders: node.need_borders(),
                driven: usb.clone().filter(|_| node.need_borders()),
            });
        }
        if let Some(usb) = usb
            && let Ok(number) = name["event".len()..].parse()
        {
            device_nodes.push(DeviceNode {
                number,
                devnode,
                usb,
                marked,
                aims,
                need_borders: node.need_borders(),
            });
        }
    }
    // one gun per device: udev's if it marks one, else its first node
    // that aims
    device_nodes.sort_by_key(|n| n.number);
    let mut devices: Vec<&std::path::Path> = Vec::new();
    let mut sindens: Vec<&std::path::Path> = Vec::new();
    for node in &device_nodes {
        if devices.contains(&node.usb.as_path()) {
            continue;
        }
        devices.push(&node.usb);
        let nodes = || device_nodes.iter().filter(|n| n.usb == node.usb);
        let need_borders = nodes().any(|n| n.need_borders);
        if need_borders {
            sindens.push(&node.usb);
        }
        if !nodes().any(|n| n.marked) {
            // a Sinden: every node that aims; another gun: the first
            let aiming = nodes()
                .filter(|n| n.aims)
                .take(if need_borders { usize::MAX } else { 1 });
            let gun: Vec<String> = aiming.map(|n| n.devnode.clone()).collect();
            if !gun.is_empty() {
                found.guns.push(FoundGun {
                    nodes: gun,
                    need_borders,
                    driven: need_borders.then(|| node.usb.clone()),
                });
            }
        }
    }
    found.sindens = sindens
        .into_iter()
        .map(std::path::Path::to_path_buf)
        .collect();
    found.guns.sort();
    found
}

#[cfg(test)]
thread_local! {
    /// How many scans ran (tests).
    static SCANS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How many scans ran on this thread (tests).
#[cfg(test)]
pub(crate) fn scan_count() -> u32 {
    SCANS.with(std::cell::Cell::get)
}

fn scan(notify: bool) {
    #[cfg(test)]
    SCANS.with(|c| c.set(c.get() + 1));
    let found = candidates();
    let new_sinden = crate::core::sinden::sync(&found.sindens);
    // a Sinden whose driver cannot run (no program, given up, its camera
    // cannot be opened) is disabled: not listed, as if it were not plugged
    let (found, disabled): (Vec<FoundGun>, Vec<FoundGun>) = found
        .guns
        .into_iter()
        .partition(|g| g.driven.as_deref().is_none_or(crate::core::sinden::serves));
    let mut changed = false;

    // removed guns
    let removed: Vec<Gun> = with(|s| {
        let (gone, kept): (Vec<Gun>, Vec<Gun>) = std::mem::take(&mut s.guns)
            .into_iter()
            .partition(|g| !found.iter().any(|f| f.nodes.contains(&g.devnode)));
        s.guns = kept;
        gone
    });
    for gun in &removed {
        log::info!("Gun removed found at {}", gun.devnode);
        changed = true;
        // a disabled Sinden goes quietly: it was never "unplugged"
        let quiet = disabled.iter().any(|d| d.nodes.contains(&gun.devnode));
        if notify && !quiet {
            notify_gun(&gun.name, "disconnected");
        }
    }

    // new guns
    let opener = opener();
    let mut opened: Vec<(String, OwnedFd)> = Vec::new();
    let mut sinden_added = false;
    for FoundGun {
        nodes,
        need_borders,
        ..
    } in found
    {
        if with(|s| s.guns.iter().any(|g| nodes.contains(&g.devnode))) {
            continue;
        }
        // the nodes that open; the first one names the gun
        let mut first: Option<OpenedGun> = None;
        let mut inputs = Vec::with_capacity(nodes.len());
        for devnode in nodes {
            let Some(gun) = opener(&devnode) else {
                continue;
            };
            inputs.push(GunInput {
                devnode: devnode.clone(),
                x_range: gun.x_range,
                y_range: gun.y_range,
            });
            if first.is_none() {
                first = Some(gun);
            } else {
                opened.push((devnode, gun.fd));
            }
        }
        let Some(gun) = first else {
            continue;
        };
        let devnode = inputs[0].devnode.clone();
        log::info!("Gun found at {devnode}");
        changed = true;
        let identity = sysfs::gun_identity(&devnode);
        let name = identity.name.map_or(gun.name, str::to_owned);
        if notify {
            notify_gun(&name, "connected");
        }
        let new_gun = Gun {
            index: 0,
            name,
            color: identity.color.map_or(0, gun_color),
            syspath: identity.syspath,
            devnode: devnode.clone(),
            need_borders,
            data: GunData {
                x: inputs[0].x_range.normalize(gun.x),
                y: inputs[0].y_range.normalize(gun.y),
                ..GunData::default()
            },
            inputs,
            joy_held: 0,
            last_tick: Some(Instant::now()),
            is_calibrating: false,
        };
        with(|s| s.guns.push(new_gun));
        opened.push((devnode, gun.fd));
        sinden_added |= need_borders;
    }

    if changed {
        renumber_guns();
        restart_reader(opened);
    }
    // a Sinden plugged is offered its databases whether or not its driver
    // runs: that is how an online user gets the driver and the cores
    if (sinden_added || new_sinden)
        && let Some(hook) = ON_SINDEN_ADDED.with(std::cell::Cell::get)
    {
        hook();
    }
}

/// How many guns the menu orders.
pub const ORDERED_GUNS: usize = 4;

/// The names of the guns to number first (`system_conf`): GUN #1 to
/// GUN #4 of LIGHTGUNS.
pub const ORDER_KEYS: [&str; ORDERED_GUNS] = [
    "global.lightgun1",
    "global.lightgun2",
    "global.lightgun3",
    "global.lightgun4",
];

/// `stringToColor`: a gun's `ID_INPUT_GUN_COLOR` as a crosshair color, 0
/// for one it does not know.
fn gun_color(name: &str) -> u32 {
    match name {
        "red" => 0xFF00_00FF,
        "blue" => 0xFFFF_0000,
        "black" => 0xFF00_0000,
        _ => 0,
    }
}

/// The names of the guns plugged (LIGHTGUNS' choices).
#[must_use]
pub fn gun_names() -> Vec<String> {
    with(|s| s.guns.iter().map(|g| g.name.clone()).collect())
}

/// `renumberGuns`: the guns by sysfs path, then by node; first, for each
/// of [`ORDER_KEYS`], the first gun left with that name. A name whose gun
/// is not plugged gives its place to the next one.
pub fn renumber_guns() {
    let wanted = with(|s| s.guns.len() > 1).then(|| ORDER_KEYS.map(system_conf::get));
    with(|s| {
        s.guns
            .sort_by(|a, b| (&a.syspath, &a.devnode).cmp(&(&b.syspath, &b.devnode)));
        let mut next = 0;
        for name in wanted.iter().flatten().filter(|n| !n.is_empty()) {
            if let Some(at) = s.guns[next..].iter().position(|g| g.name == *name) {
                s.guns[next..=next + at].rotate_right(1);
                next += 1;
            }
        }
        for (i, gun) in s.guns.iter_mut().enumerate() {
            gun.index = i;
        }
    });
}

/// The `ShowGunsNotifications` toast.
fn notify_gun(name: &str, what: &str) {
    if name.is_empty() || !settings::get_bool("ShowGunsNotifications") {
        return;
    }
    window::display_notification_message(&format!("\u{F05B} {} {what}", name.trim()), -1);
}

fn opener() -> Opener {
    #[cfg(test)]
    if let Some(opener) = with(|s| s.opener) {
        return opener;
    }
    open_device
}

// ---------------------------------------------------------------------------
// The device and the reader thread
// ---------------------------------------------------------------------------

/// `udev_addGun`: opens the node and checks it has absolute X and Y axes.
fn open_device(devnode: &str) -> Option<OpenedGun> {
    use std::os::unix::fs::OpenOptionsExt;

    // check that devnode is of form /dev/input/eventXX (to not include
    // devices aliases)
    if !devnode.starts_with("/dev/input/event") {
        return None;
    }
    let fd = OwnedFd::from(
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(devnode)
            .ok()?,
    );

    // check absolute capabilities x and y
    let mut abscaps = [0u8; 8];
    input::get_bit(&fd, EV_ABS as u8, &mut abscaps).ok()?;
    if abscaps[0] & 0b11 != 0b11 {
        return None;
    }

    let mut ident = [0u8; 256];
    let name = if input::get_name(&fd, &mut ident).is_ok() {
        let end = ident.iter().position(|&b| b == 0).unwrap_or(ident.len());
        String::from_utf8_lossy(&ident[..end]).into_owned()
    } else {
        String::new()
    };

    let abs = |axis: u16| input::get_abs(&fd, axis as u8).ok();
    let x = abs(ABS_X)?;
    let y = abs(ABS_Y)?;
    Some(OpenedGun {
        fd,
        name,
        x_range: AxisRange {
            minimum: x.minimum,
            maximum: x.maximum,
        },
        y_range: AxisRange {
            minimum: y.minimum,
            maximum: y.maximum,
        },
        x: x.value,
        y: y.value,
    })
}

/// Replaces the reader thread by one reading the guns: the descriptors
/// the old thread had (for the guns still present) and `opened`. No thread
/// when there is no gun.
fn restart_reader(opened: Vec<(String, OwnedFd)>) {
    let old = with(|s| s.reader.take());
    let mut fds = old.map(Reader::stop_and_take).unwrap_or_default();
    let present: Vec<String> = with(|s| {
        s.guns
            .iter()
            .flat_map(|g| g.inputs.iter().map(|i| i.devnode.clone()))
            .collect()
    });
    fds.retain(|(d, _)| present.contains(d));
    fds.extend(opened);
    if fds.is_empty() {
        return;
    }

    let stop = match EventFd::new() {
        Ok(stop) => Arc::new(stop),
        Err(e) => {
            log::error!("GunManager: eventfd: {e}");
            return;
        }
    };
    let thread_stop = stop.clone();
    let inbox: Inbox = Arc::new(Mutex::new(Vec::new()));
    let pending = Arc::new(AtomicBool::new(false));
    let ui = window::ui_thread();
    let handle = std::thread::Builder::new()
        .name("guns".to_owned())
        .stack_size(64 * 1024)
        .spawn(move || read_loop(fds, &thread_stop, &inbox, &pending, &ui))
        .ok();
    with(|s| s.reader = Some(Reader { stop, handle }));
}

/// The reader thread: waits on the guns' nodes, collects their events and
/// wakes the UI thread once per burst; wakes it once more 5 s after the
/// last event (crosshairs hidden).
fn read_loop(
    mut fds: Vec<(String, OwnedFd)>,
    stop: &EventFd,
    inbox: &Inbox,
    pending: &Arc<AtomicBool>,
    ui: &window::UiThread,
) -> Vec<(String, OwnedFd)> {
    let mut timeout: i32 = -1;
    let mut buf = [InputEvent::default(); 64];
    loop {
        let mut pollfds: Vec<libc::pollfd> =
            fds.iter().map(|(_, fd)| sys::poll_entry(fd)).collect();
        pollfds.push(sys::poll_entry(stop));
        let n = match sys::poll(&mut pollfds, timeout) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return fds,
        };
        if pollfds.last().is_some_and(|p| p.revents != 0) {
            // stopped: the descriptors go back to the UI thread
            return fds;
        }
        let mut batch: Vec<(String, Option<Vec<RawEvent>>)> = Vec::new();
        if n == 0 {
            // the crosshairs' timeout: redraw once
            timeout = -1;
            batch.push((String::new(), Some(Vec::new())));
        }
        let mut gone = Vec::new();
        for (i, p) in pollfds[..fds.len()].iter().enumerate() {
            if p.revents == 0 {
                continue;
            }
            let fd = fds[i].1.as_fd();
            let mut events = Vec::new();
            let mut alive = p.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) == 0;
            loop {
                let count = match input::read_events(fd, &mut buf) {
                    Ok(0) => {
                        alive = false;
                        break;
                    }
                    Ok(count) => count,
                    Err(e) => {
                        let errno = e.raw_os_error().unwrap_or(0);
                        if errno != libc::EAGAIN && errno != libc::EINTR {
                            alive = false;
                        }
                        break;
                    }
                };
                events.extend(buf[..count].iter().map(|e| RawEvent {
                    kind: e.kind,
                    code: e.code,
                    value: e.value,
                }));
                // the kernel returns whole events: fewer than asked, drained
                if count < buf.len() {
                    break;
                }
            }
            let devnode = fds[i].0.clone();
            if !events.is_empty() {
                batch.push((devnode.clone(), Some(events)));
                timeout = (CROSSHAIR_TIMEOUT.as_millis() + 100) as i32;
            }
            if !alive {
                batch.push((devnode, None));
                gone.push(i);
            }
        }
        for i in gone.into_iter().rev() {
            fds.remove(i);
        }
        if batch.is_empty() {
            continue;
        }
        inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(batch);
        if !pending.swap(true, Ordering::AcqRel) {
            let inbox = inbox.clone();
            let pending = pending.clone();
            ui.post(move || {
                pending.store(false, Ordering::Release);
                let batch =
                    std::mem::take(&mut *inbox.lock().unwrap_or_else(PoisonError::into_inner));
                on_events(batch);
            });
        }
        if fds.is_empty() {
            return fds;
        }
    }
}

// ---------------------------------------------------------------------------
// Events on the UI thread
// ---------------------------------------------------------------------------

/// Applies what the reader collected (`updateGuns`), on the UI thread.
pub fn on_events(batch: Vec<(String, Option<Vec<RawEvent>>)>) {
    let now = Instant::now();
    // off: the guns' state (crosshair, calibration) still follows them
    let navigation = menu_navigation();
    let mut calibration = None;
    let mut removed = false;
    for (devnode, events) in batch {
        let Some(events) = events else {
            // the device went away
            let gun = with(|s| {
                let i = s.guns.iter().position(|g| g.reads(&devnode))?;
                Some(s.guns.remove(i))
            });
            if let Some(gun) = gun {
                log::info!("Gun removed found at {devnode}");
                notify_gun(&gun.name, "disconnected");
                removed = true;
            }
            continue;
        };
        // one event at a time: a press and its release read together are
        // two inputs (Batocera compared the states once per frame)
        for ev in events {
            let Some((old, new)) = with(|s| {
                let gun = s.guns.iter_mut().find(|g| g.reads(&devnode))?;
                let old = gun.data;
                if let Some(c) = gun.apply_from(&devnode, &[ev], now) {
                    calibration = Some(c);
                }
                Some((old, gun.data))
            }) else {
                break;
            };
            if navigation {
                send_inputs(&old, &new);
            }
        }
    }
    if removed {
        renumber_guns();
        if with(|s| s.guns.is_empty()) {
            drop(with(|s| s.reader.take()));
        }
    }
    if let Some(c) = calibration {
        set_gun_calibration_state(c == Calibration::Start);
    }
}

/// The ES inputs of a gun's button changes: the gun configuration's
/// buttons, and the mouse buttons for the trigger and the second button,
/// clicking where the gun aims.
pub fn send_inputs(old: &GunData, new: &GunData) {
    // Batocera (I8): a gun moved by more than `GunMoveTolerence` percent
    // of the screen moves the mouse pointer (`processMouseMove(x, y,
    // true)`: what is under it is hovered, the pointer is not shown)
    let tolerance = settings::get_float("GunMoveTolerence") / 100.0;
    if (old.x - new.x).abs() > tolerance || (old.y - new.y).abs() > tolerance {
        let (w, h) = crate::core::mouse::window_size();
        crate::core::mouse::queue_motion(
            (new.x * w as f32) as i32,
            (new.y * h as f32) as i32,
            true,
        );
    }
    let gun_buttons = [
        (old.dpad_up, new.dpad_up, BTN_5),
        (old.dpad_down, new.dpad_down, BTN_6),
        (old.dpad_left, new.dpad_left, BTN_7),
        (old.dpad_right, new.dpad_right, BTN_8),
        // start / select
        (old.start, new.start, BTN_MIDDLE),
        (old.select, new.select, BTN_1),
    ];
    for (was, is, code) in gun_buttons {
        if was != is
            && let Some(config) = input_manager::get_input_config_by_device(DEVICE_GUN)
        {
            window::input(
                &config,
                Input::new(
                    DEVICE_GUN,
                    InputType::Button,
                    i32::from(code),
                    i32::from(is),
                    true,
                ),
            );
        }
    }
    // SDL reports the trigger and the second button as mouse buttons 1 and
    // 3 where the gun aims (`processMouseButton`, then `DEVICE_MOUSE`
    // inputs); here the gun manager does when the platform does not, and
    // always for a Sinden in joystick mode (no mouse button for SDL)
    let mouse = !input_manager::platform_reports_gun_buttons();
    let (w, h) = crate::core::mouse::window_size();
    let (x, y) = ((new.x * w as f32) as i32, (new.y * h as f32) as i32);
    for (was, is, button, sent) in [
        (old.l_button, new.l_button, 1, mouse),
        (old.r_button, new.r_button, 3, mouse),
        (old.joy_ok, new.joy_ok, 1, true),
        (old.joy_back, new.joy_back, 3, true),
    ] {
        if sent && was != is {
            input_manager::parse_gun_button(button, is, x, y);
        }
    }
}

/// `Window::setGunCalibrationState`.
pub fn set_gun_calibration_state(is_calibrating: bool) {
    with(|s| {
        s.calibrating = is_calibrating;
        if !is_calibrating {
            s.calibration_text = None;
        }
    });
}

/// Whether "CALIBRATING GUN" shows.
pub fn is_calibrating() -> bool {
    with(|s| s.calibrating)
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// One rectangle of the Sinden border: x, y, width, height, color.
pub type BorderRect = (f32, f32, f32, f32, u32);

/// The border settings (`controllers.guns.borders*`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BorderSettings {
    /// `thin`, `big`, else medium.
    pub size: String,
    /// `red`, `green`, `blue`, else white.
    pub color: String,
    /// `4:3`, else the full width.
    pub ratio: String,
}

/// Whether the border is drawn: a gun needs it unless the mode is
/// `hidden` or `gameonly` (borders shown by the games only), or the mode
/// is `force`.
pub fn borders_shown(need_borders: bool, mode: &str) -> bool {
    if need_borders {
        !matches!(mode, "hidden" | "gameonly")
    } else {
        // SETTING FOR DEBUGGING BORDERS
        mode == "force"
    }
}

/// The outer (black) and inner (colored) border widths for a `width`
/// screen.
fn border_widths(width: i32, settings: &BorderSettings) -> (i32, i32) {
    let w = width as f32;
    let ceil = |f: f32| (w * f).ceil() as i32;
    match settings.size.as_str() {
        "thin" => (ceil(0.00), ceil(0.01)),
        "big" => (ceil(0.01), ceil(0.02)),
        _ => (ceil(0.00), ceil(0.02)),
    }
}

/// The inner border's color (`0xRRGGBBAA`).
fn border_color(settings: &BorderSettings) -> u32 {
    match settings.color.as_str() {
        "red" => 0xFF00_00FF,
        "green" => 0x00FF_00FF,
        "blue" => 0x0000_FFFF,
        _ => 0xFFFF_FFFF,
    }
}

/// The rectangles of `renderSindenBorders` for a `width` x `height` screen
/// and the margin the UI is shrunk by (x, y).
pub fn sinden_border_rects(
    width: i32,
    height: i32,
    settings: &BorderSettings,
) -> (Vec<BorderRect>, (i32, i32)) {
    let (outer, inner) = border_widths(width, settings);
    let outer_color = 0x0000_00FF;
    let inner_color = border_color(settings);

    let (border_width, border_offset) = if settings.ratio == "4:3" {
        let bw = height / 3 * 4;
        (bw, (width - bw) / 2)
    } else {
        (width, 0)
    };

    let f = |v: i32| v as f32;
    let (bo, bw, ow, iw, h) = (border_offset, border_width, outer, inner, height);
    let rects = vec![
        // outer border
        (f(bo), 0.0, f(bw), f(ow), outer_color),
        (f(bo + bw - ow), 0.0, f(ow), f(h), outer_color),
        (f(bo), f(h - ow), f(bw), f(ow), outer_color),
        (f(bo), 0.0, f(ow), f(h), outer_color),
        // inner border
        (f(bo + ow), f(ow), f(bw - ow * 2), f(iw), inner_color),
        (
            f(bo + bw - ow - iw),
            f(ow),
            f(iw),
            f(h - ow * 2),
            inner_color,
        ),
        (
            f(bo + ow),
            f(h - ow - iw),
            f(bw - ow * 2),
            f(iw),
            inner_color,
        ),
        (f(bo + ow), f(ow), f(iw), f(h - ow * 2), inner_color),
    ];
    (rects, (bo + ow + iw, ow + iw))
}

/// What a display showing half-size motion frames can do with the border
/// ([`renderer::FrameBorder`]): the border when it is one colored frame
/// of the same width on the four sides of the whole screen (the `thin` and
/// `medium` sizes at the full width, which have no outer black border);
/// `None` for the others, whose pixels stay in the frame.
#[must_use]
pub fn sinden_frame_border(
    width: i32,
    height: i32,
    settings: &BorderSettings,
) -> Option<renderer::FrameBorder> {
    let (outer, inner) = border_widths(width, settings);
    if outer != 0 || settings.ratio == "4:3" || inner <= 0 || inner * 2 >= width.min(height) {
        return None;
    }
    Some(renderer::FrameBorder {
        left: inner,
        top: inner,
        right: inner,
        bottom: inner,
        color: border_color(settings) >> 8,
    })
}

/// The border of the screen size and settings in use: what a frame draws,
/// kept until they change (so that a frame with a border reads its three
/// settings without allocating).
struct BorderCache {
    width: i32,
    height: i32,
    settings: BorderSettings,
    rects: Vec<BorderRect>,
    margin: (i32, i32),
    frame: Option<renderer::FrameBorder>,
}

const BORDER_SIZE: &str = "controllers.guns.borderssize";
const BORDER_COLOR: &str = "controllers.guns.borderscolor";
const BORDER_RATIO: &str = "controllers.guns.bordersratio";

/// `renderSindenBorders`'s decision: whether the white border a Sinden gun
/// needs is drawn this frame (a gun needs it, or
/// `controllers.guns.bordersmode` is `force`; never over the screensaver),
/// and the margin (x, y) Batocera shrinks the UI by while it is
/// (`Renderer::setScreenMargin`), `None` without a border. Nothing is read
/// when no gun needs it and the mode is not `force`. The window sets the
/// margin before drawing the frame and draws the border with
/// [`render_borders`].
///
/// Batocera bug fixed: Batocera set the margin after drawing the GUIs, for
/// the next frame's: the frame where the border appeared had the UI on
/// the whole screen under it, and the one where it went away the UI
/// shrunk without a border. The margin of the frame's own border is used.
#[must_use]
pub fn border_margin(screensaver_shown: bool) -> Option<(i32, i32)> {
    // (no allocation per frame: the mode is read in place)
    let shown = with(|s| borders_shown(s.guns.iter().any(|g| g.need_borders), &s.borders_mode));
    if !shown || screensaver_shown {
        return None;
    }
    let (width, height) = (renderer::get_screen_width(), renderer::get_screen_height());
    with(|s| {
        let fresh = s.border.as_ref().is_some_and(|c| {
            c.width == width
                && c.height == height
                && system_conf::is(BORDER_SIZE, &c.settings.size)
                && system_conf::is(BORDER_COLOR, &c.settings.color)
                && system_conf::is(BORDER_RATIO, &c.settings.ratio)
        });
        if !fresh {
            let settings = BorderSettings {
                size: system_conf::get(BORDER_SIZE),
                color: system_conf::get(BORDER_COLOR),
                ratio: system_conf::get(BORDER_RATIO),
            };
            let (rects, margin) = sinden_border_rects(width, height, &settings);
            let frame = sinden_frame_border(width, height, &settings);
            s.border = Some(BorderCache {
                width,
                height,
                settings,
                rects,
                margin,
                frame,
            });
        }
        s.border.as_ref().map(|c| c.margin)
    })
}

/// `renderSindenBorders`: draws the border [`border_margin`] decided on
/// this frame, on the whole screen (`setScreenMargin(0, 0)` while it
/// draws), then sets the screen margin back to `margin` for what is drawn
/// after it (the help bar, the popups, the screensaver's fade...).
///
/// The border is also told to the renderer as a [`renderer::FrameBorder`]
/// when it is one frame of a color around the screen
/// ([`sinden_frame_border`]): while the screen moves (MiSTer's half-size
/// motion frames), the display then shows it at the full size itself.
pub fn render_borders(margin: (i32, i32)) {
    renderer::set_screen_margin(0, 0);
    renderer::set_matrix(&Transform::IDENTITY);
    with(|s| {
        let Some(cache) = &s.border else {
            return;
        };
        if let Some(frame) = cache.frame {
            renderer::set_frame_border(frame);
        }
        for &(x, y, w, h, color) in &cache.rects {
            renderer::draw_rect(x, y, w, h, color, color);
        }
    });
    renderer::set_screen_margin(margin.0, margin.1);
    renderer::set_matrix(&Transform::IDENTITY);
}

/// The crosshair color of gun `index` of `count` (`aimColor`), `own` being
/// its color (0: none), pressed or not.
pub fn aim_color(index: usize, count: usize, own: u32, pressed: bool) -> u32 {
    let mut color = if count == 1 {
        0xFFFFFFFF
    } else if own != 0 {
        own
    } else {
        GUN_AIM_COLORS[index % GUN_AIM_COLORS.len()]
    };
    if pressed {
        let invert = GUN_AIM_COLORS[(index + 3) % GUN_AIM_COLORS.len()];
        color = super::components::grid_tile_component::mix_colors(color, invert, 0.5);
    }
    color
}

/// The calibration screen and the crosshairs (`Window::render`'s end):
/// nothing when there is no gun.
pub fn render_overlays(transform: &Transform, screensaver_shown: bool) {
    if with(|s| s.guns.is_empty() && !s.calibrating) {
        return;
    }

    // Render calibration dark background & text
    if is_calibrating() {
        renderer::set_matrix(transform);
        renderer::draw_rect(
            0.0,
            0.0,
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
            0x000000A0,
            0x000000A0,
        );
        with(|s| {
            let text = s.calibration_text.get_or_insert_with(|| {
                let mut t = TextComponent::with_text(
                    tr("CALIBRATING GUN\nFire on targets to calibrate"),
                    Font::get(font_size_medium() as i32, Font::get_default_path()),
                    0xFFFFFFFF,
                    Alignment::Center,
                );
                t.set_size(
                    renderer::get_screen_width() as f32,
                    renderer::get_screen_height() as f32 / 2.1,
                );
                t
            });
            text.render(transform);
        });
    }

    // Render guns aims
    if screensaver_shown || gun_count() == 0 || !settings::get_bool("DrawGunCrosshair") {
        return;
    }
    let now = Instant::now();
    let texture = with(|s| {
        s.aim_texture
            .get_or_insert_with(|| TextureResource::get(":/gun.png", false, false, true, false))
            .clone()
    });
    if !texture.bind() {
        return;
    }
    // Batocera: the crosshairs aim at the screen's pixels, outside the
    // screen margin of a Sinden border (`setScreenMargin(0, 0)`)
    let margin = renderer::set_screen_margin(0, 0);
    renderer::set_matrix(&Transform::IDENTITY);
    let (w, h) = (renderer::get_screen_width(), renderer::get_screen_height());
    let vertical = h > w;
    let pointer_size = (if vertical { w } else { h } / 32) as f32;
    // (drawn from the list itself, without copying it every frame: the
    // renderer never calls back into this module)
    with(|s| {
        let guns = &s.guns;
        for gun in guns {
            if gun.is_last_tick_elapsed(now) {
                continue;
            }
            let pos = gun.screen_pos();
            let (tl, br) = (
                Vec2::new(pos.x - pointer_size, pos.y - pointer_size),
                Vec2::new(pos.x + pointer_size, pos.y + pointer_size),
            );
            let color = aim_color(
                gun.index,
                guns.len(),
                gun.color,
                gun.data.l_button || gun.data.r_button || gun.data.joy_ok || gun.data.joy_back,
            );
            let vertices = [
                Vertex::new(Vec2::new(tl.x, tl.y), Vec2::new(0.0, 0.0), color),
                Vertex::new(Vec2::new(tl.x, br.y), Vec2::new(0.0, 1.0), color),
                Vertex::new(Vec2::new(br.x, tl.y), Vec2::new(1.0, 0.0), color),
                Vertex::new(Vec2::new(br.x, br.y), Vec2::new(1.0, 1.0), color),
            ];
            renderer::draw_triangle_strips(&vertices);
        }
    });
    renderer::set_screen_margin(margin.0, margin.1);
}

#[cfg(test)]
mod tests;
