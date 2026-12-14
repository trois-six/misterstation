//! The FFmpeg player (feature `ffmpeg`, no ES equivalent): the
//! [`VideoPlayer`] of builds without libVLC, MiSTer included.
//!
//! It is `VideoVlcComponent` with libVLC replaced by [`Session`]: the same
//! functions, in the same order, with the same effects on the
//! [`VideoBase`] state (`mIsPlaying`, `mFadeIn`, `mVideoWidth`, `mSize`...),
//! so views and the screensaver see no difference:
//!
//! | VLC component | here |
//! |---|---|
//! | `libvlc_media_new_path` + async parse | [`Session::open`] (probe on the decoder thread) |
//! | `handleParsing` polls `libvlc_media_get_parsed_status` | polls [`Session::phase`] |
//! | `onMediaParsed`: video track size, `VlcScreenSaverResolution`, subtitle file removal, `PowerSaver::pause`, `setupContext`, `setMuteMode`, play | same, [`Session::play`] |
//! | lock/unlock callbacks + `initFromPixels` each render | the due picture ([`crate::core::video::pacing`]) uploaded into the texture |
//! | `handleLooping`: on `libvlc_Ended`, `setMuteMode` and play again | on [`Phase::Ended`], same, [`Session::restart`] |
//! | `stopVideo`: player released on the cleanup thread, `PowerSaver::resume` | [`Session::stop`] (the thread releases itself), `PowerSaver::resume` |
//! | `--sub-file` subtitles drawn by libVLC | [`SubtitleOverlay`] |
//! | the subtitle file next to the media (`sub-autodetect-file`) | read by the decoder thread ([`Sidecar`]): `<video base name>.srt`, libVLC's whole detection for the boot video ([`VideoPlayer::set_sidecar_detection`]) |
//!
//! Pictures are converted at the size the video is drawn at (`mSize`,
//! never above the video's own size), so the DE10-Nano never scales on the
//! CPU twice and a small view decodes into a small texture.
//!
//! MiSTer with MiSTerStation's menu core (`app::mister::compositor`): while
//! the picture is drawn as a plain axis-aligned quad (a grey vertex color,
//! no rotation, no screen effect, no picture effect but Batocera's
//! `saturation` and `roundCorners`), the player takes the FPGA's video
//! layer: the decoder copies the YUV planes into the compositor's buffers,
//! each due picture is shown by the layer, and the quad is drawn as the
//! renderer's video key (the UI transparent there, by the alpha the video
//! shows through). The saturation goes into the layer's colour matrix, the
//! rounded corners into the key, drawn through the alpha they give the
//! picture ([`KeyMask`]). Anything else, or another player holding the
//! layer, stays on the RGBA texture.

use std::rc::Rc;
use std::sync::Arc;

use super::audio_out::{self, AudioRing};
use super::decoder::{FpgaTarget, Phase, Session};
use super::subtitles::{self, Cue, Sidecar};
use crate::app::mister::compositor::abi::{CSC_BT601_FULL, CSC_BT601_LIMITED, SATURATION_ONE};
use crate::app::mister::compositor::{self, Compositor, Placement};
use crate::core::components::video_component::{
    EndAction, VideoBase, VideoComponent, VideoPlayer, remove_title_path,
};
use crate::core::gui_component::GuiComponent;
use crate::core::math::{self, Transform, Vec2, Vec3};
use crate::core::power_saver;
use crate::core::renderer::effects::PictureEffects;
use crate::core::renderer::{self, Halved, TextureRef, TextureType, Vertex};
use crate::core::resources::font::{Alignment, Font, TextCache};
use crate::core::settings;

use crate::core::components::video_vlc_component::{is_muted, resized, screensaver_video_size};

/// `VideoContext`: the texture the pictures are uploaded into.
struct VideoContext {
    texture: TextureRef,
    width: u32,
    height: u32,
    valid: bool,
}

/// MiSTer: the alpha the picture's rounded corners give it, at the size
/// the pictures would be converted to: the video key is drawn through it
/// as the picture would be ([`renderer::draw_video_key`]), so the video
/// shows where the picture's pixels would be drawn, and the UI's layers
/// in the corners.
struct KeyMask {
    texture: TextureRef,
    width: u32,
    height: u32,
    effects: PictureEffects,
}

/// The `VideoFfmpegComponent` part of a [`VideoComponent`].
pub struct VideoFfmpegComponent {
    /// The `--sub-file` of `setupVLC`.
    subtitles: String,
    /// `mMedia`.
    media: Option<Arc<Session>>,
    /// `mMediaPlayer != nullptr`.
    player_started: bool,
    context: Option<VideoContext>,
    media_parsing: bool,
    /// The `:no-audio` media option was added (it stays, like VLC's).
    no_audio: bool,
    ring: Option<Arc<AudioRing>>,
    audio_started: bool,
    overlay: SubtitleOverlay,
    /// Batocera's `isPaused`: the session is kept, its last picture shown.
    paused: bool,
    /// `OptimizeVideo` when the media was parsed: pictures converted at
    /// the drawn size (else at the video's own size).
    optimize: bool,
    /// The picture effects given to the session (Batocera's `saturation`
    /// and `roundCorners`), applied on the decoder thread.
    effects: Option<PictureEffects>,
    /// libVLC's `sub-autodetect-file`: the subtitle file next to the media
    /// is drawn when the `--sub-file` gives none: `<video base name>.srt`
    /// ([`Sidecar::Exact`]), or libVLC's whole detection for the boot
    /// video ([`Sidecar::Detect`], its `splash.srt`).
    sidecar: Sidecar,
    /// The cues of the subtitle file beside the media playing, read by the
    /// decoder thread when it opened the media (kept for the loops).
    sidecar_cues: Vec<Cue>,
    /// MiSTer: the FPGA compositor whose video layer this player holds.
    fpga: Option<Arc<Compositor>>,
    /// The last picture shown went to the compositor's layer (else into
    /// the texture).
    fpga_shown: bool,
    /// This player's id for the compositor.
    owner: u64,
    /// The rounded corners' mask of the key, while the layer shows a
    /// picture with them.
    mask: Option<KeyMask>,
}

impl VideoFfmpegComponent {
    /// `VideoVlcComponent(window, subtitles)`.
    pub fn new_component(subtitles: &str) -> VideoComponent {
        VideoComponent::new(Box::new(Self::player(subtitles)))
    }

    /// Batocera's `new VideoVlcComponent(window)` of the theme extras
    /// (`VideoComponent::new_extra`): no subtitles.
    pub fn new_extra() -> VideoComponent {
        VideoComponent::new_extra(Box::new(Self::player("")))
    }

    fn player(subtitles: &str) -> Self {
        VideoFfmpegComponent {
            subtitles: subtitles.to_owned(),
            media: None,
            player_started: false,
            context: None,
            media_parsing: false,
            no_audio: false,
            ring: None,
            audio_started: false,
            overlay: SubtitleOverlay::default(),
            paused: false,
            optimize: true,
            effects: None,
            sidecar: Sidecar::Exact,
            sidecar_cues: Vec::new(),
            fpga: None,
            fpga_shown: false,
            owner: compositor::new_owner(),
            mask: None,
        }
    }

    /// libVLC's `LoadSlaves` when the input starts: the `--sub-file` (the
    /// screensaver's), which wins when it loads; else (the gamelist
    /// removed it, or none) the cues of the subtitle file beside the
    /// media, read by the decoder thread.
    fn load_subtitles(&mut self) {
        if !self.overlay.load(&self.subtitles) && !self.sidecar_cues.is_empty() {
            self.overlay.set_cues(self.sidecar_cues.clone());
        }
    }

