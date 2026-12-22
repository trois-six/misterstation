//! Platform layer (not an ES file): display, GPU renderer and input event
//! sources. ES gets all of this from SDL2; here each piece is selectable so
//! the same program runs on a DE10-Nano (framebuffer + evdev, no GPU), on a
//! GPU board or PC (SDL2 + OpenGL/GLES, like ES), or in a desktop window
//! for development.
//!
//! The event model deliberately mirrors the subset of SDL2 that
//! `InputManager::parseEvent` and `main.cpp` consume, with SDL's numbering
//! (SDL keycodes, joystick button/axis/hat indices, GUID strings), so that
//! `es_input.cfg` files written by EmulationStation keep working whichever
//! backend produced the events.

pub mod console_kbd;
pub mod debounce;
#[cfg(feature = "desktop")]
pub mod desktop_window;
pub mod evdev;
pub mod evdev_kbd;
pub mod fbdev;
#[cfg(feature = "gl")]
pub mod gl;
#[cfg(any(feature = "gl14", feature = "gles1"))]
pub mod gl_legacy;
#[cfg(any(
    feature = "gl",
    feature = "gl14",
    feature = "gles1",
    feature = "vulkan"
))]
pub mod gpu;
pub mod keycodes;
#[cfg(feature = "sdl")]
pub mod sdl;
#[cfg(feature = "vulkan")]
pub mod vulkan;

use std::path::PathBuf;

use super::renderer::{Backend, Geometry};

/// `SDL_JoystickID`: instance id of an opened joystick.
pub type JoystickId = i32;

/// `SDL_HAT_*` bits for [`Event::JoyHatMotion`].
pub mod hat {
    pub const CENTERED: u8 = 0x00;
    pub const UP: u8 = 0x01;
    pub const RIGHT: u8 = 0x02;
    pub const DOWN: u8 = 0x04;
    pub const LEFT: u8 = 0x08;
}

/// `SDL_Keymod` bits returned by [`EventSource::mod_state`].
pub mod keymod {
    pub const LSHIFT: u16 = 0x0001;
    pub const RSHIFT: u16 = 0x0002;
    pub const LCTRL: u16 = 0x0040;
    pub const RCTRL: u16 = 0x0080;
    pub const LALT: u16 = 0x0100;
    pub const RALT: u16 = 0x0200;
    pub const LGUI: u16 = 0x0400;
    pub const RGUI: u16 = 0x0800;
    pub const NUM: u16 = 0x1000;
    pub const CAPS: u16 = 0x2000;
}

/// The SDL events ES handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// `SDL_QUIT`.
    Quit,
    /// `SDL_KEYDOWN`; `keycode` is an `SDL_Keycode` (see [`keycodes`]).
    KeyDown { keycode: i32, repeat: bool },
    /// `SDL_KEYUP`.
    KeyUp { keycode: i32 },
    /// `SDL_TEXTINPUT`, UTF-8.
    TextInput { text: InputText },
    /// `SDL_JOYAXISMOTION`.
    JoyAxisMotion {
        which: JoystickId,
        axis: u8,
        value: i16,
    },
    /// `SDL_JOYBUTTONDOWN`.
    JoyButtonDown { which: JoystickId, button: u8 },
    /// `SDL_JOYBUTTONUP`.
    JoyButtonUp { which: JoystickId, button: u8 },
    /// `SDL_JOYHATMOTION`; `value` is a combination of [`hat`] bits.
    JoyHatMotion {
        which: JoystickId,
        hat: u8,
        value: u8,
    },
    /// `SDL_JOYDEVICEADDED`; open it with [`EventSource::open_joystick`].
    JoyDeviceAdded { device_index: i32 },
    /// `SDL_JOYDEVICEREMOVED`.
    JoyDeviceRemoved { which: JoystickId },
    /// `SDL_USER_CECBUTTONDOWN`: the user event `InputManager::init`
    /// registers, pushed by `CECInput`'s libCEC key press callback;
    /// `code` (`user.code`) is a libCEC `cec_user_control_code`. No
    /// [`EventSource`] produces it (only built with `cec`).
    #[cfg(any(feature = "cec", test))]
    CecButtonDown { code: i32 },
    /// `SDL_USER_CECBUTTONUP`, see [`Event::CecButtonDown`].
    #[cfg(any(feature = "cec", test))]
    CecButtonUp { code: i32 },
    /// `SDL_MOUSEMOTION` (Batocera, I8): the pointer's position in window
    /// pixels; `touch` when SDL made it from a touch screen
    /// (`which == SDL_TOUCH_MOUSEID`).
    MouseMotion { x: i32, y: i32, touch: bool },
    /// `SDL_MOUSEBUTTONDOWN` / `SDL_MOUSEBUTTONUP` (Batocera): SDL's
    /// button number (1 left, 2 middle, 3 right, 4 and 5 the side
    /// buttons) and the pointer's position in window pixels.
    MouseButton {
        button: u8,
        down: bool,
        x: i32,
        y: i32,
    },
    /// `SDL_MOUSEWHEEL` (Batocera): `y`, positive away from the user.
    /// Wheels SDL makes from touch screens are [`Event::Other`] (Batocera
    /// ignores them).
    MouseWheel { y: i32 },
    /// Any other SDL event (window, audio device...): ES ignores
    /// it in `InputManager::parseEvent`, but receiving it still resets the
    /// power-saver timer in `main.cpp` and ends `SDL_WaitEventTimeout`.
    Other,
}

