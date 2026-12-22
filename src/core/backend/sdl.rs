//! `backend::sdl`: SDL2 display + input, the way EmulationStation uses SDL.
//! Not an ES file: it gathers the SDL calls of `Renderer::createWindow` /
//! `destroyWindow` / `init` (`es-core/src/renderers/Renderer.cpp`),
//! `setupWindow` / `createContext` / `setSwapInterval` of
//! `Renderer_GL21.cpp` / `Renderer_GLES20.cpp`, and the SDL usage of
//! `InputManager.cpp` (joysticks, event parsing) and `main.cpp` (event
//! loop).
//!
//! [`create`] opens the window and then, per [`RendererKind`]:
//! * `OpenGl`: a GL 2.1 (or GLES 2.0 with feature `gles`) context and the
//!   [`super::gl::GlBackend`];
//! * `Software`: a [`SoftwareBackend`] whose frames are copied into the SDL
//!   window surface (`SDL_GetWindowSurface` + `SDL_UpdateWindowSurfaceRects`
//!   on the dirty rectangle).
//!
//! Lifetime: SDL is reference counted by the `sdl2` crate. Dropping the
//! renderer backend (`renderer::deinit()`) destroys the window, and
//! [`EventSource::shutdown`] closes the joysticks and the event pump; once
//! both are gone `SDL_Quit` runs, as in ES before launching a game. [`create`]
//! may then be called again. Only one event source may be alive at a time
//! (SDL has a single event queue), so the previous one must be shut down or
//! dropped before calling [`create`] again.

#![allow(unsafe_code)]

use std::collections::HashMap;

use log::{error, info, warn};
use sdl2::event::{Event as SdlEvent, WindowEvent};
use sdl2::joystick::Joystick;
use sdl2::sys;
use sdl2::video::{Window, WindowBuildError};
use sdl2::{EventPump, JoystickSubsystem, Sdl, VideoSubsystem};

use super::debounce::RepeatFilter;
use super::{Event, EventSource, JoystickId, JoystickInfo, Platform, RendererKind, VideoConfig};
use crate::core::image_io;
use crate::core::renderer::software::{SoftwareBackend, Surface};
use crate::core::renderer::{self, Geometry, Rect};
use crate::core::resources::resource_manager;

#[cfg(not(feature = "mister-system"))]
pub mod overlay;

/// ES titles its window with its own name; the window shows MiSTerStation's.
/// Window rules match the application id, which follows the binary's name
/// (Batocera's labwc rule `identifier="emulationstation"`), not the title.
const WINDOW_TITLE: &str = "MiSTerStation";

/// `SDL_WINDOWPOS_UNDEFINED_MASK`.
const WINDOWPOS_UNDEFINED_MASK: i32 = 0x1FFF_0000;

/// `SDL_TOUCH_MOUSEID`: the `which` of the mouse events SDL makes from a
/// touch screen.
const SDL_TOUCH_MOUSEID: u32 = u32::MAX;

// ---------------------------------------------------------------------------
// Pure helpers (unit tested)

/// `Renderer::createWindow`: `MonitorID` falls back to display 0 when out of
/// range.
pub fn display_index(monitor_id: i32, num_displays: i32) -> i32 {
    if monitor_id < 0 || monitor_id >= num_displays {
        0
    } else {
        monitor_id
    }
}

/// `Renderer::createWindow`: window and screen geometry from the settings,
/// zero meaning "use the desktop mode" (window) or "use the window size"
/// (screen).
pub fn compute_geometry(config: &VideoConfig, desktop_w: i32, desktop_h: i32) -> Geometry {
    let or = |v: i32, default: i32| if v != 0 { v } else { default };
    let window_width = or(config.window_width, desktop_w);
    let window_height = or(config.window_height, desktop_h);
    Geometry {
        window_width,
        window_height,
        screen_width: or(config.screen_width, window_width),
        screen_height: or(config.screen_height, window_height),
        screen_offset_x: config.screen_offset_x,
        screen_offset_y: config.screen_offset_y,
        screen_rotate: config.screen_rotate,
    }
}

/// The geometry of the window SDL actually created: a window manager may
/// give a window another size than asked (GNOME shrinks a window as large as
/// the desktop to fit its work area). The window and, unless set, the screen
/// then take the window's size.
pub fn fit_geometry(config: &VideoConfig, geometry: Geometry, actual: (u32, u32)) -> Geometry {
    let (w, h) = (actual.0 as i32, actual.1 as i32);
    if w <= 0 || h <= 0 || (w, h) == (geometry.window_width, geometry.window_height) {
        return geometry;
    }
    let mut fitted = config.clone();
    fitted.window_width = w;
    fitted.window_height = h;
    compute_geometry(&fitted, w, h)
}

/// `Renderer::createWindow`: `Windowed` / `FullscreenBorderless` flags plus
/// the renderer's `getWindowFlags()` (`SDL_WINDOW_OPENGL` for GL).
pub fn window_flags(config: &VideoConfig, opengl: bool) -> u32 {
    #[cfg(not(feature = "mister-system"))]
    if config.overlay.is_some() {
        let api = u32::from(opengl) * sys::SDL_WindowFlags::SDL_WINDOW_OPENGL as u32;
        return overlay::window_flags(api);
    }
    let mode = if config.windowed {
        0
    } else if config.fullscreen_borderless {
        sys::SDL_WindowFlags::SDL_WINDOW_BORDERLESS as u32
    } else {
        sys::SDL_WindowFlags::SDL_WINDOW_FULLSCREEN as u32
    };
    let api = if opengl {
        sys::SDL_WindowFlags::SDL_WINDOW_OPENGL as u32
    } else {
        0
    };
    mode | api
}

/// [`window_flags`] for the Vulkan renderer: `SDL_WINDOW_VULKAN` makes SDL
/// load the Vulkan loader and allows `SDL_Vulkan_CreateSurface`.
#[cfg(any(feature = "vulkan", test))]
pub fn vulkan_window_flags(config: &VideoConfig) -> u32 {
    window_flags(config, false) | sys::SDL_WindowFlags::SDL_WINDOW_VULKAN as u32
}