    /// `resize`.
    fn resize(v: &mut VideoBase) {
        let texture_size = Vec2::new(v.video_width as f32, v.video_height as f32);

        if texture_size == Vec2::ZERO {
            return;
        }

        let size = resized(texture_size, v.target_size, v.target_is_max);
        v.base.set_size_raw(size);

        v.on_size_changed();
    }

    /// The size pictures are converted to: the drawn size, at most the
    /// video's (Batocera's `OptimizeVideo`); the video's own size when the
    /// setting is off. With Batocera's `linearSmooth`, the drawn size even
    /// when larger: the scaler interpolates the magnified picture (the
    /// renderer would sample it with ES's nearest filter).
    fn output_size(&self, v: &VideoBase) -> (u32, u32) {
        self.output_size_halved(v, None)
    }

    /// MiSTerStation (MiSTer's menu core): the size pictures are converted
    /// to for the frames drawn now. While a full-screen motion is drawn at
    /// half the resolution (`renderer::frame_halved`: the software
    /// renderer's half-size frames and its rasterizer's, which the menu
    /// core scales 2x), a picture converted at the drawn size
    /// ([`output_size`](Self::output_size)) is drawn at half that size:
    /// it is converted at the size those frames draw it, halved along
    /// their halved axes. Half the pixels converted (each axis), copied
    /// into the texture and, by the rasterizer, uploaded to the core's
    /// memory each picture; and the half-size frame samples it at a texel
    /// a pixel (as a 1080p frame samples a picture converted at its drawn
    /// size) instead of every other texel. The video's own size (the
    /// setting off) is kept. The pictures already converted (at most
    /// [`QUEUE_FRAMES`](super::decoder::QUEUE_FRAMES)) keep their size:
    /// after a motion, the first frames at the full size may still show
    /// one converted for its half-size frames (a deviation of the motion's
    /// frames, see `docs/porting/core-video.md`).
    fn frame_output_size(&self, v: &VideoBase) -> (u32, u32) {
        let halved = renderer::frame_halved();
        // (perf-stats builds: `MISTERSTATION_PERF_OFF=video-half` converts
        // them at the full size, the board's comparison)
        #[cfg(feature = "perf-stats")]
        let halved = halved.filter(|_| !crate::core::perf_stats::off("video-half"));
        self.output_size_halved(v, halved)
    }

    /// [`output_size`](Self::output_size) when the frames are drawn at half
    /// the resolution along the axes `halved` names (`None`: the full one).
    fn output_size_halved(&self, v: &VideoBase, halved: Option<Halved>) -> (u32, u32) {
        if !self.optimize && !v.linear_smooth {
            return (v.video_width.max(1), v.video_height.max(1));
        }
        // the whole picture's size (larger than the box with `minSize`)
        let mut size = v.picture_size();
        if let Some(h) = halved {
            // (the size drawn in those frames, rounded once)
            size = Vec2::new(
                if h.x() { size.x * 0.5 } else { size.x },
                if h.y() { size.y * 0.5 } else { size.y },
            );
        }
        if v.linear_smooth {
            size = super::limit_smooth_size(size);
        }
        let fit = |s: f32, max: u32| -> u32 {
            let s = math::round(s);
            if s.is_nan() || s < 1.0 {
                max
            } else if v.linear_smooth {
                s as u32
            } else {
                (s as u32).clamp(1, max.max(1))
            }
        };
        (fit(size.x, v.video_width), fit(size.y, v.video_height))
    }

    /// `setupContext`.
    fn setup_context(&mut self, v: &mut VideoBase) {
        if self.context.is_none() {
            Self::resize(v);
            let (w, h) = self.output_size(v);
            self.context = Some(VideoContext {
                texture: renderer::create_texture(TextureType::Rgba, true, false, w, h, None),
                width: w,
                height: h,
                valid: true,
            });
        }
    }

    /// `handleParsing`.
    fn handle_parsing(&mut self, v: &mut VideoBase) {
        if !self.media_parsing {
            return;
        }
        let Some(media) = &self.media else { return };

        // Poll — not yet parsed, come back next frame
        let phase = media.phase();
        if phase == Phase::Opening {
            return;
        }

        self.media_parsing = false;
        self.on_media_parsed(v, phase);
    }

    /// `onMediaParsed`.
    fn on_media_parsed(&mut self, v: &mut VideoBase, phase: Phase) {
        if let Phase::Opened(info) = phase {
            v.video_width = info.width.max(0) as u32;
            v.video_height = info.height.max(0) as u32;
        }

        // Make sure we found a valid video track
        if v.video_width > 0 && v.video_height > 0 {
            let has_audio = matches!(phase, Phase::Opened(i) if i.has_audio != 0);
            if v.screensaver_mode {
                let resolution = settings::get_string("VlcScreenSaverResolution");
                (v.video_width, v.video_height) = screensaver_video_size(
                    v.video_width,
                    v.video_height,
                    &resolution,
                    renderer::get_screen_width(),
                    renderer::get_screen_height(),
                );
            } else {
                remove_title_path();
            }
            self.optimize = settings::get_bool("OptimizeVideo");
            power_saver::pause();
            self.setup_context(v);

            // Setup the media player
            self.set_mute_mode(v);
            if !self.no_audio && has_audio {
                let ring = AudioRing::new();
                if audio_out::claim(&ring) {
                    self.ring = Some(ring);
                }
            }
            self.audio_started = false;
            if let (Some(media), Some(c)) = (&self.media, &self.context) {
                media.play(c.width, c.height, self.ring.clone());
            }
            self.player_started = true;
            // libVLC reads the --sub-file (or the sidecar file) when the
            // input starts
            if let Some(media) = &self.media {
                self.sidecar_cues = media.take_sidecar_cues();
            }
            self.load_subtitles();

            // Update the playing state
            v.on_video_started();

            if self.ring.is_some() {
                super::notify_playing(true);
            }
        }
    }

    /// `setMuteMode`.
    fn set_mute_mode(&mut self, v: &VideoBase) {
        if is_muted(v.screensaver_mode, v.play_audio) {
            self.no_audio = true;
        }
    }

    /// Stops the sound of the current playback.
    fn release_audio(&mut self) {
        if let Some(ring) = self.ring.take() {
            ring.close();
            audio_out::release(&ring);
            super::notify_playing(false);
        }
    }

    /// MiSTer: where the FPGA compositor can show the picture this frame,
    /// with the compositor: a plain quad (axis-aligned on the screen, not
    /// mirrored, one grey vertex color, no picture effect but a
    /// `saturation` the colour matrix takes and `roundCorners`) while the
    /// core can compose a video ([`compositor::video_compositor`]).
    fn fpga_placement(
        v: &VideoBase,
        vertices: &[Vertex; 4],
        picture: &Transform,
    ) -> Option<(Arc<Compositor>, Placement)> {
        let comp = compositor::video_compositor()?;
        let mut saturation = SATURATION_ONE;
        if let Some(fx) = v.picture_effects() {
            if !fx.saturation_and_corners_only() {
                return None;
            }
            // (as the software path takes it: 8-bit fixed point)
            saturation = (fx.saturation.max(0.0) * SATURATION_ONE as f32) as i32;
            if CSC_BT601_LIMITED.saturated(saturation).is_none()
                || CSC_BT601_FULL.saturated(saturation).is_none()
            {
                return None;
            }
        }
        let col = vertices[0].col;
        let grey = (col >> 24) == (col >> 16) & 0xFF && (col >> 16) & 0xFF == (col >> 8) & 0xFF;
        if !grey || vertices.iter().any(|v| v.col != col) {
            return None;
        }
        // the quad's corners: top-left, bottom-left, top-right, bottom-right
        // (in the screen's pixels: inside a Sinden border's screen margin,
        // where the margin shows them)
        let picture = renderer::screen_transform(picture);
        let p = vertices.map(|v| picture.apply2(v.pos));
        let t = vertices.map(|v| v.tex);
        let same = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let aligned = same(p[0].x, p[1].x)
            && same(p[2].x, p[3].x)
            && same(p[0].y, p[2].y)
            && same(p[1].y, p[3].y)
            && same(t[0].x, t[1].x)
            && same(t[2].x, t[3].x)
            && same(t[0].y, t[2].y)
            && same(t[1].y, t[3].y);
        if !aligned || p[3].x <= p[0].x || p[3].y <= p[0].y {
            return None;
        }
        Some((
            comp,
            Placement {
                rect: [p[0].x, p[0].y, p[3].x, p[3].y],
                tex: [t[0].x, t[0].y, t[3].x, t[3].y],
                clip: renderer::scissor(),
                saturation,
            },
        ))
    }

