//! `backend::evdev`: keyboards and joysticks read from `/dev/input/event*`
//! (not an ES file). This replaces SDL2's input on boards without SDL (the
//! DE10-Nano) while producing exactly the events SDL 2.26.5 produces on
//! Linux, so `es_input.cfg` files written by EmulationStation keep working:
//!
//! * keyboards behave like SDL's evdev keyboard (`SDL_evdev.c`,
//!   `SDL_keyboard.c`): `KEY_*` -> scancode -> keycode with the default
//!   (US) keymap, repeat flag, modifier state, `SDL_TEXTINPUT` (typed
//!   with the console's keymap, [`super::evdev_kbd`]);
//! * joysticks behave like SDL's Linux joystick driver
//!   (`src/joystick/linux/SDL_sysjoystick.c`, `SDL_joystick.c`):
//!   classification, device order, instance ids, names, GUIDs, button / axis
//!   / hat numbering, axis scaling, hat conversion, initial-state filtering
//!   and hotplug (inotify on `/dev/input`, with SDL's 3 s polling fallback).
//!
//! Devices are never grabbed: on MiSTer, Main_MiSTer releases its grab when
//! the Linux framebuffer is shown. See `docs/porting/backend-native.md`.

mod sdl_tables;

use std::collections::VecDeque;
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

use super::evdev_kbd::KbdState;
use super::keycodes::{self, KeyboardState};
use super::{Event, EventSource, InputText, JoystickId, JoystickInfo, hat};

// ---------------------------------------------------------------------------
// Linux input ABI (`linux/input.h`, `linux/input-event-codes.h`).
// ---------------------------------------------------------------------------

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;

const KEY_MAX: usize = 0x2ff;
const BTN_MISC: usize = 0x100;
const BTN_1: usize = 0x101;
const BTN_MOUSE: usize = 0x110;
const BTN_JOYSTICK: usize = 0x120;
const BTN_TRIGGER: usize = 0x120;
const BTN_A: usize = 0x130;
const BTN_TOOL_PEN: usize = 0x140;
const BTN_TOOL_FINGER: usize = 0x145;
const BTN_TOUCH: usize = 0x14a;
const BTN_STYLUS: usize = 0x14b;
const KEY_OK: usize = 0x160;
const BTN_DPAD_UP: usize = 0x220;
const KEY_ALS_TOGGLE: usize = 0x230;
const BTN_TRIGGER_HAPPY: usize = 0x2c0;

const ABS_X: usize = 0x00;
const ABS_Y: usize = 0x01;
const ABS_Z: usize = 0x02;
const ABS_RX: usize = 0x03;
const ABS_RY: usize = 0x04;
const ABS_RZ: usize = 0x05;
const ABS_THROTTLE: usize = 0x06;
const ABS_RUDDER: usize = 0x07;
const ABS_WHEEL: usize = 0x08;
const ABS_GAS: usize = 0x09;
const ABS_BRAKE: usize = 0x0a;
const ABS_HAT0X: usize = 0x10;
const ABS_HAT3Y: usize = 0x17;
const ABS_MAX: usize = 0x3f;

const REL_X: usize = 0x00;
const REL_Y: usize = 0x01;

/// `SDL_JOYSTICK_AXIS_MIN` / `SDL_JOYSTICK_AXIS_MAX`.
const AXIS_MIN: i32 = -32768;
const AXIS_MAX: i32 = 32767;

/// `struct input_event`. The kernel ABI uses two native `long`s for the
/// timestamp even when a 32-bit libc has a 64-bit `time_t` (musl armv7), so
/// this is defined here rather than taken from `libc`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputEvent {
    sec: libc::c_ulong,
    usec: libc::c_ulong,
    kind: u16,
    code: u16,
    value: i32,
}

// The kernel ABI sizes, checked for each target at compile time.
const _: () =
    assert!(std::mem::size_of::<InputEvent>() == 2 * std::mem::size_of::<libc::c_ulong>() + 8);
const _: () = assert!(std::mem::size_of::<AbsInfo>() == 24);
const _: () = assert!(std::mem::size_of::<InputId>() == 8);

/// `struct input_absinfo`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AbsInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

/// `struct input_id`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputId {
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

/// `_IOC(_IOC_READ, type, nr, size)` (same encoding on x86 and ARM).
const fn ioc_read(ty: u8, nr: u32, size: usize) -> u32 {
    2 << 30 | (size as u32) << 16 | (ty as u32) << 8 | nr
}
const EVIOCGID: u32 = ioc_read(b'E', 0x02, std::mem::size_of::<InputId>());
const fn eviocgname(len: usize) -> u32 {
    ioc_read(b'E', 0x06, len)
}
const fn eviocgkey(len: usize) -> u32 {
    ioc_read(b'E', 0x18, len)
}
const fn eviocgbit(ev: u32, len: usize) -> u32 {
    ioc_read(b'E', 0x20 + ev, len)
}
const fn eviocgabs(abs: usize) -> u32 {
    ioc_read(b'E', 0x40 + abs as u32, std::mem::size_of::<AbsInfo>())
}

/// `ioctl(fd, request, ptr)`, returning whether it succeeded.
///
/// # Safety
/// `ptr` must point to a writable object of the size encoded in `request`.
unsafe fn ioctl_read<T>(fd: RawFd, request: u32, ptr: *mut T) -> bool {
    // The request parameter is `c_ulong` on glibc and `c_int` on musl.
    // SAFETY: the caller's contract (`ptr` is valid for the request).
    unsafe { libc::ioctl(fd, request as _, ptr) >= 0 }
}

// ---------------------------------------------------------------------------
// Device capabilities and SDL's device classification.
// ---------------------------------------------------------------------------

/// Bytes of a `KEY_MAX` bitmap: `NBITS(KEY_MAX)` longs (768 bits).
const KEY_BYTES: usize = 96;

/// What a device reports through `EVIOCGBIT` / `EVIOCGABS` / `EVIOCGID` /
/// `EVIOCGNAME`: the input of SDL's classification and `ConfigJoystick`.
/// Bitmaps are little-endian byte arrays (bit `n` is
/// `bytes[n / 8] >> (n % 8)`), which is how the kernel's arrays of
/// `unsigned long` read on the little-endian targets.
#[derive(Debug, Clone)]
pub struct DeviceCaps {
    pub ev: [u8; 8],
    pub key: [u8; KEY_BYTES],
    pub abs: [u8; 8],
    pub rel: [u8; 8],
    /// `EVIOCGABS` for each axis whose bit is set (`None` if it failed).
    pub absinfo: [Option<AbsInfo>; ABS_MAX + 1],
    pub id: InputId,
    /// `EVIOCGNAME`, without the terminating NUL.
    pub name: Vec<u8>,
}

impl Default for DeviceCaps {
    fn default() -> Self {
        Self {
            ev: [0; 8],
            key: [0; KEY_BYTES],
            abs: [0; 8],
            rel: [0; 8],
            absinfo: [None; ABS_MAX + 1],
            id: InputId::default(),
            name: Vec::new(),
        }
    }
}

fn test_bit(bits: &[u8], bit: usize) -> bool {
    bits.get(bit / 8).is_some_and(|b| b >> (bit % 8) & 1 != 0)
}

fn set_bit(bits: &mut [u8], bit: usize) {
    bits[bit / 8] |= 1 << (bit % 8);
}

impl DeviceCaps {
    pub fn has_ev(&self, ev: u16) -> bool {
        test_bit(&self.ev, ev as usize)
    }
    pub fn has_key(&self, code: usize) -> bool {
        test_bit(&self.key, code)
    }
    pub fn has_abs(&self, code: usize) -> bool {
        test_bit(&self.abs, code)
    }
    pub fn has_rel(&self, code: usize) -> bool {
        test_bit(&self.rel, code)
    }

    /// Declares a key/button (for tests and fakes).
    pub fn with_key(mut self, code: usize) -> Self {
        set_bit(&mut self.ev, EV_KEY as usize);
        set_bit(&mut self.key, code);
        self
    }

    /// Declares an absolute axis with its `absinfo` (for tests and fakes).
    pub fn with_abs(mut self, code: usize, info: AbsInfo) -> Self {
        set_bit(&mut self.ev, EV_ABS as usize);
        set_bit(&mut self.abs, code);
        self.absinfo[code] = Some(info);
        self
    }

    /// Declares a relative axis (for tests and fakes).
    pub fn with_rel(mut self, code: usize) -> Self {
        set_bit(&mut self.ev, EV_REL as usize);
        set_bit(&mut self.rel, code);
        self
    }