/// Maps an SDL event to the subset ES handles (`InputManager::parseEvent`
/// and `main.cpp`); every other event becomes [`Event::Other`], which
/// `main.cpp` still counts as activity. Keycodes, joystick indices and hat
/// bits keep SDL's numbering.
pub fn map_event(event: SdlEvent) -> Option<Event> {
    Some(match event {
        SdlEvent::Quit { .. } => Event::Quit,
        SdlEvent::KeyDown {
            keycode, repeat, ..
        } => Event::KeyDown {
            keycode: keycode.map_or(0, |k| k.into_i32()),
            repeat,
        },
        SdlEvent::KeyUp { keycode, .. } => Event::KeyUp {
            keycode: keycode.map_or(0, |k| k.into_i32()),
        },
        SdlEvent::TextInput { text, .. } => Event::TextInput {
            text: text.as_str().into(),
        },
        SdlEvent::JoyAxisMotion {
            which,
            axis_idx,
            value,
            ..
        } => Event::JoyAxisMotion {
            which: which as JoystickId,
            axis: axis_idx,
            value,
        },
        SdlEvent::JoyButtonDown {
            which, button_idx, ..
        } => Event::JoyButtonDown {
            which: which as JoystickId,
            button: button_idx,
        },
        SdlEvent::JoyButtonUp {
            which, button_idx, ..
        } => Event::JoyButtonUp {
            which: which as JoystickId,
            button: button_idx,
        },
        SdlEvent::JoyHatMotion {
            which,
            hat_idx,
            state,
            ..
        } => Event::JoyHatMotion {
            which: which as JoystickId,
            hat: hat_idx,
            value: state.to_raw(),
        },
        SdlEvent::JoyDeviceAdded { which, .. } => Event::JoyDeviceAdded {
            device_index: which as i32,
        },
        SdlEvent::JoyDeviceRemoved { which, .. } => Event::JoyDeviceRemoved {
            which: which as JoystickId,
        },
        // Batocera (I8): the mouse and the touch screens
        SdlEvent::MouseMotion { which, x, y, .. } => Event::MouseMotion {
            x,
            y,
            touch: which == SDL_TOUCH_MOUSEID,
        },
        SdlEvent::MouseButtonDown {
            mouse_btn, x, y, ..
        } => Event::MouseButton {
            button: mouse_btn as u8,
            down: true,
            x,
            y,
        },
        SdlEvent::MouseButtonUp {
            mouse_btn, x, y, ..
        } => Event::MouseButton {
            button: mouse_btn as u8,
            down: false,
            x,
            y,
        },
        SdlEvent::MouseWheel { which, y, .. } if which != SDL_TOUCH_MOUSEID => {
            Event::MouseWheel { y }
        }
        _ => Event::Other,
    })
}

/// The control of a key, button or hat event for the duplicate press
/// filter (`debounce`): its id, its value (0: released) and SDL's time in
/// milliseconds. `None` for anything else, a key's automatic repeat
/// included (ES ignores them).
fn press_of(event: &SdlEvent) -> Option<(u64, i32, u32)> {
    let control = |kind: u64, which: u32, index: u64| kind << 62 | u64::from(which) << 8 | index;
    #[allow(clippy::cast_sign_loss)] // (a key's bits)
    let key = |k: sdl2::keyboard::Keycode| u64::from(k.into_i32() as u32);
    Some(match event {
        SdlEvent::KeyDown {
            keycode: Some(k),
            repeat: false,
            timestamp,
            ..
        } => (key(*k), 1, *timestamp),
        SdlEvent::KeyUp {
            keycode: Some(k),
            timestamp,
            ..
        } => (key(*k), 0, *timestamp),
        SdlEvent::JoyButtonDown {
            which,
            button_idx,
            timestamp,
        } => (control(1, *which, u64::from(*button_idx)), 1, *timestamp),
        SdlEvent::JoyButtonUp {
            which,
            button_idx,
            timestamp,
        } => (control(1, *which, u64::from(*button_idx)), 0, *timestamp),
        SdlEvent::JoyHatMotion {
            which,
            hat_idx,
            state,
            timestamp,
        } => (
            control(2, *which, u64::from(*hat_idx)),
            i32::from(state.to_raw()),
            *timestamp,
        ),
        _ => return None,
    })
}

/// Window events after which the previous window contents can't be trusted.
fn needs_repaint(event: &SdlEvent) -> bool {
    matches!(
        event,
        SdlEvent::Window {
            win_event: WindowEvent::Exposed
                | WindowEvent::Restored
                | WindowEvent::SizeChanged(..)
                | WindowEvent::Resized(..),
            ..
        }
    )
}

/// Keeps the number of screens for [`super::screen_count`].
fn note_screens(video: &VideoSubsystem) {
    #[cfg(not(feature = "mister-system"))]
    super::SCREENS.store(
        video.num_video_displays().unwrap_or(1),
        std::sync::atomic::Ordering::Relaxed,
    );
    #[cfg(feature = "mister-system")]
    let _ = video;
}

// ---------------------------------------------------------------------------
// Window

/// The SDL window of `Renderer::createWindow` and what `destroyWindow`
/// undoes. Shared by the GL and software backends.
pub struct SdlDisplay {
    pub(super) window: Window,
    #[cfg_attr(not(any(feature = "gl", feature = "vulkan")), allow(dead_code))]
    pub(super) video: VideoSubsystem,
    pub(super) geometry: Geometry,
    /// The display mode's refresh rate in Hz, 0 when SDL does not know it.
    pub(super) refresh_rate: i32,
    sdl: Sdl,
    initial_cursor_state: bool,
}

impl Drop for SdlDisplay {
    /// `Renderer::destroyWindow`: restores the cursor; the window is
    /// destroyed right after, and `SDL_Quit` runs once the last SDL handle is
    /// gone.
    fn drop(&mut self) {
        self.sdl.mouse().show_cursor(self.initial_cursor_state);
    }
}