    /// Takes the compositor's video layer (`Some`) or gives it back, and
    /// tells the decoder where the pictures go.
    fn use_fpga(&mut self, comp: Option<&Arc<Compositor>>) {
        if let (Some(held), Some(c)) = (&self.fpga, comp)
            && Arc::ptr_eq(held, c)
        {
            return;
        }
        if self.fpga.is_none() && comp.is_none() {
            return;
        }
        if let Some(old) = self.fpga.take() {
            old.release_video(self.owner);
            self.fpga_shown = false;
        }
        if let Some(c) = comp
            && c.claim_video(self.owner)
        {
            self.fpga = Some(c.clone());
        }
        if let Some(media) = &self.media {
            media.set_fpga(self.fpga.as_ref().map(|c| FpgaTarget {
                comp: c.clone(),
                owner: self.owner,
            }));
        }
    }

    /// Gives the compositor's video layer back (the video stops).
    fn release_fpga(&mut self) {
        if let Some(c) = self.fpga.take() {
            c.release_video(self.owner);
        }
        self.fpga_shown = false;
        self.mask = None;
    }

    /// The key's mask for a picture converted at `width` x `height` with
    /// `effects` (`None` without rounded corners): made again when they
    /// change.
    fn key_mask(
        &mut self,
        width: u32,
        height: u32,
        effects: Option<PictureEffects>,
    ) -> Option<&TextureRef> {
        let Some(effects) = effects.filter(|fx| fx.corner != Vec2::ZERO) else {
            self.mask = None;
            return None;
        };
        let same = |m: &KeyMask| {
            (m.width, m.height) == (width, height)
                && (m.effects.corner, m.effects.crop) == (effects.corner, effects.crop)
        };
        if !self.mask.as_ref().is_some_and(same) {
            self.mask = effects
                .corner_mask(width as usize, height as usize)
                .map(|alpha| KeyMask {
                    texture: renderer::create_texture(
                        TextureType::Alpha,
                        true,
                        false,
                        width,
                        height,
                        Some(&alpha),
                    ),
                    width,
                    height,
                    effects,
                });
        }
        self.mask.as_ref().map(|m| &m.texture)
    }

    /// Uploads the picture due now, if any (`initFromPixels`); a picture
    /// in the FPGA compositor's buffer goes to its video layer.
    fn upload_frame(&mut self) {
        self.show_due_picture();
    }

    /// [`upload_frame`](Self::upload_frame): whether a picture went to the
    /// compositor's layer (`Some(true)`), into the texture (`Some(false)`),
    /// or none was due (`None`).
    fn show_due_picture(&mut self) -> Option<bool> {
        let (Some(media), Some(c)) = (&self.media, &mut self.context) else {
            return None;
        };
        let (fpga, owner) = (self.fpga.as_ref(), self.owner);
        let mut to_fpga = None;
        let shown = media.show_due_frame(|f| {
            if let Some(p) = f.fpga.take() {
                // (dropped, its buffer freed, once the layer was given up)
                if let Some(comp) = fpga {
                    comp.show(owner, p.slot, p.info);
                    to_fpga = Some(true);
                }
                return;
            }
            to_fpga = Some(false);
            #[cfg(feature = "perf-stats")]
            let copy_start = std::time::Instant::now();
            if (f.width, f.height) != (c.width, c.height) {
                // the drawn size changed: a texture of the new size
                c.texture = renderer::create_texture(
                    TextureType::Rgba,
                    true,
                    false,
                    f.width,
                    f.height,
                    None,
                );
                c.width = f.width;
                c.height = f.height;
            }
            // the renderer's texels go into the texture as they are, the
            // texture's previous ones back to the decoder for its next
            // picture (a 467x368 picture's copy took 7 ms of the UI thread
            // on the DE10-Nano); RGBA bytes, or a texture that cannot take
            // them, are copied
            let swapped = f.argb && renderer::swap_texture_argb(&c.texture, &mut f.data, f.opaque);
            if !swapped {
                let data: &[u8] = bytemuck::cast_slice(&f.data);
                if f.argb {
                    renderer::update_texture_argb(&c.texture, 0, 0, f.width, f.height, data);
                } else {
                    renderer::update_texture(&c.texture, 0, 0, f.width, f.height, data);
                }
            }
            #[cfg(feature = "perf-stats")]
            super::decoder::stats::add(
                &super::decoder::stats::COPY_US,
                copy_start.elapsed().as_micros() as i64,
            );
        });
        if let Some(to_fpga) = to_fpga {
            self.fpga_shown = to_fpga;
        }
        if shown && !self.audio_started {
            self.audio_started = true;
            if let Some(ring) = &self.ring {
                ring.start();
            }
        }
        to_fpga
    }

    /// MiSTer: whether the decoder thread shows the compositor's pictures
    /// itself ([`Session::set_direct`]).
    fn set_direct(&self, direct: bool) {
        // (perf-stats builds: `MISTERSTATION_PERF_OFF=video-direct` leaves
        // the pictures to the UI's frames, the board's comparison)
        #[cfg(feature = "perf-stats")]
        let direct = direct && !crate::core::perf_stats::off("video-direct");
        if let Some(media) = &self.media {
            media.set_direct(direct);
        }
    }
}

impl VideoPlayer for VideoFfmpegComponent {
    /// MiSTer: while the FPGA compositor's layer shows the pictures
    /// through the key the last rendered frame drew, nothing on the UI's
    /// frame changes from one picture to the next. The picture due goes to
    /// the core from here, placed where that frame drew the video, and no
    /// frame is asked for (one is rendered when something else changes,
    /// and at least every 250 ms): the frames that recorded and compared
    /// the same display list on every loop are skipped, the output stays
    /// the same. Anything else (a fade, subtitles, the end of the media,
    /// a picture back in the texture...) asks for frames as before.
    ///
    /// Once a picture was published so, the decoder thread shows the next
    /// ones itself, each at its time ([`Session::set_direct`]): the UI's
    /// loop, held on several refreshes while something else on the screen
    /// changes with slow frames, took one picture per loop and dropped the
    /// others (Alekfull-ARTFLIX's system view showed 15 of its video's 30
    /// pictures a second).
    fn needs_frame(&mut self, v: &mut VideoBase) -> bool {
        let steady = v.is_playing
            && !self.paused
            && self.player_started
            && self.fpga_shown
            && v.fade_in >= 1.0
            && !self.overlay.has_cues()
            && self
                .media
                .as_ref()
                .is_some_and(|m| m.phase() == Phase::Playing);
        let Some(comp) = self.fpga.clone().filter(|_| steady) else {
            self.set_direct(false);
            return true;
        };
        if !comp.has_picture(self.owner) || self.show_due_picture() == Some(false) {
            self.set_direct(false);
            return true;
        }
        // the decoder thread then shows the next pictures itself, at their
        // time, whatever the pace of the UI's frames (`Session::set_direct`)
        let published = comp.publish_unrendered(self.owner);
        self.set_direct(published);
        !published
    }

