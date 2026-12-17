//! `backend::desktop_window`: development window (software renderer, feature
//! `desktop`). Not an ES file. The frame is presented with `minifb`; the
//! window's keyboard is turned into SDL keycode events (+ `SDL_TEXTINPUT`
//! from the OS text input), closing the window sends `SDL_QUIT`. On Linux,
//! joysticks come from evdev exactly like on the DE10-Nano.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use minifb::{Key, Window, WindowOptions};

use super::fbdev::{Blitter, PixelFormat, Placement, geometry_for};
use super::keycodes::{KeyboardState, scancode};
use super::{Event, EventSource, JoystickId, JoystickInfo, Platform, VideoConfig};
use crate::core::renderer::Rect;
use crate::core::renderer::software::{SoftwareBackend, Surface};

/// Window size when `WindowWidth` / `WindowHeight` are 0.
const DEFAULT_WIDTH: i32 = 1280;
const DEFAULT_HEIGHT: i32 = 720;

/// State shared by the surface (which updates the window when presenting)
/// and the event source (which reads its input).
struct Shared {
    window: Window,
    buffer: Vec<u32>,
    width: usize,
    height: usize,
    keyboard: KeyboardState,
    queue: VecDeque<Event>,
    input: Rc<RefCell<Vec<WindowInput>>>,
    text_input: bool,
    quit_sent: bool,
    /// The pointer's last position and buttons (left, middle, right), to
    /// turn the window's polled mouse state into SDL's mouse events.
    mouse: MouseState,
}

/// What [`Shared::harvest_mouse`] saw last.
#[derive(Default)]
struct MouseState {
    pos: Option<(i32, i32)>,
    buttons: [bool; 3],
}

/// One input callback of the window, in the order the OS sent them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum WindowInput {
    Key(Key, bool),
    Char(u32),
}