impl SdlDisplay {
    /// `Renderer::createWindow` up to `SDL_CreateWindow`, with the renderer's
    /// `setupWindow` (`gl_setup`) run before the window is created.
    pub(super) fn open(
        config: &VideoConfig,
        opengl: bool,
        gl_setup: impl FnOnce(&VideoSubsystem),
    ) -> Result<Self, String> {
        Self::open_with_flags(config, window_flags(config, opengl), gl_setup)
    }

    /// [`SdlDisplay::open`] with explicit window flags (the renderer's
    /// `SDL_WINDOW_VULKAN` for the Vulkan backend).
    pub(super) fn open_with_flags(
        config: &VideoConfig,
        flags: u32,
        gl_setup: impl FnOnce(&VideoSubsystem),
    ) -> Result<Self, String> {
        info!("Creating window...");

        let init = sdl2::init().and_then(|sdl| sdl.video().map(|video| (sdl, video)));
        let (sdl, video) = match init {
            Ok(v) => v,
            Err(e) => {
                error!("Error initializing SDL!\n\t{e}");
                return Err(format!("Error initializing SDL: {e}"));
            }
        };

        // SDL_ShowCursor(0) returns the previous state.
        let mouse = sdl.mouse();
        let initial_cursor_state = mouse.is_cursor_showing();
        mouse.show_cursor(false);

        let num_displays = video.num_video_displays().unwrap_or(0);
        note_screens(&video);
        let display = display_index(config.monitor_id, num_displays);

        let (desktop_w, desktop_h, refresh_rate) = match video.desktop_display_mode(display) {
            Ok(mode) => (mode.w, mode.h, mode.refresh_rate),
            Err(e) => {
                error!("SDL_GetDesktopDisplayMode failed: {e}");
                (0, 0, 0)
            }
        };
        let geometry = compute_geometry(config, desktop_w, desktop_h);

        gl_setup(&video);

        let pos = WINDOWPOS_UNDEFINED_MASK | display;
        let (x, y) = (pos, pos);
        // Batocera's control center over a game
        #[cfg(not(feature = "mister-system"))]
        let (x, y) = config.overlay.map_or((x, y), |o| {
            overlay::prepare(&o, &video);
            overlay::position(&o, geometry.window_width)
        });
        let window = video
            .window(
                WINDOW_TITLE,
                geometry.window_width.max(0) as u32,
                geometry.window_height.max(0) as u32,
            )
            .position(x, y)
            .set_window_flags(flags)
            .build()
            .map_err(|e| {
                let msg = match e {
                    WindowBuildError::SdlError(s) => s,
                    other => other.to_string(),
                };
                error!("Error creating SDL window!\n\t{msg}");
                format!("Error creating SDL window: {msg}")
            })?;

        info!("Created window successfully.");

        // ES bug fixed: ES kept the size it asked for, so a window the window
        // manager made smaller showed only the top-left part of the screen
        // (dialogs off-center and cut); the screen follows the window's size.
        let (aw, ah) = window.size();
        if (aw as i32, ah as i32) != (geometry.window_width, geometry.window_height) {
            warn!(
                "Window created at {aw}x{ah} instead of {}x{}",
                geometry.window_width, geometry.window_height
            );
        }
        let geometry = fit_geometry(config, geometry, (aw, ah));
        #[cfg(not(feature = "mister-system"))]
        overlay::opened(config, &window);

        Ok(Self {
            window,
            video,
            geometry,
            refresh_rate,
            sdl,
            initial_cursor_state,
        })
    }

    /// `Renderer::setIcon`.
    pub(super) fn set_icon(&mut self) {
        let Some((mut raw_data, width, height)) = window_icon() else {
            return;
        };
        // try creating SDL surface from logo data
        if let Ok(surface) = sdl2::surface::Surface::from_data(
            &mut raw_data,
            width,
            height,
            width * 4,
            sdl2::pixels::PixelFormatEnum::RGBA32,
        ) {
            self.window.set_icon(surface);
        }
    }
}

/// The pixels of `:/window_icon_256.png` (MiSTerStation's icon in place of
/// ES's, the owner's decision; RGBA, top row first), read
/// through `ResourceManager` like ES's `setIcon`; `None` when it cannot be
/// read or decoded (no icon, as in ES).
fn window_icon() -> Option<(Vec<u8>, u32, u32)> {
    let res_data = resource_manager::get_file_data(":/window_icon_256.png");
    let (mut raw_data, width, height) = image_io::load_from_memory_rgba32(res_data.as_slice());
    if raw_data.is_empty() {
        return None;
    }
    // FreeImage's rows are bottom-up
    image_io::flip_pixels_vert(&mut raw_data, width, height);
    Some((
        raw_data,
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
    ))
}