/// The text of an [`Event::TextInput`] (`SDL_TextInputEvent::text`), kept
/// inline: SDL's events hold at most `SDL_TEXTINPUTEVENT_TEXT_SIZE` (32)
/// bytes with the terminating NUL, so 31 bytes of UTF-8, and a typed
/// character allocates nothing.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct InputText {
    len: u8,
    bytes: [u8; InputText::CAPACITY],
}

impl InputText {
    /// The most bytes a text holds (SDL's 32 minus the NUL).
    pub const CAPACITY: usize = 31;

    /// `text`, cut at the last character that fits (SDL splits longer
    /// texts into several events, so none is cut in practice).
    pub fn new(text: &str) -> Self {
        let mut len = text.len().min(Self::CAPACITY);
        while !text.is_char_boundary(len) {
            len -= 1;
        }
        let mut bytes = [0; Self::CAPACITY];
        bytes[..len].copy_from_slice(&text.as_bytes()[..len]);
        Self {
            len: len as u8,
            bytes,
        }
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        // Only whole UTF-8 characters are ever copied in.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}

impl From<&str> for InputText {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl From<char> for InputText {
    fn from(c: char) -> Self {
        Self::new(c.encode_utf8(&mut [0; 4]))
    }
}

impl std::ops::Deref for InputText {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Debug for InputText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), f)
    }
}

/// What `SDL_JoystickOpen` + the `SDL_Joystick*` getters tell ES.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoystickInfo {
    pub instance_id: JoystickId,
    /// `SDL_JoystickName`.
    pub name: String,
    /// `SDL_JoystickGetGUIDString`: 32 lowercase hex digits, computed the way
    /// SDL2's Linux backend does so configs match ES's.
    pub guid: String,
    pub num_axes: i32,
    pub num_buttons: i32,
    pub num_hats: i32,
    pub vendor: u16,
    pub product: u16,
}

/// Source of input events (SDL's event queue + joystick API).
pub trait EventSource {
    /// `SDL_PollEvent`.
    fn poll_event(&mut self) -> Option<Event>;
    /// `SDL_WaitEventTimeout`; a negative timeout waits forever.
    fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event>;
    /// `SDL_NumJoysticks`.
    fn num_joysticks(&mut self) -> i32;
    /// `SDL_JoystickOpen(device_index)`.
    fn open_joystick(&mut self, device_index: i32) -> Option<JoystickInfo>;
    /// `SDL_JoystickGetDeviceInstanceID`: the instance id joystick
    /// `device_index` has (or gets when opened), `None` for an invalid
    /// index or when the source cannot tell without opening it.
    fn joystick_instance_id(&mut self, _device_index: i32) -> Option<JoystickId> {
        None
    }
    /// `SDL_JoystickClose`.
    fn close_joystick(&mut self, id: JoystickId);
    /// `SDL_JoystickGetAxis` (current value, used for initial axis state).
    fn joystick_axis(&mut self, id: JoystickId, axis: i32) -> i16;
    /// `SDL_GetModState`.
    fn mod_state(&mut self) -> u16;
    /// `SDL_StartTextInput` / `SDL_StopTextInput`.
    fn set_text_input(&mut self, enabled: bool);
    /// `SDL_JoystickPathForIndex` (SDL 2.24): the device node of joystick
    /// `device_index` (`/dev/input/event3`), `None` when the source does
    /// not know it. Batocera's `InputManager` keeps it for the players'
    /// assignment (`%CONTROLLERSCONFIG%`).
    fn joystick_path(&mut self, _device_index: i32) -> Option<String> {
        None
    }
    /// The event node and the capabilities of an open joystick (not an
    /// SDL call): what Main_MiSTer's mapping files need to name and
    /// convert the device (`app::mister::system::input_map`). Only the
    /// evdev source knows them; `None` elsewhere.
    fn joystick_device(&mut self, _id: JoystickId) -> Option<(PathBuf, evdev::DeviceCaps)> {
        None
    }
    /// `SDL_GameControllerMappingForDeviceIndex`: the GameController
    /// mapping the platform knows for a joystick (SDL's built-in pad
    /// database), used to configure an unknown pad automatically
    /// (Batocera). `None` when the source has none.
    fn game_controller_mapping(&mut self, _device_index: i32) -> Option<String> {
        None
    }
    /// `SDL_ShowCursor` (Batocera shows the mouse pointer while the mouse
    /// moves): true when the platform draws a pointer of its own, false
    /// when it has none (the window then draws Batocera's `cursor.png`).
    fn show_cursor(&mut self, _show: bool) -> bool {
        false
    }
    /// Whether the platform reports a light gun's trigger and second
    /// button as mouse buttons where it aims (SDL reads guns as mice, as
    /// for Batocera); false when the gun manager reports them (the evdev
    /// source leaves guns to it).
    fn reports_gun_buttons(&self) -> bool {
        false
    }
    /// Releases the input devices (ES calls `SDL_Quit` before launching a
    /// game); [`create`] reopens them.
    fn shutdown(&mut self) {}
}