    /// Reads the capabilities of an open evdev device. `None` when one of
    /// the `EVIOCGBIT` calls SDL makes fails.
    fn read(fd: RawFd) -> Option<Self> {
        let mut caps = Self::default();
        // SAFETY: each buffer is as large as the size in its request.
        unsafe {
            if !ioctl_read(fd, eviocgbit(0, caps.ev.len()), caps.ev.as_mut_ptr())
                || !ioctl_read(
                    fd,
                    eviocgbit(u32::from(EV_KEY), KEY_BYTES),
                    caps.key.as_mut_ptr(),
                )
                || !ioctl_read(
                    fd,
                    eviocgbit(u32::from(EV_REL), caps.rel.len()),
                    caps.rel.as_mut_ptr(),
                )
                || !ioctl_read(
                    fd,
                    eviocgbit(u32::from(EV_ABS), caps.abs.len()),
                    caps.abs.as_mut_ptr(),
                )
            {
                return None;
            }
            for code in 0..=ABS_MAX {
                if caps.has_abs(code) {
                    let mut info = AbsInfo::default();
                    if ioctl_read(fd, eviocgabs(code), &mut info) {
                        caps.absinfo[code] = Some(info);
                    }
                }
            }
            if !ioctl_read(fd, EVIOCGID, &mut caps.id) {
                caps.id = InputId::default();
            }
            let mut name = [0u8; 128];
            if ioctl_read(fd, eviocgname(name.len()), name.as_mut_ptr()) {
                let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                caps.name = name[..end].to_vec();
            }
        }
        Some(caps)
    }
}

/// `SDL_UDEV_deviceclass` bits.
pub mod devclass {
    pub const MOUSE: u32 = 0x0001;
    pub const KEYBOARD: u32 = 0x0002;
    pub const JOYSTICK: u32 = 0x0004;
    pub const TOUCHSCREEN: u32 = 0x0010;
    pub const ACCELEROMETER: u32 = 0x0020;
    pub const TOUCHPAD: u32 = 0x0040;
}

/// Port of `SDL_EVDEV_GuessDeviceClass` (`SDL_evdev_capabilities.c`).
pub fn guess_device_class(caps: &DeviceCaps) -> u32 {
    let has_ev_abs = caps.has_ev(EV_ABS);
    let has_ev_key = caps.has_ev(EV_KEY);

    // X, Y, Z axes but no buttons probably means an accelerometer
    if has_ev_abs
        && caps.has_abs(ABS_X)
        && caps.has_abs(ABS_Y)
        && caps.has_abs(ABS_Z)
        && !has_ev_key
    {
        return devclass::ACCELEROMETER;
    }
    // RX, RY, RZ axes but no buttons also probably means an accelerometer
    if has_ev_abs
        && caps.has_abs(ABS_RX)
        && caps.has_abs(ABS_RY)
        && caps.has_abs(ABS_RZ)
        && !has_ev_key
    {
        return devclass::ACCELEROMETER;
    }

    let mut class = 0;
    if has_ev_abs && caps.has_abs(ABS_X) && caps.has_abs(ABS_Y) {
        if caps.has_key(BTN_STYLUS) || caps.has_key(BTN_TOOL_PEN) {
            // ID_INPUT_TABLET
        } else if caps.has_key(BTN_TOOL_FINGER) && !caps.has_key(BTN_TOOL_PEN) {
            class |= devclass::TOUCHPAD;
        } else if caps.has_key(BTN_MOUSE) {
            class |= devclass::MOUSE;
        } else if caps.has_key(BTN_TOUCH) {
            class |= devclass::TOUCHSCREEN;
        }

        if caps.has_key(BTN_TRIGGER)
            || caps.has_key(BTN_A)
            || caps.has_key(BTN_1)
            || caps.has_abs(ABS_RX)
            || caps.has_abs(ABS_RY)
            || caps.has_abs(ABS_RZ)
            || caps.has_abs(ABS_THROTTLE)
            || caps.has_abs(ABS_RUDDER)
            || caps.has_abs(ABS_WHEEL)
            || caps.has_abs(ABS_GAS)
            || caps.has_abs(ABS_BRAKE)
        {
            class |= devclass::JOYSTICK;
        }
    }

    if caps.has_ev(EV_REL) && caps.has_rel(REL_X) && caps.has_rel(REL_Y) && caps.has_key(BTN_MOUSE)
    {
        class |= devclass::MOUSE;
    }

    if has_ev_key {
        let mut found = caps.key[..BTN_MISC / 8].iter().any(|&b| b != 0);
        // If there are no keys in the lower block, check the higher blocks
        if !found {
            found = (KEY_OK..BTN_DPAD_UP)
                .chain(KEY_ALS_TOGGLE..BTN_TRIGGER_HAPPY)
                .any(|code| caps.has_key(code));
        }
        if found {
            class |= devclass::KEYBOARD; // ID_INPUT_KEY
        }
    }

    // the first 32 bits are ESC, numbers, and Q to D; if we have any of
    // those, consider it a keyboard device; do not test KEY_RESERVED, though
    let first = u32::from_le_bytes([caps.key[0], caps.key[1], caps.key[2], caps.key[3]]);
    if first & 0xFFFF_FFFE != 0 {
        class |= devclass::KEYBOARD; // ID_INPUT_KEYBOARD
    }
    class
}

// ---------------------------------------------------------------------------
// Joystick names and GUIDs (SDL_joystick.c).
// ---------------------------------------------------------------------------

/// `SDL_crc16`.
pub fn crc16(mut crc: u16, data: &[u8]) -> u16 {
    fn crc16_for_byte(mut r: u8) -> u16 {
        let mut crc: u16 = 0;
        for _ in 0..8 {
            crc = (if (crc ^ u16::from(r)) & 1 != 0 {
                0xA001
            } else {
                0
            }) ^ crc >> 1;
            r >>= 1;
        }
        crc
    }
    for &b in data {
        crc = crc16_for_byte((crc as u8) ^ b) ^ crc >> 8;
    }
    crc
}

/// `SDL_JoystickGUID`.
pub type Guid = [u8; 16];

/// `SDL_CreateJoystickGUID` (SDL >= 2.26: the second word is the CRC16 of
/// the joystick name).
pub fn create_joystick_guid(
    bus: u16,
    vendor: u16,
    product: u16,
    version: u16,
    name: &[u8],
    driver_signature: u8,
    driver_data: u8,
) -> Guid {
    let mut guid = [0u8; 16];
    guid[0..2].copy_from_slice(&bus.to_le_bytes());
    guid[2..4].copy_from_slice(&crc16(0, name).to_le_bytes());
    if vendor != 0 && product != 0 {
        guid[4..6].copy_from_slice(&vendor.to_le_bytes());
        guid[8..10].copy_from_slice(&product.to_le_bytes());
        guid[12..14].copy_from_slice(&version.to_le_bytes());
        guid[14] = driver_signature;
        guid[15] = driver_data;
    } else {
        let mut available_space = guid.len() - 4;
        if driver_signature != 0 {
            available_space -= 2;
            guid[14] = driver_signature;
            guid[15] = driver_data;
        }
        // SDL_strlcpy: at most available_space - 1 bytes, then a NUL.
        let n = name.len().min(available_space - 1);
        guid[4..4 + n].copy_from_slice(&name[..n]);
        guid[4 + n] = 0;
    }
    guid
}

/// `SDL_GUIDToString`: 32 lowercase hex digits.
pub fn guid_to_string(guid: &Guid) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(32);
    for &b in guid {
        s.push(char::from(HEX[usize::from(b >> 4)]));
        s.push(char::from(HEX[usize::from(b & 0x0F)]));
    }
    s
}

/// `SDL_GetJoystickGUIDInfo`: (vendor, product, version, crc16).
pub fn joystick_guid_info(guid: &Guid) -> (u16, u16, u16, u16) {
    let w = |i: usize| u16::from_le_bytes([guid[2 * i], guid[2 * i + 1]]);
    let bus = w(0);
    // SDL_HARDWARE_BUS_VIRTUAL
    if (bus < 0x20 || bus == 0xFF) && w(3) == 0 && w(5) == 0 {
        (w(2), w(4), w(6), w(1))
    } else if bus < 0x20 {
        (0, 0, 0, w(1))
    } else {
        (0, 0, 0, 0)
    }
}

/// `SDL_GetJoystickGameControllerTypeFromVIDPID(vendor, product, NULL,
/// SDL_TRUE)`, reduced to the names `SDL_CreateJoystickName` falls back to.
fn controller_type_name(vendor: u16, product: u16) -> Option<&'static str> {
    use sdl_tables::Kind;
    const XBOX360: &str = "Xbox 360 Controller";
    const XBOXONE: &str = "Xbox One Controller";
    match (vendor, product) {
        // name-only identification needs a name, and the name is empty here
        (0x0000, 0x0000) | (0x0001, 0x0001) => None,
        (0x045e, 0x02fe) => Some(XBOXONE), // USB_PRODUCT_XBOX_ONE_XINPUT_CONTROLLER
        // Amazon Luna, Google Stadia, Joy-Cons, NVIDIA Shield: types without
        // a generic name
        (0x1949, 0x0419) | (0x0171, 0x0419) | (0x18d1, 0x9400) => None,
        (0x057e, 0x2006 | 0x2007 | 0x200e | 0x2008) => None,
        (0x0955, 0x7210 | 0x7214) => None,
        _ => match sdl_tables::guess_controller_type(vendor, product)? {
            Kind::Xbox360 => Some(XBOX360),
            Kind::XboxOne => Some(XBOXONE),
            Kind::Ps3 => Some("PS3 Controller"),
            Kind::Ps4 | Kind::XInputPs4 => Some("PS4 Controller"),
            Kind::Ps5 => Some("PS5 Controller"),
            Kind::SwitchPro | Kind::SwitchInputOnly | Kind::XInputSwitch => {
                Some("Nintendo Switch Pro Controller")
            }
            Kind::Other => None,
        },
    }
}