/// Opens the SDL window, the renderer selected by `config.renderer` and the
/// SDL input (`Window::init` + `InputManager::init`).
pub fn create(config: &VideoConfig) -> Result<Platform, String> {
    let (geometry, refresh_rate, backend, sdl): (Geometry, i32, Box<dyn renderer::Backend>, Sdl) =
        match config.renderer {
            RendererKind::OpenGl => {
                #[cfg(feature = "gl")]
                {
                    // `GlBackend::new` runs createContext, setIcon and
                    // setSwapInterval in ES's order.
                    let display = SdlDisplay::open(config, true, super::gl::setup_window)?;
                    let sdl = display.sdl.clone();
                    let geometry = display.geometry;
                    let refresh_rate = display.refresh_rate;
                    #[cfg(not(feature = "mister-system"))]
                    let transparent = config.overlay.is_some_and(|o| o.transparent);
                    #[cfg(feature = "mister-system")]
                    let transparent = false;
                    let backend = super::gl::GlBackend::new(display, config.vsync, transparent)?;
                    (geometry, refresh_rate, Box::new(backend), sdl)
                }
                #[cfg(not(feature = "gl"))]
                {
                    return Err("OpenGL renderer not compiled in (feature `gl`)".into());
                }
            }
            RendererKind::OpenGlLegacy => {
                #[cfg(any(feature = "gl14", feature = "gles1"))]
                {
                    // `GlLegacyBackend::new` runs createContext, setIcon and
                    // setSwapInterval in ES's order.
                    let display = SdlDisplay::open(config, true, super::gl_legacy::setup_window)?;
                    let sdl = display.sdl.clone();
                    let geometry = display.geometry;
                    let refresh_rate = display.refresh_rate;
                    let backend = super::gl_legacy::GlLegacyBackend::new(display, config.vsync)?;
                    (geometry, refresh_rate, Box::new(backend), sdl)
                }
                #[cfg(not(any(feature = "gl14", feature = "gles1")))]
                {
                    return Err(
                        "legacy OpenGL renderer not compiled in (features `gl14` / `gles1`)".into(),
                    );
                }
            }
            RendererKind::Vulkan => {
                #[cfg(feature = "vulkan")]
                {
                    let display =
                        SdlDisplay::open_with_flags(config, vulkan_window_flags(config), |_| {})?;
                    let sdl = display.sdl.clone();
                    let geometry = display.geometry;
                    let refresh_rate = display.refresh_rate;
                    let backend = super::vulkan::VulkanBackend::new(display, config.vsync)?;
                    (geometry, refresh_rate, Box::new(backend), sdl)
                }
                #[cfg(not(feature = "vulkan"))]
                {
                    return Err("Vulkan renderer not compiled in (feature `vulkan`)".into());
                }
            }
            RendererKind::Software => {
                let mut display = SdlDisplay::open(config, false, |_| {})?;
                display.set_icon();
                let sdl = display.sdl.clone();
                let geometry = display.geometry;
                let refresh_rate = display.refresh_rate;
                let surface: Box<dyn Surface> = Box::new(WindowSurface::new(display));
                // (the measurement harness: a page layer simulated)
                #[cfg(feature = "perf-stats")]
                let surface = crate::core::renderer::software::page::simulated(surface);
                let backend =
                    SoftwareBackend::new(geometry.screen_width, geometry.screen_height, surface);
                (geometry, refresh_rate, Box::new(backend), sdl)
            }
        };
    let events = SdlEvents::new(sdl, config.background_joystick_input)?;
    Ok(Platform {
        geometry,
        backend,
        events: Box::new(events),
        refresh_rate,
    })
}

/// `SDL_GetError()`, lossily decoded: `sdl2::get_error` unwraps its UTF-8
/// conversion, so an error quoting a device name or path in another
/// encoding would panic (abort, `panic = "abort"`).
pub(crate) fn last_error() -> String {
    // SAFETY: SDL_GetError returns a valid NUL-terminated string (owned by
    // SDL, copied before any other SDL call).
    unsafe { std::ffi::CStr::from_ptr(sys::SDL_GetError()) }
        .to_string_lossy()
        .into_owned()
}

// ---------------------------------------------------------------------------
// Software renderer presentation

/// Presents [`SoftwareBackend`] frames through the SDL window surface.
struct WindowSurface {
    display: SdlDisplay,
    /// Rotated copy of the dirty block (`ScreenRotate` != 0 only).
    scratch: Vec<u32>,
}

impl WindowSurface {
    fn new(display: SdlDisplay) -> Self {
        let mut s = Self {
            display,
            scratch: Vec::new(),
        };
        s.clear();
        s
    }

    /// Clears the whole window once: the software backend only repaints
    /// the screen area, ES clears the whole window every frame.
    fn clear(&mut self) {
        let window = self.display.window.raw();
        // SAFETY: `window` is a live SDL window owned by `self.display`.
        unsafe {
            let surf = sys::SDL_GetWindowSurface(window);
            if !surf.is_null() {
                sys::SDL_FillRect(surf, std::ptr::null(), 0);
                sys::SDL_UpdateWindowSurface(window);
            }
        }
    }
}

impl Surface for WindowSurface {
    fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect) {
        let g = self.display.geometry;
        let dirty = dirty.intersect(&Rect::new(0, 0, width, height));
        let dst = g.screen_rect_to_window(dirty);
        let window = self.display.window.raw();
        // SAFETY: `window` is a live SDL window; the surface pointer returned
        // by SDL stays valid until the window is resized or destroyed, which
        // can't happen during this call. The locked pixels are viewed as one
        // slice of `h * pitch` bytes, and the rows are copied through
        // bounds-checked slices of it and of the source; SDL_ConvertPixels
        // writes within `clipped` (inside the surface) and reads a source
        // whose length is asserted.
        unsafe {
            let surf = sys::SDL_GetWindowSurface(window);
            if surf.is_null() {
                error!("SDL_GetWindowSurface failed: {}", last_error());
                return;
            }
            let s = &*surf;
            let clipped = dst.intersect(&Rect::new(0, 0, s.w, s.h));
            if clipped.is_empty() {
                return;
            }

            // Source block in window orientation.
            let (src, src_pitch): (&[u32], usize) = if g.screen_rotate == 0 {
                let (sx, sy) = g.window_to_screen(clipped.x, clipped.y);
                (&frame[(sy * width + sx) as usize..], width as usize)
            } else {
                self.scratch.clear();
                self.scratch.reserve((clipped.w * clipped.h) as usize);
                for wy in clipped.y..clipped.y + clipped.h {
                    for wx in clipped.x..clipped.x + clipped.w {
                        let (x, y) = g.window_to_screen(wx, wy);
                        self.scratch.push(frame[(y * width + x) as usize]);
                    }
                }
                (&self.scratch[..], clipped.w as usize)
            };

            if sys::SDL_LockSurface(surf) != 0 {
                error!("SDL_LockSurface failed: {}", last_error());
                return;
            }
            let format = (*s.format).format;
            let dst_pitch = s.pitch as usize;
            let (cw, ch) = (clipped.w as usize, clipped.h as usize);
            let argb = sys::SDL_PixelFormatEnum::SDL_PIXELFORMAT_ARGB8888 as u32;
            let xrgb = sys::SDL_PixelFormatEnum::SDL_PIXELFORMAT_RGB888 as u32;
            if format == argb || format == xrgb {
                // Same layout as the frame (`0xFFRRGGBB` native words).
                let pixels =
                    std::slice::from_raw_parts_mut(s.pixels.cast::<u8>(), s.h as usize * dst_pitch);
                let start = clipped.y as usize * dst_pitch + clipped.x as usize * 4;
                for row in 0..ch {
                    let src_row = &src[row * src_pitch..][..cw];
                    pixels[start + row * dst_pitch..][..cw * 4]
                        .copy_from_slice(bytemuck::cast_slice(src_row));
                }
            } else {
                assert!(src.len() >= (ch - 1) * src_pitch + cw);
                let dst_ptr = s.pixels.cast::<u8>().add(
                    clipped.y as usize * dst_pitch
                        + clipped.x as usize * usize::from((*s.format).BytesPerPixel),
                );
                if sys::SDL_ConvertPixels(
                    clipped.w,
                    clipped.h,
                    argb,
                    src.as_ptr().cast(),
                    (src_pitch * 4) as i32,
                    format,
                    dst_ptr.cast(),
                    s.pitch,
                ) != 0
                {
                    error!("SDL_ConvertPixels failed: {}", last_error());
                }
            }
            sys::SDL_UnlockSurface(surf);

            let rect = sys::SDL_Rect {
                x: clipped.x,
                y: clipped.y,
                w: clipped.w,
                h: clipped.h,
            };
            sys::SDL_UpdateWindowSurfaceRects(window, &raw const rect, 1);
        }
    }
}

