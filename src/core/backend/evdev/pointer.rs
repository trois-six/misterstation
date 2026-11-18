//! Mice and touch screens of the evdev source (Batocera, I8): what SDL
//! 2.26's evdev layer (`SDL_evdev.c`) and its touch-to-mouse emulation
//! (`SDL_touch.c`, `SDL_HINT_TOUCH_MOUSE_EVENTS`) report for them, as
//! [`Event::MouseMotion`] / [`Event::MouseButton`] / [`Event::MouseWheel`].
//!
//! * A relative mouse moves SDL's one pointer (shared by every mouse),
//!   clamped to the window; a motion that does not move it is not
//!   reported.
//! * An absolute pointer (a mouse with `ABS_X` / `ABS_Y`: a light gun, a
//!   virtual machine's tablet) places the pointer at its position scaled
//!   to the window. Deviation: SDL 2.26 takes the raw axis values as
//!   window pixels (`SDL_evdev.c`: "FIXME: Normalize"), which puts such a
//!   pointer anywhere but where it points; it is scaled here as SDL scales
//!   touch screens.
//! * A touch screen (`BTN_TOUCH`) reports the kernel's single-touch
//!   emulation (`ABS_X` / `ABS_Y`, which multi-touch drivers also send for
//!   the first contact): a touch moves the pointer there and presses
//!   button 1, moves while touching, releases button 1 when lifted; its
//!   events are marked `touch` (SDL's `SDL_TOUCH_MOUSEID`).
//!
//! Touchpads and drawing tablets are not read (SDL reads them; no target
//! has one).

use std::collections::VecDeque;

use super::{
    ABS_X, ABS_Y, BTN_MOUSE, BTN_TOUCH, DeviceCaps, EV_ABS, EV_KEY, EV_REL, EV_SYN, REL_X, REL_Y,
    SYN_REPORT, devclass, guess_device_class,
};
use crate::core::backend::Event;
use crate::core::sys::input::AbsInfo;

/// `REL_WHEEL`.
const REL_WHEEL: u16 = 0x08;

/// SDL's `EvdevMouseButtons`: the SDL button of `BTN_LEFT` + n (left,
/// right, middle, side, extra, forward, back, task).
const SDL_BUTTONS: [u8; 8] = [1, 3, 2, 4, 5, 6, 7, 8];

/// SDL's mouse position (`SDL_Mouse::x` / `y`) in window pixels, shared
/// by every pointer device, and the window size it is kept in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Cursor {
    /// A pointer at SDL's start position (the window's top-left corner)
    /// in a `width` x `height` window.
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    /// Moves the pointer to `(x, y)` clamped to the window; true if it
    /// moved.
    fn move_to(&mut self, x: i32, y: i32) -> bool {
        let x = x.clamp(0, (self.width - 1).max(0));
        let y = y.clamp(0, (self.height - 1).max(0));
        let moved = (x, y) != (self.x, self.y);
        self.x = x;
        self.y = y;
        moved
    }
}

/// How a device moves the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Relative,
    Absolute { x: AbsInfo, y: AbsInfo },
    Touch { x: AbsInfo, y: AbsInfo },
}

/// `x` of an axis with `info`'s range scaled to `size` pixels (SDL's
/// normalized touch position times the window size).
fn scale(value: i32, info: &AbsInfo, size: i32) -> i32 {
    // (in i64: a device's extreme range would overflow an i32)
    let range = i64::from(info.maximum) - i64::from(info.minimum);
    if range <= 0 {
        return 0;
    }
    let norm = (i64::from(value) - i64::from(info.minimum)) as f64 / range as f64;
    (norm * f64::from(size)) as i32
}

/// The pointer side of one event node.
#[derive(Debug, Clone, PartialEq)]
pub struct Pointer {
    kind: Kind,
    /// Relative motion since the last report.
    dx: i32,
    dy: i32,
    /// Absolute position (raw axis values), updated by `ABS_X` / `ABS_Y`.
    abs_x: i32,
    abs_y: i32,
    /// An absolute axis moved since the last report.
    abs_moved: bool,
    /// `BTN_TOUCH` since the last report.
    touch: Option<bool>,
    /// A touch is down (SDL's `finger_touching`).
    touching: bool,
}

