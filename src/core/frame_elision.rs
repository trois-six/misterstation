//! Frame elision (MiSTerStation, not in ES): the main loop skips the
//! render and the swap of a frame that cannot change the screen.
//!
//! ES renders every frame of its main loop. Here a static frame (nothing
//! moved) records the whole display list and compares it with the last
//! one, only to find nothing to draw: 0.2-1.2 ms per frame on the
//! DE10-Nano at 60 frames per second. [`window::update`] still runs on
//! every frame, so timers, the screensaver countdown and animations
//! advance exactly as without it; only the drawing of a frame that would
//! show the same pixels is skipped.
//!
//! A frame is rendered when any of these holds:
//!
//! * something asked for it since the last rendered frame
//!   ([`request`], UI thread; [`wake`], any thread): input, posted work,
//!   deferred calls, a GUI pushed or removed, help prompts set, a texture
//!   updated, the screensaver started or stopped, the window put to sleep
//!   or woken, a running animation, a video starting or playing, an image
//!   loading, an active marquee or auto-scroll, a running theme storyboard,
//!   a notification on screen, the clock overlay's text changing...;
//! * one of the last [`STATIC_FRAMES`] rendered frames changed the screen:
//!   whatever moves keeps being drawn on every frame, whether or not it
//!   asked;
//! * [`SAFETY_MS`] passed since the last rendered frame: a change no
//!   source announced shows within that time rather than at the next
//!   input.
//!
//! `MISTERSTATION_FRAME_SKIP=0` (or `off`) renders every frame, as ES;
//! `MISTERSTATION_FRAME_SKIP=verify` renders every frame too, and logs a
//! warning for each frame that would have been skipped but changed the
//! screen (a missing [`request`]).
//!
//! [`window::update`]: crate::core::window::update

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Rendered frames in a row that must leave the screen unchanged before
/// frames are skipped (100 ms at 60 Hz): an animation that changes the
/// screen less often than every frame (a slow marquee, a 30 fps video)
/// keeps every frame.
pub const STATIC_FRAMES: u32 = 6;

/// The longest time between two rendered frames, in milliseconds.
pub const SAFETY_MS: u32 = 250;

/// What `MISTERSTATION_FRAME_SKIP` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Frames that cannot change are skipped (the default).
    Skip,
    /// Every frame is rendered.
    Off,
    /// Every frame is rendered; a frame that would have been skipped but
    /// changed the screen is logged.
    Verify,
}

impl Mode {
    fn parse(value: Option<&str>) -> Self {
        match value {
            Some("0" | "off" | "false" | "no") => Mode::Off,
            Some("verify") => Mode::Verify,
            _ => Mode::Skip,
        }
    }
}

/// The mode, read from the environment once.
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| Mode::parse(std::env::var("MISTERSTATION_FRAME_SKIP").ok().as_deref()))
}

/// A frame asked for by another thread (see [`wake`]).
static WOKEN: AtomicBool = AtomicBool::new(false);

struct State {
    /// A frame was asked for on this thread since the last rendered one.
    requested: Cell<bool>,
    /// Rendered frames in a row that left the screen unchanged (capped).
    unchanged: Cell<u32>,
    /// When the last frame was rendered (ticks), if one was.
    last: Cell<Option<u32>>,
    /// The decision of the frame in progress, for [`Mode::Verify`].
    would_skip: Cell<bool>,
}

thread_local! {
    static STATE: State = const {
        State {
            requested: Cell::new(true),
            unchanged: Cell::new(0),
            last: Cell::new(None),
            would_skip: Cell::new(false),
        }
    };
}

/// Asks for the next frame to be rendered (the UI thread's state changed,
/// or is about to change without input).
pub fn request() {
    STATE.with(|s| s.requested.set(true));
}

/// [`request`] from any thread (work posted to the UI thread, a texture
/// loaded, a refresh pushed): see `power_saver::push_refresh_event`.
pub fn wake() {
    WOKEN.store(true, Ordering::Release);
}

/// Whether a frame was asked for on this thread since the last rendered
/// one.
#[cfg(test)]
pub fn is_requested() -> bool {
    STATE.with(|s| s.requested.get())
}

/// Tests: forgets the requests made so far on this thread.
#[cfg(test)]
pub fn clear_request() {
    STATE.with(|s| s.requested.set(false));
}

/// Whether the frame starting now (`now`: ticks) must be rendered; the
/// requests are taken. In [`Mode::Off`] and [`Mode::Verify`], always.
pub fn should_render(now: u32) -> bool {
    should_render_in(mode(), now, take_woken())
}

/// Takes the [`wake`] of another thread.
fn take_woken() -> bool {
    // (only swapped when set: no write on a static frame)
    WOKEN.load(Ordering::Acquire) && WOKEN.swap(false, Ordering::AcqRel)
}