/// `PrefixMatch`: length of the case-insensitive common prefix.
fn prefix_match(a: &[u8], b: &[u8]) -> usize {
    a.iter()
        .zip(b)
        .take_while(|(x, y)| x.eq_ignore_ascii_case(y))
        .count()
}

/// `SDL_CreateJoystickName(vendor, product, NULL, product_name)`, as the
/// Linux driver calls it. Bytes, because the CRC of the GUID is computed on
/// the raw name.
pub fn create_joystick_name(vendor: u16, product: u16, product_name: &[u8]) -> Vec<u8> {
    const REPLACEMENTS: [(&str, &str); 10] = [
        ("ASTRO Gaming", "ASTRO"),
        ("Bensussen Deutsch & Associates,Inc.(BDA)", "BDA"),
        ("NVIDIA Corporation ", ""),
        ("Performance Designed Products", "PDP"),
        ("HORI CO.,LTD.", "HORI"),
        ("HORI CO.,LTD", "HORI"),
        ("Mad Catz Inc.", "Mad Catz"),
        ("QANBA USA, LLC", "Qanba"),
        ("QANBA USA,LLC", "Qanba"),
        ("Unknown ", ""),
    ];

    if let Some(custom) = sdl_tables::guess_controller_name(vendor, product) {
        return custom.as_bytes().to_vec();
    }

    // A C string stops at the first NUL.
    let product_name = &product_name[..product_name
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(product_name.len())];
    let skip = product_name.iter().take_while(|&&b| b == b' ').count();
    let product_name = &product_name[skip..];

    let mut name: Vec<u8> = if !product_name.is_empty() {
        product_name.to_vec()
    } else if vendor != 0 || product != 0 {
        // Couldn't find a controller name, try to give it one based on
        // device type
        match controller_type_name(vendor, product) {
            Some(n) => n.as_bytes().to_vec(),
            None => format!("0x{vendor:04x}/0x{product:04x}").into_bytes(),
        }
    } else {
        b"Controller".to_vec()
    };

    // Trim trailing whitespace
    while name.last() == Some(&b' ') {
        name.pop();
    }

    // Compress duplicate spaces
    let mut i = 0;
    while i + 1 < name.len() {
        if name[i] == b' ' && name[i + 1] == b' ' {
            name.remove(i);
        } else {
            i += 1;
        }
    }

    // Perform any manufacturer replacements
    for (prefix, replacement) in REPLACEMENTS {
        let prefix = prefix.as_bytes();
        if name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix) {
            name.splice(..prefix.len(), replacement.bytes());
            break;
        }
    }

    // Remove duplicate manufacturer or product in the name
    // e.g. Razer Razer Raiju Tournament Edition Wired
    // ES quirk kept from SDL: the loop bound uses the length before the
    // removal.
    let len = name.len();
    let mut i = 1;
    while i + 1 < len {
        let mut matchlen = prefix_match(&name, name.get(i..).unwrap_or(&[]));
        while matchlen > 0 {
            if name[matchlen] == b' ' {
                name.drain(..=matchlen);
                break;
            }
            matchlen -= 1;
        }
        if matchlen > 0 {
            // We matched the manufacturer's name and removed it
            break;
        }
        i += 1;
    }
    name
}

/// `SDL_ShouldIgnoreJoystick` (with `SDL_ShouldIgnoreGameController`'s
/// Linux checks; no hint-based allow/ignore lists).
pub fn should_ignore_joystick(name: &[u8], guid: &Guid) -> bool {
    let (vendor, product, _, _) = joystick_guid_info(guid);
    let id = sdl_tables::vidpid(vendor, product);
    if sdl_tables::JOYSTICK_BLACKLIST.contains(&id) || sdl_tables::ROG_CHAKRAM_LIST.contains(&id) {
        return true;
    }
    // Don't treat the PS3 and PS4 motion controls, the Nintendo IMU or the
    // Wii extension controls as separate game controllers.
    let ends = |s: &str| name.ends_with(s.as_bytes());
    if ends(" Motion Sensors")
        || (name.starts_with(b"Nintendo ") && name.windows(4).any(|w| w == b" IMU"))
        || ends(" Accelerometer")
        || ends(" IR")
        || ends(" Motion Plus")
        || ends(" Nunchuk")
    {
        return true;
    }
    // The Google Pixel fingerprint sensor reports itself as a joystick
    name == b"uinput-fpc"
}

/// What `IsJoystick` decides for an evdev node: the SDL name and GUID, or
/// `None` if SDL wouldn't list it as a joystick.
pub fn identify_joystick(caps: &DeviceCaps) -> Option<(Vec<u8>, Guid)> {
    // JSIOCGNAME fails on event nodes: SDL takes the EVIOCGID path, where
    // GuessIsJoystick filters (its EVIOCGBIT calls already succeeded).
    if guess_device_class(caps) & devclass::JOYSTICK == 0 {
        return None;
    }
    let mut id = caps.id;
    let name = create_joystick_name(id.vendor, id.product, &caps.name);

    // FixupDeviceInfoForMapping
    if id.vendor == 0x045e && id.product == 0x0b05 && id.version == 0x0903 {
        // This is a Microsoft Xbox One Elite Series 2 controller.
        // The first version of the firmware duplicated all the inputs.
        if caps.has_key(0x2c0) {
            id.version = 0x0902;
        }
    }
    if id.vendor == 0x3250 && (id.product == 0x1001 || id.product == 0x1002) {
        id.version = 0;
    }

    let guid = create_joystick_guid(id.bustype, id.vendor, id.product, id.version, &name, 0, 0);
    if should_ignore_joystick(&name, &guid) {
        return None;
    }
    Some((name, guid))
}

/// Keyboards SDL's evdev layer reads: keyboard class, not a joystick.
pub fn is_keyboard(caps: &DeviceCaps) -> bool {
    let class = guess_device_class(caps);
    class & devclass::KEYBOARD != 0 && class & devclass::JOYSTICK == 0
}

// ---------------------------------------------------------------------------
// Joystick configuration (ConfigJoystick) and value conversion.
// ---------------------------------------------------------------------------

/// `struct axis_correct` without the dead-zone variant (the
/// `SDL_LINUX_JOYSTICK_DEADZONES` hint, off by default, isn't set by ES).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AxisCorrect {
    pub minimum: i32,
    pub maximum: i32,
    pub scale: f32,
}

impl AxisCorrect {
    pub fn new(info: &AbsInfo) -> Self {
        let mut correct = Self {
            minimum: info.minimum,
            maximum: info.maximum,
            scale: 0.0,
        };
        if correct.minimum != correct.maximum {
            let value_range = correct.maximum.wrapping_sub(correct.minimum) as f32;
            let output_range = (AXIS_MAX - AXIS_MIN) as f32;
            correct.scale = output_range / value_range;
        }
        correct
    }

    /// `AxisCorrect`: raw evdev value -> -32768..32767.
    pub fn apply(&self, mut value: i32) -> i16 {
        if self.minimum != self.maximum {
            value =
                ((value.wrapping_sub(self.minimum)) as f32 * self.scale + AXIS_MIN as f32 + 0.5f32)
                    .floor() as i32;
        }
        value.clamp(AXIS_MIN, AXIS_MAX) as i16
    }
}

/// `struct hat_axis_correct`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HatCorrect {
    pub use_deadzones: bool,
    pub minimum: [i32; 2],
    pub maximum: [i32; 2],
}

/// `GuessIfAxesAreDigitalHat` (no `SDL_LINUX_DIGITAL_HATS` hint).
fn axes_are_digital_hat(x: Option<&AbsInfo>, y: Option<&AbsInfo>) -> bool {
    // If both axes are missing, they're not anything.
    if x.is_none() && y.is_none() {
        return false;
    }
    // If both axes have ranges constrained between -1 and 1, they're
    // definitely digital.
    let unit = |a: Option<&AbsInfo>| a.is_none_or(|a| a.minimum == -1 && a.maximum == 1);
    if unit(x) && unit(y) {
        return true;
    }
    // If both axes lack fuzz, flat, and resolution values, they're probably
    // digital.
    let plain =
        |a: Option<&AbsInfo>| a.is_none_or(|a| a.fuzz == 0 && a.flat == 0 && a.resolution == 0);
    plain(x) && plain(y)
}

