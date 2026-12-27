//! Port of `es-core/src/components/VideoComponent.{h,cpp}`.
//!
//! ES's `VideoComponent` is an abstract class: the concrete players
//! (`VideoVlcComponent`, `VideoPlayerComponent`, and MiSTerStation's FFmpeg
//! backend) derive from it and override `render`, `setResize`,
//! `setMaxSize`, `startVideo`, `stopVideo` and `handleLooping`. Here:
//!
//! * [`VideoBase`] holds ES's data members (the `protected` ones are
//!   `pub(crate)` so the players can use them) and the non-virtual code;
//! * [`VideoPlayer`] is the set of virtual functions a player overrides;
//!   each gets the [`VideoBase`] it belongs to, and calls back into it the
//!   way ES calls `VideoComponent::render(parentTrans)`;
//! * [`VideoComponent`] pairs the two and is the `GuiComponent` the views
//!   and the screensaver hold.
//!
//! Which player a view gets is decided by
//! [`crate::core::video::create_video_component`], the equivalent of the
//! `#ifdef _OMX_` blocks at ES's creation sites.

use std::cell::Cell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use crate::core::components::image_component::{ImageComponent, outset_of};
use crate::core::components::theme_ext::{self, ThemeExt};
use crate::core::components::video_vlc_component::video_vertices;
use crate::core::gui_component::{GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::help_prompt::HelpPrompt;
use crate::core::math::{Transform, Vec2, Vec4};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::renderer::Vertex;
use crate::core::renderer::effects::{ImageEffects, ImageTint, PictureEffects};
use crate::core::settings;
use crate::core::theme_data::{ThemeData, ThemeElement, theme_flags};
use crate::core::utils::file_system_util;
use crate::core::window;

mod batocera;
pub mod picture_shader;

pub use batocera::{M3uVideoPlaylist, VideoPlaylist, register_theme_extra};
use picture_shader::PictureShader;

pub const FADE_TIME_MS: u32 = 200;

/// Batocera's `FADE_TIME_MS`: a delayed video of a `batocera` theme fades
/// in over its snapshot (its opacity, cubic) in this time.
pub const BATOCERA_FADE_TIME_MS: u32 = 400;

/// Batocera's playlists skip the fade-in most videos begin with
/// (`:start-time=0.7`, "most videos have a fader").
pub const PLAYLIST_START_US: i64 = 700_000;

/// What the selected storyboard of a `batocera` video animates, read when
/// it is drawn (Batocera's `hasStoryBoard()`,
/// `currentStoryBoardHasProperty`, `isStoryBoardRunning()`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StoryboardState {
    /// A storyboard is selected.
    pub has: bool,
    /// It animates `scale`.
    pub has_scale: bool,
    /// It runs and animates `opacity`: the fade-in is not applied.
    pub opacity_running: bool,
    /// It runs and animates `scale`: the start effect is not applied.
    pub scale_running: bool,
}

thread_local! {
    /// Test hook replacing `SDL_GetTicks` on this thread.
    static TICKS_OVERRIDE: Cell<Option<u32>> = const { Cell::new(None) };
}

/// `SDL_GetTicks`: milliseconds since the first call.
pub(crate) fn get_ticks() -> u32 {
    if let Some(t) = TICKS_OVERRIDE.with(Cell::get) {
        return t;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u32
}

/// Freezes [`get_ticks`] at `ticks` on this thread (`None` restores the
/// clock). For tests of time-dependent component code.
#[cfg(test)]
pub(crate) fn set_test_ticks(ticks: Option<u32>) {
    TICKS_OVERRIDE.with(|t| t.set(ticks));
}

/// `getTitlePath`.
pub fn get_title_path() -> String {
    let title_folder = get_title_folder();
    title_folder + "last_title.srt"
}

/// `getTitleFolder`.
pub fn get_title_folder() -> String {
    crate::core::paths::user_es() + "/tmp/"
}

/// `writeSubtitle`: writes the SubRip file the players show over a
/// screensaver video (game name, then the system name in italics).
pub fn write_subtitle(game_name: &str, system_name: &str, always: bool) {
    let end = settings::get_int("ScreenSaverSwapVideoTimeout") / (1000);
    let mut s = String::new();
    if always {
        let _ = write!(s, "1\n00:00:01,000 --> 00:00:{end},000\n");
    } else {
        s.push_str("1\n00:00:01,000 --> 00:00:08,000\n");
    }
    let _ = writeln!(s, "{game_name}");
    let _ = write!(s, "<i>{system_name}</i>\n\n");

    if !always && end > 12 {
        let _ = writeln!(
            s,
            "2\n00:00:{},000 --> 00:00:{end},000\n{game_name}\n<i>{system_name}</i>",
            end - 4
        );
    }

    // ES bug fixed: ES writes through `fopen` without checking it, and
    // crashes when the file cannot be created; the error is logged instead.
    if let Err(e) = std::fs::write(get_title_path(), s) {
        log::error!("writeSubtitle: {}: {e}", get_title_path());
    }
}

/// `remove(getTitlePath().c_str())`.
pub(crate) fn remove_title_path() {
    let _ = std::fs::remove_file(get_title_path());
}

/// `VideoComponent::Configuration`: groups together the configuration of
/// the video component.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Configuration {
    pub start_delay: u32,
    pub show_snapshot_no_video: bool,
    pub show_snapshot_delay: bool,
    pub default_video_path: String,
    /// Batocera's `snapshotSource`: the game media the view shows as the
    /// snapshot (read by the views).
    pub snapshot_source: SnapshotSource,
}

/// Batocera's `VideoVlcFlags::VideoVlcEffect`: how a video with a start
/// delay appears (`effect` theme property).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VideoEffect {
    /// ES's appearance: the fade from black only.
    #[default]
    None,
    /// A bounce of the scale (Batocera's default in its theme dialect).
    Bump,
    /// The scale grows from 0 (cubic ease out).
    Size,
    /// Batocera's slide (its code is commented out: drawn as `None`).
    SlideRight,
}

/// Batocera's `ImageSource` for the video snapshot (`snapshotSource`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SnapshotSource {
    Thumbnail,
    /// Batocera's default.
    #[default]
    Image,
    Marquee,
    Fanart,
    Titleshot,
    Boxart,
    Cartridge,
    Boxback,
    Mix,
}

impl SnapshotSource {
    /// The `snapshotSource` value (anything unknown is the thumbnail).
    pub fn parse(value: &str) -> Self {
        match value {
            "image" => Self::Image,
            "marquee" => Self::Marquee,
            "fanart" => Self::Fanart,
            "titleshot" => Self::Titleshot,
            "boxart" => Self::Boxart,
            "cartridge" => Self::Cartridge,
            "boxback" => Self::Boxback,
            "mix" => Self::Mix,
            _ => Self::Thumbnail,
        }
    }
}

/// Batocera's `mVideoEnded`: called when a playback reaches the end of the
/// file; returning `false` stops the video instead of looping it.
pub type VideoEndedCallback = Box<dyn FnMut() -> bool>;

/// What a player does when its media reached its end (Batocera's
/// `handleLooping` on `libvlc_Ended`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndAction {
    /// Play it again (ES's loop).
    Restart,
    /// Stop the playback (the end callback asked for it).
    Stop,
    /// Stop and forget the video: its `loops` are played.
    StopAndForget,
}

/// The virtual functions of `VideoComponent` that the concrete players
/// override. `v` is the component the player belongs to.
pub trait VideoPlayer {
    /// `render`. Implementations call [`VideoBase::render`] (ES's
    /// `VideoComponent::render(parentTrans)`) and draw the frame or
    /// [`VideoBase::render_snapshot`].
    fn render(&mut self, v: &mut VideoBase, parent_trans: &Transform);

    /// `setResize`: resize the video to fit this size. If one axis is zero,
    /// scale that axis to maintain aspect ratio. If both are non-zero,
    /// potentially break the aspect ratio. If both are zero, no resizing.
    /// Can be set before or after a video is loaded. `set_max_size` and
    /// `set_resize` are mutually exclusive.
    fn set_resize(&mut self, v: &mut VideoBase, width: f32, height: f32);

    /// `setMaxSize`: resize the video to be as large as possible but fit
    /// within a box of this size. Can be set before or after a video is
    /// loaded. Never breaks the aspect ratio. `set_max_size` and
    /// `set_resize` are mutually exclusive.
    fn set_max_size(&mut self, v: &mut VideoBase, width: f32, height: f32);

    /// Batocera's `setMinSize`: the video covers a box of this size, its
    /// overflowing sides cropped equally. The player lays the box out as
    /// [`set_resize`](Self::set_resize) does; the crop is in the picture's
    /// texture coordinates ([`VideoBase::picture_vertices`]). The snapshot
    /// fits in the box (Batocera's `mStaticImage.setMaxSize`).
    fn set_min_size(&mut self, v: &mut VideoBase, width: f32, height: f32) {
        self.set_resize(v, width, height);
        v.target_is_min = true;
        v.static_image.set_max_size(width, height);
    }

    /// `startVideo`: start the video immediately.
    fn start_video(&mut self, v: &mut VideoBase);

    /// `stopVideo`: stop the video.
    fn stop_video(&mut self, _v: &mut VideoBase) {}

    /// `handleLooping`: handle looping the video. Must be called
    /// periodically. Players reaching the end of their media ask
    /// [`VideoBase::on_end_reached`] what to do.
    fn handle_looping(&mut self, _v: &mut VideoBase) {}

    /// Batocera's `pauseVideo`: pauses a playing video, keeping its media
    /// and its last picture (a menu opened above it). Players that cannot
    /// pause stop instead.
    fn pause_video(&mut self, v: &mut VideoBase) {
        self.stop_video(v);
    }

    /// Batocera's `resumeVideo`: plays a paused video again.
    fn resume_video(&mut self, _v: &mut VideoBase) {}

    /// Batocera's `isPaused`.
    fn is_paused(&self) -> bool {
        false
    }

    /// MiSTerStation (frame elision): whether the playing video needs the
    /// next frame rendered (called by every update while it plays). The
    /// FFmpeg player answers `false` while MiSTer's FPGA compositor shows
    /// its pictures under an unchanged frame, handing them to the core
    /// itself.
    fn needs_frame(&mut self, _v: &mut VideoBase) -> bool {
        true
    }

    /// Whether the player can play videos at all: `false` only for the
    /// [`NullPlayer`](crate::core::video::NullPlayer) of builds without a
    /// video backend, whose component shows its snapshot instead (see
    /// [`VideoBase::snapshot_without_player`]).
    fn plays_videos(&self) -> bool {
        true
    }

    /// How the player finds the subtitle file next to its media (libVLC's
    /// `sub-autodetect-file`): with `full`, libVLC's whole detection (the
    /// `--video` boot video); else only `<video base name>.srt` beside it.
    /// libVLC always detects by itself (nothing to do); the FFmpeg player
    /// follows this.
    fn set_sidecar_detection(&mut self, _full: bool) {}

    /// The player as `Any`, so tests and callers can reach the concrete
    /// type.
    fn as_any(&self) -> &dyn std::any::Any;
}

/// The data members and non-virtual code of ES's `VideoComponent`.
pub struct VideoBase {
    pub(crate) base: GuiComponentBase,