/// Turns the window's input callbacks into SDL events. Every key press and
/// release is kept, in order (minifb's polled key lists lose releases on
/// Wayland, where its key state is snapshotted after the events are
/// applied, and lose presses shorter than a frame). Like SDL, a key's
/// text follows its `KeyDown`.
fn translate(
    inputs: &[WindowInput],
    keyboard: &mut KeyboardState,
    text_input: bool,
    queue: &mut VecDeque<Event>,
) {
    let mut text = Vec::new();
    let flush = |text: &mut Vec<u32>, queue: &mut VecDeque<Event>| {
        for c in text.drain(..) {
            // SDL_SendKeyboardText drops unprintable characters.
            if !text_input || c < 0x20 || c == 0x7F {
                continue;
            }
            if let Some(c) = char::from_u32(c) {
                queue.push_back(Event::TextInput { text: c.into() });
            }
        }
    };
    for input in inputs {
        match *input {
            WindowInput::Char(c) => text.push(c),
            WindowInput::Key(key, down) => {
                if let Some(ev) = scancode_of(key).and_then(|sc| keyboard.send_key(down, sc)) {
                    queue.push_back(if down {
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
                if down {
                    flush(&mut text, queue);
                }
            }
        }
    }
    flush(&mut text, queue);
}

impl Shared {
    /// Collects the input received by the last window update.
    fn harvest(&mut self) {
        let inputs = std::mem::take(&mut *self.input.borrow_mut());
        translate(
            &inputs,
            &mut self.keyboard,
            self.text_input,
            &mut self.queue,
        );
        self.harvest_mouse();
        if !self.window.is_open() && !self.quit_sent {
            self.quit_sent = true;
            self.queue.push_back(Event::Quit);
        }
    }

    /// The mouse (Batocera, I8): the window's pointer, buttons and wheel
    /// as SDL's mouse events (the window has no mouse callbacks: its state
    /// is compared with the last one seen).
    fn harvest_mouse(&mut self) {
        use minifb::{MouseButton, MouseMode};
        let pos = self
            .window
            .get_mouse_pos(MouseMode::Discard)
            .map(|(x, y)| (x as i32, y as i32));
        if let Some((x, y)) = pos
            && self.mouse.pos != pos
        {
            self.queue
                .push_back(Event::MouseMotion { x, y, touch: false });
        }
        if pos.is_some() {
            self.mouse.pos = pos;
        }
        let (x, y) = self.mouse.pos.unwrap_or_default();
        for (i, (button, sdl)) in [
            (MouseButton::Left, 1),
            (MouseButton::Middle, 2),
            (MouseButton::Right, 3),
        ]
        .into_iter()
        .enumerate()
        {
            let down = self.window.get_mouse_down(button);
            if down != self.mouse.buttons[i] {
                self.mouse.buttons[i] = down;
                self.queue.push_back(Event::MouseButton {
                    button: sdl,
                    down,
                    x,
                    y,
                });
            }
        }
        if let Some((_, dy)) = self.window.get_scroll_wheel()
            && dy != 0.0
        {
            self.queue.push_back(Event::MouseWheel {
                y: dy.signum() as i32,
            });
        }
    }
}

/// Receives the key events and the OS text input of the window.
struct InputCallback(Rc<RefCell<Vec<WindowInput>>>);

impl minifb::InputCallback for InputCallback {
    fn add_char(&mut self, uni_char: u32) {
        self.0.borrow_mut().push(WindowInput::Char(uni_char));
    }

    fn set_key_state(&mut self, key: Key, state: bool) {
        self.0.borrow_mut().push(WindowInput::Key(key, state));
    }
}

struct WindowSurface {
    shared: Rc<RefCell<Shared>>,
    blitter: Blitter,
}

impl Surface for WindowSurface {
    fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect) {
        let mut s = self.shared.borrow_mut();
        let s = &mut *s;
        let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut s.buffer);
        self.blitter.blit(frame, width, height, dirty, bytes);
        if let Err(e) = s.window.update_with_buffer(&s.buffer, s.width, s.height) {
            log::error!("Error presenting the window: {e}");
        }
        s.harvest();
    }
}

/// How often [`WindowEvents::wait_event_timeout`] looks at the window.
const POLL_SLICE: Duration = Duration::from_millis(5);

struct WindowEvents {
    shared: Rc<RefCell<Shared>>,
    #[cfg(target_os = "linux")]
    joysticks: super::evdev::EvdevEventSource,
}

impl WindowEvents {
    fn pump(&mut self) -> Option<Event> {
        {
            let mut s = self.shared.borrow_mut();
            if s.queue.is_empty() {
                s.window.update();
                s.harvest();
            }
            if let Some(ev) = s.queue.pop_front() {
                return Some(ev);
            }
        }
        #[cfg(target_os = "linux")]
        {
            self.joysticks.poll_event()
        }
        // (on Linux the joysticks' poll also watches the refresh descriptor
        // and the `wait_fds` descriptors)
        #[cfg(not(target_os = "linux"))]
        {
            crate::core::power_saver::take_refresh_wake().then_some(Event::Other)
        }
    }
}

impl EventSource for WindowEvents {
    fn poll_event(&mut self) -> Option<Event> {
        self.pump()
    }

    fn wait_event_timeout(&mut self, timeout_ms: i32) -> Option<Event> {
        let deadline =
            (timeout_ms >= 0).then(|| Instant::now() + Duration::from_millis(timeout_ms as u64));
        loop {
            if let Some(ev) = self.pump() {
                return Some(ev);
            }
            let slice = match deadline {
                Some(d) => {
                    let left = d.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return None;
                    }
                    left.min(POLL_SLICE)
                }
                None => POLL_SLICE,
            };
            // The window has no waitable descriptor: poll at ~200 Hz,
            // without sleeping past the deadline (the main loop's frame
            // pacing waits here).
            std::thread::sleep(slice);
        }
    }

    fn num_joysticks(&mut self) -> i32 {
        #[cfg(target_os = "linux")]
        {
            self.joysticks.num_joysticks()
        }
        #[cfg(not(target_os = "linux"))]
        0
    }

    fn open_joystick(&mut self, _device_index: i32) -> Option<JoystickInfo> {
        #[cfg(target_os = "linux")]
        {
            self.joysticks.open_joystick(_device_index)
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    fn joystick_instance_id(&mut self, _device_index: i32) -> Option<JoystickId> {
        #[cfg(target_os = "linux")]
        {
            self.joysticks.joystick_instance_id(_device_index)
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    fn close_joystick(&mut self, _id: JoystickId) {
        #[cfg(target_os = "linux")]
        self.joysticks.close_joystick(_id);
    }

    fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
        #[cfg(target_os = "linux")]
        {
            self.joysticks.joystick_axis(_id, _axis)
        }
        #[cfg(not(target_os = "linux"))]
        0
    }

    fn mod_state(&mut self) -> u16 {
        self.shared.borrow().keyboard.mod_state()
    }

    fn set_text_input(&mut self, enabled: bool) {
        self.shared.borrow_mut().text_input = enabled;
    }

    /// The window system moves its pointer with the light guns it knows.
    fn reports_gun_buttons(&self) -> bool {
        true
    }

    /// The window system draws its own pointer over the window.
    fn show_cursor(&mut self, _show: bool) -> bool {
        true
    }

    fn joystick_path(&mut self, _device_index: i32) -> Option<String> {
        #[cfg(target_os = "linux")]
        {
            self.joysticks.joystick_path(_device_index)
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    fn joystick_device(
        &mut self,
        _id: JoystickId,
    ) -> Option<(std::path::PathBuf, super::evdev::DeviceCaps)> {
        #[cfg(target_os = "linux")]
        {
            self.joysticks.joystick_device(_id)
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    fn shutdown(&mut self) {
        #[cfg(target_os = "linux")]
        self.joysticks.shutdown();
    }
}

/// Opens the development window.
pub fn create(config: &VideoConfig) -> Result<Platform, String> {
    let geometry = geometry_for(config, DEFAULT_WIDTH, DEFAULT_HEIGHT);
    let (w, h) = (geometry.window_width, geometry.window_height);
    if w <= 0 || h <= 0 {
        return Err(format!("invalid window size {w}x{h}"));
    }
    log::info!("Creating window...");
    let mut window = Window::new(
        "MiSTerStation",
        w as usize,
        h as usize,
        WindowOptions {
            borderless: config.fullscreen_borderless && !config.windowed,
            // The frame is shown 1:1 (centered if a window manager gives
            // the window another size). minifb's default, `Stretch`,
            // resampled the whole frame bilinearly on every present even
            // at the window's own size: about 9.2 M instructions per
            // presented frame at 1280x720, which no DE10-Nano present
            // does (its framebuffer gets the dirty rectangles) and which
            // hid the renderer's share in every measurement of the
            // harness.
            scale_mode: minifb::ScaleMode::Center,
            ..WindowOptions::default()
        },
    )
    .map_err(|e| format!("Error creating window!\n\t{e:?}"))?;
    // ES paces itself; don't let minifb sleep in update().
    window.set_target_fps(0);
    let input = Rc::new(RefCell::new(Vec::new()));
    window.set_input_callback(Box::new(InputCallback(input.clone())));
    log::info!("Created window successfully.");

    let placement = Placement {
        fb_width: w,
        fb_height: h,
        window_width: w,
        window_height: h,
        screen_offset_x: geometry.screen_offset_x,
        screen_offset_y: geometry.screen_offset_y,
        screen_rotate: geometry.screen_rotate,
        line_pairs: false,
    };
    let blitter = Blitter::new(PixelFormat::XRGB8888, w as usize * 4, placement)?;
    let shared = Rc::new(RefCell::new(Shared {
        window,
        buffer: vec![0xFF00_0000; (w * h) as usize],
        width: w as usize,
        height: h as usize,
        keyboard: KeyboardState::default(),
        queue: VecDeque::new(),
        input,
        // SDL starts text input by default.
        text_input: true,
        quit_sent: false,
        mouse: MouseState::default(),
    }));
    let surface = WindowSurface {
        shared: shared.clone(),
        blitter,
    };
    let events = WindowEvents {
        shared,
        #[cfg(target_os = "linux")]
        joysticks: super::evdev::EvdevEventSource::new(super::evdev::EvdevOptions {
            keyboards: false,
            ..Default::default()
        }),
    };
    Ok(Platform {
        geometry,
        backend: Box::new(SoftwareBackend::new(
            geometry.screen_width,
            geometry.screen_height,
            Box::new(surface),
        )),
        events: Box::new(events),
        // minifb does not tell: the main loop assumes 60 Hz
        refresh_rate: 0,
    })
}

/// minifb key -> `SDL_Scancode` (physical position, US layout names).
fn scancode_of(key: Key) -> Option<u16> {
    use scancode as sc;
    Some(match key {
        Key::Key0 => sc::_0,
        Key::Key1 => sc::_1,
        Key::Key2 => sc::_2,
        Key::Key3 => sc::_3,
        Key::Key4 => sc::_4,
        Key::Key5 => sc::_5,
        Key::Key6 => sc::_6,
        Key::Key7 => sc::_7,
        Key::Key8 => sc::_8,
        Key::Key9 => sc::_9,
        Key::A => sc::A,
        Key::B => sc::B,
        Key::C => sc::C,
        Key::D => sc::D,
        Key::E => sc::E,
        Key::F => sc::F,
        Key::G => sc::G,
        Key::H => sc::H,
        Key::I => sc::I,
        Key::J => sc::J,
        Key::K => sc::K,
        Key::L => sc::L,
        Key::M => sc::M,
        Key::N => sc::N,
        Key::O => sc::O,
        Key::P => sc::P,
        Key::Q => sc::Q,
        Key::R => sc::R,
        Key::S => sc::S,
        Key::T => sc::T,
        Key::U => sc::U,
        Key::V => sc::V,
        Key::W => sc::W,
        Key::X => sc::X,
        Key::Y => sc::Y,
        Key::Z => sc::Z,
        Key::F1 => sc::F1,
        Key::F2 => sc::F2,
        Key::F3 => sc::F3,
        Key::F4 => sc::F4,
        Key::F5 => sc::F5,
        Key::F6 => sc::F6,
        Key::F7 => sc::F7,
        Key::F8 => sc::F8,
        Key::F9 => sc::F9,
        Key::F10 => sc::F10,
        Key::F11 => sc::F11,
        Key::F12 => sc::F12,
        Key::F13 => sc::F13,
        Key::F14 => sc::F14,
        Key::F15 => sc::F15,
        Key::Down => sc::DOWN,
        Key::Left => sc::LEFT,
        Key::Right => sc::RIGHT,
        Key::Up => sc::UP,
        Key::Apostrophe => sc::APOSTROPHE,
        Key::Backquote => sc::GRAVE,
        Key::Backslash => sc::BACKSLASH,
        Key::Comma => sc::COMMA,
        Key::Equal => sc::EQUALS,
        Key::LeftBracket => sc::LEFTBRACKET,
        Key::Minus => sc::MINUS,
        Key::Period => sc::PERIOD,
        Key::RightBracket => sc::RIGHTBRACKET,
        Key::Semicolon => sc::SEMICOLON,
        Key::Slash => sc::SLASH,
        Key::Backspace => sc::BACKSPACE,
        Key::Delete => sc::DELETE,
        Key::End => sc::END,
        Key::Enter => sc::RETURN,
        Key::Escape => sc::ESCAPE,
        Key::Home => sc::HOME,
        Key::Insert => sc::INSERT,
        Key::Menu => sc::APPLICATION,
        Key::PageDown => sc::PAGEDOWN,
        Key::PageUp => sc::PAGEUP,
        Key::Pause => sc::PAUSE,
        Key::Space => sc::SPACE,
        Key::Tab => sc::TAB,
        Key::NumLock => sc::NUMLOCKCLEAR,
        Key::CapsLock => sc::CAPSLOCK,
        Key::ScrollLock => sc::SCROLLLOCK,
        Key::LeftShift => sc::LSHIFT,
        Key::RightShift => sc::RSHIFT,
        Key::LeftCtrl => sc::LCTRL,
        Key::RightCtrl => sc::RCTRL,
        Key::NumPad0 => sc::KP_0,
        Key::NumPad1 => sc::KP_1,
        Key::NumPad2 => sc::KP_2,
        Key::NumPad3 => sc::KP_3,
        Key::NumPad4 => sc::KP_4,
        Key::NumPad5 => sc::KP_5,
        Key::NumPad6 => sc::KP_6,
        Key::NumPad7 => sc::KP_7,
        Key::NumPad8 => sc::KP_8,
        Key::NumPad9 => sc::KP_9,
        Key::NumPadDot => sc::KP_PERIOD,
        Key::NumPadSlash => sc::KP_DIVIDE,
        Key::NumPadAsterisk => sc::KP_MULTIPLY,
        Key::NumPadMinus => sc::KP_MINUS,
        Key::NumPadPlus => sc::KP_PLUS,
        Key::NumPadEnter => sc::KP_ENTER,
        Key::LeftAlt => sc::LALT,
        Key::RightAlt => sc::RALT,
        Key::LeftSuper => sc::LGUI,
        Key::RightSuper => sc::RGUI,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{self, *};

    #[test]
    fn window_keys_map_to_sdl_keycodes() {
        let kc = |k| keycodes::default_keycode(scancode_of(k).unwrap());
        assert_eq!(kc(Key::A), SDLK_a);
        assert_eq!(kc(Key::Key1), SDLK_1);
        assert_eq!(kc(Key::Enter), SDLK_RETURN);
        assert_eq!(kc(Key::Escape), SDLK_ESCAPE);
        assert_eq!(kc(Key::Up), SDLK_UP);
        assert_eq!(kc(Key::F4), SDLK_F4);
        assert_eq!(kc(Key::LeftBracket), SDLK_LEFTBRACKET);
        assert_eq!(kc(Key::NumPadEnter), SDLK_KP_ENTER);
        assert_eq!(kc(Key::RightAlt), SDLK_RALT);
        assert_eq!(scancode_of(Key::Unknown), None);
    }

    fn events(inputs: &[WindowInput], keyboard: &mut KeyboardState) -> Vec<Event> {
        let mut queue = VecDeque::new();
        translate(inputs, keyboard, true, &mut queue);
        queue.into_iter().collect()
    }

    #[test]
    fn every_press_and_release_is_kept_in_order() {
        use WindowInput::Key as K;
        let mut kb = KeyboardState::default();
        // right, then left, each pressed and released within one frame
        let evs = events(
            &[
                K(Key::Right, true),
                K(Key::Right, false),
                K(Key::Left, true),
                K(Key::Left, false),
            ],
            &mut kb,
        );
        assert_eq!(
            evs,
            [
                Event::KeyDown {
                    keycode: SDLK_RIGHT,
                    repeat: false
                },
                Event::KeyUp {
                    keycode: SDLK_RIGHT
                },
                Event::KeyDown {
                    keycode: SDLK_LEFT,
                    repeat: false
                },
                Event::KeyUp { keycode: SDLK_LEFT },
            ]
        );
        // X11's detectable auto-repeat: presses without releases are repeats
        let evs = events(&[K(Key::Up, true), K(Key::Up, true)], &mut kb);
        assert_eq!(
            evs[1],
            Event::KeyDown {
                keycode: SDLK_UP,
                repeat: true
            }
        );
        // a release of a key not seen pressed is dropped
        assert!(events(&[K(Key::Down, false)], &mut kb).is_empty());
    }

    #[test]
    fn text_follows_its_key_down() {
        let mut kb = KeyboardState::default();
        let evs = events(
            &[
                WindowInput::Char('a' as u32),
                WindowInput::Key(Key::A, true),
                WindowInput::Char(0x1B),
                WindowInput::Key(Key::A, false),
            ],
            &mut kb,
        );
        assert_eq!(
            evs,
            [
                Event::KeyDown {
                    keycode: SDLK_a,
                    repeat: false
                },
                Event::TextInput { text: "a".into() },
                Event::KeyUp { keycode: SDLK_a },
            ]
        );
    }
}