/// Which renderer turns the display list into pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererKind {
    /// CPU rasterizer, for boards without a GPU (DE10-Nano).
    Software,
    /// OpenGL 2.1 / GLES 2.0 through SDL2, like ES.
    OpenGl,
    /// Fixed-function OpenGL 1.4 / OpenGL ES 1.0 through SDL2
    /// (`Renderer_GL14` / `Renderer_GLES10`, features `gl14` / `gles1`).
    OpenGlLegacy,
    /// Vulkan through SDL2 (feature `vulkan`; not part of ES).
    Vulkan,
}

/// Which platform provides the display and the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoDriver {
    /// Linux framebuffer (`/dev/fb0`) + evdev. MiSTer and GPU-less boards.
    Fbdev,
    /// SDL2: window or KMS/DRM, keyboard and joysticks through SDL.
    Sdl,
    /// Desktop window (development).
    Desktop,
}

/// Parameters of `Renderer::createWindow`, decided from the settings
/// (`WindowWidth`, `ScreenWidth`, `ScreenOffsetX`, `ScreenRotate`,
/// `Windowed`, `FullscreenBorderless`, `VSync`, `MonitorID`), the
/// `BackgroundJoystickInput` setting `InputManager::init` reads, and the
/// command line.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoConfig {
    pub driver: VideoDriver,
    pub renderer: RendererKind,
    /// 0 means "use the display's current mode", as in ES.
    pub window_width: i32,
    pub window_height: i32,
    pub screen_width: i32,
    pub screen_height: i32,
    pub screen_offset_x: i32,
    pub screen_offset_y: i32,
    pub screen_rotate: i32,
    pub windowed: bool,
    pub fullscreen_borderless: bool,
    pub vsync: bool,
    pub monitor_id: i32,
    /// Framebuffer device for [`VideoDriver::Fbdev`].
    pub fb_device: String,
    /// `BackgroundJoystickInput`: SDL's
    /// `SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS` (SDL platform only; the
    /// evdev source always reads its devices).
    pub background_joystick_input: bool,
    /// A quarter turn (`screen_rotate` 1 or 3) also turns the screen's size
    /// when `screen_width`/`screen_height` are not set: the window's size
    /// swapped, a portrait screen (MiSTer's SCREEN ROTATION row, as
    /// Batocera's display rotation gives ES a turned display). False keeps
    /// the window's size, ES's quirk with `--screenrotate`. Only the
    /// framebuffer display (MiSTer) reads it.
    pub turn_screen_size: bool,
    /// The window of Batocera's control center over a game, in place of
    /// the frontend's (SDL only).
    #[cfg(all(feature = "sdl", not(feature = "mister-system")))]
    pub overlay: Option<sdl::overlay::Overlay>,
}

/// A live display: the renderer backend for [`crate::core::renderer::init`]
/// and the input event source that goes with it.
pub struct Platform {
    pub geometry: Geometry,
    pub backend: Box<dyn Backend>,
    pub events: Box<dyn EventSource>,
    /// The display's refresh rate in Hz, 0 when unknown (like
    /// `SDL_DisplayMode::refresh_rate`): the main loop runs at most one
    /// frame per refresh.
    pub refresh_rate: i32,
}

/// The screens the desktop has (`SDL_GetNumVideoDisplays`).
#[cfg(not(feature = "mister-system"))]
static SCREENS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

/// `SDL_GetNumVideoDisplays`, from any thread: as SDL last told it, 1
/// with the other platforms.
#[cfg(not(feature = "mister-system"))]
pub fn screen_count() -> i32 {
    SCREENS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Opens the display and input devices (`Renderer::init` +
/// `SDL_Init`).
pub fn create(config: &VideoConfig) -> Result<Platform, String> {
    match config.driver {
        VideoDriver::Fbdev => fbdev::create(config),
        #[cfg(feature = "sdl")]
        VideoDriver::Sdl => sdl::create(config),
        #[cfg(feature = "desktop")]
        VideoDriver::Desktop => desktop_window::create(config),
        #[allow(unreachable_patterns)]
        other => Err(format!("video driver {other:?} not compiled in")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_text_is_kept_inline_and_cut_at_a_character() {
        assert_eq!(InputText::from('é').as_str(), "é");
        assert_eq!(&*InputText::from("abc"), "abc");
        assert_eq!(InputText::default().as_str(), "");
        assert_eq!(format!("{:?}", InputText::from("a")), "\"a\"");
        // 31 bytes fit; a character crossing the end is left out
        let long = "x".repeat(30) + "é";
        assert_eq!(InputText::new(&long).as_str(), "x".repeat(30));
        let fits = "x".repeat(29) + "é";
        assert_eq!(InputText::new(&fits).as_str(), fits);
        // a plain value: no heap behind the event
        assert!(std::mem::size_of::<Event>() <= 40);
    }
}