// ---------------------------------------------------------------------------
// Input

/// SDL's event queue and joystick API (`InputManager`'s SDL side).
pub struct SdlEvents {
    // Field order is drop order: joysticks close before their subsystem
    // quits, and the SDL handle goes last.
    joysticks: HashMap<JoystickId, Joystick>,
    joystick: Option<JoystickSubsystem>,
    pump: Option<EventPump>,
    video: Option<VideoSubsystem>,
    sdl: Option<Sdl>,
    /// Degauss: duplicate presses dropped (`debounce`).
    repeats: RepeatFilter,
}

impl SdlEvents {
    /// `InputManager::init`'s SDL calls.
    fn new(sdl: Sdl, background_joystick_input: bool) -> Result<Self, String> {
        sdl2::hint::set(
            "SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS",
            if background_joystick_input { "1" } else { "0" },
        );
        // Don't enable the HIDAPI drivers by default, it will break the
        // existing configurations for a few controller types, since the
        // names and the input mappings are different.
        sdl2::hint::set("SDL_JOYSTICK_HIDAPI", "0");
        let joystick = sdl.joystick()?;
        joystick.set_event_state(true);
        let video = sdl.video()?;
        let pump = sdl.event_pump()?;
        // Batocera's refresh event: work posted to the UI thread by a
        // worker ends `SDL_WaitEventTimeout` (an ignored user event)
        #[cfg(not(test))]
        {
            let _ = REFRESH_SENDER.set(sdl.event()?.event_sender());
            crate::core::power_saver::set_refresh_hook(Some(push_refresh_event));
        }
        Ok(Self {
            joysticks: HashMap::new(),
            joystick: Some(joystick),
            pump: Some(pump),
            video: Some(video),
            sdl: Some(sdl),
            repeats: RepeatFilter::default(),
        })
    }

    /// Maps a received event, noting the ones after which the window must
    /// be repainted.
    fn drain(&mut self, first: Option<SdlEvent>) -> Option<Event> {
        let event = first?;
        if needs_repaint(&event) {
            renderer::invalidate();
        }
        if let (SdlEvent::Display { .. }, Some(video)) = (&event, &self.video) {
            note_screens(video);
        }
        // Degauss: a duplicate press (an event ES ignores)
        if let Some((id, value, timestamp)) = press_of(&event)
            && !self.repeats.keeps(id, value, u64::from(timestamp) * 1000)
        {
            return Some(Event::Other);
        }
        map_event(event)
    }
}

/// What [`push_refresh_event`] pushes with (stateless: one serves every
/// SDL initialization).
#[cfg(not(test))]
static REFRESH_SENDER: std::sync::OnceLock<sdl2::event::EventSender> = std::sync::OnceLock::new();

/// Pushes an `SDL_USEREVENT` from any thread (`SDL_PushEvent` is thread
/// safe); it maps to `Event::Other`.
#[cfg(not(test))]
fn push_refresh_event() {
    if let Some(sender) = REFRESH_SENDER.get() {
        let _ = sender.push_event(SdlEvent::User {
            timestamp: 0,
            window_id: 0,
            type_: sys::SDL_EventType::SDL_USEREVENT as u32,
            code: 0,
            data1: std::ptr::null_mut(),
            data2: std::ptr::null_mut(),
        });
    }
}

impl EventSource for SdlEvents {
    fn poll_event(&mut self) -> Option<Event> {
        let first = self.pump.as_mut()?.poll_event();
        self.drain(first)
    }

    fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event> {
        let pump = self.pump.as_mut()?;
        let first = if timeout_ms < 0 {
            Some(pump.wait_event())
        } else {
            pump.wait_event_timeout(timeout_ms as u32)
        };
        // An event ES ignores (mouse motion...) ends the wait like in ES,
        // as `Event::Other`.
        self.drain(first)
    }

    fn num_joysticks(&mut self) -> i32 {
        self.joystick
            .as_ref()
            .and_then(|j| j.num_joysticks().ok())
            .map_or(0, |n| n as i32)
    }

