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
//! * [`NullPlayer`]: builds with no video backend; nothing is played and
//!   the component shows its snapshot in place of the video, where the
//!   theme shows one without a video or during a start delay
//!   ([`VideoBase::snapshot_without_player`]).

#[cfg(feature = "ffmpeg")]
pub mod audio_out;
#[cfg(feature = "ffmpeg")]
pub mod decoder;
#[cfg(feature = "ffmpeg")]
pub mod ffmpeg;
#[cfg(feature = "ffmpeg")]
pub(crate) mod ffmpeg_sys;
#[cfg(any(feature = "ffmpeg", test))]
pub mod pacing;
#[cfg(any(feature = "ffmpeg", test))]
pub mod subtitles;

use std::cell::{Cell, RefCell};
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

/// Batocera's `new VideoVlcComponent(window)` of
/// `ThemeData::createExtraComponent`: the player of a `video` theme extra
/// or themed child (`batocera` themes). Nothing is opened until the
/// component shows with a video. omxplayer builds take the default player
/// too (Batocera has no omxplayer).
pub fn create_extra_video_component() -> VideoComponent {
    #[cfg(feature = "vlc")]
    {
        use crate::core::components::video_vlc_component::VideoVlcComponent;
        VideoVlcComponent::new_extra()
    }
    #[cfg(all(not(feature = "vlc"), feature = "ffmpeg"))]
    {
        ffmpeg::VideoFfmpegComponent::new_extra()
    }
    #[cfg(not(any(feature = "vlc", feature = "ffmpeg")))]
    {
        VideoComponent::new_extra(Box::new(NullPlayer))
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

thread_local! {
    /// What [`notify_playing`] calls.
    static PLAYING_LISTENER: Cell<Option<fn(bool)>> = const { Cell::new(None) };
}

/// Registers what is told when a video with sound starts or stops playing
/// (Batocera's `AudioManager::setVideoPlaying`, which lowers the music):
/// the audio manager registers it; nothing is called before.
pub fn set_playing_listener(listener: Option<fn(bool)>) {
    PLAYING_LISTENER.with(|l| l.set(listener));
}

/// Batocera's `AudioManager::setVideoPlaying(playing)`, called by the
/// players: `true` when a video with an audible sound track starts or
/// resumes, `false` when a video stops or pauses.
#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
pub(crate) fn notify_playing(playing: bool) {
    if let Some(listener) = PLAYING_LISTENER.with(Cell::get) {
        listener(playing);
    }
}

/// Batocera's `ImageIO::adjustPictureSize(imageSize, maxSize,
/// externSize)`: the size of a `image`-sized picture fitting in `max`
/// (aspect ratio kept), or, with `extern_size`, covering it
/// (`getPictureMinSize`).
pub fn adjust_picture_size(image: (i32, i32), max: (i32, i32), extern_size: bool) -> (i32, i32) {
    if extern_size {
        // getPictureMinSize
        if image.0 == 0 || image.1 == 0 {
            return image;
        }
        let (iw, ih) = (image.0 as f32, image.1 as f32);
        let (mw, mh) = (max.0 as f32, max.1 as f32);
        let (mut cx, mut cy) = (mw, mh);
        let x_coef = mw / iw;
        let y_coef = mh / ih;
        if iw * y_coef < mw {
            cy = ih * x_coef;
        } else {
            cx = iw * y_coef;
        }
        return (cx as i32, cy as i32);
    }

    let (mut cx, mut cy) = image;
    if cx == 0 || cy == 0 {
        return image;
    }
    let (max_x, max_y) = max;
    let x_coef = f64::from(max_x) / f64::from(cx);
    let y_coef = f64::from(max_y) / f64::from(cy);
    let coef = x_coef.max(y_coef);
    cy = (f64::from(cy) * coef) as i32;
    cx = (f64::from(cx) * coef) as i32;

    if cx > max_x {
        cy = (f64::from(cy) * f64::from(max_x) / f64::from(cx)) as i32;
        cx = max_x;
    }
    if cy > max_y {
        cx = (f64::from(cx) * f64::from(max_y) / f64::from(cy)) as i32;
        cy = max_y;
    }
    (cx, cy)
}

/// Batocera's `OptimizeVideo` (`onMediaParsed`): the size a `width` x
/// `height` video is decoded at, never above the screen nor, when it is
/// smaller, the component's target size. `None` when the setting is off
/// or the video is already small enough.
#[cfg_attr(not(feature = "vlc"), allow(dead_code))]
pub(crate) fn optimized_video_size(
    width: u32,
    height: u32,
    target: Vec2,
    target_is_min: bool,
    screen: (i32, i32),
) -> Option<(u32, u32)> {
    if width <= 1 || height == 0 || !crate::core::settings::get_bool("OptimizeVideo") {
        return None;
    }
    // Avoid videos bigger than resolution
    let mut max = Vec2::new(screen.0 as f32, screen.1 as f32);
    if target.x > 0.0 && target.y > 0.0 && (target.x < max.x || target.y < max.y) {
        max = target;
    }
    // If video is bigger than display, ask for a smaller image
    let (w, h) = adjust_picture_size(
        (width as i32, height as i32),
        (max.x as i32, max.y as i32),
        target_is_min,
    );
    if w > 0 && h > 0 && ((w as u32) < width || (h as u32) < height) {
        Some((w as u32, h as u32))
    } else {
        None
    }
}

/// The longest side Batocera's `linearSmooth` magnifies a video's pictures
/// to: 4096 pixels (64 MiB of RGBA), above a 4K screen covered by any
/// picture of a usual aspect ratio.
///
/// Batocera bug fixed: Batocera converts the pictures at the drawn size
/// whatever it is, and a theme's `<size>` (or a `minSize` covering a tall
/// box) asks for gigabytes: an abort, or on 32-bit builds a size in bytes
/// that wraps to a small buffer the scaler writes past. Larger pictures
/// are converted at this size and magnified by the renderer.
#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
pub(crate) const MAX_SMOOTH_SIDE: u32 = 4096;

/// `size` scaled down (aspect kept) so that neither side exceeds
/// [`MAX_SMOOTH_SIDE`]; sides that are not finite become that limit.
#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
pub(crate) fn limit_smooth_size(size: Vec2) -> Vec2 {
    let max = MAX_SMOOTH_SIDE as f32;
    let largest = size.x.max(size.y);
    if largest > max && largest.is_finite() {
        let scale = max / largest;
        Vec2::new(size.x * scale, size.y * scale)
    } else {
        Vec2::new(size.x.min(max), size.y.min(max))
    }
}

/// The bytes of a `width` x `height` RGBA picture; `None` when they don't
/// fit in memory's address space (32-bit targets).
#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
pub(crate) fn rgba_bytes(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

/// Batocera's `linearSmooth` (the video texture magnified with
/// `GL_LINEAR`) for the libVLC player: the size a `width` x `height` video
/// is asked at, the size it is drawn at when that is larger (libVLC's
/// scaler interpolates while it converts the pictures; the renderer would
/// magnify them with ES's nearest filter). The aspect ratio is kept, so the
/// drawn size doesn't change. `None` when the video isn't magnified or its
/// box is unknown.
#[cfg_attr(not(feature = "vlc"), allow(dead_code))]
pub(crate) fn smooth_video_size(
    width: u32,
    height: u32,
    target: Vec2,
    target_is_max: bool,
    target_is_min: bool,
) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let video = Vec2::new(width as f32, height as f32);
    let drawn = if target_is_min {
        // the whole picture covers the box
        if target.x <= 0.0 || target.y <= 0.0 {
            return None;
        }
        let scale = (target.x / video.x).max(target.y / video.y);
        Vec2::new(video.x * scale, video.y * scale)
    } else {
        crate::core::components::video_vlc_component::resized(video, target, target_is_max)
    };
    let drawn = limit_smooth_size(drawn);
    let (w, h) = (
        crate::core::math::round(drawn.x),
        crate::core::math::round(drawn.y),
    );
    (w >= 1.0 && h >= 1.0 && (w > video.x || h > video.y)).then_some((w as u32, h as u32))
}

/// The player of builds without a video backend: plays nothing
/// ([`VideoPlayer::plays_videos`]), so the component never starts a video
/// (no start delay, no frame requested) and draws its snapshot in place
/// of the video ([`VideoBase::snapshot_without_player`]).
pub struct NullPlayer;

#[cfg(test)]
thread_local! {
    /// See [`NullPlayerStarts`].
    static NULL_PLAYER_STARTS: Cell<bool> = const { Cell::new(false) };
}

/// Test builds: while held, the [`NullPlayer`]s created on this thread
/// start their videos like a player whose media never opens (the path
/// taken, nothing decoded), so the tests of the views' and theme
/// extras' playback logic run the same in builds without a backend.
#[cfg(test)]
pub(crate) struct NullPlayerStarts;

#[cfg(test)]
impl NullPlayerStarts {
    pub(crate) fn new() -> Self {
        NULL_PLAYER_STARTS.with(|s| s.set(true));
        Self
    }
}

#[cfg(test)]
impl Drop for NullPlayerStarts {
    fn drop(&mut self) {
        NULL_PLAYER_STARTS.with(|s| s.set(false));
    }
}

/// Whether a [`NullPlayerStarts`] is held on this thread.
#[cfg(test)]
fn null_player_starts() -> bool {
    NULL_PLAYER_STARTS.with(Cell::get)
}

/// Never outside tests.
#[cfg(not(test))]
fn null_player_starts() -> bool {
    false
}

impl VideoPlayer for NullPlayer {
    fn plays_videos(&self) -> bool {
        null_player_starts()
    }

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
        // `manage_state` starts nothing without a player (only reached
        // in tests, see `NullPlayerStarts`)
        if !v.is_playing && !v.video_path.is_empty() {
            v.video_width = 0;
            v.video_height = 0;
            v.playing_video_path = v.video_path.clone();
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
    fn picture_sizes_follow_batocera() {
        // fit (aspect kept), or cover with `extern_size`
        assert_eq!(
            adjust_picture_size((640, 480), (320, 320), false),
            (320, 240)
        );
        assert_eq!(
            adjust_picture_size((640, 480), (1280, 720), false),
            (960, 720)
        );
        assert_eq!(
            adjust_picture_size((640, 480), (320, 320), true),
            (426, 320)
        );
        assert_eq!(adjust_picture_size((0, 480), (320, 320), false), (0, 480));
    }

    #[test]
    fn optimize_video_never_decodes_above_the_screen_or_the_view() {
        let _env = TestEnv::new();
        settings_guard(true, || {
            let screen = (1280, 720);
            // a 1080p video on a 720p screen
            assert_eq!(
                optimized_video_size(1920, 1080, Vec2::ZERO, false, screen),
                Some((1280, 720))
            );
            // drawn smaller than the screen: that size
            assert_eq!(
                optimized_video_size(640, 480, Vec2::new(320.0, 240.0), false, screen),
                Some((320, 240))
            );
            // already small enough
            assert_eq!(
                optimized_video_size(320, 240, Vec2::new(640.0, 480.0), false, screen),
                None
            );
        });
        settings_guard(false, || {
            assert_eq!(
                optimized_video_size(1920, 1080, Vec2::ZERO, false, (1280, 720)),
                None
            );
        });
    }

    #[test]
    fn linear_smooth_asks_libvlc_for_the_magnified_size() {
        // fitted in a larger box: the drawn size, aspect kept
        assert_eq!(
            smooth_video_size(320, 240, Vec2::new(1280.0, 720.0), true, false),
            Some((960, 720))
        );
        // stretched
        assert_eq!(
            smooth_video_size(320, 240, Vec2::new(640.0, 360.0), false, false),
            Some((640, 360))
        );
        // covering the box (`minSize`): the whole picture's size
        assert_eq!(
            smooth_video_size(320, 240, Vec2::new(1280.0, 720.0), false, true),
            Some((1280, 960))
        );
        // drawn smaller, or no box: the video's size
        assert_eq!(
            smooth_video_size(640, 480, Vec2::new(320.0, 240.0), true, false),
            None
        );
        assert_eq!(smooth_video_size(640, 480, Vec2::ZERO, false, false), None);
        assert_eq!(smooth_video_size(640, 480, Vec2::ZERO, false, true), None);
    }

    #[test]
    fn linear_smooth_sizes_are_bounded() {
        // a 65536x65536 box (a 32-bit size in bytes of 0): the limit, aspect kept
        assert_eq!(
            smooth_video_size(320, 240, Vec2::new(65536.0, 65536.0), false, false),
            Some((4096, 4096))
        );
        assert_eq!(
            smooth_video_size(320, 240, Vec2::new(65536.0, 65536.0), true, false),
            Some((4096, 3072))
        );
        // covering a tall box
        assert_eq!(
            smooth_video_size(320, 240, Vec2::new(1920.0, 100_000.0), false, true),
            Some((4096, 3072))
        );
        // sizes that are not numbers
        assert_eq!(
            smooth_video_size(320, 240, Vec2::new(f32::INFINITY, 240.0), false, false),
            Some((4096, 240))
        );
        assert_eq!(
            limit_smooth_size(Vec2::new(f32::NAN, f32::NAN)),
            Vec2::new(4096.0, 4096.0)
        );
        // real sizes are kept
        assert_eq!(
            limit_smooth_size(Vec2::new(3840.0, 2880.0)),
            Vec2::new(3840.0, 2880.0)
        );
        assert_eq!(rgba_bytes(4096, 4096), Some(64 << 20));
        assert_eq!(rgba_bytes(u32::MAX, u32::MAX), None);
    }

    fn settings_guard(optimize: bool, f: impl FnOnce()) {
        crate::core::settings::set_bool("OptimizeVideo", optimize);
        f();
        crate::core::settings::set_bool("OptimizeVideo", true);
    }

    thread_local! {
        static PLAYING: Cell<Option<bool>> = const { Cell::new(None) };
    }

    #[test]
    fn the_playing_listener_is_told_when_registered() {
        notify_playing(true);
        set_playing_listener(Some(|p| PLAYING.with(|c| c.set(Some(p)))));
        notify_playing(true);
        assert_eq!(PLAYING.with(Cell::get), Some(true));
        notify_playing(false);
        assert_eq!(PLAYING.with(Cell::get), Some(false));
        set_playing_listener(None);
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

    /// A component on the [`NullPlayer`] showing a red 32x32 snapshot,
    /// and the recorder of what it draws.
    fn null_with_snapshot(
        dir: &std::path::Path,
    ) -> (VideoComponent, crate::core::components::test_util::Recorder) {
        let rec = crate::core::components::test_util::Recorder::install(64, 64);
        let png = dir.join("snap.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .save(&png)
            .unwrap();
        let mut c = VideoComponent::new(Box::new(NullPlayer));
        c.set_resize(32.0, 32.0);
        c.set_image(png.to_str().unwrap());
        (c, rec)
    }

    #[test]
    fn without_a_player_the_snapshot_stands_in_for_the_video() {
        let _env = TestEnv::new();
        let dir = tempfile::tempdir().unwrap();
        let (mut c, rec) = null_with_snapshot(dir.path());
        assert!(!c.plays_videos());
        // carbon's `md_video`: showSnapshotNoVideo, no delayed snapshot
        c.v.config.show_snapshot_no_video = true;
        c.v.config.start_delay = 200;
        c.set_video("/roms/snap.mp4");
        c.on_show();
        crate::core::frame_elision::clear_request();
        // it fades in like the snapshot of a game without a video
        c.update(100);
        assert_eq!(c.video().fade_in(), 0.5);
        c.render(&Transform::IDENTITY);
        let frame = rec.frame();
        assert_eq!(frame.len(), 1);
        assert_eq!(frame[0].verts[0].col & 0xFF, 0x7F);
        c.update(100);
        c.render(&Transform::IDENTITY);
        assert_eq!(rec.frame()[0].verts[0].col & 0xFF, 0xFF);
        // no start delay, no playback, no frame asked for: it stays
        assert!(!c.video().is_start_delayed() && !c.is_playing());
        assert!(c.video().playing_video_path.is_empty());
        assert!(!crate::core::frame_elision::is_requested());
        c.update(10_000);
        c.render(&Transform::IDENTITY);
        assert_eq!(rec.frame().len(), 1);
    }

    #[test]
    fn without_a_player_the_snapshot_follows_the_theme() {
        let _env = TestEnv::new();
        let dir = tempfile::tempdir().unwrap();
        let (mut c, rec) = null_with_snapshot(dir.path());
        c.set_video("/roms/snap.mp4");
        c.on_show();
        c.update(1000);
        // no snapshot configured: nothing, as for a game without a video
        c.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
        // a snapshot during the start delay: the delay never ends
        c.v.config.show_snapshot_delay = true;
        c.v.config.start_delay = 1000;
        c.render(&Transform::IDENTITY);
        assert_eq!(rec.frame().len(), 1);
        // ... but there is no delay to show it in without a `delay`
        c.v.config.start_delay = 0;
        c.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
        // without a video path, ES's conditions apply: only
        // showSnapshotNoVideo shows it
        c.v.config.start_delay = 1000;
        c.set_video("");
        c.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
        c.v.config.show_snapshot_no_video = true;
        c.render(&Transform::IDENTITY);
        assert_eq!(rec.frame().len(), 1);
    }

    #[test]
    fn without_a_player_a_batocera_snapshot_shows_at_once() {
        let _env = TestEnv::new();
        let dir = tempfile::tempdir().unwrap();
        let (mut c, rec) = null_with_snapshot(dir.path());
        c.v.batocera = true;
        c.v.config.show_snapshot_no_video = true;
        c.set_video("/roms/snap.mp4");
        c.on_show();
        c.update(16);
        // Batocera's snapshot is opaque until a video fades in over it
        c.render(&Transform::IDENTITY);
        let frame = rec.frame();
        assert_eq!(frame.len(), 1);
        assert_eq!(frame[0].verts[0].col & 0xFF, 0xFF);
    }
}
