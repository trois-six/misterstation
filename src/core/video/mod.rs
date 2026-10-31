//! Video playback (not an ES file): the player selection ES does with
//! `#ifdef _OMX_` at each creation site, and MiSTerStation's FFmpeg
//! software player.
//!
//! Players, all behind [`VideoComponent`]:
//!
//! * `VideoVlcComponent` (feature `vlc`): ES's libVLC player, the
//!   EmulationStation-replacement path on PCs;
//! * `VideoPlayerComponent` (feature `omxplayer`): ES's omxplayer
//!   subprocess for legacy Raspberry Pi systems, used when the
//!   `VideoOmxPlayer` / `ScreenSaverOmxPlayer` setting asks for it;
//! * [`ffmpeg::VideoFfmpegComponent`] (feature `ffmpeg`): decodes with
//!   libavformat/libavcodec on a background thread and scales with
//!   libswscale straight to the on-screen size; the player of builds
//!   without libVLC, MiSTer (DE10-Nano) included. It reproduces the VLC
//!   component's behavior as seen by `VideoComponent`;
//! * [`NullPlayer`]: builds with no video backend; it behaves like a VLC
//!   component whose media never has a video track (only the snapshot
//!   configured by the theme is shown).

#[cfg(feature = "ffmpeg")]
pub mod audio_out;
#[cfg(feature = "ffmpeg")]
pub mod decoder;
#[cfg(feature = "ffmpeg")]
pub mod ffmpeg;
#[cfg(feature = "ffmpeg")]
mod ffmpeg_sys;
#[cfg(any(feature = "ffmpeg", test))]
pub mod pacing;
#[cfg(any(feature = "ffmpeg", test))]
pub mod subtitles;

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::components::video_component::{VideoBase, VideoComponent, VideoPlayer};
use crate::core::gui_component::{self, GuiComponent};
use crate::core::math::{Transform, Vec2};

/// Where a video component is created: ES picks the player from a
/// different setting, and gives it a different subtitle path, in each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoUse {
    /// `VideoGameListView` / `GridGameListView` (`VideoOmxPlayer`).
    GameList,
    /// `SystemScreenSaver::setVideoScreensaver` (`ScreenSaverOmxPlayer`).
    ScreenSaver,
}

/// Creates the video component of a view or of the screensaver, like ES's
///
/// ```c++
/// #ifdef _OMX_
/// if (Settings::getInstance()->getBool("VideoOmxPlayer"))
///     mVideo = new VideoPlayerComponent(window, "");
/// else
///     mVideo = new VideoVlcComponent(window, getTitlePath());
/// #else
/// mVideo = new VideoVlcComponent(window, getTitlePath());
/// #endif
/// ```
///
/// (`ScreenSaverOmxPlayer` and `VideoPlayerComponent(window,
/// getTitlePath())` for the screensaver). Without libVLC the FFmpeg player
/// takes the VLC component's place, and without either a [`NullPlayer`].
///
/// `VideoGameListView` also removes the subtitle file first under
/// `_OMX_`; that stays in the view.
pub fn create_video_component(usage: VideoUse) -> Rc<RefCell<VideoComponent>> {
    #[cfg(feature = "omxplayer")]
    {
        use crate::core::components::video_component::get_title_path;
        use crate::core::components::video_player_component::VideoPlayerComponent;
        use crate::core::settings;
        let (setting, subtitles) = match usage {
            VideoUse::GameList => ("VideoOmxPlayer", String::new()),
            VideoUse::ScreenSaver => ("ScreenSaverOmxPlayer", get_title_path()),
        };
        if settings::get_bool(setting) {
            return gui_component::make(VideoPlayerComponent::new_component(&subtitles));
        }
    }
    let _ = usage;
    gui_component::make(new_default_player())
}

/// `new VideoVlcComponent(window, getTitlePath())`, or its replacement.
fn new_default_player() -> VideoComponent {
    #[cfg(feature = "vlc")]
    {
        use crate::core::components::video_component::get_title_path;
        use crate::core::components::video_vlc_component::VideoVlcComponent;
        VideoVlcComponent::new_component(&get_title_path())
    }
    #[cfg(all(not(feature = "vlc"), feature = "ffmpeg"))]
    {
        use crate::core::components::video_component::get_title_path;
        ffmpeg::VideoFfmpegComponent::new_component(&get_title_path())
    }
    #[cfg(not(any(feature = "vlc", feature = "ffmpeg")))]
    {
        VideoComponent::new(Box::new(NullPlayer))
    }
}

/// `VideoVlcComponent::deinit()` (called by ES's `main` after
/// `window.deinit()`): waits for the players' background work and releases
/// the shared backend state. Call it once every video component is gone.
pub fn deinit() {
    #[cfg(feature = "vlc")]
    crate::core::components::video_vlc_component::VideoVlcComponent::deinit();
    #[cfg(feature = "ffmpeg")]
    decoder::deinit();
}

/// The player of builds without a video backend: never finds a video
/// track, like a VLC component given a file it cannot parse.
pub struct NullPlayer;

impl VideoPlayer for NullPlayer {
    fn render(&mut self, v: &mut VideoBase, parent_trans: &Transform) {
        if !v.is_visible() {
            return;
        }
        v.render(self, parent_trans);
        v.render_snapshot(parent_trans);
    }

    fn set_resize(&mut self, v: &mut VideoBase, width: f32, height: f32) {
        v.target_size = Vec2::new(width, height);
        v.target_is_max = false;
        v.static_image.set_resize(width, height);
    }

    fn set_max_size(&mut self, v: &mut VideoBase, width: f32, height: f32) {
        v.target_size = Vec2::new(width, height);
        v.target_is_max = true;
        v.static_image.set_max_size(width, height);
    }

    fn start_video(&mut self, v: &mut VideoBase) {
        if !v.is_playing {
            v.video_width = 0;
            v.video_height = 0;
            if !v.video_path.is_empty() {
                v.playing_video_path = v.video_path.clone();
            }
        }
    }

    fn stop_video(&mut self, v: &mut VideoBase) {
        v.is_playing = false;
        v.start_delayed = false;
        v.playing_video_path.clear();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::video_component::tests::TestEnv;

    #[test]
    fn factory_returns_a_working_component() {
        let _env = TestEnv::new();
        let c = create_video_component(VideoUse::GameList);
        let mut c = c.borrow_mut();
        assert!(c.set_video("/nonexistent/video.mp4"));
        c.set_resize(100.0, 0.0);
        c.on_show();
        c.update(16);
        c.on_hide();
        assert!(!c.is_playing());
        let s = create_video_component(VideoUse::ScreenSaver);
        s.borrow_mut().set_screensaver_mode(true);
    }

    #[test]
    fn null_player_never_plays() {
        let _env = TestEnv::new();
        let mut c = VideoComponent::new(Box::new(NullPlayer));
        c.set_video("/a.mp4");
        c.on_show();
        assert!(!c.is_playing());
        // the start is not retried until the path changes or the
        // component is hidden
        c.update(16);
        assert!(!c.is_playing());
        c.render(&Transform::IDENTITY);
        c.on_hide();
        c.on_show();
        assert!(!c.is_playing());
    }
}