/// The per-device tables `ConfigJoystick` builds: which evdev code is which
/// SDL button / axis / hat.
#[derive(Debug, Clone)]
pub struct JoyConfig {
    pub nbuttons: i32,
    pub naxes: i32,
    pub nhats: i32,
    pub nballs: i32,
    /// `key_map`: evdev key code -> button index (`0xFF` = none).
    key_map: Vec<u8>,
    has_key: Vec<bool>,
    abs_map: [u8; ABS_MAX],
    has_abs: [bool; ABS_MAX],
    abs_correct: [AxisCorrect; ABS_MAX],
    hats_indices: [i32; 4],
    has_hat: [bool; 4],
    hat_correct: [HatCorrect; 4],
}

impl JoyConfig {
    /// Port of `ConfigJoystick` for event nodes (default hints: no axis
    /// dead zones, hat dead zones on).
    pub fn new(caps: &DeviceCaps) -> Self {
        let mut cfg = Self {
            nbuttons: 0,
            naxes: 0,
            nhats: 0,
            nballs: 0,
            key_map: vec![0xFF; KEY_MAX],
            has_key: vec![false; KEY_MAX],
            abs_map: [0xFF; ABS_MAX],
            has_abs: [false; ABS_MAX],
            abs_correct: [AxisCorrect::default(); ABS_MAX],
            hats_indices: [0; 4],
            has_hat: [false; 4],
            hat_correct: [HatCorrect::default(); 4],
        };

        // Get the number of buttons, axes, and other thingamajigs
        for i in (BTN_JOYSTICK..KEY_MAX).chain(0..BTN_JOYSTICK) {
            if caps.has_key(i) {
                cfg.key_map[i] = cfg.nbuttons as u8;
                cfg.has_key[i] = true;
                cfg.nbuttons += 1;
            }
        }
        for i in (ABS_HAT0X..=ABS_HAT3Y).step_by(2) {
            let x = caps.has_abs(i).then_some(caps.absinfo[i]).flatten();
            let y = caps.has_abs(i + 1).then_some(caps.absinfo[i + 1]).flatten();
            if axes_are_digital_hat(x.as_ref(), y.as_ref()) {
                let hat_index = (i - ABS_HAT0X) / 2;
                cfg.hats_indices[hat_index] = cfg.nhats;
                cfg.has_hat[hat_index] = true;
                cfg.hat_correct[hat_index] = HatCorrect {
                    use_deadzones: true,
                    minimum: [x.map_or(-1, |a| a.minimum), y.map_or(-1, |a| a.minimum)],
                    maximum: [x.map_or(1, |a| a.maximum), y.map_or(1, |a| a.maximum)],
                };
                cfg.nhats += 1;
            }
        }
        for i in 0..ABS_MAX {
            // Skip digital hats
            if cfg.sdl226_has_hat_lookup((i as i32 - ABS_HAT0X as i32) / 2) {
                continue;
            }
            if caps.has_abs(i) {
                let Some(info) = caps.absinfo[i] else {
                    continue;
                };
                cfg.abs_map[i] = cfg.naxes as u8;
                cfg.has_abs[i] = true;
                cfg.abs_correct[i] = AxisCorrect::new(&info);
                cfg.naxes += 1;
            }
        }
        if caps.has_rel(REL_X) || caps.has_rel(REL_Y) {
            cfg.nballs += 1;
        }
        cfg
    }

    /// SDL 2.26 quirk kept: the "skip digital hats" test of `ConfigJoystick`
    /// reads `has_hat[(i - ABS_HAT0X) / 2]` for every axis code, i.e. out of
    /// the array for codes outside the hat range (fixed in SDL 2.30). With
    /// the `struct joystick_hwdata` layout of SDL 2.26 (all 4-byte fields,
    /// identical on armhf and x86-64), those reads land on:
    /// `-8` `abs_correct[62].scale`, `-7` `fresh`, `-6`
    /// `recovering_from_dropped`, `-5` `m_bSteamController` (all zero at
    /// that point), `-4..-1` `hats_indices[0..4]`, and `4..23` the fields of
    /// `hat_correct[0..4]`. So, e.g., ABS_GAS / ABS_BRAKE disappear when a
    /// device has two digital hats, and axes 0x18-0x21 disappear when hat 0
    /// is digital. Reproducing it keeps axis numbers equal to ES's.
    fn sdl226_has_hat_lookup(&self, index: i32) -> bool {
        match index {
            0..=3 => self.has_hat[index as usize],
            -4..=-1 => self.hats_indices[(index + 4) as usize] != 0,
            4..=23 => {
                let hc = &self.hat_correct[((index - 4) / 5) as usize];
                let field = match (index - 4) % 5 {
                    0 => i32::from(hc.use_deadzones),
                    1 => hc.minimum[0],
                    2 => hc.minimum[1],
                    3 => hc.maximum[0],
                    _ => hc.maximum[1],
                };
                field != 0
            }
            _ => false,
        }
    }

    /// Button index of an evdev key code (`None` when not a button).
    pub fn button_of(&self, code: usize) -> Option<u8> {
        self.key_map.get(code).copied().filter(|&b| b != 0xFF)
    }

    /// Axis index of an evdev ABS code (`None` when not an SDL axis).
    pub fn axis_of(&self, code: usize) -> Option<u8> {
        self.abs_map.get(code).copied().filter(|&a| a != 0xFF)
    }

    /// Hat index of a hat pair (`None` when it isn't a digital hat).
    pub fn hat_of(&self, hat_pair: usize) -> Option<u8> {
        (hat_pair < 4 && self.has_hat[hat_pair]).then(|| self.hats_indices[hat_pair] as u8)
    }

    fn axis_correct(&self, code: usize) -> AxisCorrect {
        self.abs_correct.get(code).copied().unwrap_or_default()
    }
}

/// `SDL_JoystickAxesCenteredAtZero`.
fn axes_centered_at_zero(vendor: u16, product: u16, naxes: i32) -> bool {
    const ZERO_CENTERED: [u32; 2] = [
        sdl_tables::vidpid(0x0e8f, 0x3013), // HuiJia SNES USB adapter
        sdl_tables::vidpid(0x05a0, 0x3232), // 8Bitdo Zero Gamepad
    ];
    // Assume D-pad or thumbstick style axes are centered at 0
    naxes == 2 || ZERO_CENTERED.contains(&sdl_tables::vidpid(vendor, product))
}

/// `SDL_JoystickAxisInfo`.
#[derive(Debug, Clone, Copy, Default)]
struct AxisInfo {
    initial_value: i16,
    value: i16,
    zero: i16,
    has_initial_value: bool,
    has_second_value: bool,
    sent_initial_value: bool,
    sending_initial_value: bool,
}

/// Snapshot of a device's current state (`EVIOCGABS` values and
/// `EVIOCGKEY`), as read by `PollAllValues`.
#[derive(Debug, Clone)]
pub struct DeviceState {
    pub abs: [Option<i32>; ABS_MAX + 1],
    pub keys: Option<[u8; KEY_BYTES]>,
}

impl Default for DeviceState {
    fn default() -> Self {
        Self {
            abs: [None; ABS_MAX + 1],
            keys: None,
        }
    }
}

/// An opened joystick: `SDL_Joystick` + `struct joystick_hwdata`. All the
/// event logic is here, independent of the file descriptor, so it can be
/// tested with fake devices.
#[derive(Debug)]
pub struct Joystick {
    pub instance_id: JoystickId,
    pub name: String,
    pub guid: Guid,
    pub config: JoyConfig,
    ref_count: i32,
    attached: bool,
    /// `hwdata->item` link: the joylist entry, cleared when removed.
    path: Option<PathBuf>,
    fd: Option<OwnedFd>,
    hat_axes: Vec<[i32; 2]>,
    axes: Vec<AxisInfo>,
    buttons: Vec<u8>,
    hats: Vec<u8>,
    recovering_from_dropped: bool,
    gone: bool,
}

const SDL_PRESSED: u8 = 1;
const SDL_RELEASED: u8 = 0;

impl Joystick {
    /// `SDL_JoystickOpen` minus the I/O: allocates the state for `caps`.
    pub fn new(instance_id: JoystickId, name: String, guid: Guid, caps: &DeviceCaps) -> Self {
        let config = JoyConfig::new(caps);
        let (vendor, product, _, _) = joystick_guid_info(&guid);
        let mut axes = vec![AxisInfo::default(); config.naxes as usize];
        // If this joystick is known to have all zero centered axes, skip
        // the auto-centering code
        if axes_centered_at_zero(vendor, product, config.naxes) {
            for a in &mut axes {
                a.has_initial_value = true;
            }
        }
        Self {
            instance_id,
            name,
            guid,
            ref_count: 1,
            attached: true,
            path: None,
            fd: None,
            hat_axes: vec![[1, 1]; config.nhats as usize],
            axes,
            buttons: vec![SDL_RELEASED; config.nbuttons as usize],
            hats: vec![hat::CENTERED; config.nhats as usize],
            recovering_from_dropped: false,
            gone: false,
            config,
        }
    }

