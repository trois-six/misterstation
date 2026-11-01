//! Port of `es-core/src/components/VideoPlayerComponent.{h,cpp}` (feature
//! `omxplayer`, ES's `_OMX_`): plays the video with the external
//! `/usr/bin/omxplayer.bin` of legacy Raspberry Pi systems, in a hardware
//! overlay layer placed over the component's rectangle.
//!
//! The command line is built before `fork` (ES builds it in the child);
//! the child only redirects its standard streams and `execve`s, the only
//! safe thing to do after forking a multithreaded process.

use std::ffi::{CString, c_int};

use crate::app::volume_control;
use crate::core::audio_manager;
use crate::core::components::video_component::{VideoBase, VideoComponent, VideoPlayer};
use crate::core::gui_component::GuiComponent;
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::settings;
use crate::core::utils::string_util;

/// The `VideoPlayerComponent` part of a [`VideoComponent`].
pub struct VideoPlayerComponent {
    player_pid: libc::pid_t,
    subtitle_path: String,
}

impl VideoPlayerComponent {
    /// `VideoPlayerComponent(window, path)`.
    pub fn new_component(path: &str) -> VideoComponent {
        VideoComponent::new(Box::new(VideoPlayerComponent {
            player_pid: -1,
            subtitle_path: path.to_owned(),
        }))
    }
}

/// The settings `startVideo` reads in the child.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OmxSettings {
    pub video_audio: bool,
    pub volume: i32,
    pub screensaver_video_mute: bool,
    pub stretch_video_on_screensaver: bool,
    pub screensaver_game_info: String,
    pub subtitle_font: String,
    pub subtitle_italic_font: String,
    pub subtitle_size: i32,
    pub subtitle_alignment: String,
    pub omx_audio_dev: String,
}

impl OmxSettings {
    fn read() -> Self {
        Self {
            video_audio: settings::get_bool("VideoAudio"),
            volume: {
                volume_control::get_instance();
                volume_control::get_volume()
            },
            screensaver_video_mute: settings::get_bool("ScreenSaverVideoMute"),
            stretch_video_on_screensaver: settings::get_bool("StretchVideoOnScreenSaver"),
            screensaver_game_info: settings::get_string("ScreenSaverGameInfo"),
            subtitle_font: settings::get_string("SubtitleFont"),
            subtitle_italic_font: settings::get_string("SubtitleItalicFont"),
            subtitle_size: settings::get_int("SubtitleSize"),
            subtitle_alignment: settings::get_string("SubtitleAlignment"),
            omx_audio_dev: settings::get_string("OMXAudioDev"),
        }
    }
}

/// The screen geometry `startVideo` positions the overlay with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Screen {
    pub rotate: i32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub window_width: i32,
    pub window_height: i32,
}