    fn render(&mut self, v: &mut VideoBase, parent_trans: &Transform) {
        if !v.is_visible() {
            return;
        }

        // Poll for async media parsing completion each frame
        self.handle_parsing(v);

        v.render(self, parent_trans);
        let trans = *parent_trans * v.get_transform();
        // ES quirk: the children were already rendered by
        // VideoComponent::render and are rendered a second time.
        v.base.render_children(&trans);
        renderer::set_matrix(&trans);

        // Batocera: a paused video keeps showing its last picture
        if (v.is_playing || self.paused) && self.context.as_ref().is_some_and(|c| c.valid) {
            let size = v.base.size();
            let vertices = v.picture_vertices();
            let picture = v.picture_transform(parent_trans);
            renderer::set_matrix(&picture);

            // MiSTer: the FPGA compositor's video layer when it can show
            // the picture
            let fpga = Self::fpga_placement(v, &vertices, &picture);
            self.use_fpga(fpga.as_ref().map(|(c, _)| c));

            if !self.paused {
                // Follow the drawn size (in the frames drawn now)
                let wanted = self.frame_output_size(v);
                let effects = v.picture_effects();
                if let Some(media) = &self.media {
                    if media.output_size() != wanted {
                        media.set_output_size(wanted.0, wanted.1);
                    }
                    if effects != self.effects {
                        media.set_effects(effects);
                        self.effects = effects;
                    }
                }

                // Build a texture for the video frame
                self.upload_frame();
            }
            if v.picture_hidden() {
                return;
            }
            let texture = self.context.as_ref().map(|c| c.texture.clone());

            // Render it (Batocera's video texture is `linear` with
            // `linearSmooth`), with its `<shader>`'s shapes; on MiSTer's
            // compositor, the key the layer shows through
            match (&self.fpga, fpga) {
                (Some(comp), Some((_, placement)))
                    if self.fpga_shown && comp.has_picture(self.owner) =>
                {
                    comp.place(self.owner, placement);
                    let (w, h) = self.output_size(v);
                    let mask = self.key_mask(w, h, v.picture_effects());
                    v.draw_picture_key(&vertices, mask);
                }
                _ => {
                    self.mask = None;
                    v.draw_picture(&vertices, texture.as_ref(), v.linear_smooth);
                }
            }

            // The subtitles libVLC would draw into the picture
            let clock = self.media.as_ref().and_then(|m| m.clock_us());
            if let Some(clock) = clock {
                self.overlay.render(&picture, size, v.fade_in, clock / 1000);
            }
        } else {
            v.render_snapshot(parent_trans);
        }
    }

    fn set_resize(&mut self, v: &mut VideoBase, width: f32, height: f32) {
        v.target_size = Vec2::new(width, height);
        v.target_is_max = false;
        v.static_image.set_resize(width, height);
        Self::resize(v);
    }

    fn set_max_size(&mut self, v: &mut VideoBase, width: f32, height: f32) {
        v.target_size = Vec2::new(width, height);
        v.target_is_max = true;
        v.static_image.set_max_size(width, height);
        Self::resize(v);
    }

    fn start_video(&mut self, v: &mut VideoBase) {
        if !v.is_playing && !self.media_parsing {
            v.video_width = 0;
            v.video_height = 0;

            let path = v.video_path.clone();
            // Make sure we have a video path
            if !path.is_empty() {
                // Set the video that we are going to be playing so we don't attempt to restart it
                v.playing_video_path = v.video_path.clone();
                v.current_loop = 0;
                self.paused = false;

                // ES bug fixed: a media parsed without a video track is
                // replaced without being released (a leak); here its
                // (finished) session is stopped.
                if let Some(old) = self.media.take() {
                    old.stop();
                }

                // Open the media: start async parse — we will poll for
                // completion in handleParsing()
                self.media = Some(Session::open_with(&path, self.sidecar));
                self.sidecar_cues.clear();
                // Batocera: a playlist's video skips its first 0.7 s
                if let Some(media) = &self.media {
                    media.set_start_us(v.start_time_us());
                }
                self.effects = None;
                self.media_parsing = true;
            }
        }
    }

    fn stop_video(&mut self, v: &mut VideoBase) {
        v.is_playing = false;
        v.start_delayed = false;
        v.playing_video_path.clear();
        self.paused = false;
        // If we were mid-parse with no player yet, cancel the parse (the
        // decoder thread gives up by itself, never stalling the UI).
        if self.media_parsing && self.media.is_some() {
            if let Some(media) = self.media.take() {
                media.stop();
            }
            self.media_parsing = false;
            return;
        }
        self.media_parsing = false;
        // Release the player: the decoder thread frees everything itself.
        if self.player_started {
            if let Some(media) = self.media.take() {
                media.stop();
            }
            self.player_started = false;
            self.context = None;
            self.release_fpga();
            self.release_audio();
            self.overlay.clear();
            power_saver::resume();
        }
    }

    fn handle_looping(&mut self, v: &mut VideoBase) {
        if v.is_playing && self.player_started {
            let ended = self
                .media
                .as_ref()
                .is_some_and(|m| m.phase() == Phase::Ended);
            if ended {
                // Batocera: the theme's `loops`, then the end callback
                match v.on_end_reached() {
                    EndAction::StopAndForget => {
                        self.stop_video(v);
                        v.forget_video();
                        return;
                    }
                    EndAction::Stop => {
                        self.stop_video(v);
                        return;
                    }
                    EndAction::Restart => {}
                }
                self.set_mute_mode(v);
                if self.no_audio {
                    self.release_audio();
                }
                if let Some(ring) = &self.ring {
                    ring.clear();
                }
                self.audio_started = false;
                if let Some(media) = &self.media {
                    media.restart(self.ring.is_some());
                }
                self.load_subtitles();
            }
        }
    }

    fn pause_video(&mut self, v: &mut VideoBase) {
        if !v.is_playing && !v.start_delayed {
            return;
        }
        v.is_playing = false;
        v.start_delayed = false;

        let Some(media) = self.media.as_ref().filter(|_| self.player_started) else {
            self.stop_video(v);
            return;
        };
        media.pause();
        // the output goes back to the sounds of the menu meanwhile
        if let Some(ring) = &self.ring {
            ring.pause();
            audio_out::release(ring);
            super::notify_playing(false);
        }
        self.paused = true;
        power_saver::resume();
    }

    fn resume_video(&mut self, v: &mut VideoBase) {
        if v.is_playing || !self.paused {
            return;
        }
        self.paused = false;
        v.is_playing = true;
        // the clock first: the sound joins the picture where it resumed
        if let Some(media) = &self.media {
            media.resume();
        }
        if let Some(ring) = self.ring.clone() {
            if audio_out::claim(&ring) {
                if self.audio_started {
                    match self.media.as_ref().and_then(|m| m.clock_origin()) {
                        Some(origin) => ring.resume(origin),
                        None => ring.start(),
                    }
                }
                super::notify_playing(true);
            } else {
                // no output any more (the device taken by another program):
                // the video goes on silent, instead of its decoder waiting
                // for a ring nothing plays (the picture froze)
                ring.close();
                self.ring = None;
                if let Some(media) = &self.media {
                    media.drop_audio();
                }
            }
        }
        power_saver::pause();
    }