impl Pointer {
    /// The pointer of a device SDL reads as a mouse or a touch screen,
    /// `None` for any other device.
    pub fn from_caps(caps: &DeviceCaps) -> Option<Self> {
        let class = guess_device_class(caps);
        let axes = || {
            let x = caps.absinfo[ABS_X]?;
            let y = caps.absinfo[ABS_Y]?;
            Some((x, y))
        };
        let kind = if class & devclass::MOUSE != 0 {
            if caps.has_rel(REL_X) && caps.has_rel(REL_Y) {
                Kind::Relative
            } else {
                let (x, y) = axes()?;
                Kind::Absolute { x, y }
            }
        } else if class & devclass::TOUCHSCREEN != 0 {
            let (x, y) = axes()?;
            Kind::Touch { x, y }
        } else {
            return None;
        };
        let (abs_x, abs_y) = axes().map_or((0, 0), |(x, y)| (x.value, y.value));
        Some(Self {
            kind,
            dx: 0,
            dy: 0,
            abs_x,
            abs_y,
            abs_moved: false,
            touch: None,
            touching: false,
        })
    }

    /// Whether the device is a touch screen.
    pub fn is_touch(&self) -> bool {
        matches!(self.kind, Kind::Touch { .. })
    }

    /// One input event of the device: the SDL events it makes are queued
    /// in `out`.
    pub fn handle(
        &mut self,
        kind: u16,
        code: u16,
        value: i32,
        cursor: &mut Cursor,
        out: &mut VecDeque<Event>,
    ) {
        match kind {
            EV_REL => match code {
                c if usize::from(c) == REL_X => self.dx += value,
                c if usize::from(c) == REL_Y => self.dy += value,
                REL_WHEEL => {
                    self.flush_motion(cursor, out);
                    if value != 0 {
                        out.push_back(Event::MouseWheel { y: value });
                    }
                }
                _ => {}
            },
            EV_ABS => match usize::from(code) {
                ABS_X => {
                    self.abs_x = value;
                    self.abs_moved = true;
                }
                ABS_Y => {
                    self.abs_y = value;
                    self.abs_moved = true;
                }
                _ => {}
            },
            EV_KEY => {
                let code = usize::from(code);
                if self.is_touch() {
                    if code == BTN_TOUCH {
                        self.touch = Some(value != 0);
                    }
                } else if (BTN_MOUSE..BTN_MOUSE + SDL_BUTTONS.len()).contains(&code) && value != 2 {
                    // the motion read before the button comes first
                    self.flush_motion(cursor, out);
                    out.push_back(Event::MouseButton {
                        button: SDL_BUTTONS[code - BTN_MOUSE],
                        down: value != 0,
                        x: cursor.x,
                        y: cursor.y,
                    });
                }
            }
            EV_SYN if code == SYN_REPORT => {
                if self.is_touch() {
                    self.report_touch(cursor, out);
                } else {
                    self.flush_motion(cursor, out);
                }
            }
            _ => {}
        }
    }

    /// The position the absolute axes give, in window pixels.
    fn absolute_position(&self, cursor: &Cursor) -> Option<(i32, i32)> {
        match &self.kind {
            Kind::Absolute { x, y } | Kind::Touch { x, y } => Some((
                scale(self.abs_x, x, cursor.width),
                scale(self.abs_y, y, cursor.height),
            )),
            Kind::Relative => None,
        }
    }

    /// The motion of a mouse read so far.
    fn flush_motion(&mut self, cursor: &mut Cursor, out: &mut VecDeque<Event>) {
        let target = match self.kind {
            Kind::Relative => {
                if self.dx == 0 && self.dy == 0 {
                    return;
                }
                let target = (cursor.x + self.dx, cursor.y + self.dy);
                self.dx = 0;
                self.dy = 0;
                target
            }
            Kind::Absolute { .. } => {
                if !std::mem::take(&mut self.abs_moved) {
                    return;
                }
                let Some(target) = self.absolute_position(cursor) else {
                    return;
                };
                target
            }
            Kind::Touch { .. } => return,
        };
        if cursor.move_to(target.0, target.1) {
            out.push_back(Event::MouseMotion {
                x: cursor.x,
                y: cursor.y,
                touch: false,
            });
        }
    }