    fn open_joystick(&mut self, device_index: i32) -> Option<JoystickInfo> {
        let subsystem = self.joystick.as_ref()?;
        // ES bug fixed: the state a joystick is in when it is opened (a
        // button held down, a GPIO input wired to nothing that always reads
        // "pressed", an axis resting off center) was reported as presses,
        // so a stuck START opened the menu at every start-up. SDL reads that
        // state with events off: only later changes are input, as with
        // Batocera.
        let events_on = subsystem.event_state();
        subsystem.set_event_state(false);
        let opened = subsystem.open(u32::try_from(device_index).ok()?);
        if opened.is_ok() {
            subsystem.update();
        }
        subsystem.set_event_state(events_on);
        let joy = match opened {
            Ok(j) => j,
            Err(e) => {
                error!("SDL_JoystickOpen({device_index}) failed: {e}");
                return None;
            }
        };
        let instance_id = joy.instance_id() as JoystickId;
        // SAFETY: the joystick is open, so SDL finds it by instance id.
        let (vendor, product) = unsafe {
            let raw = sys::SDL_JoystickFromInstanceID(instance_id);
            if raw.is_null() {
                (0, 0)
            } else {
                (
                    sys::SDL_JoystickGetVendor(raw),
                    sys::SDL_JoystickGetProduct(raw),
                )
            }
        };
        let info = JoystickInfo {
            instance_id,
            name: joy.name(),
            guid: joy.guid().string(),
            num_axes: joy.num_axes() as i32,
            num_buttons: joy.num_buttons() as i32,
            num_hats: joy.num_hats() as i32,
            vendor,
            product,
        };
        self.joysticks.insert(instance_id, joy);
        Some(info)
    }

    fn joystick_instance_id(&mut self, device_index: i32) -> Option<JoystickId> {
        self.joystick.as_ref()?;
        // SAFETY: the joystick subsystem is initialized; SDL returns -1 for
        // an invalid index.
        let id = unsafe { sys::SDL_JoystickGetDeviceInstanceID(device_index) };
        (id >= 0).then_some(id as JoystickId)
    }

    fn close_joystick(&mut self, id: JoystickId) {
        self.joysticks.remove(&id);
    }

    fn game_controller_mapping(&mut self, device_index: i32) -> Option<String> {
        self.joystick.as_ref()?;
        // SAFETY: the joystick subsystem is initialized; SDL returns NULL
        // when it has no mapping, else a string the caller frees.
        unsafe {
            let mapping = sys::SDL_GameControllerMappingForDeviceIndex(device_index);
            if mapping.is_null() {
                return None;
            }
            let text = std::ffi::CStr::from_ptr(mapping)
                .to_string_lossy()
                .into_owned();
            sys::SDL_free(mapping.cast());
            Some(text)
        }
    }

    fn joystick_path(&mut self, device_index: i32) -> Option<String> {
        self.joystick.as_ref()?;
        // SAFETY: the joystick subsystem is initialized; SDL returns NULL
        // for an invalid index, else a string it owns.
        unsafe {
            let path = sys::SDL_JoystickPathForIndex(device_index);
            (!path.is_null()).then(|| {
                std::ffi::CStr::from_ptr(path)
                    .to_string_lossy()
                    .into_owned()
            })
        }
    }

    fn joystick_axis(&mut self, id: JoystickId, axis: i32) -> i16 {
        self.joysticks
            .get(&id)
            .and_then(|j| j.axis(u32::try_from(axis).ok()?).ok())
            .unwrap_or(0)
    }

    fn mod_state(&mut self) -> u16 {
        self.sdl
            .as_ref()
            .map_or(0, |s| s.keyboard().mod_state().bits())
    }

    fn set_text_input(&mut self, enabled: bool) {
        if let Some(video) = &self.video {
            if enabled {
                video.text_input().start();
            } else {
                video.text_input().stop();
            }
        }
    }

    /// SDL reads light guns as mice.
    fn reports_gun_buttons(&self) -> bool {
        true
    }

    /// `SDL_ShowCursor`: SDL draws the system pointer.
    fn show_cursor(&mut self, show: bool) -> bool {
        if let Some(video) = &self.video {
            video.sdl().mouse().show_cursor(show);
        }
        true
    }