/// The `argv` of the omxplayer child (without the empty `argv[0]`
/// trailing slots ES leaves blank).
#[allow(clippy::too_many_arguments)]
pub(crate) fn omx_args(
    position: Vec2,
    origin: Vec2,
    size: Vec2,
    screen: Screen,
    s: &OmxSettings,
    screensaver_mode: bool,
    subtitle_path: &str,
    target_is_max: bool,
    playing_video_path: &str,
) -> Vec<String> {
    // Find out the pixel position of the video view and build a command line for
    // omxplayer to position it in the right place
    let x = position.x - (origin.x * size.x);
    let y = position.y - (origin.y * size.y);

    // fix x and y
    let buf1 = match screen.rotate {
        0 => {
            let x1 = (screen.offset_x as f32 + x) as i32;
            let y1 = (screen.offset_y as f32 + y) as i32;
            let x2 = (x1 as f32 + size.x) as i32;
            let y2 = (y1 as f32 + size.y) as i32;
            format!("{x1},{y1},{x2},{y2}")
        }
        1 => {
            let x1 = (screen.window_width as f32 - screen.offset_y as f32 - y - size.y) as i32;
            let y1 = (screen.offset_x as f32 + x) as i32;
            let x2 = (x1 as f32 + size.y) as i32;
            let y2 = (y1 as f32 + size.x) as i32;
            format!("{x1},{y1},{x2},{y2}")
        }
        2 => {
            let x1 = (screen.window_width as f32 - screen.offset_x as f32 - x - size.x) as i32;
            let y1 = (screen.window_height as f32 - screen.offset_y as f32 - y - size.y) as i32;
            let x2 = (x1 as f32 + size.x) as i32;
            let y2 = (y1 as f32 + size.y) as i32;
            format!("{x1},{y1},{x2},{y2}")
        }
        3 => {
            let x1 = (screen.offset_y as f32 + y) as i32;
            let y1 = (screen.window_height as f32 - screen.offset_x as f32 - x - size.x) as i32;
            let x2 = (x1 as f32 + size.y) as i32;
            let y2 = (y1 as f32 + size.x) as i32;
            format!("{x1},{y1},{x2},{y2}")
        }
        // ES bug fixed: buf1 is left uninitialized (undefined behavior) for
        // another rotation; empty here.
        _ => String::new(),
    };

    // rotate the video
    let buf2 = match screen.rotate {
        0 => "0",
        1 => "90",
        2 => "180",
        3 => "270",
        // ES bug fixed: uninitialized buffer (undefined behavior); empty.
        _ => "",
    }
    .to_owned();

    // We need to specify the layer of 10000 or above to ensure the video is displayed on top
    // of our SDL display

    let mut argv: Vec<String> = [
        "",
        "--layer",
        "10010",
        "--loop",
        "--no-osd",
        "--aspect-mode",
        "letterbox",
        "--vol",
        "0",
        "-o",
        "both",
        "--win",
        &buf1,
        "--orientation",
        &buf2,
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();

    // check if we want to mute the audio
    if (!s.video_audio || s.volume as f32 == 0.0) || (s.screensaver_video_mute && screensaver_mode)
    {
        argv[8] = "-1000000".to_owned();
    } else {
        let percent_volume = s.volume as f32;
        let omx_volume = ((percent_volume - 98.0) * 105.0) as i32;
        // ES bug fixed: ES stores the pointer of a destroyed temporary
        // string here (undefined behavior that usually works); the value is
        // used.
        argv[8] = omx_volume.to_string();
    }

    // test if there's a path for possible subtitles, meaning we're a screensaver video
    if !subtitle_path.is_empty() {
        // if we are rendering a screensaver

        // check if we want to stretch the image
        if s.stretch_video_on_screensaver {
            argv[6] = "stretch".to_owned();
        }

        if s.screensaver_game_info != "never" {
            // if we have chosen to render subtitles
            argv[15] = "--subtitles".to_owned();
            argv[16] = subtitle_path.to_owned();
            argv[17] = playing_video_path.to_owned();
            argv[18] = "--font".to_owned();
            argv[19] = s.subtitle_font.clone();
            argv[20] = "--italic-font".to_owned();
            argv[21] = s.subtitle_italic_font.clone();
            argv[22] = "--font-size".to_owned();
            argv[23] = s.subtitle_size.to_string();
            argv[24] = "--align".to_owned();
            argv[25] = s.subtitle_alignment.clone();
        } else {
            // if we have chosen NOT to render subtitles in the screensaver
            argv[15] = playing_video_path.to_owned();
        }
    } else {
        // if we are rendering a video gamelist
        if !target_is_max {
            argv[6] = "stretch".to_owned();
        }
        argv[15] = playing_video_path.to_owned();
    }

    argv[10] = s.omx_audio_dev.clone();

    argv
}

/// `catch_child`.
extern "C" fn catch_child(_sig_num: c_int) {
    // When we get here, we know there's at least 1 zombie child waiting.  There
    // may be others if, for example, a Scripting event was fired at the same time
    // that the video was stopped.
    loop {
        let mut child_status = 0;
        // SAFETY: waitpid is async-signal-safe.
        let pid = unsafe { libc::waitpid(-1, &mut child_status, libc::WNOHANG) };
        if pid <= 0 {
            break;
        }
    }
}

impl VideoPlayer for VideoPlayerComponent {
    fn render(&mut self, v: &mut VideoBase, parent_trans: &Transform) {
        if !v.is_visible() {
            return;
        }

        v.render(self, parent_trans);

        if !v.is_playing || self.player_pid == -1 {
            v.render_snapshot(parent_trans);
        }
    }

    fn set_resize(&mut self, v: &mut VideoBase, width: f32, height: f32) {
        v.set_size(width, height);
        v.target_size = Vec2::new(width, height);
        v.target_is_max = false;
        v.static_image.set_resize(width, height);
        v.on_size_changed();
    }

    fn set_max_size(&mut self, v: &mut VideoBase, width: f32, height: f32) {
        v.set_size(width, height);
        v.target_size = Vec2::new(width, height);
        v.target_is_max = true;
        v.static_image.set_max_size(width, height);
        v.on_size_changed();
    }

    fn start_video(&mut self, v: &mut VideoBase) {
        if !v.is_playing {
            v.video_width = 0;
            v.video_height = 0;

            let path = v.video_path.clone();

            // Make sure we have a video path
            if !path.is_empty() && self.player_pid == -1 {
                // Set the video that we are going to be playing so we don't attempt to restart it
                v.playing_video_path = v.video_path.clone();

                // Disable AudioManager so video can play, in case we're requesting ALSA
                if string_util::starts_with(&settings::get_string("OMXAudioDev"), "alsa") {
                    audio_manager::get_instance();
                    audio_manager::deinit();
                }

                let screen = Screen {
                    rotate: renderer::get_screen_rotate(),
                    offset_x: renderer::get_screen_offset_x(),
                    offset_y: renderer::get_screen_offset_y(),
                    window_width: renderer::get_window_width(),
                    window_height: renderer::get_window_height(),
                };
                let args = omx_args(
                    Vec2::new(v.base.position.x, v.base.position.y),
                    v.base.origin,
                    v.base.size(),
                    screen,
                    &OmxSettings::read(),
                    v.screensaver_mode,
                    &self.subtitle_path,
                    v.target_is_max,
                    &v.playing_video_path,
                );
                let args: Vec<CString> = args
                    .into_iter()
                    .map(|a| CString::new(a).unwrap_or_default())
                    .collect();
                let mut argv: Vec<*const libc::c_char> = args.iter().map(|a| a.as_ptr()).collect();
                argv.push(std::ptr::null());
                let env_var = c"LD_LIBRARY_PATH=/opt/vc/libs:/usr/lib/omxplayer";
                let env = [env_var.as_ptr(), std::ptr::null()];

                // Start the player process
                // SAFETY: fork; the child only calls async-signal-safe
                // functions on memory prepared before the fork.
                let pid = unsafe { libc::fork() };
                if pid == -1 {
                    // Failed
                    v.playing_video_path.clear();
                } else if pid > 0 {
                    self.player_pid = pid;
                    // Update the playing state
                    // Test builds leave SIGCHLD alone: the handler is
                    // process-wide and would reap the children of unrelated
                    // tests running `system()` concurrently.
                    if !cfg!(test) {
                        // SAFETY: installs a handler that only calls waitpid.
                        unsafe {
                            libc::signal(
                                libc::SIGCHLD,
                                catch_child as extern "C" fn(c_int) as libc::sighandler_t,
                            )
                        };
                    }
                    v.is_playing = true;
                    v.fade_in = 0.0;
                } else {
                    // SAFETY: in the child: redirect stdout and exec.
                    unsafe {
                        // Redirect stdout
                        let fdin = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY);
                        let fdout = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY);
                        libc::dup2(fdin, 0);
                        libc::dup2(fdout, 1);
                        // Run the omxplayer binary
                        libc::execve(
                            c"/usr/bin/omxplayer.bin".as_ptr(),
                            argv.as_ptr(),
                            env.as_ptr(),
                        );

                        libc::_exit(libc::EXIT_FAILURE);
                    }
                }
            }
        }
    }

    fn stop_video(&mut self, v: &mut VideoBase) {
        v.is_playing = false;
        v.start_delayed = false;
        v.playing_video_path.clear();

        // Stop the player process
        if self.player_pid != -1 {
            let mut status = 0;
            // SAFETY: plain syscalls on our child's pid.
            unsafe {
                libc::kill(self.player_pid, libc::SIGKILL);
                libc::waitpid(self.player_pid, &mut status, libc::WNOHANG);
            }
            self.player_pid = -1;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> OmxSettings {
        OmxSettings {
            video_audio: true,
            volume: 80,
            screensaver_video_mute: false,
            stretch_video_on_screensaver: false,
            screensaver_game_info: "never".into(),
            subtitle_font: "/f.ttf".into(),
            subtitle_italic_font: "/i.ttf".into(),
            subtitle_size: 55,
            subtitle_alignment: "left".into(),
            omx_audio_dev: "both".into(),
        }
    }

    const SCREEN: Screen = Screen {
        rotate: 0,
        offset_x: 10,
        offset_y: 20,
        window_width: 1920,
        window_height: 1080,
    };

    #[test]
    fn gamelist_arguments() {
        let a = omx_args(
            Vec2::new(320.0, 240.0),
            Vec2::new(0.5, 0.5),
            Vec2::new(200.0, 100.0),
            SCREEN,
            &settings(),
            false,
            "",
            false,
            "/v.mp4",
        );
        assert_eq!(
            &a[..16],
            [
                "",
                "--layer",
                "10010",
                "--loop",
                "--no-osd",
                "--aspect-mode",
                "stretch",
                "--vol",
                "-1890",
                "-o",
                "both",
                "--win",
                "230,210,430,310",
                "--orientation",
                "0",
                "/v.mp4"
            ]
        );
        assert!(a[16..].iter().all(String::is_empty));
    }

    #[test]
    fn screensaver_subtitles_mute_and_rotation() {
        let mut s = settings();
        s.screensaver_game_info = "always".into();
        s.screensaver_video_mute = true;
        let screen = Screen {
            rotate: 1,
            ..SCREEN
        };
        let a = omx_args(
            Vec2::new(0.0, 0.0),
            Vec2::ZERO,
            Vec2::new(100.0, 50.0),
            screen,
            &s,
            true,
            "/t.srt",
            true,
            "/v.mp4",
        );
        assert_eq!(a[6], "letterbox");
        assert_eq!(a[8], "-1000000");
        assert_eq!(a[12], "1850,10,1900,110");
        assert_eq!(a[14], "90");
        assert_eq!(
            &a[15..],
            [
                "--subtitles",
                "/t.srt",
                "/v.mp4",
                "--font",
                "/f.ttf",
                "--italic-font",
                "/i.ttf",
                "--font-size",
                "55",
                "--align",
                "left"
            ]
        );
    }
}
