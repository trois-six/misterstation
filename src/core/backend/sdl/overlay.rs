//! The window Batocera's control center shows in over a game (not in ES;
//! `app::control_center::process`): above the others, without a border,
//! hidden and shown again, its background transparent when the desktop
//! can (Wayland).

use std::cell::RefCell;

use sdl2::hint;
use sdl2::sys::SDL_WindowFlags;
use sdl2::video::{FullscreenType, Window, WindowPos};
use sdl2::{Sdl, VideoSubsystem};

use super::super::VideoConfig;
use super::Rect;

/// `SDL_WINDOWPOS_CENTERED_MASK`.
const WINDOWPOS_CENTERED_MASK: i32 = 0x2FFF_0000;

/// What the window is, in [`VideoConfig::overlay`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overlay {
    /// The whole screen, transparent where nothing is drawn (OpenGL
    /// only), else a window of the size asked at the top of the screen.
    pub transparent: bool,
    /// SDL's index of the screen.
    pub screen: i32,
    /// The screen's place on the desktop.
    pub bounds: Rect,
}

/// The screens of the desktop. Keeps SDL's video open while it lives.
pub struct Screens {
    video: VideoSubsystem,
    // (after `video`: dropped last)
    _sdl: Sdl,
}

impl Screens {
    /// `SDL_InitSubSystem(SDL_INIT_VIDEO)`.
    pub fn open() -> Result<Self, String> {
        let sdl = sdl2::init()?;
        let video = sdl.video()?;
        Ok(Self { video, _sdl: sdl })
    }

    #[must_use]
    pub fn is_wayland(&self) -> bool {
        self.video.current_video_driver() == "wayland"
    }

    /// The screens' names (empty when SDL knows none).
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let count = self.video.num_video_displays().unwrap_or(0);
        (0..count)
            .map(|i| self.video.display_name(i).unwrap_or_default())
            .collect()
    }

    /// `SDL_GetDisplayBounds`.
    #[must_use]
    pub fn bounds(&self, screen: i32) -> Option<Rect> {
        let r = self.video.display_bounds(screen).ok()?;
        let (w, h) = (i32::try_from(r.width()), i32::try_from(r.height()));
        Some(Rect::new(r.x(), r.y(), w.ok()?, h.ok()?))
    }
}

/// The window of the last display opened with an [`Overlay`].
pub struct OverlayWindow {
    window: Window,
    overlay: Overlay,
}

thread_local! {
    static OPENED: RefCell<Option<OverlayWindow>> = const { RefCell::new(None) };
}

/// The window opened by [`super::create`] for [`VideoConfig::overlay`].
#[must_use]
pub fn take_window() -> Option<OverlayWindow> {
    OPENED.with_borrow_mut(Option::take)
}

/// Keeps `window` for [`take_window`].
pub(super) fn opened(config: &VideoConfig, window: &Window) {
    if let Some(overlay) = config.overlay {
        let window = Window::from_ref(window.context());
        OPENED.set(Some(OverlayWindow { window, overlay }));
    }
}

/// The flags of the window, `api` those of the renderer; made hidden.
pub(super) fn window_flags(api: u32) -> u32 {
    [
        SDL_WindowFlags::SDL_WINDOW_HIDDEN,
        SDL_WindowFlags::SDL_WINDOW_BORDERLESS,
        SDL_WindowFlags::SDL_WINDOW_ALWAYS_ON_TOP,
        SDL_WindowFlags::SDL_WINDOW_SKIP_TASKBAR,
    ]
    .into_iter()
    .fold(api, |flags, flag| flags | flag as u32)
}

/// Where the window is made, `width` pixels wide.
pub(super) fn position(overlay: &Overlay, width: i32) -> (i32, i32) {
    if overlay.transparent {
        let any = super::WINDOWPOS_UNDEFINED_MASK | overlay.screen;
        return (any, any);
    }
    let b = overlay.bounds;
    (b.x + (b.w - width) / 2, b.y)
}

/// What a transparent window needs before it is made.
pub(super) fn prepare(overlay: &Overlay, video: &VideoSubsystem) {
    if overlay.transparent {
        // (else SDL gives EGL an opaque surface)
        hint::set("SDL_VIDEO_EGL_ALLOW_TRANSPARENCY", "1");
        video.gl_attr().set_alpha_size(8);
    }
}

impl OverlayWindow {
    pub fn show(&mut self) {
        self.window.show();
        if self.overlay.transparent {
            let at = WindowPos::Positioned(WINDOWPOS_CENTERED_MASK | self.overlay.screen);
            self.window.set_position(at, at);
            if let Err(e) = self.window.set_fullscreen(FullscreenType::Desktop) {
                log::warn!("ControlCenter: not the whole screen: {e}");
            }
        }
    }

    pub fn hide(&mut self) {
        self.window.hide();
    }

    /// Shows the window again, above one opened since.
    pub fn raise(&mut self) {
        self.hide();
        self.show();
        self.window.raise();
    }

    #[must_use]
    pub fn has_focus(&self) -> bool {
        self.window.has_input_focus()
    }

    /// Its size in pixels.
    #[must_use]
    pub fn size(&self) -> (i32, i32) {
        let (w, h) = self.window.size();
        (
            i32::try_from(w).unwrap_or(i32::MAX),
            i32::try_from(h).unwrap_or(i32::MAX),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_above_the_others_and_starts_hidden() {
        let flags = window_flags(SDL_WindowFlags::SDL_WINDOW_OPENGL as u32);
        // SDL_WINDOW_OPENGL | HIDDEN | BORDERLESS | ALWAYS_ON_TOP | SKIP_TASKBAR
        assert_eq!(flags, 0x2 | 0x8 | 0x10 | 0x8000 | 0x1_0000);
    }

    #[test]
    fn a_card_is_at_the_top_of_its_screen() {
        let mut overlay = Overlay {
            transparent: false,
            screen: 1,
            bounds: Rect::new(1920, 100, 1280, 720),
        };
        assert_eq!(position(&overlay, 960), (1920 + 160, 100));
        overlay.transparent = true;
        assert_eq!(position(&overlay, 1280), (0x1FFF_0001, 0x1FFF_0001));
    }
}