    pub(crate) video_width: u32,
    pub(crate) video_height: u32,
    pub(crate) target_size: Vec2,
    pub(crate) fade_in: f32,
    pub(crate) static_image_path: String,
    pub(crate) static_image: ImageComponent,

    pub(crate) video_path: String,
    pub(crate) playing_video_path: String,
    pub(crate) start_delayed: bool,
    pub(crate) start_time: u32,
    pub(crate) is_playing: bool,
    pub(crate) showing: bool,
    pub(crate) disable: bool,
    pub(crate) screensaver_active: bool,
    pub(crate) screensaver_mode: bool,
    pub(crate) target_is_max: bool,
    /// Batocera's `mTargetIsMin` (`minSize`): the picture covers the box.
    pub(crate) target_is_min: bool,

    pub(crate) config: Configuration,

    // Batocera additions
    /// `mEnabled` (`enabled` theme property): a disabled video is paused.
    pub(crate) enabled: bool,
    /// `mPlayAudio` (`audio` theme property).
    pub(crate) play_audio: bool,
    /// `mLoops`: plays after the first one before the video stops; -1
    /// loops forever (ES).
    pub(crate) loops: i32,
    /// `mCurrentLoop`.
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) current_loop: i32,
    /// `mEffect`.
    pub(crate) effect: VideoEffect,
    /// `mColorShift` (`color` theme property).
    pub(crate) color_shift: u32,
    /// `mSaturation` (`saturation`; 1: unchanged).
    pub(crate) saturation: f32,
    /// `mRoundCorners` (`roundCorners`: below 1, a fraction of the larger
    /// side; else pixels).
    pub(crate) round_corners: f32,
    /// `mLinearSmooth` (`linearSmooth`): pictures magnified smoothly. The
    /// players then convert them to the drawn size even when it is larger
    /// than the video's (their scalers interpolate).
    pub(crate) linear_smooth: bool,
    /// The `<shader>` the software renderer applies to the pictures
    /// (`grayscale`, `negative`; with `pixelate`; others are not rendered).
    pub(crate) tint: ImageTint,
    /// `pixelate.glsl`'s `pixelSize` (0: none).
    pub(crate) pixelate: f32,
    /// The `<shader>` drawn as geometry with the picture (`shadow`,
    /// `scanlines`, `border`).
    pub(crate) shader: PictureShader,
    /// The `saturation` uniform of a `scanlines` or `border` shader (the
    /// picture's saturation instead of the element's).
    pub(crate) shader_saturation: Option<f32>,
    /// Batocera's `mConfig.scaleSnapshot`: the snapshot shrinks while the
    /// video fades in (unless the element's `effect` is none).
    pub(crate) scale_snapshot: bool,
    /// The selected storyboard (`batocera` themes), set at each draw.
    pub(crate) storyboard: StoryboardState,
    /// `mVideoEnded`.
    on_video_ended: Option<VideoEndedCallback>,
    /// Themed by a `batocera` theme: a video without start delay shows at
    /// once (Batocera's `onVideoStarted`).
    pub(crate) batocera: bool,
    /// Batocera's `mThemedPath`: the theme's `path` (or `default`), what a
    /// re-enabled video plays again.
    pub(crate) themed_path: String,
    /// Batocera's `mPlaylist` (a system view extra's `{random}` or `.m3u`
    /// path).
    pub(crate) playlist: Option<Box<dyn VideoPlaylist>>,
    /// The playlist's first video is not taken yet: it is taken the first
    /// time the component shows (Batocera takes it when the playlist is
    /// set, for every system at start-up).
    pub(crate) playlist_pending: bool,
    /// The player plays no video (builds without a video backend, see
    /// [`VideoPlayer::plays_videos`]): nothing is started, the snapshot
    /// stands in for the video.
    pub(crate) no_player: bool,
}