    /// What `SDL_JoystickOpen` + the getters ES calls report.
    pub fn info(&self) -> JoystickInfo {
        let (vendor, product, _, _) = joystick_guid_info(&self.guid);
        JoystickInfo {
            instance_id: self.instance_id,
            name: self.name.clone(),
            guid: guid_to_string(&self.guid),
            num_axes: self.config.naxes,
            num_buttons: self.config.nbuttons,
            num_hats: self.config.nhats,
            vendor,
            product,
        }
    }

    /// `SDL_JoystickGetAxis`.
    pub fn axis(&self, axis: i32) -> i16 {
        usize::try_from(axis)
            .ok()
            .and_then(|a| self.axes.get(a))
            .map_or(0, |a| a.value)
    }

    /// `SDL_PrivateJoystickAxis` (background events allowed).
    fn private_axis(&mut self, axis: u8, value: i16, out: &mut VecDeque<Event>) {
        let id = self.instance_id;
        // Make sure we're not getting garbage or duplicate events
        let Some(info) = self.axes.get_mut(usize::from(axis)) else {
            return;
        };
        if !info.has_initial_value
            || (!info.has_second_value
                && (info.initial_value <= -32767 || info.initial_value == 32767)
                && i32::from(value).abs() < AXIS_MAX / 4)
        {
            info.initial_value = value;
            info.value = value;
            info.zero = value;
            info.has_initial_value = true;
        } else if value == info.value && !info.sending_initial_value {
            return;
        } else {
            info.has_second_value = true;
        }
        if !info.sent_initial_value {
            // Make sure we don't send motion until there's real activity on
            // this axis
            const MAX_ALLOWED_JITTER: i32 = AXIS_MAX / 80;
            if (i32::from(value) - i32::from(info.value)).abs() <= MAX_ALLOWED_JITTER {
                return;
            }
            info.sent_initial_value = true;
            info.sending_initial_value = true;
            let initial = info.initial_value;
            self.private_axis(axis, initial, out);
            let info = &mut self.axes[usize::from(axis)];
            info.sending_initial_value = false;
        }
        // Update internal joystick state
        self.axes[usize::from(axis)].value = value;
        out.push_back(Event::JoyAxisMotion {
            which: id,
            axis,
            value,
        });
    }

    /// `SDL_PrivateJoystickHat`.
    fn private_hat(&mut self, hat: u8, value: u8, out: &mut VecDeque<Event>) {
        let Some(cur) = self.hats.get_mut(usize::from(hat)) else {
            return;
        };
        if *cur == value {
            return;
        }
        *cur = value;
        out.push_back(Event::JoyHatMotion {
            which: self.instance_id,
            hat,
            value,
        });
    }

    /// `SDL_PrivateJoystickButton`; `state` is the raw evdev value (2,
    /// autorepeat, is an invalid state SDL drops).
    fn private_button(&mut self, button: u8, state: i32, out: &mut VecDeque<Event>) {
        let state = match state {
            1 => SDL_PRESSED,
            0 => SDL_RELEASED,
            _ => return,
        };
        let Some(cur) = self.buttons.get_mut(usize::from(button)) else {
            return;
        };
        if *cur == state {
            return;
        }
        *cur = state;
        let which = self.instance_id;
        out.push_back(if state == SDL_PRESSED {
            Event::JoyButtonDown { which, button }
        } else {
            Event::JoyButtonUp { which, button }
        });
    }

    /// `HandleHat`: digital hat axis value -> `SDL_HAT_*` position.
    fn handle_hat(
        &mut self,
        hat_pair: usize,
        axis: usize,
        mut value: i32,
        out: &mut VecDeque<Event>,
    ) {
        const POSITION_MAP: [[u8; 3]; 3] = [
            [hat::LEFT | hat::UP, hat::UP, hat::RIGHT | hat::UP],
            [hat::LEFT, hat::CENTERED, hat::RIGHT],
            [hat::LEFT | hat::DOWN, hat::DOWN, hat::RIGHT | hat::DOWN],
        ];
        let hatnum = self.config.hats_indices[hat_pair] as usize;
        let correct = &mut self.config.hat_correct[hat_pair];
        // The dead zones prevent the slightest of twitches on an analog axis
        // from registering as a hat movement.
        if value < 0 {
            if value <= correct.minimum[axis] {
                correct.minimum[axis] = value;
                value = 0;
            } else if !correct.use_deadzones || value < correct.minimum[axis] / 3 {
                value = 0;
            } else {
                value = 1;
            }
        } else if value > 0 {
            if value >= correct.maximum[axis] {
                correct.maximum[axis] = value;
                value = 2;
            } else if !correct.use_deadzones || value > correct.maximum[axis] / 3 {
                value = 2;
            } else {
                value = 1;
            }
        } else {
            value = 1;
        }
        let Some(the_hat) = self.hat_axes.get_mut(hatnum) else {
            return;
        };
        if value != the_hat[axis] {
            the_hat[axis] = value;
            let pos = POSITION_MAP[the_hat[1] as usize][the_hat[0] as usize];
            self.private_hat(hatnum as u8, pos, out);
        }
    }

    /// One `struct input_event` of `HandleInputEvents`. Returns `true` when
    /// the state must be re-read (`PollAllValues`) after a `SYN_DROPPED`.
    pub fn handle_event(
        &mut self,
        kind: u16,
        code: u16,
        value: i32,
        out: &mut VecDeque<Event>,
    ) -> bool {
        // If the kernel sent a SYN_DROPPED, we are supposed to ignore the
        // rest of the packet (the end of it signified by a SYN_REPORT)
        if self.recovering_from_dropped && (kind != EV_SYN || code != SYN_REPORT) {
            return false;
        }
        let code = usize::from(code);
        match kind {
            EV_KEY => {
                if let Some(button) = self.config.button_of(code) {
                    self.private_button(button, value, out);
                }
            }
            EV_ABS => {
                if (ABS_HAT0X..=ABS_HAT3Y).contains(&code) {
                    let hat_pair = (code - ABS_HAT0X) / 2;
                    if self.config.has_hat[hat_pair] {
                        self.handle_hat(hat_pair, code % 2, value, out);
                        return false;
                    }
                }
                let value = self.config.axis_correct(code).apply(value);
                if let Some(axis) = self.config.axis_of(code) {
                    self.private_axis(axis, value, out);
                }
            }
            EV_SYN => match code as u16 {
                SYN_DROPPED => self.recovering_from_dropped = true,
                SYN_REPORT if self.recovering_from_dropped => {
                    self.recovering_from_dropped = false;
                    // try to sync up to current state now
                    return true;
                }
                _ => {}
            },
            _ => {}
        }
        false
    }

    /// `PollAllValues`: sends the current state (at open time and after a
    /// `SYN_DROPPED`).
    pub fn poll_all_values(&mut self, state: &DeviceState, out: &mut VecDeque<Event>) {
        // Poll all axis
        for code in ABS_X..ABS_MAX {
            if self.config.has_abs[code]
                && let Some(v) = state.abs[code]
            {
                let v = self.config.abs_correct[code].apply(v);
                self.private_axis(self.config.abs_map[code], v, out);
            }
        }
        // Poll all digital hats
        for code in ABS_HAT0X..=ABS_HAT3Y {
            let base = code - ABS_HAT0X;
            if self.config.has_hat[base / 2]
                && let Some(v) = state.abs[code]
            {
                self.handle_hat(base / 2, base % 2, v, out);
            }
        }
        // Poll all buttons
        if let Some(keys) = &state.keys {
            for code in 0..KEY_MAX {
                if self.config.has_key[code] {
                    let pressed = test_bit(keys, code);
                    self.private_button(self.config.key_map[code], i32::from(pressed), out);
                }
            }
        }
    }

    /// `SDL_PrivateJoystickForceRecentering`.
    fn force_recentering(&mut self, out: &mut VecDeque<Event>) {
        for i in 0..self.axes.len() {
            if self.axes[i].has_initial_value {
                let zero = self.axes[i].zero;
                self.private_axis(i as u8, zero, out);
            }
        }
        for i in 0..self.buttons.len() {
            self.private_button(i as u8, 0, out);
        }
        for i in 0..self.hats.len() {
            self.private_hat(i as u8, hat::CENTERED, out);
        }
    }

    /// Reads the current state of the device (`PollAllValues`' ioctls).
    fn read_state(&self) -> DeviceState {
        let mut state = DeviceState::default();
        let Some(fd) = &self.fd else {
            return state;
        };
        let fd = fd.as_raw_fd();
        for code in 0..ABS_MAX {
            if self.config.has_abs[code] || (ABS_HAT0X..=ABS_HAT3Y).contains(&code) {
                let mut info = AbsInfo::default();
                // SAFETY: `info` is a `struct input_absinfo`.
                if unsafe { ioctl_read(fd, eviocgabs(code), &mut info) } {
                    state.abs[code] = Some(info.value);
                }
            }
        }
        let mut keys = [0u8; KEY_BYTES];
        // SAFETY: `keys` has the size encoded in the request.
        if unsafe { ioctl_read(fd, eviocgkey(KEY_BYTES), keys.as_mut_ptr()) } {
            state.keys = Some(keys);
        }
        state
    }