    fn is_paused(&self) -> bool {
        self.paused
    }

    fn set_sidecar_detection(&mut self, full: bool) {
        self.sidecar = if full {
            Sidecar::Detect
        } else {
            Sidecar::Exact
        };
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Draws the `--sub-file` cues over the picture as libVLC does: white
/// text with a black outline, centered at the bottom, its height 6.25 % of
/// the picture's (VLC's default relative font size).
#[derive(Default)]
pub struct SubtitleOverlay {
    cues: Vec<Cue>,
    /// The cue the caches hold, and the font size they were built at.
    built: Option<(usize, i32, i32)>,
    font: Option<Rc<Font>>,
    text: TextCache,
    outline: TextCache,
    color: u32,
}

impl SubtitleOverlay {
    /// Reads the subtitle file (nothing when empty or missing): whether it
    /// gave cues.
    pub fn load(&mut self, path: &str) -> bool {
        if path.is_empty() {
            self.clear();
            return false;
        }
        self.load_path(std::path::Path::new(path))
    }

    /// [`load`](Self::load) of a path, decoded as libVLC does
    /// ([`subtitles::decode`]).
    pub fn load_path(&mut self, path: &std::path::Path) -> bool {
        self.set_cues(subtitles::read_cues(path));
        self.has_cues()
    }

    /// Shows `cues` (already read).
    pub fn set_cues(&mut self, cues: Vec<Cue>) {
        self.clear();
        self.cues = cues;
    }

    pub fn clear(&mut self) {
        self.cues.clear();
        self.built = None;
    }

    /// Whether cues are loaded.
    pub fn has_cues(&self) -> bool {
        !self.cues.is_empty()
    }

    fn render(&mut self, trans: &Transform, size: Vec2, fade_in: f32, t_ms: i64) {
        if self.cues.is_empty() {
            return;
        }
        let Some(cue) = subtitles::active(&self.cues, t_ms) else {
            return;
        };
        let index = self
            .cues
            .iter()
            .position(|c| std::ptr::eq(c, cue))
            .unwrap_or(0);
        let font_size = (math::round(size.y * 0.0625) as i32).max(1);
        let width = math::round(size.x) as i32;
        if self.built != Some((index, font_size, width)) {
            let text = cue
                .lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let font = Font::get(font_size, Font::get_default_path());
            self.text = font.build_text_cache(
                &text,
                Vec2::ZERO,
                0xFFFFFFFF,
                size.x,
                Alignment::Center,
                1.0,
            );
            self.outline = font.build_text_cache(
                &text,
                Vec2::ZERO,
                0x000000FF,
                size.x,
                Alignment::Center,
                1.0,
            );
            self.color = 0xFFFFFFFF;
            self.font = Some(font);
            self.built = Some((index, font_size, width));
        }
        let Some(font) = self.font.clone() else {
            return;
        };

        // the picture fades in from black, its subtitles too
        let f = (math::clamp(0.0, 1.0, fade_in) * 255.0) as u32;
        let color = (f << 24) | (f << 16) | (f << 8) | 255;
        if color != self.color {
            self.text.set_color(color);
            self.color = color;
        }

        let text_h = self.text.metrics.size.y;
        let y = size.y - text_h - (font_size as f32 * 0.5);
        let o = (font_size as f32 / 16.0).max(1.0);
        for (dx, dy) in [(-o, 0.0), (o, 0.0), (0.0, -o), (0.0, o)] {
            let mut t = *trans;
            t.translate(Vec3::new(dx, y + dy, 0.0));
            renderer::set_matrix(&t);
            font.render_text_cache(Some(&self.outline));
        }
        let mut t = *trans;
        t.translate(Vec3::new(0.0, y, 0.0));
        renderer::set_matrix(&t);
        font.render_text_cache(Some(&self.text));
        renderer::set_matrix(trans);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::core::components::test_util::Recorder;
    use crate::core::components::video_component::tests::TestEnv;
    use crate::core::components::video_component::{get_title_path, write_subtitle};
    use crate::core::renderer::Pixels;

    fn fixture(name: &str) -> String {
        format!("{}/tests/fixtures/video/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn center_pixel(tex: &TextureRef) -> u32 {
        match &*tex.pixels() {
            Pixels::Rgba(p) => p[p.len() / 2 + tex.width() as usize / 2],
            Pixels::Alpha(_) => 0,
        }
    }

    /// Renders frames until `until` is true or `test_support::WAIT` passed.
    fn pump(
        c: &mut VideoComponent,
        rec: &Recorder,
        mut until: impl FnMut(&mut VideoComponent, &[renderer::DrawCmd]) -> bool,
    ) -> bool {
        let start = Instant::now();
        while start.elapsed() < crate::test_support::WAIT {
            c.update(16);
            c.render(&Transform::IDENTITY);
            let frame = rec.frame();
            if until(c, &frame) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        false
    }

    #[test]
    fn linear_smooth_output_sizes_are_bounded() {
        let _env = TestEnv::new();
        let mut c = VideoFfmpegComponent::new_component("");
        let player = VideoFfmpegComponent::player("");
        c.v.video_width = 64;
        c.v.video_height = 48;
        c.v.linear_smooth = true;
        // magnified to the drawn size
        c.v.base.set_size_raw(Vec2::new(640.0, 480.0));
        assert_eq!(player.output_size(&c.v), (640, 480));
        // a 65536x65536 box (0 bytes in 32-bit arithmetic): the limit
        c.v.base.set_size_raw(Vec2::new(65536.0, 65536.0));
        assert_eq!(player.output_size(&c.v), (4096, 4096));
        c.v.base.set_size_raw(Vec2::new(1e9, 1e6));
        assert_eq!(player.output_size(&c.v), (4096, 4));
        c.v.base.set_size_raw(Vec2::new(f32::NAN, 480.0));
        assert_eq!(player.output_size(&c.v), (4096, 480));
    }

    /// MiSTerStation: while the frames are drawn at half the resolution
    /// (a full-screen motion on MiSTer's menu core), the pictures that
    /// follow the drawn size are converted at the size those frames draw
    /// them, along each halved axis; the video's own size is kept.
    #[test]
    fn pictures_follow_the_frames_drawn_at_half_the_resolution() {
        let _env = TestEnv::new();
        let mut c = VideoFfmpegComponent::new_component("");
        let mut player = VideoFfmpegComponent::player("");
        c.v.video_width = 1920;
        c.v.video_height = 1080;
        // Hypermax-Plus-PixN's video box at 1080p
        c.v.base.set_size_raw(Vec2::new(933.12, 736.56));
        player.optimize = true;
        renderer::set_frame_halved(None);
        assert_eq!(player.frame_output_size(&c.v), (933, 737));
        renderer::set_frame_halved(Some(Halved::Both));
        assert_eq!(player.frame_output_size(&c.v), (467, 368));
        // the setup and the FPGA key's mask keep the full size
        assert_eq!(player.output_size(&c.v), (933, 737));
        renderer::set_frame_halved(Some(Halved::Columns));
        assert_eq!(player.frame_output_size(&c.v), (467, 737));
        renderer::set_frame_halved(Some(Halved::Rows));
        assert_eq!(player.frame_output_size(&c.v), (933, 368));
        // never more than the video's size, never 0
        c.v.base.set_size_raw(Vec2::new(4000.0, 1.0));
        renderer::set_frame_halved(Some(Halved::Both));
        assert_eq!(player.frame_output_size(&c.v), (1920, 1));
        // `linearSmooth`: the drawn size, halved
        c.v.linear_smooth = true;
        c.v.base.set_size_raw(Vec2::new(3840.0, 2160.0));
        assert_eq!(player.frame_output_size(&c.v), (1920, 1080));
        // the setting off: the video's own size, whatever the frames
        c.v.linear_smooth = false;
        player.optimize = false;
        assert_eq!(player.frame_output_size(&c.v), (1920, 1080));
        renderer::set_frame_halved(None);
    }

    #[test]
    fn plays_like_the_vlc_component() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        let mut c = VideoFfmpegComponent::new_component(&get_title_path());
        c.set_max_size(32.0, 32.0);
        assert!(c.set_video(&fixture("red_blue_64x48.mp4")));
        c.on_show();
        // parsing is asynchronous: not playing yet
        assert!(!c.is_playing());

        let mut red = false;
        assert!(pump(&mut c, &rec, |c, frame| {
            if !c.is_playing() {
                return false;
            }
            assert_eq!(c.video().video_size(), (64, 48));
            // setMaxSize(32, 32) of a 64x48 video
            assert_eq!(c.get_size(), Vec2::new(32.0, 24.0));
            if let Some(tex) = frame.first().and_then(|cmd| cmd.texture.clone()) {
                // converted at the drawn size
                assert_eq!((tex.width(), tex.height()), (32, 24));
                let px = center_pixel(&tex);
                red |= (px >> 16) & 0xFF > 200 && px & 0xFF < 60;
            }
            red
        }));
        // fades in from black
        c.update(1000);
        let mut blue = false;
        assert!(pump(&mut c, &rec, |_, frame| {
            let cmd = &frame[0];
            assert_eq!(cmd.verts[0].col, 0xFFFFFFFF);
            let px = center_pixel(cmd.texture.as_ref().unwrap());
            blue |= px & 0xFF > 200 && (px >> 16) & 0xFF < 60;
            blue
        }));

        // loops: red again after the end
        let mut red_again = false;
        assert!(pump(&mut c, &rec, |_, frame| {
            let px = center_pixel(frame[0].texture.as_ref().unwrap());
            red_again |= (px >> 16) & 0xFF > 200 && px & 0xFF < 60;
            red_again
        }));
        assert!(c.is_playing());

        c.on_hide();
        assert!(!c.is_playing());
        settings::set_bool("VideoAudio", true);
    }

    /// `len` bytes of the file standing in for `/dev/mem` at `addr`.
    fn ddr(file: &std::path::Path, addr: u32, len: usize) -> Vec<u8> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(file).unwrap();
        f.seek(SeekFrom::Start(u64::from(addr))).unwrap();
        let mut b = vec![0; len];
        f.read_exact(&mut b).unwrap();
        b
    }

    #[test]
    fn mister_s_compositor_shows_the_pictures_through_a_key() {
        use crate::app::mister::compositor::{Display, abi};
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        let mem = tempfile::NamedTempFile::new().unwrap();
        mem.as_file()
            .set_len(u64::from(abi::BUF1_ADDR + abi::BUF1_SIZE))
            .unwrap();
        let display = Display {
            fb_width: 320,
            fb_height: 240,
            offset_x: 0,
            offset_y: 0,
            rotate: 0,
            alpha: true,
        };
        compositor::install_for_test(mem.path(), (320, 240), (640, 480), display);
        let table = || {
            let b = ddr(mem.path(), abi::DESC_ADDR, abi::DESC_SIZE);
            let w: Vec<u32> = b
                .chunks(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            abi::Descriptor::unpack(&w.try_into().unwrap())
        };

        let mut c = VideoFfmpegComponent::new_component("");
        c.set_max_size(32.0, 32.0);
        assert!(c.set_video(&fixture("red_blue_64x48.mp4")));
        c.on_show();
        // the picture goes to the layer, the quad becomes the key: black,
        // untextured
        assert!(pump(&mut c, &rec, |c, frame| {
            c.is_playing()
                && frame
                    .first()
                    .is_some_and(|cmd| cmd.texture.is_none() && cmd.verts[0].col & 0xFFFF_FF00 == 0)
        }));
        let d = table();
        assert!(d.video.enable);
        assert_eq!(d.ui.fmt, abi::RgbFormat::Pargb8888);
        // the whole 64x48 picture (no CPU scaling), twice the 32x24 quad
        // on the 2x output
        assert_eq!((d.video.src_w, d.video.src_h), (64, 48));
        assert_eq!((d.video.dst_w, d.video.dst_h), (64, 48));
        assert_eq!(d.video.csc, abi::CSC_BT601_LIMITED);
        // a red picture's luma (BT.601: 81) in the buffer
        let y = ddr(mem.path(), d.video.base_y + 24 * d.video.stride_y + 32, 1)[0];
        assert!((60..=100).contains(&y), "luma {y}");
        let v = ddr(mem.path(), d.video.base_v + 12 * d.video.stride_c + 16, 1)[0];
        assert!(v > 200, "red's V {v}");

        // stopped: the layer goes off, the UI opaque again
        c.on_hide();
        rec.frame();
        let d = table();
        assert!(!d.video.enable);
        assert_eq!(d.ui.fmt, abi::RgbFormat::Xrgb8888);
        compositor::release();
        assert_eq!(table().flags, 0);
        settings::set_bool("VideoAudio", true);
    }

    /// Batocera's `saturation` and `roundCorners` keep the video on the
    /// layer: the saturation in its colour matrix, the key drawn through
    /// the alpha the corners give the picture converted at the drawn size;
    /// a `<shader>` tint sends it back to the texture.
    #[test]
    fn mister_s_compositor_takes_the_saturation_and_the_round_corners() {
        use crate::app::mister::compositor::{Display, abi};
        use crate::core::renderer::effects::ImageTint;
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        let mem = tempfile::NamedTempFile::new().unwrap();
        mem.as_file()
            .set_len(u64::from(abi::BUF1_ADDR + abi::BUF1_SIZE))
            .unwrap();
        let display = Display {
            fb_width: 320,
            fb_height: 240,
            offset_x: 0,
            offset_y: 0,
            rotate: 0,
            alpha: true,
        };
        compositor::install_for_test(mem.path(), (320, 240), (640, 480), display);
        let table = || {
            let b = ddr(mem.path(), abi::DESC_ADDR, abi::DESC_SIZE);
            let w: Vec<u32> = b
                .chunks(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            abi::Descriptor::unpack(&w.try_into().unwrap())
        };

        let mut c = VideoFfmpegComponent::new_component("");
        c.set_max_size(32.0, 32.0);
        c.v.set_saturation(0.75);
        // a radius of 8 pixels on the 32x24 quad
        c.set_round_corners(0.25);
        assert!(c.set_video(&fixture("red_blue_64x48.mp4")));
        c.on_show();
        // the key: black, through an alpha mask
        let mut mask = None;
        assert!(pump(&mut c, &rec, |c, frame| {
            mask = frame
                .first()
                .filter(|cmd| c.is_playing() && cmd.verts[0].col & 0xFFFF_FF00 == 0)
                .and_then(|cmd| cmd.texture.clone())
                .filter(|t| matches!(&*t.pixels(), Pixels::Alpha(_)));
            mask.is_some()
        }));
        let mask = mask.unwrap();
        let fx = c.v.picture_effects().unwrap();
        assert_eq!((mask.width(), mask.height()), (32, 24));
        if let Pixels::Alpha(a) = &*mask.pixels() {
            assert_eq!(a.as_slice(), fx.corner_mask(32, 24).unwrap());
        }
        let d = table();
        assert!(d.video.enable);
        assert_eq!(d.video.csc, abi::CSC_BT601_LIMITED.saturated(192).unwrap());
        assert_ne!(d.video.csc, abi::CSC_BT601_LIMITED);

        // a tint: the picture back in the texture, converted with it
        c.v.tint = ImageTint::Grayscale { colorize: 0 };
        assert!(pump(&mut c, &rec, |_, frame| {
            frame.first().is_some_and(|cmd| {
                cmd.verts[0].col == 0xFFFF_FFFF
                    && cmd
                        .texture
                        .as_ref()
                        .is_some_and(|t| matches!(&*t.pixels(), Pixels::Rgba(_)))
            })
        }));

        c.on_hide();
        rec.frame();
        compositor::release();
        settings::set_bool("VideoAudio", true);
    }

    /// Once the picture shows through the key, the next pictures reach
    /// the layer without frames (frame elision skips them: the UI frame
    /// does not change), placed where the last frame drew the video.
    #[test]
    fn mister_s_compositor_gets_the_pictures_without_frames() {
        use crate::app::mister::compositor::{Display, abi};
        use crate::core::frame_elision::{clear_request, is_requested};
        use std::io::{Seek, SeekFrom, Write};
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        let mem = tempfile::NamedTempFile::new().unwrap();
        mem.as_file()
            .set_len(u64::from(abi::BUF1_ADDR + abi::BUF1_SIZE))
            .unwrap();
        let display = Display {
            fb_width: 320,
            fb_height: 240,
            offset_x: 0,
            offset_y: 0,
            rotate: 0,
            alpha: true,
        };
        compositor::install_for_test(mem.path(), (320, 240), (640, 480), display);
        let table = || {
            let b = ddr(mem.path(), abi::DESC_ADDR, abi::DESC_SIZE);
            let w: Vec<u32> = b
                .chunks(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            abi::Descriptor::unpack(&w.try_into().unwrap())
        };
        // the core: applies each table (its buffers free again)
        let apply = || {
            let seq = ddr(mem.path(), abi::DESC_ADDR + abi::OFF_SEQ as u32, 4);
            let mut f = mem.reopen().unwrap();
            f.seek(SeekFrom::Start(
                u64::from(abi::STAT_ADDR) + abi::S_SEQ as u64,
            ))
            .unwrap();
            f.write_all(&seq).unwrap();
        };

        let mut c = VideoFfmpegComponent::new_component("");
        c.set_max_size(32.0, 32.0);
        assert!(c.set_video(&fixture("red_blue_64x48.mp4")));
        c.on_show();
        assert!(pump(&mut c, &rec, |c, frame| {
            apply();
            c.is_playing() && frame.first().is_some_and(|cmd| cmd.texture.is_none())
        }));
        // faded in, the key drawn at full color by a last frame
        c.update(1000);
        c.render(&Transform::IDENTITY);
        rec.frame();
        let placed = table();
        assert!(placed.video.enable);

        // the pictures change (the 10 fps fixture), no frame is asked for
        let mut buffers = std::collections::HashSet::new();
        let mut frames = 0;
        let start = Instant::now();
        while buffers.len() < 4 && start.elapsed() < crate::test_support::WAIT {
            clear_request();
            c.update(16);
            if is_requested() {
                frames += 1;
                c.render(&Transform::IDENTITY);
                rec.frame();
            }
            let d = table();
            assert!(d.video.enable);
            assert_eq!(
                (d.video.dst_x, d.video.dst_y, d.video.dst_w, d.video.dst_h),
                (
                    placed.video.dst_x,
                    placed.video.dst_y,
                    placed.video.dst_w,
                    placed.video.dst_h
                ),
                "where the last frame drew it"
            );
            buffers.insert(d.video.base_y);
            apply();
            std::thread::sleep(Duration::from_millis(8));
        }
        assert_eq!(buffers.len(), 4, "pictures published");
        assert_eq!(frames, 0, "frames asked for");

        // the UI's loop stalls (its frames held on several refreshes): the
        // decoder thread shows the next pictures itself, at their time
        let clock = |c: &VideoComponent| {
            let p = c.player().as_any().downcast_ref::<VideoFfmpegComponent>();
            p.and_then(|p| p.media.as_ref()).and_then(|m| m.clock_us())
        };
        let mut buffers = std::collections::HashSet::new();
        let start = Instant::now();
        let first = clock(&c).unwrap();
        while buffers.len() < 4 && start.elapsed() < crate::test_support::WAIT {
            let d = table();
            assert!(d.video.enable);
            assert_eq!(
                (d.video.dst_x, d.video.dst_w),
                (placed.video.dst_x, placed.video.dst_w)
            );
            buffers.insert(d.video.base_y);
            apply();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(buffers.len(), 4, "pictures shown by the decoder thread");
        // at the fixture's 10 pictures a second, not ahead of their time
        assert!(clock(&c).unwrap() - first >= 150_000);

        // stopped: the layer goes off
        c.on_hide();
        rec.frame();
        compositor::release();
        settings::set_bool("VideoAudio", true);
    }

    #[test]
    fn reports_the_end_and_stops_when_asked() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        let mut c = VideoFfmpegComponent::new_component("");
        c.set_max_size(32.0, 32.0);
        let ended = Rc::new(std::cell::Cell::new(0));
        let n = ended.clone();
        // the boot video: stop at the end of the file
        c.set_on_video_ended(Some(Box::new(move || {
            n.set(n.get() + 1);
            false
        })));
        c.set_video(&fixture("red_blue_64x48.mp4"));
        c.on_show();
        assert!(pump(&mut c, &rec, |c, _| c.is_playing()));
        assert!(pump(&mut c, &rec, |_, _| ended.get() > 0));
        assert_eq!(ended.get(), 1);
        assert!(!c.is_playing());
        c.on_hide();
        settings::set_bool("VideoAudio", true);
    }

    #[test]
    fn pauses_under_a_menu_and_resumes_where_it_was() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        settings::set_bool("OptimizeVideo", false);
        let rec = Recorder::install(320, 240);
        let mut c = VideoFfmpegComponent::new_component("");
        c.set_max_size(32.0, 32.0);
        c.set_video(&fixture("red_blue_64x48.mp4"));
        c.on_show();
        let player = |c: &VideoComponent| -> (bool, Option<i64>, (u32, u32)) {
            let p = c
                .player()
                .as_any()
                .downcast_ref::<VideoFfmpegComponent>()
                .unwrap();
            p.media.as_ref().map_or((p.paused, None, (0, 0)), |media| {
                (p.paused, media.clock_us(), media.output_size())
            })
        };
        // playing, its first picture shown (the clock started)
        assert!(pump(&mut c, &rec, |c, _| c.is_playing() && player(c).1.is_some()));
        // OptimizeVideo off: converted at the video's size
        assert_eq!(player(&c).2, (64, 48));

        c.top_window(false);
        assert!(c.is_paused() && !c.is_playing());
        let (paused, clock, _) = player(&c);
        assert!(paused);
        let media = |c: &VideoComponent| {
            let p = c.player().as_any().downcast_ref::<VideoFfmpegComponent>();
            p.and_then(|p| p.media.clone()).unwrap()
        };
        // the decoder fills its queue, then sleeps until a command (it
        // used to wake every 50 ms)
        let m = media(&c);
        let deadline = Instant::now() + crate::test_support::WAIT;
        let mut queued = usize::MAX;
        while m.queued() != queued && Instant::now() < deadline {
            queued = m.queued();
            std::thread::sleep(Duration::from_millis(30));
        }
        let before = m.wakeups();
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(m.wakeups(), before, "no wakeup while paused");
        // the clock stands still, the last picture is still drawn
        assert_eq!(player(&c).1, clock);
        c.update(16);
        c.render(&Transform::IDENTITY);
        assert_eq!(rec.frame().len(), 1);

        // resumed where it was: not restarted, and moved on by at most the
        // time since the resume (whatever the machine's load), not by the
        // time the pause lasted
        let resuming = Instant::now();
        c.top_window(true);
        assert!(c.is_playing() && !c.is_paused());
        let resumed = player(&c).1.unwrap();
        let since = resuming.elapsed().as_micros() as i64;
        let moved = resumed - clock.unwrap();
        // + 1: both clocks round down to the microsecond
        assert!(
            (0..=since + 1).contains(&moved),
            "moved {moved} us in {since} us"
        );
        c.on_hide();
        settings::set_bool("OptimizeVideo", true);
        settings::set_bool("VideoAudio", true);
    }

    #[test]
    fn missing_file_shows_the_snapshot_logic() {
        let _env = TestEnv::new();
        let rec = Recorder::install(320, 240);
        let mut c = VideoFfmpegComponent::new_component("");
        c.set_video("/nonexistent/clip.mp4");
        c.on_show();
        let player = c
            .player()
            .as_any()
            .downcast_ref::<VideoFfmpegComponent>()
            .unwrap();
        assert!(player.media_parsing);
        // parse fails: never plays, and is not retried
        let gave_up = pump(&mut c, &rec, |c, _| {
            let p = c
                .player()
                .as_any()
                .downcast_ref::<VideoFfmpegComponent>()
                .unwrap();
            !p.media_parsing
        });
        assert!(gave_up);
        assert!(!c.is_playing());
        assert_eq!(c.video().video_size(), (0, 0));
    }

    #[test]
    fn screensaver_mode_scales_and_loads_subtitles() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        settings::set_string("VlcScreenSaverResolution", "low");
        settings::set_int("ScreenSaverSwapVideoTimeout", 30000);
        let rec = Recorder::install(320, 240);
        let mut c = VideoFfmpegComponent::new_component(&get_title_path());
        c.set_screensaver_mode(true);
        c.set_resize(320.0, 240.0);
        write_subtitle("Game", "System", true);
        c.set_video(&fixture("red_blue_64x48.mp4"));
        c.on_show();
        assert!(pump(&mut c, &rec, |c, _| c.is_playing()));
        // 25 % of the 320x240 screen
        assert_eq!(c.video().video_size(), (80, 60));
        let p = c
            .player()
            .as_any()
            .downcast_ref::<VideoFfmpegComponent>()
            .unwrap();
        assert!(p.overlay.has_cues());
        // the subtitle file is kept in screensaver mode
        assert!(std::path::Path::new(&get_title_path()).exists());
        // the cue starts at 1 s: text quads appear on top of the video
        assert!(pump(&mut c, &rec, |_, frame| frame.len() > 1));
        c.on_hide();
        settings::set_string("VlcScreenSaverResolution", "original");
        settings::set_bool("VideoAudio", true);
    }

    #[test]
    fn gamelist_mode_removes_the_subtitle_file() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        let mut c = VideoFfmpegComponent::new_component(&get_title_path());
        write_subtitle("Game", "System", true);
        c.set_video(&fixture("green_64x48.avi"));
        c.on_show();
        assert!(pump(&mut c, &rec, |c, _| c.is_playing()));
        assert!(!std::path::Path::new(&get_title_path()).exists());
        let p = c
            .player()
            .as_any()
            .downcast_ref::<VideoFfmpegComponent>()
            .unwrap();
        assert!(!p.overlay.has_cues());
        settings::set_bool("VideoAudio", true);
    }

    /// A copy of the red and blue clip as `splash.mp4` with a subtitle
    /// file named `srt` beside it (Batocera's boot video writes
    /// `splash.srt`: the version over the first two seconds).
    fn splash_dir(srt: &str) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("splash.mp4");
        std::fs::copy(fixture("red_blue_64x48.mp4"), &media).unwrap();
        std::fs::write(
            dir.path().join(srt),
            "1\n00:00:00,000 --> 00:00:02,000\n43 2026/11/13\n",
        )
        .unwrap();
        (dir, media.to_string_lossy().into_owned())
    }

    fn ffmpeg_player(c: &VideoComponent) -> &VideoFfmpegComponent {
        c.player()
            .as_any()
            .downcast_ref::<VideoFfmpegComponent>()
            .unwrap()
    }

    /// Plays `media` on `c` until it plays: whether its subtitles were
    /// loaded.
    fn plays_with_cues(c: &mut VideoComponent, rec: &Recorder, media: &str) -> bool {
        c.set_max_size(320.0, 240.0);
        c.set_video(media);
        c.on_show();
        assert!(pump(c, rec, |c, _| c.is_playing()));
        let cues = ffmpeg_player(c).overlay.has_cues();
        c.on_hide();
        cues
    }

    #[test]
    fn the_boot_video_draws_the_subtitles_beside_it() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        let (_dir, media) = splash_dir("splash.srt");
        // `play_video`'s component (gamelist mode: the --sub-file goes)
        let mut c = VideoFfmpegComponent::new_component(&get_title_path());
        c.set_sidecar_detection(true);
        c.set_max_size(320.0, 240.0);
        c.set_video(&media);
        c.on_show();
        assert!(pump(&mut c, &rec, |c, _| c.is_playing()));
        assert!(ffmpeg_player(&c).overlay.has_cues());
        // the cue starts at once: text quads over the picture
        assert!(pump(&mut c, &rec, |_, frame| frame.len() > 1));
        c.on_hide();
        settings::set_bool("VideoAudio", true);
    }

    #[test]
    fn other_videos_only_load_the_subtitles_of_their_exact_name() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(320, 240);
        // `splash.srt`: every video finds it
        let (_dir, media) = splash_dir("splash.srt");
        let mut gamelist = VideoFfmpegComponent::new_component(&get_title_path());
        assert!(plays_with_cues(&mut gamelist, &rec, &media));
        let mut extra = VideoFfmpegComponent::new_extra();
        assert!(plays_with_cues(&mut extra, &rec, &media));

        // `splash.en.srt`: only libVLC's detection, the boot video's
        let (_dir, media) = splash_dir("splash.en.srt");
        let mut gamelist = VideoFfmpegComponent::new_component(&get_title_path());
        assert!(!plays_with_cues(&mut gamelist, &rec, &media));
        let mut boot = VideoFfmpegComponent::new_component(&get_title_path());
        boot.set_sidecar_detection(true);
        assert!(plays_with_cues(&mut boot, &rec, &media));
        settings::set_bool("VideoAudio", true);
    }

    #[test]
    fn the_sub_file_goes_before_the_sidecar_file() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        settings::set_int("ScreenSaverSwapVideoTimeout", 30000);
        let rec = Recorder::install(320, 240);
        let (_dir, media) = splash_dir("splash.srt");
        let mut c = VideoFfmpegComponent::new_component(&get_title_path());
        c.set_screensaver_mode(true);
        write_subtitle("Game", "System", true);
        c.set_video(&media);
        c.on_show();
        assert!(pump(&mut c, &rec, |c, _| c.is_playing()));
        // writeSubtitle's cue starts at 1 s, the sidecar's at 0
        assert_eq!(ffmpeg_player(&c).overlay.cues[0].start_ms, 1000);
        c.on_hide();

        // without the screensaver's file, its video's own subtitles
        remove_title_path();
        let mut c = VideoFfmpegComponent::new_component(&get_title_path());
        c.set_screensaver_mode(true);
        c.set_video(&media);
        c.on_show();
        assert!(pump(&mut c, &rec, |c, _| c.is_playing()));
        assert_eq!(ffmpeg_player(&c).overlay.cues[0].start_ms, 0);
        c.on_hide();
        settings::set_bool("VideoAudio", true);
    }
}