    /// A touch screen's report: SDL's emulated mouse (`SDL_SendTouch`,
    /// `SDL_SendTouchMotion`).
    fn report_touch(&mut self, cursor: &mut Cursor, out: &mut VecDeque<Event>) {
        let moved = std::mem::take(&mut self.abs_moved);
        let touch = self.touch.take();
        let motion = |cursor: &Cursor, out: &mut VecDeque<Event>| {
            out.push_back(Event::MouseMotion {
                x: cursor.x,
                y: cursor.y,
                touch: true,
            });
        };
        if touch == Some(true) && !self.touching {
            self.touching = true;
            if let Some((x, y)) = self.absolute_position(cursor) {
                cursor.move_to(x, y);
            }
            motion(cursor, out);
            out.push_back(Event::MouseButton {
                button: 1,
                down: true,
                x: cursor.x,
                y: cursor.y,
            });
            return;
        }
        if self.touching
            && moved
            && let Some((x, y)) = self.absolute_position(cursor)
            && cursor.move_to(x, y)
        {
            motion(cursor, out);
        }
        if touch == Some(false) && self.touching {
            self.touching = false;
            out.push_back(Event::MouseButton {
                button: 1,
                down: false,
                x: cursor.x,
                y: cursor.y,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::evdev::{BTN_TOOL_FINGER, EV_KEY as KEY};

    const BTN_LEFT: u16 = 0x110;
    const BTN_RIGHT: u16 = 0x111;

    fn axis(max: i32) -> AbsInfo {
        AbsInfo {
            maximum: max,
            ..AbsInfo::default()
        }
    }

    fn mouse() -> DeviceCaps {
        DeviceCaps::default()
            .with_rel(REL_X)
            .with_rel(REL_Y)
            .with_key(BTN_MOUSE)
            .with_key(BTN_MOUSE + 1)
    }

    fn touch_screen() -> DeviceCaps {
        DeviceCaps::default()
            .with_abs(ABS_X, axis(4095))
            .with_abs(ABS_Y, axis(4095))
            .with_key(BTN_TOUCH)
    }

    fn events(p: &mut Pointer, cursor: &mut Cursor, input: &[(u16, u16, i32)]) -> Vec<Event> {
        let mut out = VecDeque::new();
        for &(kind, code, value) in input {
            p.handle(kind, code, value, cursor, &mut out);
        }
        out.into()
    }

    const SYN: (u16, u16, i32) = (EV_SYN, SYN_REPORT, 0);

    #[test]
    fn devices_sdl_reads_as_pointers() {
        assert!(Pointer::from_caps(&mouse()).is_some_and(|p| !p.is_touch()));
        assert!(Pointer::from_caps(&touch_screen()).is_some_and(|p| p.is_touch()));
        // an absolute mouse (light gun, virtual machine tablet)
        let gun = DeviceCaps::default()
            .with_abs(ABS_X, axis(1000))
            .with_abs(ABS_Y, axis(1000))
            .with_key(BTN_MOUSE);
        assert!(Pointer::from_caps(&gun).is_some_and(|p| !p.is_touch()));
        // a keyboard, a touchpad: no pointer
        assert!(Pointer::from_caps(&DeviceCaps::default().with_key(30)).is_none());
        let touchpad = touch_screen().with_key(BTN_TOOL_FINGER);
        assert!(Pointer::from_caps(&touchpad).is_none());
    }

    #[test]
    fn a_relative_mouse_moves_the_pointer_inside_the_window() {
        let mut p = Pointer::from_caps(&mouse()).unwrap();
        let mut c = Cursor::new(640, 480);
        let rel = |code: usize, v| (EV_REL, code as u16, v);
        let motion = |x, y| Event::MouseMotion { x, y, touch: false };
        assert_eq!(
            events(&mut p, &mut c, &[rel(REL_X, 10), rel(REL_Y, 5), SYN]),
            vec![motion(10, 5)]
        );
        // clamped; no motion when the pointer stays put
        assert_eq!(
            events(&mut p, &mut c, &[rel(REL_X, -50), SYN]),
            vec![motion(0, 5)]
        );
        assert!(events(&mut p, &mut c, &[rel(REL_X, -1), SYN]).is_empty());
        assert_eq!(
            events(&mut p, &mut c, &[rel(REL_X, 5000), rel(REL_Y, 5000), SYN]),
            vec![motion(639, 479)]
        );
    }

    #[test]
    fn buttons_and_the_wheel_follow_sdl() {
        let mut p = Pointer::from_caps(&mouse()).unwrap();
        let mut c = Cursor::new(640, 480);
        let button = |button, down| Event::MouseButton {
            button,
            down,
            x: 3,
            y: 4,
        };
        assert_eq!(
            events(
                &mut p,
                &mut c,
                &[
                    (EV_REL, REL_X as u16, 3),
                    (EV_REL, REL_Y as u16, 4),
                    (KEY, BTN_LEFT, 1),
                    SYN,
                    (KEY, BTN_LEFT, 2),
                    (KEY, BTN_LEFT, 0),
                    (KEY, BTN_RIGHT, 1),
                    (KEY, 0x112, 0),
                    (EV_REL, REL_WHEEL, -1),
                    SYN,
                ]
            ),
            vec![
                // the motion read before the button first
                Event::MouseMotion {
                    x: 3,
                    y: 4,
                    touch: false
                },
                button(1, true),
                button(1, false),
                button(3, true),
                button(2, false),
                Event::MouseWheel { y: -1 },
            ]
        );
    }

    #[test]
    fn a_touch_is_a_click_where_it_lands() {
        let mut p = Pointer::from_caps(&touch_screen()).unwrap();
        let mut c = Cursor::new(640, 480);
        let abs = |code: usize, v| (EV_ABS, code as u16, v);
        let motion = |x, y| Event::MouseMotion { x, y, touch: true };
        let button = |down, x, y| Event::MouseButton {
            button: 1,
            down,
            x,
            y,
        };
        // a hover without contact moves nothing
        assert!(events(&mut p, &mut c, &[abs(ABS_X, 100), SYN]).is_empty());
        assert_eq!(
            events(
                &mut p,
                &mut c,
                &[
                    abs(ABS_X, 4095),
                    abs(ABS_Y, 2048),
                    (KEY, BTN_TOUCH as u16, 1),
                    SYN
                ]
            ),
            vec![motion(639, 240), button(true, 639, 240)]
        );
        assert_eq!(
            events(&mut p, &mut c, &[abs(ABS_X, 0), SYN]),
            vec![motion(0, 240)]
        );
        assert_eq!(
            events(&mut p, &mut c, &[(KEY, BTN_TOUCH as u16, 0), SYN]),
            vec![button(false, 0, 240)]
        );
    }

    #[test]
    fn extreme_axis_ranges_do_not_overflow() {
        // review W2-10: `max - min` and `value - min` overflowed an i32
        let full = AbsInfo {
            minimum: i32::MIN,
            maximum: i32::MAX,
            ..AbsInfo::default()
        };
        assert_eq!(scale(i32::MIN, &full, 640), 0);
        assert_eq!(scale(i32::MAX, &full, 640), 640);
        assert_eq!(scale(0, &full, 640), 320);
        // an empty range is the origin
        assert_eq!(scale(5, &axis(0), 640), 0);
    }

    #[test]
    fn an_absolute_pointer_is_scaled_to_the_window() {
        let gun = DeviceCaps::default()
            .with_abs(ABS_X, axis(1000))
            .with_abs(ABS_Y, axis(1000))
            .with_key(BTN_MOUSE);
        let mut p = Pointer::from_caps(&gun).unwrap();
        let mut c = Cursor::new(640, 480);
        assert_eq!(
            events(
                &mut p,
                &mut c,
                &[
                    (EV_ABS, ABS_X as u16, 500),
                    (EV_ABS, ABS_Y as u16, 250),
                    (KEY, BTN_LEFT, 1),
                ]
            ),
            vec![
                Event::MouseMotion {
                    x: 320,
                    y: 120,
                    touch: false
                },
                Event::MouseButton {
                    button: 1,
                    down: true,
                    x: 320,
                    y: 120
                },
            ]
        );
    }
}