impl VideoBase {
    pub(crate) fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            video_width: 0,
            video_height: 0,
            target_size: Vec2::new(0.0, 0.0),
            // ES leaves mFadeIn uninitialized until setImage or a start.
            fade_in: 0.0,
            static_image_path: String::new(),
            static_image: ImageComponent::new(),
            video_path: String::new(),
            playing_video_path: String::new(),
            start_delayed: false,
            start_time: 0,
            is_playing: false,
            showing: false,
            disable: false,
            screensaver_active: false,
            screensaver_mode: false,
            target_is_max: false,
            target_is_min: false,
            // Setup the default configuration
            config: Configuration::default(),
            enabled: true,
            play_audio: true,
            loops: -1,
            current_loop: 0,
            effect: VideoEffect::None,
            color_shift: 0xFFFFFFFF,
            saturation: 1.0,
            round_corners: 0.0,
            linear_smooth: false,
            tint: ImageTint::None,
            pixelate: 0.0,
            shader: PictureShader::None,
            shader_saturation: None,
            scale_snapshot: true,
            storyboard: StoryboardState::default(),
            on_video_ended: None,
            batocera: false,
            themed_path: String::new(),
            playlist: None,
            playlist_pending: false,
            no_player: false,
        }
    }

    /// The part of the picture shown: the fraction cut on each side
    /// horizontally and vertically (`minSize`: the picture covers the box,
    /// Batocera's `crop`); zero otherwise.
    pub fn picture_crop(&self) -> Vec2 {
        let size = self.base.size();
        let video = Vec2::new(self.video_width as f32, self.video_height as f32);
        if !self.target_is_min || size.x <= 0.0 || size.y <= 0.0 || video.x <= 0.0 || video.y <= 0.0
        {
            return Vec2::ZERO;
        }
        let scale = Vec2::new(size.x / video.x, size.y / video.y);
        if scale.x > scale.y {
            let h = video.y * scale.x;
            Vec2::new(0.0, (h - size.y) / (h * 2.0))
        } else {
            let w = video.x * scale.y;
            Vec2::new((w - size.x) / (w * 2.0), 0.0)
        }
    }

    /// The size the whole picture is drawn at: the box, or with `minSize`
    /// the larger size covering it (the players convert pictures to it);
    /// a `shadow` or `border` shader draws it in a part of the box.
    pub fn picture_size(&self) -> Vec2 {
        let crop = self.picture_crop();
        let size = self.drawn_picture_size();
        Vec2::new(size.x / (1.0 - 2.0 * crop.x), size.y / (1.0 - 2.0 * crop.y))
    }

    /// The size of the picture's quad: the box, or its part a `shadow` or
    /// `border` shader leaves to the picture.
    fn drawn_picture_size(&self) -> Vec2 {
        let size = self.base.size();
        if !self.shader.insets_picture() {
            return size;
        }
        let ((p0, p1), _) = picture_shader::picture_rect(&self.shader, size);
        p1 - p0
    }

    /// Batocera's fade-in of a delayed video (`updateColors`): the
    /// picture's opacity over [`BATOCERA_FADE_TIME_MS`], a cubic ease in
    /// (`1 - lerp(0, 1, (f - 1)^3 + 1)`... `f^3`).
    pub(crate) fn batocera_fade(&self) -> f32 {
        let f = self.fade_in.clamp(0.0, 1.0);
        if f < 1.0 { f * f * f } else { 1.0 }
    }

    /// Whether the picture is not drawn at all: a `batocera` video that
    /// has not started fading in (Batocera's `if (t == 0.0) return;`).
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) fn picture_hidden(&self) -> bool {
        self.batocera && self.batocera_fade() <= 0.0
    }

    /// The picture's vertex color: ES's fade from black (`0xFFFFFFFF`
    /// scaled), modulated by `color`; with a `batocera` theme Batocera's
    /// `updateColors`: `color`'s alpha times the component's opacity and
    /// the fade-in (the fade left out while a storyboard animates the
    /// opacity).
    fn picture_color(&self) -> (f32, u32) {
        if !self.batocera {
            return (self.fade_in, self.color_shift);
        }
        let mut opacity = f32::from(self.base.opacity) / 255.0;
        if !self.storyboard.opacity_running {
            opacity *= self.batocera_fade();
        }
        let alpha = ((self.color_shift & 0xFF) as f32 * opacity) as u32;
        (1.0, (self.color_shift & 0xFFFF_FF00) | alpha.min(255))
    }

    /// The picture's quad over the box (`render`), faded in, modulated by
    /// `color`, its texture coordinates cropped with `minSize` (Batocera
    /// draws the cropped picture over the box: `mTopLeftCrop`,
    /// `mBottomRightCrop`). A `shadow` or `border` shader moves it into
    /// a part of the box ([`picture_shader::picture_rect`]).
    pub fn picture_vertices(&self) -> [Vertex; 4] {
        let (fade, color) = self.picture_color();
        let size = self.base.size();
        let mut vertices = video_vertices(size, fade, color);
        if self.shader.insets_picture() {
            let ((p0, p1), (t0, t1)) = picture_shader::picture_rect(&self.shader, size);
            let corners = [(p0, t0), (Vec2::new(p0.x, p1.y), Vec2::new(t0.x, t1.y))];
            let corners = [
                corners[0],
                corners[1],
                (Vec2::new(p1.x, p0.y), Vec2::new(t1.x, t0.y)),
                (p1, t1),
            ];
            for (v, (pos, tex)) in vertices.iter_mut().zip(corners) {
                v.pos = pos;
                v.tex = tex;
            }
        }
        let crop = self.picture_crop();
        if crop != Vec2::ZERO {
            for v in &mut vertices {
                v.tex = Vec2::new(
                    crop.x + v.tex.x * (1.0 - 2.0 * crop.x),
                    crop.y + v.tex.y * (1.0 - 2.0 * crop.y),
                );
            }
        }
        vertices
    }

    /// The `saturation`, `roundCorners` and `<shader>` the player applies
    /// to each picture (`None` without them: every RetroPie theme).
    pub fn picture_effects(&self) -> Option<PictureEffects> {
        // `scanlines.glsl` and `border.glsl` mix the saturation of their
        // `saturation` uniform: the theme's, else the element's
        let saturation = match self.shader {
            PictureShader::Scanlines | PictureShader::Border(_) => {
                self.shader_saturation.unwrap_or(self.saturation)
            }
            _ => self.saturation,
        };
        if saturation == 1.0
            && self.round_corners == 0.0
            && self.tint == ImageTint::None
            && self.pixelate <= 0.0
        {
            return None;
        }
        // the radius from the box (Batocera's `mSize`), over the picture's
        // quad (smaller with a `shadow` or `border` shader)
        let box_size = self.base.size();
        let size = self.drawn_picture_size();
        // (negative: the corners of the box the video is fitted in)
        let outset = if self.round_corners < 0.0 {
            outset_of(self.target_size, box_size, self.base.origin)
        } else {
            Vec4::ZERO
        };
        let radius = self.round_corners.abs();
        let radius = if radius < 1.0 {
            (box_size.x + outset.x + outset.z).max(box_size.y + outset.y + outset.w) * radius
        } else {
            radius
        };
        let corner = if radius > 0.0 && size.x > 0.0 && size.y > 0.0 {
            Vec2::new(radius / size.x, radius / size.y)
        } else {
            Vec2::ZERO
        };
        let corner_outset = if corner == Vec2::ZERO {
            Vec4::ZERO
        } else {
            outset / Vec4::new(size.x, size.y, size.x, size.y)
        };
        let pixelate = if self.pixelate > 0.0 && size.x > 0.0 && size.y > 0.0 {
            Vec2::new(self.pixelate / size.x, self.pixelate / size.y)
        } else {
            Vec2::ZERO
        };
        Some(PictureEffects {
            saturation,
            corner,
            corner_outset,
            tint: self.tint,
            crop: self.picture_crop(),
            pixelate,
        })
    }

    /// `setRoundCorners`: the static image gets them too.
    pub fn set_round_corners(&mut self, value: f32) {
        self.round_corners = value;
        if value != 0.0 || self.static_image.has_batocera_properties() {
            self.static_image.set_round_corners(value);
        }
    }

    /// `setSaturation` (the static image keeps its own).
    pub fn set_saturation(&mut self, saturation: f32) {
        self.saturation = saturation;
    }

    /// Batocera's `setOnVideoEnded`: `callback` runs each time the video
    /// reaches its end; returning `false` stops it (otherwise it loops).
    pub fn set_on_video_ended(&mut self, callback: Option<VideoEndedCallback>) {
        self.on_video_ended = callback;
    }

    /// Batocera's `setPlayAudio`.
    pub fn set_play_audio(&mut self, play_audio: bool) {
        self.play_audio = play_audio;
    }

    /// Batocera's `getPlayAudio`.
    #[cfg(test)]
    pub fn play_audio(&self) -> bool {
        self.play_audio
    }

    /// `mEffect`.
    #[cfg(test)]
    pub fn effect(&self) -> VideoEffect {
        self.effect
    }

    /// `mLoops`.
    #[cfg(test)]
    pub fn loops(&self) -> i32 {
        self.loops
    }

    /// `mEnabled`.
    #[cfg(test)]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The first picture of the video is ready (the players' media
    /// parsed): playing, faded in from black (ES); with a `batocera` theme
    /// a video without start delay shows at once (Batocera's
    /// `onVideoStarted`).
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) fn on_video_started(&mut self) {
        self.is_playing = true;
        self.fade_in = if self.batocera
            && (self.config.start_delay == 0
                || power_saver::get_mode() == power_saver::Mode::Instant)
        {
            1.0
        } else {
            0.0
        };
    }

    /// The end of the media was reached (Batocera's `handleLooping` on
    /// `libvlc_Ended`): counts the loops, then asks the end callback.
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) fn on_end_reached(&mut self) -> EndAction {
        if self.loops >= 0 {
            self.current_loop += 1;
            if self.current_loop > self.loops {
                return EndAction::StopAndForget;
            }
        }

        // Batocera: a playlist goes on with its next video (started again
        // by `manageState`), or ends when it has none
        if let Some(playlist) = self.playlist.as_mut() {
            let next = playlist.next_item();
            if !next.is_empty() {
                self.set_video(&next);
                return EndAction::Stop;
            }
            self.playlist = None;
        }

        if let Some(mut callback) = self.on_video_ended.take() {
            let cont = callback();
            // the callback may have replaced itself
            if self.on_video_ended.is_none() {
                self.on_video_ended = Some(callback);
            }
            if !cont {
                return EndAction::Stop;
            }
        }
        EndAction::Restart
    }

    /// What follows `stopVideo` once the `loops` are played: the video is
    /// forgotten, so it is not started again.
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) fn forget_video(&mut self) {
        self.fade_in = 0.0;
        self.playing_video_path.clear();
        self.video_path.clear();
    }

    /// The transform of the video picture: Batocera's start `effect` scales
    /// it while a delayed video fades in, around its origin.
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) fn picture_transform(&mut self, parent_trans: &Transform) -> Transform {
        let bump = match self.effect {
            _ if !(self.fade_in > 0.0 && self.fade_in < 1.0 && self.config.start_delay > 0) => None,
            // `isDefaultEffectDisabled`: a storyboard scales it
            _ if self.storyboard.scale_running => None,
            // Math::easeOutCubic
            VideoEffect::Size => Some(1.0 - (1.0 - self.fade_in).powi(3)),
            VideoEffect::Bump => {
                let f = self.fade_in;
                Some(
                    (std::f32::consts::FRAC_PI_2 * f).sin()
                        + (std::f32::consts::PI * f).sin() / 2.0,
                )
            }
            VideoEffect::None | VideoEffect::SlideRight => None,
        };
        let Some(bump) = bump else {
            return *parent_trans * self.get_transform();
        };
        let scale = self.base.scale;
        self.base.scale = scale * bump;
        let trans = *parent_trans * self.get_transform();
        self.base.scale = scale;
        trans
    }

    /// The Batocera properties of a `video` element (`VideoComponent` and
    /// `VideoVlcComponent::applyTheme`), for themes of the `batocera`
    /// dialect only. `roundCorners`, `saturation` and the `grayscale` /
    /// `negative` `<shader>` are applied to the pictures by the player (see
    /// [`VideoBase::picture_effects`]), `minSize` crops them
    /// ([`VideoBase::picture_vertices`]), `linearSmooth` asks the players
    /// for pictures at the drawn size.
    fn apply_batocera_theme(&mut self, elem: &ThemeElement, properties: u32) {
        use theme_flags::*;

        if elem.has("roundCorners") {
            self.set_round_corners(elem.get_float("roundCorners"));
        }
        // Batocera's `Math::clamp(value, 0, 1)` keeps only the lower bound
        // (over-saturation kept, as for images)
        if properties & COLOR != 0 && elem.has("saturation") {
            self.set_saturation(elem.get_float("saturation").max(0.0));
        }
        if properties & COLOR != 0 {
            if elem.has("linearSmooth") {
                self.linear_smooth = elem.get_bool("linearSmooth");
            }
            // `parseCustomShader`: the shaders applied to the pictures (as
            // the software renderer bakes them into images), those drawn
            // as geometry with them (`shadow`, `scanlines`, `border`);
            // `crt`, `blur` and theme files are not rendered
            if let Some(shader) = elem.shader("shader") {
                let (geometry, saturation) =
                    PictureShader::from_shader(&shader.path, &shader.parameters);
                self.shader = geometry;
                self.shader_saturation = saturation;
                let fx = match geometry {
                    // `shadow` is baked into images, drawn here
                    PictureShader::None => {
                        ImageEffects::default().with_shader(&shader.path, &shader.parameters)
                    }
                    _ => None,
                };
                self.tint = fx.map_or(ImageTint::None, |fx| fx.tint);
                self.pixelate = fx.map_or(0.0, |fx| fx.pixelate);
                // `mStaticImage.setCustomShader`: the snapshot gets it too
                self.static_image
                    .set_custom_shader(Some((shader.path, shader.parameters)));
            }
        }

        // Batocera's default effect (`BUMP`, set by its constructor)
        self.effect = if elem.has("effect") {
            let effect = match elem.get_string("effect") {
                "slideRight" => VideoEffect::SlideRight,
                "size" => VideoEffect::Size,
                "bump" => VideoEffect::Bump,
                _ => VideoEffect::None,
            };
            self.scale_snapshot = effect != VideoEffect::None;
            effect
        } else {
            VideoEffect::Bump
        };

        if properties & COLOR != 0 && elem.has("color") {
            self.color_shift = elem.get_uint("color");
        }

        self.loops = if elem.has("loops") {
            elem.get_float("loops") as i32
        } else {
            -1
        };

        if elem.has("enabled") {
            self.enabled = elem.get_bool("enabled");
        }

        if elem.has("snapshotSource") {
            self.config.snapshot_source = SnapshotSource::parse(elem.get_string("snapshotSource"));
        }

        if properties & VISIBLE != 0 && elem.has("audio") {
            self.set_play_audio(elem.get_bool("audio"));
        }

        if elem.has("defaultSnapshot") {
            self.static_image
                .set_default_image(elem.get_string("defaultSnapshot"));
        }

        // `mStaticImage.applyStoryboard(elem, "snapshot")`: the snapshot
        // plays the element's `snapshot` storyboard (started when the
        // video shows); a snapshot without one gets no Batocera state
        if elem.storyboards().iter().any(|sb| sb.event == "snapshot")
            || theme_ext::Themed::theme_ext(&self.static_image).is_some()
        {
            theme_ext::apply_storyboard(&mut self.static_image, elem, "snapshot");
        }
    }

    /// `setScreensaverMode`: sets whether it's going to render in
    /// screensaver mode.
    pub fn set_screensaver_mode(&mut self, is_screensaver: bool) {
        self.screensaver_mode = is_screensaver;
    }

    /// `setVideo`: loads the video at the given filepath.
    pub fn set_video(&mut self, path: &str) -> bool {
        // Convert the path into a generic format
        let full_path = if path.is_empty() {
            path.to_owned()
        } else {
            file_system_util::get_absolute_path(path, &file_system_util::get_cwd_path())
        };

        // Check that it's changed
        if full_path == self.video_path {
            return !path.is_empty();
        }

        // Store the path
        self.video_path = full_path;

        // Return true if there's a path to attempt; missing files are handled
        // gracefully by VLC, avoiding a blocking stat() call on NAS paths.
        !self.video_path.is_empty()
    }

    /// `setImage`: loads a static image that is displayed if the video
    /// cannot be played.
    pub fn set_image(&mut self, path: &str) {
        // Check that the image has changed
        if path == self.static_image_path {
            return;
        }

        self.static_image.set_image(path, false);
        self.fade_in = 0.0;
        self.static_image_path = path.to_owned();
    }

    /// `setImageAsync`: loads a static image asynchronously in a background
    /// thread.
    pub fn set_image_async(&mut self, path: &str) {
        // Check that the image has changed
        if path == self.static_image_path {
            return;
        }

        if !settings::get_bool("AsyncFileIO") {
            self.static_image.set_image(path, false);
        } else {
            self.static_image.set_image_async(path, false);
        }

        self.fade_in = 0.0;
        self.static_image_path = path.to_owned();
    }

    /// `setDefaultVideo`: configures the component to show the default
    /// video.
    pub fn set_default_video(&mut self) {
        let path = self.config.default_video_path.clone();
        self.set_video(&path);
    }

    /// `VideoComponent::render`: renders the children, sets the matrix and
    /// drives the start delay and the looping.
    pub fn render(&mut self, p: &mut dyn VideoPlayer, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }

        let trans = *parent_trans * self.get_transform();
        self.base.render_children(&trans);
        // Batocera draws the snapshot here, under the video fading in
        if self.batocera {
            self.render_snapshot_batocera(parent_trans);
        }

        renderer::set_matrix(&trans);

        // Handle the case where the video is delayed
        self.handle_start_delay(p);

        // Handle looping of the video
        p.handle_looping(self);
    }

    /// Draws the picture with its quad `vertices` and `texture` (sampled
    /// smoothly with `linear`), and what a `shadow`, `scanlines` or
    /// `border` shader draws around or over it. The current matrix places
    /// the quad.
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) fn draw_picture(
        &self,
        vertices: &[Vertex; 4],
        texture: Option<&renderer::TextureRef>,
        linear: bool,
    ) {
        self.draw_picture_with(vertices, || {
            renderer::bind_texture(texture);
            renderer::set_texture_linear(linear);
            renderer::draw_triangle_strips(vertices);
        });
    }

    /// [`draw_picture`](Self::draw_picture) with the quad drawn as the
    /// video key MiSTer's FPGA compositor shows its video layer through
    /// ([`renderer::draw_video_key`]).
    #[cfg(feature = "ffmpeg")]
    pub(crate) fn draw_picture_key(
        &self,
        vertices: &[Vertex; 4],
        mask: Option<&renderer::TextureRef>,
    ) {
        self.draw_picture_with(vertices, || {
            renderer::draw_video_key(vertices, mask.map(|m| (m, self.linear_smooth)));
        });
    }

    /// The picture's quad drawn by `draw`, with its shader's shapes.
    fn draw_picture_with(&self, vertices: &[Vertex; 4], draw: impl FnOnce()) {
        let alpha = vertices[0].col & 0xFF;
        let size = self.base.size();
        if let PictureShader::Shadow { offset } = self.shader {
            picture_shader::draw_shadow(size, offset, alpha);
        }
        draw();
        match self.shader {
            PictureShader::Scanlines => picture_shader::draw_scanlines(vertices, alpha),
            PictureShader::Border(b) => picture_shader::draw_border(&b, size, alpha),
            PictureShader::None | PictureShader::Shadow { .. } => {}
        }
    }

    /// Batocera's `renderSnapshot`, drawn under the video by
    /// [`render`](Self::render): during the start delay, without a video,
    /// and while the video fades in, the snapshot fading out
    /// (`1 - fade^3`) and, with a start effect, shrinking as the video
    /// grows, unless the snapshot's own `snapshot` storyboard runs.
    pub(crate) fn render_snapshot_batocera(&mut self, parent_trans: &Transform) {
        let delayed = (self.start_delayed || self.fade_in < 1.0) && self.config.show_snapshot_delay;
        if !((self.config.show_snapshot_no_video && self.video_path.is_empty())
            || delayed
            || self.snapshot_without_player())
        {
            return;
        }
        // `t = lerp(0, 1, (-fade)^3 + 1)`
        let ease = 1.0 - self.batocera_fade();
        let opacity = f32::from(self.base.opacity);
        let t = if self.storyboard.has {
            ease * 255.0
        } else {
            ease * opacity
        };
        if t == 0.0 {
            return;
        }
        if !theme_ext::is_storyboard_running(&self.static_image, "snapshot") {
            // Batocera quirk kept: the component's opacity applies twice
            let t = (opacity / 255.0) * (t / 255.0) * 255.0;
            self.static_image.set_opacity(t as u8);
            if !self.storyboard.has_scale && self.base.scale == 1.0 {
                let scale = if self.is_playing && self.scale_snapshot {
                    t / 255.0
                } else {
                    self.base.scale
                };
                self.static_image.set_scale(scale);
            }
        }
        self.static_image.render(parent_trans);
    }

    /// `renderSnapshot`.
    pub fn render_snapshot(&mut self, parent_trans: &Transform) {
        // a `batocera` video's snapshot was drawn by `render`, under it
        if self.batocera {
            return;
        }
        // This is the case where the video is not currently being displayed. Work out
        // if we need to display a static image
        if (self.config.show_snapshot_no_video && self.video_path.is_empty())
            || (self.start_delayed && self.config.show_snapshot_delay)
            || self.snapshot_without_player()
        {
            // Display the static image instead
            self.static_image.set_opacity((self.fade_in * 255.0) as u8);
            self.static_image.render(parent_trans);
        }
    }

    /// Batocera's `showSnapshots`: the element shows a snapshot without a
    /// video (`showSnapshotNoVideo`), or during a start delay
    /// (`showSnapshotDelay` with a `delay`).
    pub(crate) fn shows_snapshots(&self) -> bool {
        let c = &self.config;
        c.show_snapshot_no_video || (c.show_snapshot_delay && c.start_delay > 0)
    }

    /// Builds without a video backend (MiSTerStation, no ES equivalent:
    /// ES always has libVLC): a game's video is never displayed, so the
    /// snapshot stands in for it wherever the theme shows one in place of
    /// a video, as for a game without a video (`showSnapshotNoVideo`) or
    /// for a video whose start delay never ends (`showSnapshotDelay` with
    /// a `delay`), with the same fade-in. A theme showing no snapshot
    /// shows nothing, as ES does for a game without a video. Without a
    /// video path, ES's own conditions apply unchanged.
    pub(crate) fn snapshot_without_player(&self) -> bool {
        self.no_player && !self.video_path.is_empty() && self.shows_snapshots()
    }

    /// `VideoComponent::applyTheme`.
    pub fn apply_theme(
        &mut self,
        p: &mut dyn VideoPlayer,
        theme: &Rc<ThemeData>,
        view: &str,
        element: &str,
        properties: u32,
    ) {
        use theme_flags::*;

        // ES quirk: `properties ^ SIZE` *adds* SIZE when the caller did not
        // ask for it, so the base `<size>` is applied in that case.
        let base_properties = (properties ^ SIZE)
            | if properties & (SIZE | POSITION) != 0 {
                ORIGIN
            } else {
                0
            };
        apply_theme_base(self, theme, view, element, base_properties);

        let Some(elem) = theme.get_element(view, element, "video") else {
            return;
        };

        let scale = self.base.parent_size_or_screen();
        self.apply_element(p, theme, elem, properties, scale);
    }

    /// The element part of [`apply_theme`](Self::apply_theme) (after
    /// `GuiComponent::applyTheme`), `scale` being the size normalized
    /// values are relative to: also used for Batocera's themed children.
    pub(crate) fn apply_element(
        &mut self,
        p: &mut dyn VideoPlayer,
        theme: &ThemeData,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        use theme_flags::*;

        if properties & SIZE != 0 {
            if elem.has("size") {
                let s = elem.get_vec2("size") * scale;
                self.target_is_min = false;
                p.set_resize(self, s.x, s.y);
            } else if elem.has("maxSize") {
                let s = elem.get_vec2("maxSize") * scale;
                self.target_is_min = false;
                p.set_max_size(self, s.x, s.y);
            } else if theme.is_batocera() && elem.has("minSize") {
                // Batocera's `minSize` (the `retropie` dialect has none)
                let s = elem.get_vec2("minSize") * scale;
                p.set_min_size(self, s.x, s.y);
            }
        }

        if elem.has("default") {
            self.config.default_video_path = elem.get_string("default").to_owned();
        }

        if properties & DELAY != 0 && elem.has("delay") {
            self.config.start_delay = (elem.get_float("delay") * 1000.0) as u32;
        }

        if elem.has("showSnapshotNoVideo") {
            self.config.show_snapshot_no_video = elem.get_bool("showSnapshotNoVideo");
        }

        if elem.has("showSnapshotDelay") {
            self.config.show_snapshot_delay = elem.get_bool("showSnapshotDelay");
        }

        self.batocera = theme.is_batocera();
        if theme.is_batocera() {
            self.apply_batocera_theme(elem, properties);
            self.apply_batocera_path(elem, properties);
        }
    }

    /// Batocera's `path` (under `PATH`): the video the element plays
    /// itself (a system view extra's console video), else its `default`.
    /// The parser keeps only paths that exist (Batocera checks them again
    /// here). A binding (`{system:...}`, `{game:video}`) or a `{random}`
    /// path is not played as such: its binding or the system view's
    /// playlist gives the video (Batocera would try to open the text).
    fn apply_batocera_path(&mut self, elem: &ThemeElement, properties: u32) {
        if properties & theme_flags::PATH == 0 {
            return;
        }
        if elem.has("path") {
            let path = elem.get_string("path");
            if path.starts_with('{') {
                self.themed_path = path.to_owned();
            } else {
                self.set_video(path);
                self.themed_path = self.video_path.clone();
            }
        } else if !self.config.default_video_path.is_empty() {
            self.set_default_video();
            self.themed_path = self.video_path.clone();
        }
    }

    /// `handleStartDelay`: handle any delay to the start of playing the
    /// video clip. Must be called periodically.
    fn handle_start_delay(&mut self, p: &mut dyn VideoPlayer) {
        // Only play if any delay has timed out
        if self.start_delayed {
            // If the snapshot image is still loading, keep pushing the deadline forward
            // so the delay doesn't expire before the user has had a chance to see it.
            if self.config.show_snapshot_delay && self.static_image.is_async_pending() {
                self.start_time = get_ticks().wrapping_add(self.config.start_delay);
                return;
            }
            if self.start_time > get_ticks() {
                // Timeout not yet completed
                return;
            }
            // Completed
            self.start_delayed = false;
            p.start_video(self);
        }
    }

    /// MiSTerStation (frame elision): whether the start delay changes the
    /// next frame. ES's snapshot fades in over [`FADE_TIME_MS`] and out
    /// over the last [`FADE_TIME_MS`] of the delay; while it is still
    /// loading the render pushes the deadline back; when the delay ends
    /// the render starts the video ([`handle_start_delay`]). In between
    /// (and through Batocera's whole delay, its snapshot still) the frame
    /// does not change: the loop is only woken for the next change
    /// ([`power_saver::wake_in`]).
    ///
    /// [`handle_start_delay`]: Self::handle_start_delay
    fn start_delay_changes(&self) -> bool {
        if !self.start_delayed {
            return false;
        }
        if self.config.show_snapshot_delay && self.static_image.is_async_pending() {
            return true;
        }
        // (0 once `handle_start_delay`'s `start_time > ticks` fails)
        let left = self.start_time.saturating_sub(get_ticks());
        let fade_out = if self.batocera { 0 } else { FADE_TIME_MS };
        if left <= fade_out || !self.batocera && self.fade_in < 1.0 {
            return true;
        }
        power_saver::wake_in(i32::try_from(left - fade_out).unwrap_or(i32::MAX));
        false
    }

    /// `startVideoWithDelay`: start the video after any configured delay.
    fn start_video_with_delay(&mut self, p: &mut dyn VideoPlayer) {
        // If not playing and not already preparing to play, start the process
        if !self.is_playing && self.playing_video_path.is_empty() {
            // Set the video that we are going to be playing so we don't attempt to restart it
            self.playing_video_path = self.video_path.clone();

            if self.config.start_delay == 0 || power_saver::get_mode() == power_saver::Mode::Instant
            {
                // No delay. Just start the video
                self.start_delayed = false;
                p.start_video(self);
            } else {
                // Configure the start delay
                self.start_delayed = true;
                self.fade_in = 0.0;
                self.start_time = get_ticks().wrapping_add(self.config.start_delay);
            }
        }
    }

    /// `VideoComponent::update`.
    pub fn update(&mut self, p: &mut dyn VideoPlayer, delta_time: i32) {
        self.manage_state(p);

        // MiSTerStation (frame elision): a video changes the screen without
        // input while its start delay moves the snapshot (or ends: the
        // render starts the video), while it opens, and while it plays
        // (unless the player shows its pictures without frames). A paused
        // video shows its last picture: nothing changes until it resumes.
        let opening = !self.is_playing
            && !self.start_delayed
            && !self.playing_video_path.is_empty()
            && !p.is_paused();
        if self.start_delay_changes() || opening || self.is_playing && p.needs_frame(self) {
            crate::core::frame_elision::request();
        }

        // mStaticImage is not a child, so we must pump its update manually
        // to let its async-load polling (mAsyncPending) resolve.
        self.static_image.update(delta_time);

        // Batocera: the snapshot stays during the delay, then the video
        // fades in over it once playing, over 400 ms
        if self.batocera {
            if self.is_playing && self.fade_in < 1.0 {
                self.fade_in += delta_time as f32 / BATOCERA_FADE_TIME_MS as f32;
                if self.fade_in > 1.0 {
                    self.fade_in = 1.0;
                }
            }
            self.base.update_self(delta_time);
            self.base.update_children(delta_time);
            return;
        }

        // If the video start is delayed and there is less than the fade time then set the image fade
        // accordingly
        if self.start_delayed {
            let ticks = get_ticks();
            if self.start_time > ticks {
                let diff = self.start_time - ticks;
                if diff < FADE_TIME_MS {
                    self.fade_in = diff as f32 / FADE_TIME_MS as f32;
                    // ES quirk: returns before GuiComponent::update, so the
                    // animations and children are not updated meanwhile.
                    return;
                }
            }
        }
        // If the fade in is less than 1 then increment it
        if self.fade_in < 1.0 {
            self.fade_in += delta_time as f32 / FADE_TIME_MS as f32;
            if self.fade_in > 1.0 {
                self.fade_in = 1.0;
            }
        }
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }

    /// `manageState`: manage the playing state of the component.
    pub(crate) fn manage_state(&mut self, p: &mut dyn VideoPlayer) {
        // We will only show if the component is on display and the screensaver
        // is not active and the component is visible (and, Batocera, enabled)
        let show = self.showing
            && !self.screensaver_active
            && !self.disable
            && self.base.visible
            && self.enabled;

        if p.is_paused() {
            // Batocera keeps a paused video (and its decoder) through the
            // screensaver and while hidden; it is stopped here, so at most
            // the videos under the open menus hold their media.
            if !self.showing
                || self.screensaver_active
                || !self.base.visible
                || self.video_path != self.playing_video_path
            {
                p.stop_video(self);
            } else if show {
                p.resume_video(self);
            }
        } else if self.is_playing || !self.playing_video_path.is_empty() {
            // See if we're already playing (or mid-parse preparing to play)
            if !show {
                // If we are not on display then stop the video from playing;
                // Batocera pauses it under a menu (or disabled) instead
                if (self.disable || !self.enabled)
                    && self.showing
                    && !self.screensaver_active
                    && self.is_playing
                    && self.base.visible
                {
                    p.pause_video(self);
                } else {
                    p.stop_video(self);
                }
            } else if self.video_path != self.playing_video_path {
                // Path changed. Stop the video. We will start it again below because
                // mIsPlaying will be modified by stopVideo to be false
                p.stop_video(self);
            }
        }
        // Need to recheck variable rather than 'else' because it may be modified above
        if !self.is_playing && self.playing_video_path.is_empty() && !p.is_paused() {
            // If we are on display then see if we should start the video
            // (MiSTerStation: never without a player; no start delay runs
            // and nothing asks for frames, the snapshot stays)
            if show && !self.video_path.is_empty() && !self.no_player {
                self.start_video_with_delay(p);
            }
        }
    }

    /// `mIsPlaying`.
    #[cfg(test)]
    pub fn is_playing(&self) -> bool {
        self.is_playing
    }

    /// Where a playback starts, in microseconds: Batocera's playlists
    /// skip the first 0.7 s (`:start-time=0.7`) of the videos they play
    /// at once without a snapshot; 0 otherwise.
    #[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
    pub(crate) fn start_time_us(&self) -> i64 {
        if self.playlist.is_some()
            && self.config.start_delay == 0
            && !self.config.show_snapshot_delay
            && !self.config.show_snapshot_no_video
        {
            PLAYLIST_START_US
        } else {
            0
        }
    }

    /// `mStartDelayed`.
    #[cfg(test)]
    pub fn is_start_delayed(&self) -> bool {
        self.start_delayed
    }

    /// `mFadeIn`.
    #[cfg(test)]
    pub fn fade_in(&self) -> f32 {
        self.fade_in
    }

    /// `mVideoPath`.
    pub fn video_path(&self) -> &str {
        &self.video_path
    }

    /// `mConfig`.
    pub fn config(&self) -> &Configuration {
        &self.config
    }

    /// `getTargetSize`: the size the video is fitted in or resized to.
    pub fn target_size(&self) -> Vec2 {
        self.target_size
    }

    /// `mVideoWidth` x `mVideoHeight`.
    #[cfg(test)]
    pub fn video_size(&self) -> (u32, u32) {
        (self.video_width, self.video_height)
    }

    /// The embedded static image (`mStaticImage`).
    #[cfg(test)]
    pub fn static_image(&self) -> &ImageComponent {
        &self.static_image
    }
}