    /// The state the joystick is in when it is opened, taken as its rest
    /// state: SDL's `driver->Update` at open, with events off.
    ///
    /// ES bug fixed: that state (a button held down, a GPIO input wired to
    /// nothing that always reads "pressed", an axis resting off center) was
    /// reported as input, so a stuck START opened the menu at every
    /// start-up; the SDL backend already reads it with events off
    /// (`sdl.rs`, `open_joystick`). Only later changes are input now, on
    /// both backends.
    fn absorb_state_at_open(&mut self, state: &DeviceState) {
        let mut ignored = VecDeque::new();
        self.poll_all_values(state, &mut ignored);
        self.update(&mut ignored);
    }

    /// `HandleInputEvents`: drains the device.
    fn update(&mut self, out: &mut VecDeque<Event>) {
        let Some(fd) = self.fd.as_ref().map(AsRawFd::as_raw_fd) else {
            return;
        };
        let mut events = [InputEvent::default(); 32];
        loop {
            match read_events(fd, &mut events) {
                Ok(0) => break,
                Ok(n) => {
                    for ev in &events[..n] {
                        if self.handle_event(ev.kind, ev.code, ev.value, out) {
                            let state = self.read_state();
                            self.poll_all_values(&state, out);
                        }
                    }
                }
                Err(e) => {
                    if e == libc::ENODEV {
                        // We have to wait until the JoystickDetect callback
                        // to remove this
                        self.gone = true;
                    }
                    break;
                }
            }
        }
    }
}

/// Reads whole `input_event`s from a non-blocking fd: `Ok(0)` when there is
/// nothing to read, `Err(errno)` on error.
fn read_events(fd: RawFd, buf: &mut [InputEvent]) -> Result<usize, i32> {
    let size = std::mem::size_of_val(buf);
    // SAFETY: `buf` is valid for `size` bytes and `InputEvent` is plain data.
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), size) };
    if n < 0 {
        let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return if errno == libc::EAGAIN || errno == libc::EINTR {
            Ok(0)
        } else {
            Err(errno)
        };
    }
    Ok(n as usize / std::mem::size_of::<InputEvent>())
}

// ---------------------------------------------------------------------------
// The event source.
// ---------------------------------------------------------------------------

/// `SDL_last_joystick_instance_id`: process-wide, so ids keep increasing
/// across `SDL_QuitSubSystem` / re-init like in ES (game launches).
static NEXT_INSTANCE_ID: AtomicI32 = AtomicI32::new(0);

/// `SDL_JOY_DETECT_INTERVAL_MS` of the polling fallback.
const JOY_DETECT_INTERVAL: Duration = Duration::from_millis(3000);

/// An `SDL_joylist_item`.
#[derive(Debug)]
struct JoyItem {
    instance_id: JoystickId,
    path: PathBuf,
    name: String,
    guid: Guid,
    devnum: u64,
    caps: DeviceCaps,
}

/// A keyboard read by SDL's evdev layer.
#[derive(Debug)]
struct KeyboardDev {
    path: PathBuf,
    fd: OwnedFd,
}

/// Options of [`EvdevEventSource`].
#[derive(Debug, Clone)]
pub struct EvdevOptions {
    /// Directory of the event nodes (`/dev/input`).
    pub input_dir: PathBuf,
    /// Sysfs input class (`/sys/class/input`), used to order joysticks by
    /// their `jsN` number like SDL.
    pub sys_class_input: PathBuf,
    /// Read keyboards (off when a window system provides the keyboard).
    pub keyboards: bool,
    /// Devices skipped entirely, by exact `EVIOCGNAME`. Not an SDL feature:
    /// on MiSTer, Main_MiSTer's uinput keyboard replays gamepad d-pads as
    /// arrow keys while the Linux framebuffer is shown, which would deliver
    /// every press twice, and our own uinput keyboard only sends F9/F12 to
    /// Main.
    pub ignored_names: Vec<String>,
    /// The console whose keymap the keyboards' text follows (SDL's
    /// `/dev/tty`), opened at the first key event; `None`: the kernel's
    /// default US keymap.
    pub console: Option<PathBuf>,
}

impl Default for EvdevOptions {
    fn default() -> Self {
        Self {
            input_dir: PathBuf::from("/dev/input"),
            sys_class_input: PathBuf::from("/sys/class/input"),
            keyboards: true,
            ignored_names: vec![
                MISTER_UINPUT_NAME.to_owned(),
                MISTERSTATION_UINPUT_NAME.to_owned(),
            ],
            // (the tests never read the console of the terminal running
            // them)
            console: (!cfg!(test)).then(|| PathBuf::from("/dev/tty")),
        }
    }
}

/// `UINPUT_NAME` of Main_MiSTer (`input.cpp`).
pub const MISTER_UINPUT_NAME: &str = "MiSTer virtual input";
/// Name of the uinput keyboard `app::mister::framebuffer` creates.
pub const MISTERSTATION_UINPUT_NAME: &str = "MiSTerStation virtual keyboard";

/// SDL's event queue fed by evdev keyboards and joysticks.
pub struct EvdevEventSource {
    opts: EvdevOptions,
    inotify: Option<OwnedFd>,
    last_detect: Option<Instant>,
    last_dir_mtime: i64,
    keyboards: Vec<KeyboardDev>,
    /// `SDL_joylist`, in device index order.
    joylist: Vec<JoyItem>,
    /// `SDL_joysticks`: opened joysticks, most recently opened first.
    joysticks: Vec<Joystick>,
    queue: VecDeque<Event>,
    keyboard: KeyboardState,
    text_input: bool,
    /// The keymap of the typed text (`SDL_EVDEV_kbd_init`), chosen at the
    /// first key event.
    text_keymap: TextKeymap,
    pollfds: Vec<libc::pollfd>,
}

/// Where the keyboards' text comes from.
enum TextKeymap {
    /// No key event yet: the console is not opened.
    NotOpened,
    /// The console's keymap (SDL's).
    Console(Box<KbdState>),
    /// No console: the kernel's default US keymap.
    Us,
}

impl EvdevEventSource {
    /// `SDL_InitSubSystem(SDL_INIT_JOYSTICK)` (+ the evdev keyboard): scans
    /// the existing devices, queuing `JoyDeviceAdded` for each joystick like
    /// SDL, and watches `/dev/input` for hotplug.
    pub fn new(opts: EvdevOptions) -> Self {
        let mut src = Self {
            opts,
            inotify: None,
            last_detect: None,
            last_dir_mtime: 0,
            keyboards: Vec::new(),
            joylist: Vec::new(),
            joysticks: Vec::new(),
            queue: VecDeque::new(),
            keyboard: KeyboardState::default(),
            // SDL_VideoInit starts text input when there's no screen
            // keyboard, so it is on until SDL_StopTextInput.
            text_input: true,
            text_keymap: TextKeymap::NotOpened,
            pollfds: Vec::new(),
        };
        // Manually scan first, since we sort by device number
        src.fallback_detect(true);
        src.inotify = src.init_inotify();
        src
    }