    /// `InputManager::deinit`: closes the joysticks, quits the joystick
    /// subsystem and releases the event queue.
    fn shutdown(&mut self) {
        self.joysticks.clear();
        if let Some(j) = &self.joystick {
            j.set_event_state(false);
        }
        self.joystick = None;
        self.pump = None;
        self.video = None;
        self.sdl = None;
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::core::backend::{VideoDriver, hat};
    use crate::test_support::geometry;
    use sdl2::joystick::HatState;
    use sdl2::keyboard::{Keycode, Mod};

    /// SDL may only be initialized from one thread at a time: tests that
    /// open SDL hold this lock.
    #[allow(dead_code)]
    pub(in crate::core::backend) static SDL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn config() -> VideoConfig {
        test_config(RendererKind::Software)
    }

    pub(in crate::core::backend) fn test_config(renderer: RendererKind) -> VideoConfig {
        VideoConfig {
            driver: VideoDriver::Sdl,
            renderer,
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
            monitor_id: -1,
            fb_device: String::new(),
            background_joystick_input: false,
            turn_screen_size: false,
            #[cfg(not(feature = "mister-system"))]
            overlay: None,
        }
    }

    #[test]
    fn monitor_id_out_of_range_falls_back_to_zero() {
        assert_eq!(display_index(-1, 2), 0);
        assert_eq!(display_index(2, 2), 0);
        assert_eq!(display_index(1, 2), 1);
        assert_eq!(display_index(0, 0), 0);
    }

    #[test]
    fn the_screen_follows_the_window_the_window_manager_gave() {
        // asked for the desktop size, given a smaller window
        let c = config();
        let g = compute_geometry(&c, 2560, 1600);
        let f = fit_geometry(&c, g, (2048, 1280));
        assert_eq!((f.window_width, f.window_height), (2048, 1280));
        assert_eq!((f.screen_width, f.screen_height), (2048, 1280));
        // the size asked for: unchanged
        assert_eq!(fit_geometry(&c, g, (2560, 1600)), g);
        // nothing known: unchanged
        assert_eq!(fit_geometry(&c, g, (0, 0)), g);
        // a screen size set on the command line is kept
        let mut c = config();
        c.screen_width = 640;
        c.screen_height = 480;
        c.screen_offset_x = 3;
        let g = compute_geometry(&c, 2560, 1600);
        let f = fit_geometry(&c, g, (2048, 1280));
        assert_eq!((f.window_width, f.window_height), (2048, 1280));
        assert_eq!(
            (f.screen_width, f.screen_height, f.screen_offset_x),
            (640, 480, 3)
        );
    }

    #[test]
    fn geometry_defaults_to_desktop_then_window() {
        let g = compute_geometry(&config(), 1920, 1080);
        assert_eq!((g.window_width, g.window_height), (1920, 1080));
        assert_eq!((g.screen_width, g.screen_height), (1920, 1080));

        let mut c = config();
        c.window_width = 1280;
        c.window_height = 720;
        c.screen_width = 640;
        c.screen_offset_x = 5;
        c.screen_rotate = 1;
        let g = compute_geometry(&c, 1920, 1080);
        assert_eq!((g.window_width, g.window_height), (1280, 720));
        assert_eq!((g.screen_width, g.screen_height), (640, 720));
        assert_eq!((g.screen_offset_x, g.screen_rotate), (5, 1));
    }

    #[test]
    fn window_flags_follow_es() {
        let fullscreen = sys::SDL_WindowFlags::SDL_WINDOW_FULLSCREEN as u32;
        let borderless = sys::SDL_WindowFlags::SDL_WINDOW_BORDERLESS as u32;
        let opengl = sys::SDL_WindowFlags::SDL_WINDOW_OPENGL as u32;
        let mut c = config();
        assert_eq!(window_flags(&c, true), fullscreen | opengl);
        c.fullscreen_borderless = true;
        assert_eq!(window_flags(&c, false), borderless);
        c.windowed = true;
        assert_eq!(window_flags(&c, true), opengl);
        let vulkan = sys::SDL_WindowFlags::SDL_WINDOW_VULKAN as u32;
        assert_eq!(vulkan_window_flags(&c), vulkan);
        c.windowed = false;
        assert_eq!(vulkan_window_flags(&c), borderless | vulkan);
    }

    #[test]
    fn clip_rect_transform_matches_push_clip_rect() {
        let b = Rect::new(30, 40, 100, 50);
        assert_eq!(
            geometry(0).screen_rect_to_window(b),
            Rect::new(40, 60, 100, 50)
        );
        // ES: Rect(windowWidth - screenOffsetY - box.y - box.h, screenOffsetX + box.x, box.h, box.w)
        assert_eq!(
            geometry(1).screen_rect_to_window(b),
            Rect::new(1000 - 20 - 40 - 50, 10 + 30, 50, 100)
        );
        assert_eq!(
            geometry(2).screen_rect_to_window(b),
            Rect::new(1000 - 10 - 30 - 100, 800 - 20 - 40 - 50, 100, 50)
        );
        assert_eq!(
            geometry(3).screen_rect_to_window(b),
            Rect::new(20 + 40, 800 - 10 - 30 - 100, 50, 100)
        );
    }

    #[test]
    fn window_to_screen_inverts_the_clip_transform() {
        for rotate in 0..4 {
            let g = geometry(rotate);
            for &(x, y) in &[(0, 0), (639, 0), (0, 479), (639, 479), (123, 321)] {
                let w = g.screen_rect_to_window(Rect::new(x, y, 1, 1));
                assert_eq!((w.w, w.h), (1, 1));
                assert_eq!(g.window_to_screen(w.x, w.y), (x, y), "rotate {rotate}");
            }
        }
    }

    #[test]
    fn rotation_turns_the_screen_clockwise() {
        // ScreenRotate 1: the screen's top-left corner lands at the top-right
        // of the rotated viewport.
        let g = Geometry {
            screen_offset_x: 0,
            screen_offset_y: 0,
            window_width: 480,
            window_height: 640,
            ..geometry(1)
        };
        assert_eq!(
            g.screen_rect_to_window(Rect::new(0, 0, 1, 1)),
            Rect::new(479, 0, 1, 1)
        );
    }

    #[test]
    fn maps_keyboard_events() {
        let down = SdlEvent::KeyDown {
            timestamp: 0,
            window_id: 0,
            keycode: Some(Keycode::RETURN),
            scancode: None,
            keymod: Mod::NOMOD,
            repeat: true,
        };
        assert_eq!(
            map_event(down),
            Some(Event::KeyDown {
                keycode: 13,
                repeat: true
            })
        );
        let up = SdlEvent::KeyUp {
            timestamp: 0,
            window_id: 0,
            keycode: None,
            scancode: None,
            keymod: Mod::NOMOD,
            repeat: false,
        };
        assert_eq!(map_event(up), Some(Event::KeyUp { keycode: 0 }));
        assert_eq!(
            map_event(SdlEvent::TextInput {
                timestamp: 0,
                window_id: 0,
                text: "é".into()
            }),
            Some(Event::TextInput { text: "é".into() })
        );
        assert_eq!(
            map_event(SdlEvent::Quit { timestamp: 0 }),
            Some(Event::Quit)
        );
    }

    #[test]
    fn maps_joystick_events() {
        assert_eq!(
            map_event(SdlEvent::JoyAxisMotion {
                timestamp: 0,
                which: 3,
                axis_idx: 1,
                value: -32768
            }),
            Some(Event::JoyAxisMotion {
                which: 3,
                axis: 1,
                value: -32768
            })
        );
        assert_eq!(
            map_event(SdlEvent::JoyButtonDown {
                timestamp: 0,
                which: 1,
                button_idx: 7
            }),
            Some(Event::JoyButtonDown {
                which: 1,
                button: 7
            })
        );
        assert_eq!(
            map_event(SdlEvent::JoyButtonUp {
                timestamp: 0,
                which: 1,
                button_idx: 7
            }),
            Some(Event::JoyButtonUp {
                which: 1,
                button: 7
            })
        );
        assert_eq!(
            map_event(SdlEvent::JoyHatMotion {
                timestamp: 0,
                which: 2,
                hat_idx: 0,
                state: HatState::LeftUp
            }),
            Some(Event::JoyHatMotion {
                which: 2,
                hat: 0,
                value: hat::LEFT | hat::UP
            })
        );
        assert_eq!(
            map_event(SdlEvent::JoyDeviceAdded {
                timestamp: 0,
                which: 4
            }),
            Some(Event::JoyDeviceAdded { device_index: 4 })
        );
        assert_eq!(
            map_event(SdlEvent::JoyDeviceRemoved {
                timestamp: 0,
                which: 9
            }),
            Some(Event::JoyDeviceRemoved { which: 9 })
        );
    }

    #[test]
    fn forwards_other_events_and_notices_exposure() {
        let exposed = SdlEvent::Window {
            timestamp: 0,
            window_id: 1,
            win_event: WindowEvent::Exposed,
        };
        assert!(needs_repaint(&exposed));
        assert_eq!(map_event(exposed), Some(Event::Other));
        let moved = SdlEvent::MouseMotion {
            timestamp: 0,
            window_id: 1,
            which: 0,
            mousestate: sdl2::mouse::MouseState::from_sdl_state(0),
            x: 1,
            y: 1,
            xrel: 1,
            yrel: 1,
        };
        assert!(!needs_repaint(&moved));
        assert_eq!(
            map_event(moved),
            Some(Event::MouseMotion {
                x: 1,
                y: 1,
                touch: false
            })
        );
    }

    /// `setIcon` reads `:/window_icon_256.png` through `ResourceManager`
    /// (the bundled one: `cargo test` runs in the repository root) and
    /// hands SDL its rows top first.
    #[test]
    fn window_icon_is_read_through_the_resource_manager() {
        let _lock = crate::core::test_lock::lock();
        let (pixels, w, h) = window_icon().expect("bundled icon");
        assert_eq!((w, h), (256, 256));
        let path = resource_manager::get_resource_path(":/window_icon_256.png");
        assert!(path.ends_with("/resources/window_icon_256.png"), "{path}");
        let expected = image::open(&path).unwrap().to_rgba8();
        assert_eq!(pixels, expected.into_raw());
    }

    #[test]
    fn keymod_bits_match_sdl() {
        use crate::core::backend::keymod;
        assert_eq!(Mod::LSHIFTMOD.bits(), keymod::LSHIFT);
        assert_eq!(Mod::RCTRLMOD.bits(), keymod::RCTRL);
        assert_eq!(Mod::LALTMOD.bits(), keymod::LALT);
        assert_eq!(Mod::RGUIMOD.bits(), keymod::RGUI);
        assert_eq!(Mod::CAPSMOD.bits(), keymod::CAPS);
    }

    /// Forces SDL's video driver (the `SDL_VIDEODRIVER` hint, without
    /// touching the process environment).
    #[cfg(feature = "sdl-bundled")]
    fn use_video_driver(name: &str) {
        sdl2::hint::set_with_priority("SDL_VIDEODRIVER", name, &sdl2::hint::Hint::Override);
    }

    /// Reads window pixel `(x, y)` (RGB) from the SDL window surface.
    #[cfg(feature = "sdl-bundled")]
    fn surface_pixel(display: &SdlDisplay, x: i32, y: i32) -> u32 {
        // SAFETY: the window is alive; `(x, y)` is checked against the
        // surface size.
        unsafe {
            let surf = sys::SDL_GetWindowSurface(display.window.raw());
            assert!(!surf.is_null());
            let s = &*surf;
            assert!(x < s.w && y < s.h);
            assert_eq!(usize::from((*s.format).BytesPerPixel), 4);
            let p = (s.pixels as *const u8).add(y as usize * s.pitch as usize + x as usize * 4);
            (p as *const u32).read_unaligned() & 0x00FF_FFFF
        }
    }

    #[cfg(feature = "sdl-bundled")]
    #[test]
    fn software_frames_reach_the_window_surface() {
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // A 4x3 screen; pixel (x, y) has color x + 16 * y + 1.
        let frame: Vec<u32> = (0..12)
            .map(|i| 0xFF00_0000 | ((i % 4) + 16 * (i / 4) + 1))
            .collect();
        for rotate in 0..4 {
            let mut c = config();
            c.windowed = true;
            c.window_width = if rotate % 2 == 0 { 7 } else { 6 };
            c.window_height = if rotate % 2 == 0 { 6 } else { 7 };
            c.screen_width = 4;
            c.screen_height = 3;
            c.screen_offset_x = 1;
            c.screen_offset_y = 2;
            c.screen_rotate = rotate;
            // SDL_Quit (previous iteration) clears the hints.
            use_video_driver("dummy");
            let display = SdlDisplay::open(&c, false, |_| {}).expect("dummy SDL video driver");
            let g = display.geometry;
            let mut surface = WindowSurface::new(display);
            surface.present(&frame, 4, 3, Rect::new(0, 0, 4, 3));
            for y in 0..3 {
                for x in 0..4 {
                    let w = g.screen_rect_to_window(Rect::new(x, y, 1, 1));
                    assert_eq!(
                        surface_pixel(&surface.display, w.x, w.y),
                        (x + 16 * y + 1) as u32,
                        "rotate {rotate}, screen ({x}, {y})"
                    );
                }
            }
            // Outside the screen area stays black.
            assert_eq!(surface_pixel(&surface.display, 0, 0), 0, "rotate {rotate}");
        }
    }

    #[cfg(feature = "sdl-bundled")]
    #[test]
    fn create_opens_display_and_input_and_can_be_recreated() {
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..2 {
            let mut c = config();
            c.windowed = true;
            c.window_width = 320;
            c.screen_offset_x = 3;
            use_video_driver("dummy");
            let mut platform = create(&c).expect("dummy SDL video driver");
            assert_eq!(platform.geometry.window_width, 320);
            // The dummy driver's desktop mode is 1024x768.
            assert_eq!(platform.geometry.window_height, 768);
            assert_eq!(platform.geometry.screen_width, 320);
            assert_eq!(platform.geometry.screen_offset_x, 3);
            assert!(platform.events.num_joysticks() >= 0);
            assert_eq!(platform.events.open_joystick(1000), None);
            assert_eq!(platform.events.joystick_axis(42, 0), 0);
            platform.events.set_text_input(true);
            platform.events.set_text_input(false);
            while platform.events.poll_event().is_some() {}
            assert_eq!(platform.events.wait_event_timeout(1), None);
            let _ = platform.events.mod_state();
            // ES: InputManager::deinit, then Window::deinit (SDL_Quit).
            platform.events.shutdown();
            assert_eq!(platform.events.poll_event(), None);
            drop(platform);
        }
    }
}