/// The `GuiComponent` side of [`VideoBase`]: the overrides ES's
/// `VideoComponent` makes that do not involve the player. Only reached
/// through [`VideoComponent`] and the players.
impl GuiComponent for VideoBase {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_origin_changed(&mut self) {
        // Update the embeded static image
        self.static_image.set_origin_v(self.base.origin);
    }

    fn on_position_changed(&mut self) {
        // Update the embeded static image
        self.static_image.set_position_v(self.base.position);
    }

    fn on_size_changed(&mut self) {
        // Update the embeded static image
        self.static_image.on_size_changed();
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        // Update the embeded static image
        self.static_image.set_opacity(opacity);
    }
}

/// `class VideoComponent`, with its player.
pub struct VideoComponent {
    pub(crate) v: VideoBase,
    pub(crate) player: Box<dyn VideoPlayer>,
    /// Batocera's theme state (`batocera` themes only, see
    /// [`theme_ext`](super::theme_ext)).
    pub(crate) ext: Option<Box<ThemeExt>>,
    /// Made by ES's constructor: it created the title folder and removes
    /// the subtitle file when dropped. Batocera's theme extras show no
    /// subtitles and leave both alone.
    title_files: bool,
}

impl VideoComponent {
    /// `VideoComponent(window)`, completed by the player's constructor.
    pub fn new(player: Box<dyn VideoPlayer>) -> Self {
        let mut c = Self::new_extra(player);
        c.title_files = true;

        let path = get_title_folder();
        if !file_system_util::exists(&path) {
            file_system_util::create_directory(&path);
        }
        c
    }