    fn init_inotify(&self) -> Option<OwnedFd> {
        // SAFETY: plain syscall; the fd is owned right away.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            log::warn!(
                "Unable to initialize inotify, falling back to polling: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        // SAFETY: `fd` was just created and is owned by nobody else.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let dir = CString::new(self.opts.input_dir.as_os_str().as_bytes()).ok()?;
        // We need to watch for attribute changes in addition to creation,
        // because when a device is first created, it has permissions that
        // we can't read.
        let mask = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVE | libc::IN_ATTRIB;
        // SAFETY: valid fd and NUL-terminated path.
        if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), dir.as_ptr(), mask) } < 0 {
            log::warn!(
                "Unable to add inotify watch, falling back to polling: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        Some(fd)
    }

    /// `IsJoystickEventNode`.
    fn is_event_node(name: &[u8]) -> bool {
        name.strip_prefix(b"event")
            .is_some_and(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit))
    }

    /// `get_event_joystick_index`: the `jsN` number of an event node.
    fn event_joystick_index(&self, event: i32) -> i32 {
        let dir = self
            .opts
            .sys_class_input
            .join(format!("event{event}/device"));
        let Ok(entries) = std::fs::read_dir(dir) else {
            return -1;
        };
        let mut names: Vec<Vec<u8>> = entries
            .flatten()
            .map(|e| e.file_name().as_bytes().to_vec())
            .collect();
        names.sort();
        let mut index = -1;
        for n in names {
            if let Some(rest) = n.strip_prefix(b"js") {
                index = atoi(rest);
            }
        }
        index
    }

    /// `LINUX_FallbackJoystickDetect`: scans `/dev/input` (at init, and every
    /// 3 s when inotify isn't available).
    fn fallback_detect(&mut self, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last_detect
                .is_some_and(|t| now.duration_since(t) < JOY_DETECT_INTERVAL)
        {
            return;
        }
        // Opening input devices can generate synchronous device I/O, so
        // avoid it if we can
        if let Some(mtime) = dir_mtime(&self.opts.input_dir)
            && (mtime != self.last_dir_mtime || force)
        {
            let mut nodes: Vec<(i32, i32, Vec<u8>)> = std::fs::read_dir(&self.opts.input_dir)
                .map(|d| {
                    d.flatten()
                        .map(|e| e.file_name().as_bytes().to_vec())
                        .filter(|n| Self::is_event_node(n))
                        .map(|n| {
                            let num = atoi(&n[5..]);
                            (num, self.event_joystick_index(num), n)
                        })
                        .collect()
                })
                .unwrap_or_default();
            nodes.sort_by(|a, b| sort_entries((a.0, a.1), (b.0, b.1)));
            for (_, _, n) in nodes {
                let path = self.opts.input_dir.join(std::ffi::OsStr::from_bytes(&n));
                self.maybe_add_device(&path);
            }
            self.last_dir_mtime = mtime;
        }
        self.last_detect = Some(now);
    }

    /// `MaybeAddDevice` (+ the keyboard side of SDL's evdev hotplug).
    fn maybe_add_device(&mut self, path: &Path) {
        let Ok(meta) = std::fs::metadata(path) else {
            return;
        };
        let devnum = std::os::unix::fs::MetadataExt::rdev(&meta);
        // Check to make sure it's not already in list.
        let known_joystick = self.joylist.iter().any(|j| j.devnum == devnum);
        let known_keyboard = self.keyboards.iter().any(|k| k.path == path);
        if known_joystick || known_keyboard {
            return;
        }
        let Some(fd) = open_device(path, libc::O_RDONLY | libc::O_NONBLOCK) else {
            return;
        };
        let Some(caps) = DeviceCaps::read(fd.as_raw_fd()) else {
            return;
        };
        if self
            .opts
            .ignored_names
            .iter()
            .any(|n| n.as_bytes() == caps.name.as_slice())
        {
            return;
        }
        if let Some((name, guid)) = identify_joystick(&caps) {
            drop(fd);
            let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
            self.joylist.push(JoyItem {
                instance_id,
                path: path.to_path_buf(),
                name: String::from_utf8_lossy(&name).into_owned(),
                guid,
                devnum,
                caps,
            });
            // SDL_PrivateJoystickAdded
            self.queue.push_back(Event::JoyDeviceAdded {
                device_index: self.joylist.len() as i32 - 1,
            });
        } else if self.opts.keyboards && is_keyboard(&caps) {
            self.keyboards.push(KeyboardDev {
                path: path.to_path_buf(),
                fd,
            });
        }
    }

    /// `MaybeRemoveDevice`.
    fn maybe_remove_device(&mut self, path: &Path) {
        self.keyboards.retain(|k| k.path != path);
        if let Some(i) = self.joylist.iter().position(|j| j.path == path) {
            self.remove_joylist_item(i);
        }
    }

    /// `RemoveJoylistItem` + `SDL_PrivateJoystickRemoved`.
    fn remove_joylist_item(&mut self, index: usize) {
        let item = self.joylist.remove(index);
        // Find this joystick... (ES quirk kept from SDL: the index used to
        // fix up queued add events is the position in the *opened* list)
        let mut device_index = 0;
        let mut found = None;
        for (i, j) in self.joysticks.iter().enumerate() {
            if j.instance_id == item.instance_id {
                found = Some(i);
                break;
            }
            device_index += 1;
        }
        if let Some(i) = found {
            let j = &mut self.joysticks[i];
            j.force_recentering(&mut self.queue);
            j.attached = false;
            j.path = None;
            j.fd = None;
        }
        self.queue.push_back(Event::JoyDeviceRemoved {
            which: item.instance_id,
        });
        // UpdateEventsForDeviceRemoval
        let mut kept = VecDeque::with_capacity(self.queue.len());
        for ev in self.queue.drain(..) {
            match ev {
                Event::JoyDeviceAdded { device_index: d } if d == device_index => {}
                Event::JoyDeviceAdded { device_index: d } if d > device_index => {
                    kept.push_back(Event::JoyDeviceAdded {
                        device_index: d - 1,
                    });
                }
                other => kept.push_back(other),
            }
        }
        self.queue = kept;
    }

    /// `LINUX_InotifyJoystickDetect`.
    fn inotify_detect(&mut self) {
        let Some(fd) = self.inotify.as_ref().map(AsRawFd::as_raw_fd) else {
            return;
        };
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: `buf` is valid for its length.
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
            let mut off = 0;
            let header = std::mem::size_of::<libc::inotify_event>();
            while off + header <= n as usize {
                // SAFETY: the kernel wrote a whole inotify_event here;
                // read_unaligned copes with the byte buffer's alignment.
                let ev: libc::inotify_event =
                    unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
                let name_len = ev.len as usize;
                let name = &buf[off + header..(off + header + name_len).min(n as usize)];
                let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
                if name_len > 0 && Self::is_event_node(name) {
                    let path = self.opts.input_dir.join(std::ffi::OsStr::from_bytes(name));
                    if ev.mask & (libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_ATTRIB) != 0 {
                        self.maybe_add_device(&path);
                    } else if ev.mask & (libc::IN_DELETE | libc::IN_MOVED_FROM) != 0 {
                        self.maybe_remove_device(&path);
                    }
                    // Batocera: a light gun may have no joystick node, so
                    // every event node change looks for guns again
                    if ev.mask
                        & (libc::IN_CREATE
                            | libc::IN_MOVED_TO
                            | libc::IN_DELETE
                            | libc::IN_MOVED_FROM)
                        != 0
                    {
                        crate::core::gun_manager::request_rescan();
                    }
                }
                off += header + name_len;
            }
        }
    }

    /// `LINUX_JoystickDetect` + `HandlePendingRemovals`. `inotify_ready`:
    /// whether `poll(2)` reported the inotify descriptor readable.
    fn detect(&mut self, inotify_ready: bool) {
        if self.inotify.is_some() {
            if inotify_ready {
                self.inotify_detect();
            }
        } else {
            self.fallback_detect(false);
        }
        // HandlePendingRemovals
        let mut i = 0;
        while i < self.joylist.len() {
            let path = &self.joylist[i].path;
            let gone = self
                .joysticks
                .iter()
                .any(|j| j.attached && j.gone && j.path.as_ref() == Some(path));
            if gone {
                self.remove_joylist_item(i);
            } else {
                i += 1;
            }
        }
    }

    /// Reads a keyboard's pending events (`SDL_EVDEV_Poll`).
    fn read_keyboard(&mut self, k: usize) -> bool {
        let fd = self.keyboards[k].fd.as_raw_fd();
        let mut events = [InputEvent::default(); 32];
        loop {
            match read_events(fd, &mut events) {
                Ok(0) => return true,
                Ok(n) => {
                    for ev in &events[..n] {
                        if ev.kind == EV_KEY {
                            self.handle_key(u32::from(ev.code), ev.value);
                        }
                    }
                }
                Err(_) => return false,
            }
        }
    }

    /// The `EV_KEY` branch of `SDL_EVDEV_Poll` for keyboards (+ the text of
    /// `SDL_EVDEV_kbd_keycode`).
    fn handle_key(&mut self, code: u32, value: i32) {
        // Mouse buttons are not keys.
        if (BTN_MOUSE..BTN_MOUSE + 8).contains(&(code as usize)) {
            return;
        }
        let scancode = keycodes::scancode_from_linux(code);
        if scancode != keycodes::scancode::UNKNOWN {
            let down = match value {
                0 => Some(false),
                1 | 2 => Some(true),
                _ => None,
            };
            if let Some(ev) = down.and_then(|d| self.keyboard.send_key(d, scancode)) {
                self.queue.push_back(if ev.down {
                    Event::KeyDown {
                        keycode: ev.keycode,
                        repeat: ev.repeat,
                    }
                } else {
                    Event::KeyUp {
                        keycode: ev.keycode,
                    }
                });
            }
        }
        // SDL_EVDEV_kbd_keycode
        if matches!(self.text_keymap, TextKeymap::NotOpened) {
            self.text_keymap = match self.opts.console.as_deref().and_then(KbdState::open) {
                Some(kbd) => TextKeymap::Console(Box::new(kbd)),
                None => TextKeymap::Us,
            };
        }
        let text = match &mut self.text_keymap {
            // (every key event: the console's modifiers are its own keys)
            TextKeymap::Console(kbd) => kbd.keycode(code, value),
            _ if value != 0 && self.text_input => {
                keycodes::us_text(scancode, self.keyboard.mod_state()).map(InputText::from)
            }
            _ => None,
        };
        // SDL_SendKeyboardText: don't post text events for unprintable
        // characters
        if let Some(text) = text
            && self.text_input
            && text
                .as_bytes()
                .first()
                .is_some_and(|&c| c >= b' ' && c != 127)
        {
            self.queue.push_back(Event::TextInput { text });
        }
    }

    /// `SDL_PumpEvents`: keyboards, then joysticks, then hotplug. Only the
    /// descriptors `poll(2)` reports readable are read.
    fn pump(&mut self, timeout_ms: i32) {
        self.pollfds.clear();
        let push = |v: &mut Vec<libc::pollfd>, fd: RawFd| {
            v.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        };
        for k in &self.keyboards {
            push(&mut self.pollfds, k.fd.as_raw_fd());
        }
        for j in &self.joysticks {
            match &j.fd {
                Some(fd) if j.attached && !j.gone => push(&mut self.pollfds, fd.as_raw_fd()),
                _ => push(&mut self.pollfds, -1),
            }
        }
        let inotify_index = self.pollfds.len();
        if let Some(fd) = &self.inotify {
            push(&mut self.pollfds, fd.as_raw_fd());
        }
        // Batocera's refresh event: work posted to the UI thread by a
        // worker ends the wait (the window drains the descriptor)
        let refresh_index = self.pollfds.len();
        let refresh_fd = crate::core::power_saver::refresh_fd();
        if let Some(fd) = refresh_fd {
            push(&mut self.pollfds, fd);
        }
        // the descriptors registered with `wait_fds` (Batocera's overlays:
        // volume, network, battery); none while nothing is watched
        let watched_index = self.pollfds.len();
        let watched = crate::core::wait_fds::add_to_poll_set(&mut self.pollfds);
        // SAFETY: `pollfds` is a valid array of its length.
        let n = unsafe {
            libc::poll(
                self.pollfds.as_mut_ptr(),
                self.pollfds.len() as libc::nfds_t,
                timeout_ms,
            )
        };
        let ready = |p: &libc::pollfd| n > 0 && p.fd >= 0 && p.revents != 0;

        let nk = self.keyboards.len();
        let mut dead_keyboards = Vec::new();
        for k in 0..nk {
            if ready(&self.pollfds[k]) && !self.read_keyboard(k) {
                dead_keyboards.push(k);
            }
        }
        for j in 0..self.joysticks.len() {
            if ready(&self.pollfds[nk + j]) {
                self.joysticks[j].update(&mut self.queue);
            }
        }
        for k in dead_keyboards.into_iter().rev() {
            self.keyboards.remove(k);
        }
        let inotify_ready = self.inotify.is_some() && ready(&self.pollfds[inotify_index]);
        self.detect(inotify_ready);
        // one event per wake-up: reported while the descriptor stayed
        // readable, a poll loop never ended (the frame drains it)
        if refresh_fd.is_some()
            && ready(&self.pollfds[refresh_index])
            && crate::core::power_saver::take_refresh_wake()
        {
            self.queue.push_back(Event::Other);
        }
        // a watched descriptor its filter accepted: the frame runs its
        // owner (`wait_fds::dispatch`)
        if n > 0
            && crate::core::wait_fds::take_poll_results(
                &self.pollfds[watched_index..watched_index + watched],
            )
        {
            self.queue.push_back(Event::Other);
        }
    }

    /// Opened joystick by instance id.
    fn joystick(&mut self, id: JoystickId) -> Option<&mut Joystick> {
        self.joysticks.iter_mut().find(|j| j.instance_id == id)
    }
}