fn should_render_in(mode: Mode, now: u32, woken: bool) -> bool {
    STATE.with(|s| {
        let requested = s.requested.replace(false);
        let render = requested
            || woken
            || s.unchanged.get() < STATIC_FRAMES
            || s.last
                .get()
                .is_none_or(|t| now.wrapping_sub(t) >= SAFETY_MS);
        s.would_skip.set(!render);
        render || mode != Mode::Skip
    })
}

/// Records a rendered frame (`now`: ticks), and whether it changed the
/// screen.
pub fn rendered(now: u32, changed: bool) {
    STATE.with(|s| {
        if changed {
            s.unchanged.set(0);
            if s.would_skip.get() && mode() == Mode::Verify {
                log::warn!(
                    "Frame elision: a frame that would have been skipped changed the screen"
                );
            }
        } else {
            s.unchanged.set((s.unchanged.get() + 1).min(STATIC_FRAMES));
        }
        s.last.set(Some(now));
        s.would_skip.set(false);
    });
}

/// Forgets the frames rendered so far: the next ones are rendered (the
/// display was recreated).
pub fn reset() {
    STATE.with(|s| {
        s.requested.set(true);
        s.unchanged.set(0);
        s.last.set(None);
    });
}

/// Tests: whether the frame of the previous [`should_render`] would have
/// been skipped.
#[cfg(test)]
pub fn would_skip() -> bool {
    STATE.with(|s| s.would_skip.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders frames until they are skipped; returns the ticks reached.
    fn settle(mut now: u32) -> u32 {
        for _ in 0..STATIC_FRAMES + 2 {
            if should_render_in(Mode::Skip, now, false) {
                rendered(now, false);
            }
            now = now.wrapping_add(16);
        }
        now
    }

    #[test]
    fn modes_parse_like_the_documentation() {
        assert_eq!(Mode::parse(None), Mode::Skip);
        assert_eq!(Mode::parse(Some("1")), Mode::Skip);
        assert_eq!(Mode::parse(Some("0")), Mode::Off);
        assert_eq!(Mode::parse(Some("off")), Mode::Off);
        assert_eq!(Mode::parse(Some("verify")), Mode::Verify);
    }

    #[test]
    fn static_frames_are_skipped_after_a_run_of_unchanged_ones() {
        reset();
        // the first frames render (nothing rendered yet, then too few
        // unchanged in a row)
        let mut now = 1000;
        for i in 0..STATIC_FRAMES {
            assert!(should_render_in(Mode::Skip, now, false), "frame {i}");
            rendered(now, i == 0);
            now += 16;
        }
        // one more unchanged frame was needed after the changed first one
        assert!(should_render_in(Mode::Skip, now, false));
        rendered(now, false);
        now += 16;
        assert!(!should_render_in(Mode::Skip, now, false));
        assert!(would_skip());
        // the other modes render it
        assert!(should_render_in(Mode::Off, now, false));
        assert!(should_render_in(Mode::Verify, now, false));
    }

    #[test]
    fn a_request_renders_the_next_frame_only() {
        reset();
        let now = settle(1000);
        request();
        assert!(is_requested());
        assert!(should_render_in(Mode::Skip, now, false));
        rendered(now, false);
        assert!(!should_render_in(Mode::Skip, now + 16, false));
    }

    #[test]
    fn a_frame_that_changes_the_screen_keeps_the_next_ones() {
        reset();
        let now = settle(1000);
        request();
        assert!(should_render_in(Mode::Skip, now, false));
        rendered(now, true);
        // an animation: every frame for STATIC_FRAMES unchanged ones
        for i in 1..=STATIC_FRAMES {
            let t = now + 16 * i;
            assert!(should_render_in(Mode::Skip, t, false), "frame {i}");
            rendered(t, false);
        }
        assert!(!should_render_in(
            Mode::Skip,
            now + 16 * (STATIC_FRAMES + 1),
            false
        ));
    }

    #[test]
    fn a_frame_is_rendered_at_least_every_safety_period() {
        reset();
        let now = settle(1000);
        // (the last rendered frame was three frames ago)
        let last = now - 16 * 3;
        assert!(!should_render_in(Mode::Skip, last + SAFETY_MS - 1, false));
        assert!(should_render_in(Mode::Skip, last + SAFETY_MS, false));
        // across the wrap of the ticks too
        reset();
        let now = settle(u32::MAX - 100);
        assert!(!should_render_in(Mode::Skip, now, false));
        assert!(should_render_in(
            Mode::Skip,
            now.wrapping_add(SAFETY_MS),
            false
        ));
    }

    #[test]
    fn another_thread_can_ask_for_a_frame() {
        reset();
        let now = settle(1000);
        std::thread::spawn(wake).join().unwrap();
        // (other tests may wake too: only a wake is checked, not its
        // absence)
        let woken = take_woken();
        assert!(woken);
        assert!(should_render_in(Mode::Skip, now, woken));
        rendered(now, false);
        assert!(!should_render_in(Mode::Skip, now + 16, false));
    }

    #[test]
    fn reset_renders_again() {
        reset();
        let now = settle(1000);
        reset();
        assert!(should_render_in(Mode::Skip, now, false));
    }
}