    /// Batocera's `VideoComponent(window)`, the constructor of the theme
    /// extras: as [`new`](Self::new) without the title folder and the
    /// subtitle file (the extras show no subtitles; Batocera removes the
    /// file when any video goes, here a theme's hundred console videos
    /// leave it alone).
    pub fn new_extra(player: Box<dyn VideoPlayer>) -> Self {
        let mut v = VideoBase::new();
        v.no_player = !player.plays_videos();
        let mut c = Self {
            v,
            player,
            ext: None,
            title_files: false,
        };
        if window::get_gui_stack_size() > 1 {
            c.top_window(false);
        }
        c
    }

    /// The shared state (ES's data members).
    pub fn video(&self) -> &VideoBase {
        &self.v
    }

    /// The concrete player.
    #[cfg(test)]
    pub fn player(&self) -> &dyn VideoPlayer {
        self.player.as_ref()
    }

    /// `setVideo`: loads the video at the given filepath.
    pub fn set_video(&mut self, path: &str) -> bool {
        self.v.set_video(path)
    }

    /// `setImage`: loads a static image that is displayed if the video
    /// cannot be played.
    pub fn set_image(&mut self, path: &str) {
        self.v.set_image(path);
    }

    /// `setImageAsync`: loads a static image asynchronously in a background
    /// thread.
    pub fn set_image_async(&mut self, path: &str) {
        self.v.set_image_async(path);
    }

    /// `setDefaultVideo`: configures the component to show the default
    /// video.
    pub fn set_default_video(&mut self) {
        self.v.set_default_video();
    }

    /// `setScreensaverMode`: sets whether it's going to render in
    /// screensaver mode.
    pub fn set_screensaver_mode(&mut self, is_screensaver: bool) {
        self.v.set_screensaver_mode(is_screensaver);
    }

    /// `setResize` (see [`VideoPlayer::set_resize`]).
    pub fn set_resize(&mut self, width: f32, height: f32) {
        self.v.target_is_min = false;
        self.player.set_resize(&mut self.v, width, height);
    }

    /// `setMaxSize` (see [`VideoPlayer::set_max_size`]).
    pub fn set_max_size(&mut self, width: f32, height: f32) {
        self.v.target_is_min = false;
        self.player.set_max_size(&mut self.v, width, height);
    }

    pub fn set_max_size_v(&mut self, size: Vec2) {
        self.set_max_size(size.x, size.y);
    }

    /// Batocera's `setMinSize` (see [`VideoPlayer::set_min_size`]).
    pub fn set_min_size(&mut self, width: f32, height: f32) {
        self.player.set_min_size(&mut self.v, width, height);
    }

    /// `mIsPlaying`.
    pub fn is_playing(&self) -> bool {
        self.v.is_playing
    }

    /// Batocera's `showSnapshots`: a snapshot shows without a video, or
    /// during a start delay.
    pub fn show_snapshots(&self) -> bool {
        self.v.shows_snapshots()
    }

    /// Whether the player can play videos (`false` in builds without a
    /// video backend, see [`VideoPlayer::plays_videos`]).
    pub fn plays_videos(&self) -> bool {
        self.player.plays_videos()
    }

    /// Finds the subtitle file next to the media with libVLC's whole
    /// detection (`full`), or only by its exact name (see
    /// [`VideoPlayer::set_sidecar_detection`]).
    pub fn set_sidecar_detection(&mut self, full: bool) {
        self.player.set_sidecar_detection(full);
    }

    /// Batocera's `isFading`: playing, not faded in yet.
    pub fn is_fading(&self) -> bool {
        self.v.is_playing && self.v.fade_in < 1.0
    }

    /// Batocera's `getFade`: how far the playing video faded in (0 when
    /// not playing).
    pub fn get_fade(&self) -> f32 {
        if self.v.is_playing {
            self.v.fade_in
        } else {
            0.0
        }
    }

    /// `setStartDelay` (milliseconds).
    pub fn set_start_delay(&mut self, delay: u32) {
        self.v.config.start_delay = delay;
    }

    /// Batocera's `setEffect`: how a delayed video appears.
    pub fn set_effect(&mut self, effect: VideoEffect) {
        self.v.effect = effect;
    }

    /// Batocera's `setRoundCorners` (the snapshot gets them too).
    pub fn set_round_corners(&mut self, value: f32) {
        if self.v.round_corners != value {
            self.v.set_round_corners(value);
        }
    }

    /// Batocera's `isPaused`.
    #[cfg(test)]
    pub fn is_paused(&self) -> bool {
        self.player.is_paused()
    }

    /// Batocera's `setOnVideoEnded` (see [`VideoBase::set_on_video_ended`]).
    pub fn set_on_video_ended(&mut self, callback: Option<VideoEndedCallback>) {
        self.v.set_on_video_ended(callback);
    }
}