impl EventSource for EvdevEventSource {
    fn poll_event(&mut self) -> Option<Event> {
        if self.queue.is_empty() {
            self.pump(0);
        }
        self.queue.pop_front()
    }

    fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event> {
        let deadline =
            (timeout_ms >= 0).then(|| Instant::now() + Duration::from_millis(timeout_ms as u64));
        loop {
            if let Some(ev) = self.poll_event() {
                return Some(ev);
            }
            let mut wait = match deadline {
                Some(d) => {
                    let left = d.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return None;
                    }
                    // rounded up: a wait shorter than the time left would
                    // poll without sleeping until the deadline
                    left.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
                }
                None => -1,
            };
            if self.inotify.is_none() {
                // Wake up for the polling hotplug fallback.
                let detect = JOY_DETECT_INTERVAL.as_millis() as i32;
                wait = if wait < 0 { detect } else { wait.min(detect) };
            }
            self.pump(wait);
            if let Some(ev) = self.queue.pop_front() {
                return Some(ev);
            }
        }
    }

    fn num_joysticks(&mut self) -> i32 {
        self.joylist.len() as i32
    }

    fn open_joystick(&mut self, device_index: i32) -> Option<JoystickInfo> {
        let item = self.joylist.get(usize::try_from(device_index).ok()?)?;
        // If the joystick is already open, return it
        let instance_id = item.instance_id;
        if let Some(j) = self.joystick(instance_id) {
            j.ref_count += 1;
            return Some(j.info());
        }
        let item = &self.joylist[device_index as usize];
        // Try read-write first, so we can do rumble
        let fd = open_device(&item.path, libc::O_RDWR | libc::O_NONBLOCK)
            .or_else(|| open_device(&item.path, libc::O_RDONLY | libc::O_NONBLOCK));
        let Some(fd) = fd else {
            log::error!("Unable to open {}", item.path.display());
            return None;
        };
        // Re-read the capabilities like ConfigJoystick does at open time.
        let caps = DeviceCaps::read(fd.as_raw_fd()).unwrap_or_else(|| item.caps.clone());
        let mut joystick = Joystick::new(instance_id, item.name.clone(), item.guid, &caps);
        joystick.path = Some(item.path.clone());
        joystick.fd = Some(fd);
        // driver->Update: the joystick is fresh, poll its current state.
        let state = joystick.read_state();
        joystick.absorb_state_at_open(&state);
        let info = joystick.info();
        self.joysticks.insert(0, joystick);
        Some(info)
    }

    fn joystick_instance_id(&mut self, device_index: i32) -> Option<JoystickId> {
        let item = self.joylist.get(usize::try_from(device_index).ok()?)?;
        Some(item.instance_id)
    }

    fn close_joystick(&mut self, id: JoystickId) {
        if let Some(i) = self.joysticks.iter().position(|j| j.instance_id == id) {
            self.joysticks[i].ref_count -= 1;
            if self.joysticks[i].ref_count <= 0 {
                self.joysticks.remove(i);
            }
        }
    }

    fn joystick_axis(&mut self, id: JoystickId, axis: i32) -> i16 {
        self.joystick(id).map_or(0, |j| j.axis(axis))
    }

    fn mod_state(&mut self) -> u16 {
        self.keyboard.mod_state()
    }

    fn set_text_input(&mut self, enabled: bool) {
        self.text_input = enabled;
    }

    fn joystick_path(&mut self, device_index: i32) -> Option<String> {
        let item = self.joylist.get(usize::try_from(device_index).ok()?)?;
        Some(item.path.to_string_lossy().into_owned())
    }

    fn joystick_device(&mut self, id: JoystickId) -> Option<(PathBuf, DeviceCaps)> {
        // the joylist entry of an open joystick: its node and the
        // capabilities read when it appeared
        self.joysticks.iter().find(|j| j.instance_id == id)?;
        let item = self.joylist.iter().find(|j| j.instance_id == id)?;
        Some((item.path.clone(), item.caps.clone()))
    }

    fn shutdown(&mut self) {
        self.joysticks.clear();
        self.joylist.clear();
        self.keyboards.clear();
        // SDL_EVDEV_kbd_quit: the console is closed
        self.text_keymap = TextKeymap::NotOpened;
        self.inotify = None;
        self.queue.clear();
    }
}

/// `SDL_atoi` on a byte string (leading digits).
fn atoi(s: &[u8]) -> i32 {
    s.iter()
        .take_while(|b| b.is_ascii_digit())
        .fold(0i32, |n, &d| {
            n.wrapping_mul(10).wrapping_add(i32::from(d - b'0'))
        })
}

/// `sort_entries`: joysticks with a `jsN` node first, by `N`, then the
/// others by event number. Arguments are `(event number, js index)`.
fn sort_entries(a: (i32, i32), b: (i32, i32)) -> std::cmp::Ordering {
    let (mut num_a, js_a) = a;
    let (mut num_b, js_b) = b;
    if js_a >= 0 && js_b >= 0 {
        num_a = js_a;
        num_b = js_b;
    } else if js_a >= 0 {
        return std::cmp::Ordering::Less;
    } else if js_b >= 0 {
        return std::cmp::Ordering::Greater;
    }
    num_a.cmp(&num_b)
}

fn dir_mtime(dir: &Path) -> Option<i64> {
    std::fs::metadata(dir)
        .ok()
        .map(|m| std::os::unix::fs::MetadataExt::mtime(&m))
}

fn open_device(path: &Path, flags: libc::c_int) -> Option<OwnedFd> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: NUL-terminated path; the fd is owned right away.
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC) };
    // SAFETY: `fd` is a fresh descriptor nobody else owns.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

#[cfg(test)]
mod tests;