impl Drop for VideoComponent {
    fn drop(&mut self) {
        // ~VideoVlcComponent / ~VideoPlayerComponent: stopVideo()
        self.player.stop_video(&mut self.v);
        // ~VideoComponent: stopVideo() resolves to the base class's empty
        // implementation inside a destructor.
        // Delete subtitle file, if existing
        if self.title_files {
            remove_title_path();
        }
    }
}

impl GuiComponent for VideoComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.v.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.v.base
    }

    fn on_show(&mut self) {
        if self.v.playlist.is_some() {
            self.v.playlist_on_show();
        }
        self.v.showing = true;
        self.v.manage_state(self.player.as_mut());
        // `VideoVlcComponent::onShow`: the snapshot's storyboard starts
        if self.v.batocera {
            self.v.static_image.on_show();
        }
        if self.ext.is_some() {
            self.ext_on_show();
        }
    }

    fn on_hide(&mut self) {
        self.v.showing = false;
        self.v.manage_state(self.player.as_mut());
        if self.ext.is_some() {
            theme_ext::on_hide(self);
        }
    }

    fn on_screen_saver_activate(&mut self) {
        self.v.screensaver_active = true;
        self.v.manage_state(self.player.as_mut());
    }

    fn on_screen_saver_deactivate(&mut self) {
        self.v.screensaver_active = false;
        self.v.manage_state(self.player.as_mut());
    }

    fn top_window(&mut self, is_top: bool) {
        self.v.disable = !is_top;
        self.v.manage_state(self.player.as_mut());
    }

    fn on_origin_changed(&mut self) {
        self.v.on_origin_changed();
    }

    fn on_position_changed(&mut self) {
        self.v.on_position_changed();
    }

    fn on_size_changed(&mut self) {
        self.v.on_size_changed();
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.v.set_opacity(opacity);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if self.ext.is_some() {
            self.render_batocera(parent_trans);
            return;
        }
        self.player.render(&mut self.v, parent_trans);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        self.v
            .apply_theme(self.player.as_mut(), theme, view, element, properties);
        if theme.is_batocera()
            && let Some(elem) = theme.get_element(view, element, "video")
        {
            theme_ext::apply_shared(self, theme, elem, properties);
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            crate::core::input_config::button_ok().to_owned(),
            "select".to_owned(),
        )]
    }

    fn update(&mut self, delta_time: i32) {
        self.v.update(self.player.as_mut(), delta_time);
        if self.ext.is_some() {
            self.ext_update(delta_time);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::math::Vec3;
    use crate::core::theme_data::theme_flags;

    /// Sets a temporary home (the constructor creates
    /// `~/.emulationstation/tmp`) and holds the settings lock.
    pub(crate) struct TestEnv {
        _lock: crate::core::test_lock::TestLock,
        _dir: tempfile::TempDir,
    }

    impl TestEnv {
        pub(crate) fn new() -> Self {
            let lock = test_util::settings_lock();
            let dir = tempfile::tempdir().unwrap();
            file_system_util::set_home_path(dir.path().to_str().unwrap());
            settings::set_string("PowerSaverMode", "disabled");
            power_saver::update_mode();
            set_test_ticks(Some(1000));
            Self {
                _lock: lock,
                _dir: dir,
            }
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            set_test_ticks(None);
        }
    }

    /// A player that records the virtual calls and behaves like the VLC
    /// component once its media is parsed.
    pub(crate) struct FakePlayer {
        pub calls: Rc<RefCell<Vec<String>>>,
        /// Pauses like Batocera's players (else the trait's stop).
        pub pausable: bool,
        pub paused: bool,
        /// The media reached its end (checked by `handle_looping`).
        pub at_end: Rc<std::cell::Cell<bool>>,
    }

    impl VideoPlayer for FakePlayer {
        fn render(&mut self, v: &mut VideoBase, parent_trans: &Transform) {
            if !v.is_visible() {
                return;
            }
            v.render(self, parent_trans);
            if !v.is_playing {
                v.render_snapshot(parent_trans);
            }
        }
        fn set_resize(&mut self, v: &mut VideoBase, width: f32, height: f32) {
            self.calls
                .borrow_mut()
                .push(format!("resize {width} {height}"));
            v.target_size = Vec2::new(width, height);
            v.target_is_max = false;
            v.static_image.set_resize(width, height);
        }
        fn set_max_size(&mut self, v: &mut VideoBase, width: f32, height: f32) {
            self.calls
                .borrow_mut()
                .push(format!("max {width} {height}"));
            v.target_size = Vec2::new(width, height);
            v.target_is_max = true;
            v.static_image.set_max_size(width, height);
        }
        fn start_video(&mut self, v: &mut VideoBase) {
            self.calls
                .borrow_mut()
                .push(format!("start {}", v.video_path));
            v.playing_video_path = v.video_path.clone();
            v.is_playing = true;
            v.fade_in = 0.0;
        }
        fn stop_video(&mut self, v: &mut VideoBase) {
            self.calls.borrow_mut().push("stop".to_owned());
            self.paused = false;
            v.is_playing = false;
            v.start_delayed = false;
            v.playing_video_path.clear();
        }
        fn handle_looping(&mut self, v: &mut VideoBase) {
            self.calls.borrow_mut().push("loop".to_owned());
            if v.is_playing && self.at_end.replace(false) {
                match v.on_end_reached() {
                    EndAction::Restart => self.calls.borrow_mut().push("restart".to_owned()),
                    EndAction::Stop => self.stop_video(v),
                    EndAction::StopAndForget => {
                        self.stop_video(v);
                        v.forget_video();
                    }
                }
            }
        }
        fn pause_video(&mut self, v: &mut VideoBase) {
            if !self.pausable {
                self.stop_video(v);
                return;
            }
            self.calls.borrow_mut().push("pause".to_owned());
            v.is_playing = false;
            self.paused = true;
        }
        fn resume_video(&mut self, v: &mut VideoBase) {
            self.calls.borrow_mut().push("resume".to_owned());
            v.is_playing = true;
            self.paused = false;
        }
        fn is_paused(&self) -> bool {
            self.paused
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    /// A component on a fake player and the player's calls.
    pub(crate) type Fake = (VideoComponent, Rc<RefCell<Vec<String>>>);

    fn fake() -> Fake {
        fake_ex(false).0
    }

    /// A component on a fake player; `pausable` players pause under a
    /// menu. Also returns the player's end-of-media switch.
    pub(crate) fn fake_ex(pausable: bool) -> (Fake, Rc<std::cell::Cell<bool>>) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let at_end = Rc::new(std::cell::Cell::new(false));
        let c = VideoComponent::new(Box::new(FakePlayer {
            calls: calls.clone(),
            pausable,
            paused: false,
            at_end: at_end.clone(),
        }));
        ((c, calls), at_end)
    }

    pub(crate) fn take(calls: &Rc<RefCell<Vec<String>>>) -> Vec<String> {
        std::mem::take(&mut *calls.borrow_mut())
    }

    #[test]
    fn constructor_creates_title_folder_and_drop_removes_subtitles() {
        let env = TestEnv::new();
        let (c, _) = fake();
        let folder = get_title_folder();
        assert!(folder.ends_with("/.emulationstation/tmp/"));
        assert!(std::path::Path::new(&folder).is_dir());
        std::fs::write(get_title_path(), "x").unwrap();
        drop(c);
        assert!(!std::path::Path::new(&get_title_path()).exists());
        drop(env);
    }

    #[test]
    fn set_video_makes_paths_absolute_and_reports_changes() {
        let _env = TestEnv::new();
        let (mut c, _) = fake();
        assert!(!c.set_video(""));
        assert!(c.set_video("/roms/snap.mp4"));
        assert_eq!(c.video().video_path(), "/roms/snap.mp4");
        // unchanged: still true because the path is not empty
        assert!(c.set_video("/roms/snap.mp4"));
        let cwd = file_system_util::get_cwd_path();
        assert!(c.set_video("snap.mp4"));
        assert_eq!(c.video().video_path(), format!("{cwd}/snap.mp4"));
        assert!(!c.set_video(""));
        assert_eq!(c.video().video_path(), "");
    }

    #[test]
    fn show_starts_and_hide_stops_without_delay() {
        let _env = TestEnv::new();
        let (mut c, calls) = fake();
        c.set_video("/v.mp4");
        // not shown yet
        c.update(16);
        assert!(take(&calls).is_empty());
        c.on_show();
        assert_eq!(take(&calls), ["start /v.mp4"]);
        assert!(c.is_playing());
        // already playing: nothing more
        c.update(16);
        assert!(take(&calls).is_empty());
        c.on_hide();
        assert_eq!(take(&calls), ["stop"]);
        assert!(!c.is_playing());
    }

    #[test]
    fn a_starting_or_playing_video_asks_for_its_frames() {
        use crate::core::frame_elision::{clear_request, is_requested};
        let _env = TestEnv::new();
        let (mut c, _calls) = fake();
        c.set_video("/v.mp4");
        clear_request();
        c.update(16);
        assert!(!is_requested(), "not shown");
        c.on_show();
        clear_request();
        c.update(16);
        assert!(is_requested(), "playing");
        c.on_hide();
        clear_request();
        c.update(16);
        assert!(!is_requested(), "stopped");
    }

    /// Frame elision: a paused video asks for no frame, and a start delay
    /// only for the frames its snapshot changes in and the one ending it.
    /// Returns the frames asked for from 10,000 ms, 16 ms apart, rendering
    /// those only, until the video starts, and the ticks it started at.
    fn delay_frames(c: &mut VideoComponent) -> (u32, u32) {
        use crate::core::frame_elision::{clear_request, is_requested};
        let mut frames = 0;
        for k in 0..200 {
            let t = 10_000 + 16 * k;
            set_test_ticks(Some(t));
            clear_request();
            c.update(16);
            if is_requested() {
                frames += 1;
                c.render(&Transform::IDENTITY);
            }
            if c.is_playing() {
                return (frames, t);
            }
        }
        (frames, 0)
    }

    #[test]
    fn paused_and_delayed_videos_ask_for_no_idle_frames() {
        use crate::core::frame_elision::{clear_request, is_requested};
        let _env = TestEnv::new();
        let _rec = Recorder::install(320, 240);
        let ((mut c, calls), _) = fake_ex(true);
        c.set_video("/a.mp4");
        c.on_show();
        assert_eq!(take(&calls), ["start /a.mp4"]);
        // paused under a menu: 60 updates, no frame
        c.top_window(false);
        assert!(c.is_paused());
        let mut frames = 0;
        for _ in 0..60 {
            clear_request();
            c.update(16);
            frames += u32::from(is_requested());
        }
        assert_eq!(frames, 0, "paused");
        c.top_window(true);
        clear_request();
        c.update(16);
        assert!(is_requested(), "resumed");
        c.on_hide();

        // ES's delay of 1 s: the snapshot's fade-in (13 frames of 16 ms
        // over 200 ms), its fade-out over the last 200 ms (13), and the
        // frame that starts the video, exactly when it starts without the
        // elision
        c.set_start_delay(1000);
        set_test_ticks(Some(10_000));
        c.on_show();
        assert!(c.video().is_start_delayed());
        assert_eq!(delay_frames(&mut c), (27, 11_008));
        c.on_hide();

        // Batocera's snapshot stays still through the delay: one frame
        c.v.batocera = true;
        set_test_ticks(Some(10_000));
        c.on_show();
        assert!(c.video().is_start_delayed());
        assert_eq!(delay_frames(&mut c), (1, 11_008));
        c.on_hide();
    }

    #[test]
    fn path_change_restarts_and_empty_path_stops() {
        let _env = TestEnv::new();
        let (mut c, calls) = fake();
        c.set_video("/a.mp4");
        c.on_show();
        take(&calls);
        c.set_video("/b.mp4");
        c.update(16);
        assert_eq!(take(&calls), ["stop", "start /b.mp4"]);
        c.set_video("");
        c.update(16);
        assert_eq!(take(&calls), ["stop"]);
    }

    #[test]
    fn screensaver_top_window_and_visibility_gate_playback() {
        let _env = TestEnv::new();
        let (mut c, calls) = fake();
        c.set_video("/a.mp4");
        c.on_show();
        take(&calls);

        c.on_screen_saver_activate();
        assert_eq!(take(&calls), ["stop"]);
        c.on_screen_saver_deactivate();
        assert_eq!(take(&calls), ["start /a.mp4"]);

        c.top_window(false);
        assert_eq!(take(&calls), ["stop"]);
        c.top_window(true);
        assert_eq!(take(&calls), ["start /a.mp4"]);

        // visibility is only looked at by manageState (update)
        c.set_visible(false);
        assert!(take(&calls).is_empty());
        c.update(16);
        assert_eq!(take(&calls), ["stop"]);
        c.set_visible(true);
        c.update(16);
        assert_eq!(take(&calls), ["start /a.mp4"]);
    }

    #[test]
    fn start_delay_fades_the_snapshot_then_starts_on_render() {
        let _env = TestEnv::new();
        let _rec = Recorder::install(320, 240);
        let theme = test_util::theme(
            r#"<view name="video"><video name="md_video"><delay>1.0</delay>
               <showSnapshotDelay>true</showSnapshotDelay></video></view>"#,
        );
        let (mut c, calls) = fake();
        c.apply_theme(&theme, "video", "md_video", theme_flags::ALL);
        assert_eq!(c.video().config().start_delay, 1000);
        assert!(c.video().config().show_snapshot_delay);
        take(&calls);

        set_test_ticks(Some(10_000));
        c.set_video("/a.mp4");
        c.on_show();
        assert!(take(&calls).is_empty());
        assert!(c.video().is_start_delayed());
        assert_eq!(c.video().fade_in(), 0.0);

        // fading in the snapshot
        c.update(100);
        assert_eq!(c.video().fade_in(), 0.5);
        // within FADE_TIME_MS of the start: the snapshot fades out
        set_test_ticks(Some(10_900));
        c.update(16);
        assert_eq!(c.video().fade_in(), 0.5);
        set_test_ticks(Some(10_950));
        c.update(16);
        assert_eq!(c.video().fade_in(), 0.25);

        // render before the deadline: still waiting
        c.render(&Transform::IDENTITY);
        assert_eq!(take(&calls), ["loop"]);
        set_test_ticks(Some(11_000));
        c.render(&Transform::IDENTITY);
        assert_eq!(take(&calls), ["start /a.mp4", "loop"]);
        assert!(!c.video().is_start_delayed());

        // hiding during a delay cancels it (stopVideo resets mStartDelayed)
        c.on_hide();
        take(&calls);
        c.on_show();
        assert!(c.video().is_start_delayed());
        c.on_hide();
        assert_eq!(take(&calls), ["stop"]);
        assert!(!c.video().is_start_delayed());
    }

    #[test]
    fn instant_power_saver_mode_skips_the_delay() {
        let _env = TestEnv::new();
        settings::set_string("PowerSaverMode", "instant");
        power_saver::update_mode();
        let theme = test_util::theme(
            r#"<view name="video"><video name="md_video"><delay>2</delay></video></view>"#,
        );
        let (mut c, calls) = fake();
        c.apply_theme(&theme, "video", "md_video", theme_flags::ALL);
        c.set_video("/a.mp4");
        c.on_show();
        assert_eq!(take(&calls), ["start /a.mp4"]);
        settings::set_string("PowerSaverMode", "disabled");
        power_saver::update_mode();
    }

    #[test]
    fn delay_needs_the_delay_flag() {
        let _env = TestEnv::new();
        let theme = test_util::theme(
            r#"<view name="video"><video name="md_video"><delay>2</delay>
               <default>./default.mp4</default>
               <showSnapshotNoVideo>true</showSnapshotNoVideo></video></view>"#,
        );
        let (mut c, _) = fake();
        c.apply_theme(&theme, "video", "md_video", theme_flags::POSITION);
        let cfg = c.video().config();
        assert_eq!(cfg.start_delay, 0);
        assert!(cfg.show_snapshot_no_video);
        assert!(cfg.default_video_path.ends_with("/default.mp4"));
        let default = cfg.default_video_path.clone();
        c.set_default_video();
        assert_eq!(c.video().video_path(), default);
    }

    #[test]
    fn theme_size_and_max_size_go_to_the_player() {
        let _env = TestEnv::new();
        test_util::screen();
        let theme = test_util::theme(
            r#"<view name="video">
               <video name="a"><pos>0.5 0.5</pos><size>0.5 0.25</size><origin>0.5 0.5</origin></video>
               <video name="b"><maxSize>0.25 0.5</maxSize></video></view>"#,
        );
        let (mut c, calls) = fake();
        c.apply_theme(&theme, "video", "a", theme_flags::ALL);
        assert_eq!(take(&calls), ["resize 640 180"]);
        assert_eq!(c.get_position().x, 640.0);
        // origin and position are mirrored on the static image
        assert_eq!(c.video().static_image().get_origin(), Vec2::new(0.5, 0.5));
        assert_eq!(c.video().static_image().get_position().y, 360.0);
        c.apply_theme(&theme, "video", "b", theme_flags::ALL);
        assert_eq!(take(&calls), ["max 320 360"]);
        // without SIZE, the player is not resized
        c.apply_theme(&theme, "video", "a", theme_flags::POSITION);
        assert!(take(&calls).is_empty());
    }

    #[test]
    fn snapshot_is_drawn_only_when_configured() {
        let _env = TestEnv::new();
        let rec = Recorder::install(64, 64);
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("snap.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .save(&png)
            .unwrap();
        let (mut c, _) = fake();
        c.set_resize(32.0, 32.0);
        c.set_image(png.to_str().unwrap());
        c.update(1000);
        assert_eq!(c.video().fade_in(), 1.0);
        c.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty(), "no snapshot without the config");

        c.v.config.show_snapshot_no_video = true;
        c.render(&Transform::IDENTITY);
        let frame = rec.frame();
        assert_eq!(frame.len(), 1);
        assert_eq!(frame[0].verts[0].col & 0xFF, 0xFF);

        // a video path hides it again (not playing, no delay)
        c.set_video("/a.mp4");
        c.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
    }

    #[test]
    fn opacity_reaches_the_static_image_and_help() {
        let _env = TestEnv::new();
        let (mut c, _) = fake();
        c.set_opacity(128);
        assert_eq!(c.get_opacity(), 128);
        assert_eq!(c.video().static_image().get_opacity(), 128);
        assert_eq!(
            c.get_help_prompts(),
            vec![("a".to_owned(), "select".to_owned())]
        );
    }

    #[test]
    fn menus_pause_and_resume_the_video() {
        let _env = TestEnv::new();
        let ((mut c, calls), _) = fake_ex(true);
        c.set_video("/a.mp4");
        c.on_show();
        assert_eq!(take(&calls), ["start /a.mp4"]);

        // a menu opens: paused, kept while it stays open
        c.top_window(false);
        assert_eq!(take(&calls), ["pause"]);
        assert!(c.is_paused() && !c.is_playing());
        c.update(16);
        assert!(take(&calls).is_empty());

        // closed: resumed, not restarted
        c.top_window(true);
        assert_eq!(take(&calls), ["resume"]);
        assert!(c.is_playing() && !c.is_paused());

        // a paused video is stopped when hidden or by the screensaver
        c.top_window(false);
        take(&calls);
        c.on_hide();
        assert_eq!(take(&calls), ["stop"]);
        assert!(!c.is_paused());
        c.top_window(true);
        c.on_show();
        assert_eq!(take(&calls), ["start /a.mp4"]);
        c.top_window(false);
        assert_eq!(take(&calls), ["pause"]);
        c.on_screen_saver_activate();
        assert_eq!(take(&calls), ["stop"]);
        c.on_screen_saver_deactivate();
        assert!(take(&calls).is_empty(), "still under the menu");
        c.top_window(true);
        assert_eq!(take(&calls), ["start /a.mp4"]);

        // a new path while paused: stopped, then the new one starts
        c.top_window(false);
        take(&calls);
        c.set_video("/b.mp4");
        c.update(16);
        assert_eq!(take(&calls), ["stop"]);
        c.top_window(true);
        assert_eq!(take(&calls), ["start /b.mp4"]);
    }

    #[test]
    fn the_end_callback_and_loops_stop_the_video() {
        let _env = TestEnv::new();
        let ((mut c, calls), at_end) = fake_ex(false);
        c.set_video("/a.mp4");
        c.on_show();
        take(&calls);

        // ES: loops forever
        at_end.set(true);
        c.render(&Transform::IDENTITY);
        assert_eq!(take(&calls), ["loop", "restart"]);

        // the callback can stop it (the boot video)
        let ends = Rc::new(std::cell::Cell::new(0));
        let n = ends.clone();
        c.set_on_video_ended(Some(Box::new(move || {
            n.set(n.get() + 1);
            n.get() < 2
        })));
        at_end.set(true);
        c.render(&Transform::IDENTITY);
        assert_eq!(take(&calls), ["loop", "restart"]);
        at_end.set(true);
        c.render(&Transform::IDENTITY);
        assert_eq!(take(&calls), ["loop", "stop"]);
        assert_eq!(ends.get(), 2);
        assert!(!c.is_playing());
        c.set_on_video_ended(None);

        // Batocera's `loops`: played once more, then forgotten
        c.update(16);
        take(&calls);
        c.v.loops = 1;
        at_end.set(true);
        c.render(&Transform::IDENTITY);
        assert_eq!(take(&calls), ["loop", "restart"]);
        at_end.set(true);
        c.render(&Transform::IDENTITY);
        assert_eq!(take(&calls), ["loop", "stop"]);
        assert_eq!(c.video().video_path(), "");
        c.update(16);
        assert!(take(&calls).is_empty(), "not started again");
    }

    #[test]
    fn batocera_video_properties() {
        let _env = TestEnv::new();
        let props = r#"<view name="video"><video name="md_video">
               <effect>size</effect><loops>2</loops><audio>false</audio>
               <enabled>false</enabled><color>FF000080</color>
               <snapshotSource>marquee</snapshotSource></video>
               <video name="plain"><delay>1</delay></video></view>"#;

        // RetroPie themes: ES's video (no start effect)
        let (mut c, _) = fake();
        let retropie = test_util::theme(
            r#"<view name="video"><video name="plain"><delay>1</delay></video></view>"#,
        );
        assert!(!retropie.is_batocera());
        c.apply_theme(&retropie, "video", "plain", theme_flags::ALL);
        let v = c.video();
        assert_eq!(v.effect(), VideoEffect::None);
        assert_eq!(v.loops(), -1);
        assert!(v.play_audio() && v.is_enabled());
        assert_eq!(v.color_shift, 0xFFFFFFFF);
        assert_eq!(v.config().snapshot_source, SnapshotSource::Image);

        let theme = test_util::theme_batocera(props);
        let (mut c, calls) = fake();
        c.apply_theme(&theme, "video", "md_video", theme_flags::ALL);
        let v = c.video();
        assert_eq!(v.effect(), VideoEffect::Size);
        assert_eq!(v.loops(), 2);
        assert!(!v.play_audio() && !v.is_enabled());
        assert_eq!(v.color_shift, 0xFF000080);
        assert_eq!(v.config().snapshot_source, SnapshotSource::Marquee);
        // disabled: never started
        take(&calls);
        c.set_video("/a.mp4");
        c.on_show();
        c.update(16);
        assert!(take(&calls).is_empty());

        // Batocera's default effect is the bump; loops reset
        c.apply_theme(&theme, "video", "plain", theme_flags::ALL);
        assert_eq!(c.video().effect(), VideoEffect::Bump);
        assert_eq!(c.video().loops(), -1);
        assert_eq!(SnapshotSource::parse("other"), SnapshotSource::Thumbnail);
    }

    #[test]
    fn start_effects_scale_the_picture_while_it_fades_in() {
        let _env = TestEnv::new();
        let (mut c, _) = fake();
        c.set_position(100.0, 50.0, 0.0);
        c.v.base.set_size_raw(Vec2::new(40.0, 20.0));
        let at = |c: &mut VideoComponent| {
            let t = c.v.picture_transform(&Transform::IDENTITY);
            (t * Vec3::new(40.0, 20.0, 0.0)).x
        };
        // no effect, no delay, or not fading: ES's transform
        c.v.fade_in = 0.5;
        assert_eq!(at(&mut c), 140.0);
        c.v.effect = VideoEffect::Size;
        assert_eq!(at(&mut c), 140.0, "needs a start delay");
        c.v.config.start_delay = 1000;
        // easeOutCubic(0.5) = 0.875
        assert!((at(&mut c) - (100.0 + 40.0 * 0.875)).abs() < 1e-3);
        // bump: sin(pi/4) + sin(pi/2)/2
        c.v.effect = VideoEffect::Bump;
        let bump = std::f32::consts::FRAC_1_SQRT_2 + 0.5;
        assert!((at(&mut c) - (100.0 + 40.0 * bump)).abs() < 1e-3);
        c.v.fade_in = 1.0;
        assert_eq!(at(&mut c), 140.0);
        assert_eq!(c.v.base.scale, 1.0, "the scale is restored");
    }

    #[test]
    fn saturation_and_round_corners_go_to_the_pictures() {
        let _env = TestEnv::new();
        test_util::screen();
        // RetroPie: nothing to apply
        let (mut c, _) = fake();
        let retropie = test_util::theme(
            r#"<view name="video"><video name="v"><size>0.5 0.25</size></video></view>"#,
        );
        c.apply_theme(&retropie, "video", "v", theme_flags::ALL);
        assert_eq!(c.video().picture_effects(), None);

        let theme = test_util::theme_batocera(
            r#"<view name="video">
                 <video name="v"><size>0.25 0.25</size><roundCorners>0.1</roundCorners>
                   <saturation>1.5</saturation></video>
                 <video name="px"><roundCorners>16</roundCorners></video>
               </view>"#,
        );
        let (mut c, _) = fake();
        c.apply_theme(&theme, "video", "v", theme_flags::ALL);
        c.v.base.set_size_raw(Vec2::new(320.0, 180.0));
        let fx = c.video().picture_effects().unwrap();
        // over-saturation kept; the radius: 10 % of the larger side
        assert_eq!(fx.saturation, 1.5);
        assert!((fx.corner.x - 0.1).abs() < 1e-6);
        assert!((fx.corner.y - 32.0 / 180.0).abs() < 1e-6);
        // the snapshot is rounded too
        assert!(c.video().static_image().has_batocera_properties());

        c.apply_theme(&theme, "video", "px", theme_flags::ALL);
        c.v.saturation = 1.0;
        c.v.base.set_size_raw(Vec2::new(320.0, 160.0));
        let fx = c.video().picture_effects().unwrap();
        assert_eq!(fx.corner, Vec2::new(16.0 / 320.0, 16.0 / 160.0));
        assert_eq!(fx.corner_outset, Vec4::ZERO);

        // negative: the corners of the box the video is centered in
        c.v.round_corners = -16.0;
        c.v.base.origin = Vec2::new(0.5, 0.0);
        c.v.target_size = Vec2::new(400.0, 160.0);
        let fx = c.video().picture_effects().unwrap();
        assert_eq!(fx.corner, Vec2::new(16.0 / 320.0, 16.0 / 160.0));
        assert_eq!(fx.corner_outset, Vec4::new(0.125, 0.0, 0.125, 0.0));
    }

    #[test]
    fn the_shader_goes_to_the_pictures_and_the_snapshot() {
        let _env = TestEnv::new();
        test_util::screen();
        let theme = test_util::theme_batocera(
            r#"<view name="video">
                 <video name="px"><size>0.25 0.25</size>
                   <shader><path>:/shaders/pixelate.glsl</path><pixelSize>4</pixelSize></shader>
                 </video>
                 <video name="crt"><shader><path>:/shaders/crt.glsl</path></shader></video>
               </view>"#,
        );
        let (mut c, _) = fake();
        c.apply_theme(&theme, "video", "px", theme_flags::ALL);
        c.v.base.set_size_raw(Vec2::new(320.0, 160.0));
        let fx = c.video().picture_effects().expect("pixelated");
        assert_eq!(fx.pixelate, Vec2::new(4.0 / 320.0, 4.0 / 160.0));
        assert_eq!(fx.tint, ImageTint::None);
        // Batocera's `mStaticImage.setCustomShader`
        assert_eq!(
            c.video().static_image().custom_shader_path(),
            Some(":/shaders/pixelate.glsl")
        );

        // not rendered on pictures: drawn as is, the snapshot keeps it
        // (an image doesn't render it either)
        let (mut c, _) = fake();
        c.apply_theme(&theme, "video", "crt", theme_flags::ALL);
        assert_eq!(c.video().picture_effects(), None);
        assert_eq!(
            c.video().static_image().custom_shader_path(),
            Some(":/shaders/crt.glsl")
        );
    }

    #[test]
    fn min_size_covers_the_box_and_crops_the_picture() {
        let _env = TestEnv::new();
        test_util::screen();
        let theme = test_util::theme_batocera(
            r#"<view name="video">
                 <video name="min"><minSize>0.25 0.25</minSize><linearSmooth>true</linearSmooth>
                   <shader><path>:/shaders/grayscale.glsl</path></shader></video>
                 <video name="size"><size>0.25 0.25</size>
                   <shader><path>:/shaders/crt.glsl</path></shader></video>
               </view>"#,
        );
        let (mut c, calls) = fake();
        c.apply_theme(&theme, "video", "min", theme_flags::ALL);
        // laid out as a box of that size
        assert_eq!(take(&calls), ["resize 320 180"]);
        assert!(c.v.target_is_min && c.v.linear_smooth);
        assert_eq!(c.v.tint, ImageTint::Grayscale { colorize: 0 });
        c.v.base.set_size_raw(Vec2::new(320.0, 180.0));
        // no picture yet: nothing cropped
        assert_eq!(c.video().picture_crop(), Vec2::ZERO);
        // a 4:3 video in a 16:9 box: scaled to 320 x 240, 30 lines cut at
        // the top and the bottom
        c.v.video_width = 640;
        c.v.video_height = 480;
        let crop = c.video().picture_crop();
        assert_eq!(crop, Vec2::new(0.0, 0.125));
        assert_eq!(c.video().picture_size(), Vec2::new(320.0, 240.0));
        let v = c.video().picture_vertices();
        assert_eq!(v[0].pos, Vec2::ZERO);
        assert_eq!(v[3].pos, Vec2::new(320.0, 180.0));
        assert_eq!(v[0].tex, Vec2::new(0.0, 0.125));
        assert_eq!(v[3].tex, Vec2::new(1.0, 0.875));
        let fx = c.video().picture_effects().unwrap();
        assert_eq!(fx.crop, crop);
        assert_eq!(fx.tint, ImageTint::Grayscale { colorize: 0 });
        // a wide video: scaled to 720 x 180, cut on the sides
        c.v.video_width = 400;
        c.v.video_height = 100;
        let crop = c.video().picture_crop();
        assert!(crop.y == 0.0 && (crop.x - (720.0 - 320.0) / 1440.0).abs() < 1e-6);
        assert!((c.video().picture_size().x - 720.0).abs() < 1e-3);

        // `size` clears it; an unrendered shader leaves no tint
        c.apply_theme(&theme, "video", "size", theme_flags::ALL);
        assert!(!c.v.target_is_min);
        assert_eq!(c.v.tint, ImageTint::None);
        assert_eq!(c.video().picture_crop(), Vec2::ZERO);
        let v = c.video().picture_vertices();
        assert_eq!(v[3].tex, Vec2::new(1.0, 1.0));

        // a RetroPie video: ES's quad
        let retropie = test_util::theme(
            r#"<view name="video"><video name="v"><size>0.25 0.25</size></video></view>"#,
        );
        let (mut c, _) = fake();
        c.apply_theme(&retropie, "video", "v", theme_flags::ALL);
        c.v.base.set_size_raw(Vec2::new(320.0, 180.0));
        c.v.video_width = 640;
        c.v.video_height = 480;
        assert!(!c.v.target_is_min && !c.v.linear_smooth);
        assert_eq!(
            c.video().picture_vertices(),
            video_vertices(Vec2::new(320.0, 180.0), c.v.fade_in, 0xFFFFFFFF)
        );
        assert_eq!(c.video().picture_effects(), None);
    }

    #[test]
    fn write_subtitle_matches_es() {
        let _env = TestEnv::new();
        let (_c, _) = fake();
        settings::set_int("ScreenSaverSwapVideoTimeout", 30000);
        write_subtitle("Game", "System", false);
        assert_eq!(
            std::fs::read_to_string(get_title_path()).unwrap(),
            "1\n00:00:01,000 --> 00:00:08,000\nGame\n<i>System</i>\n\n\
             2\n00:00:26,000 --> 00:00:30,000\nGame\n<i>System</i>\n"
        );
        write_subtitle("Game", "System", true);
        assert_eq!(
            std::fs::read_to_string(get_title_path()).unwrap(),
            "1\n00:00:01,000 --> 00:00:30,000\nGame\n<i>System</i>\n\n"
        );
        settings::set_int("ScreenSaverSwapVideoTimeout", 10000);
        write_subtitle("G", "S", false);
        assert_eq!(
            std::fs::read_to_string(get_title_path()).unwrap(),
            "1\n00:00:01,000 --> 00:00:08,000\nG\n<i>S</i>\n\n"
        );
        settings::set_int("ScreenSaverSwapVideoTimeout", 30000);
    }
}
