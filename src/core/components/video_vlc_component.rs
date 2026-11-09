//! Port of `es-core/src/components/VideoVlcComponent.{h,cpp}`: plays the
//! video with libVLC (feature `vlc`; the computations that do not involve
//! libVLC are always built, the FFmpeg player shares them), which renders each frame into an
//! RGBA buffer through the video callbacks; the buffer is uploaded into a
//! texture drawn like ES's.
//!
//! libVLC is linked from the system (`libvlc.so`, `libvlc-dev` on Debian)
//! through the minimal FFI below: only the functions ES calls.
//!
//! Differences from ES, none visible:
//! * ES rebuilds the GL texture from the buffer on every render
//!   (`initFromPixels`, which frees and recreates it); here one texture of
//!   the video size is created with the buffer and updated in place, and
//!   only when libVLC delivered a new frame since the last upload;
//! * ES reads the buffer without taking the mutex libVLC writes it under;
//!   here the upload takes it, so a frame is never torn.

#[cfg(feature = "vlc")]
use std::cell::UnsafeCell;
#[cfg(feature = "vlc")]
use std::collections::VecDeque;
#[cfg(feature = "vlc")]
use std::ffi::{CString, c_char, c_int, c_void};
#[cfg(feature = "vlc")]
use std::ptr;
#[cfg(feature = "vlc")]
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
#[cfg(feature = "vlc")]
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
#[cfg(feature = "vlc")]
use std::thread::JoinHandle;

#[cfg(feature = "vlc")]
use crate::core::components::video_component::{
    EndAction, VideoBase, VideoComponent, VideoPlayer, remove_title_path,
};
#[cfg(feature = "vlc")]
use crate::core::gui_component::GuiComponent;
#[cfg(feature = "vlc")]
use crate::core::math::Transform;
use crate::core::math::{self, Vec2};
#[cfg(feature = "vlc")]
use crate::core::power_saver;
use crate::core::renderer::Vertex;
#[cfg(feature = "vlc")]
use crate::core::renderer::effects::PictureEffects;
#[cfg(feature = "vlc")]
use crate::core::renderer::{self, TextureRef, TextureType};
use crate::core::settings;
#[cfg(feature = "vlc")]
use crate::core::system_conf;
#[cfg(feature = "vlc")]
use crate::core::video;

/// The libVLC 3 API ES uses (`<vlc/vlc.h>`).
#[cfg(feature = "vlc")]
#[allow(non_camel_case_types)]
mod ffi {
    use std::ffi::{c_char, c_int, c_uint, c_void};

    #[repr(C)]
    pub struct libvlc_instance_t {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct libvlc_media_t {
        _private: [u8; 0],
    }
    #[repr(C)]
    pub struct libvlc_media_player_t {
        _private: [u8; 0],
    }

    /// `libvlc_video_track_t` (only the leading members are read).
    #[repr(C)]
    pub struct libvlc_video_track_t {
        pub i_height: c_uint,
        pub i_width: c_uint,
    }

    /// `libvlc_media_track_t`.
    #[repr(C)]
    pub struct libvlc_media_track_t {
        pub i_codec: u32,
        pub i_original_fourcc: u32,
        pub i_id: c_int,
        pub i_type: c_int,
        pub i_profile: c_int,
        pub i_level: c_int,
        /// union { audio; video; subtitle; }
        pub video: *mut libvlc_video_track_t,
        pub i_bitrate: c_uint,
        pub psz_language: *mut c_char,
        pub psz_description: *mut c_char,
    }

    pub const LIBVLC_TRACK_AUDIO: c_int = 0;
    pub const LIBVLC_TRACK_VIDEO: c_int = 1;
    pub const LIBVLC_MEDIA_FETCH_LOCAL: c_int = 0x02;
    /// `libvlc_state_t::libvlc_Ended`.
    pub const LIBVLC_ENDED: c_int = 6;

    pub type LockCb = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> *mut c_void;
    pub type UnlockCb = unsafe extern "C" fn(*mut c_void, *mut c_void, *const *mut c_void);
    pub type DisplayCb = unsafe extern "C" fn(*mut c_void, *mut c_void);

    #[link(name = "vlc")]
    unsafe extern "C" {
        pub fn libvlc_new(argc: c_int, argv: *const *const c_char) -> *mut libvlc_instance_t;
        pub fn libvlc_release(p_instance: *mut libvlc_instance_t);
        pub fn libvlc_media_new_path(
            p_instance: *mut libvlc_instance_t,
            path: *const c_char,
        ) -> *mut libvlc_media_t;
        pub fn libvlc_media_parse_with_options(
            p_md: *mut libvlc_media_t,
            parse_flag: c_int,
            timeout: c_int,
        ) -> c_int;
        pub fn libvlc_media_parse_stop(p_md: *mut libvlc_media_t);
        pub fn libvlc_media_get_parsed_status(p_md: *mut libvlc_media_t) -> c_int;
        pub fn libvlc_media_tracks_get(
            p_md: *mut libvlc_media_t,
            tracks: *mut *mut *mut libvlc_media_track_t,
        ) -> c_uint;
        pub fn libvlc_media_tracks_release(
            p_tracks: *mut *mut libvlc_media_track_t,
            i_count: c_uint,
        );
        pub fn libvlc_media_add_option(p_md: *mut libvlc_media_t, psz_options: *const c_char);
        pub fn libvlc_media_release(p_md: *mut libvlc_media_t);
        pub fn libvlc_media_player_new_from_media(
            p_md: *mut libvlc_media_t,
        ) -> *mut libvlc_media_player_t;
        pub fn libvlc_media_player_set_media(
            p_mi: *mut libvlc_media_player_t,
            p_md: *mut libvlc_media_t,
        );
        pub fn libvlc_media_player_play(p_mi: *mut libvlc_media_player_t) -> c_int;
        pub fn libvlc_media_player_set_pause(p_mi: *mut libvlc_media_player_t, do_pause: c_int);
        pub fn libvlc_media_player_stop(p_mi: *mut libvlc_media_player_t);
        pub fn libvlc_media_player_release(p_mi: *mut libvlc_media_player_t);
        pub fn libvlc_media_player_get_state(p_mi: *mut libvlc_media_player_t) -> c_int;
        pub fn libvlc_video_set_callbacks(
            mp: *mut libvlc_media_player_t,
            lock: Option<LockCb>,
            unlock: Option<UnlockCb>,
            display: Option<DisplayCb>,
            opaque: *mut c_void,
        );
        pub fn libvlc_video_set_format(
            mp: *mut libvlc_media_player_t,
            chroma: *const c_char,
            width: c_uint,
            height: c_uint,
            pitch: c_uint,
        );
    }
}

#[cfg(feature = "vlc")]
use ffi::*;

#[cfg(feature = "vlc")]
/// `VideoVlcComponent::mVLC`.
static VLC: AtomicPtr<libvlc_instance_t> = AtomicPtr::new(ptr::null_mut());

#[cfg(feature = "vlc")]
/// The cleanup worker statics (`sCleanupThread`, `sCleanupMutex`,
/// `sCleanupQueue`, `sCleanupExit`; `sCleanupRunning` is whether
/// `thread` holds a live worker).
struct Cleanup {
    thread: Option<JoinHandle<()>>,
    queue: VecDeque<Box<dyn FnOnce() + Send>>,
    exit: bool,
}

#[cfg(feature = "vlc")]
/// Persistent worker thread statics for non-blocking VLC cleanup
static CLEANUP: Mutex<Cleanup> = Mutex::new(Cleanup {
    thread: None,
    queue: VecDeque::new(),
    exit: false,
});
#[cfg(feature = "vlc")]
/// `sCleanupCond`.
static CLEANUP_COND: Condvar = Condvar::new();

#[cfg(feature = "vlc")]
fn lock_cleanup() -> MutexGuard<'static, Cleanup> {
    CLEANUP.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(feature = "vlc")]
/// A libVLC object handed to the cleanup thread (libVLC is thread-safe).
struct SendPtr<T>(*mut T);
#[cfg(feature = "vlc")]
// SAFETY: libVLC objects may be used from any thread; the pointer is owned
// by the task it is moved into.
unsafe impl<T> Send for SendPtr<T> {}

#[cfg(feature = "vlc")]
/// `VideoContext`: the buffer libVLC renders into, and its mutex.
struct VideoContext {
    surface: UnsafeCell<Vec<u8>>,
    width: u32,
    height: u32,
    /// ES's `SDL_mutex`, held from libVLC's `lock` callback to its
    /// `unlock` callback (two calls, so no guard can span them): a binary
    /// semaphore, `true` while a thread holds the surface.
    busy: Mutex<bool>,
    /// Signaled when `busy` becomes `false`.
    idle: Condvar,
    /// Frames rendered so far (incremented by `unlock`).
    frames: AtomicU32,
    valid: bool,
}

#[cfg(feature = "vlc")]
// SAFETY: the surface is only accessed with the semaphore held (by
// libVLC's threads between lock/unlock and by the UI thread in render).
unsafe impl Send for VideoContext {}
#[cfg(feature = "vlc")]
// SAFETY: as for `Send`: shared accesses to the surface take the semaphore.
unsafe impl Sync for VideoContext {}

#[cfg(feature = "vlc")]
impl VideoContext {
    /// `SDL_LockMutex`: waits until no other thread holds the surface.
    fn lock(&self) {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        while *busy {
            busy = self.idle.wait(busy).unwrap_or_else(PoisonError::into_inner);
        }
        *busy = true;
    }

    /// `SDL_UnlockMutex`: hands the surface to the next waiter.
    fn unlock(&self) {
        *self.busy.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.idle.notify_one();
    }
}

#[cfg(feature = "vlc")]
/// VLC prepares to render a video frame.
unsafe extern "C" fn lock(data: *mut c_void, p_pixels: *mut *mut c_void) -> *mut c_void {
    // SAFETY: `data` is the VideoContext registered with the callbacks,
    // alive until the player is stopped.
    let c = unsafe { &*(data as *const VideoContext) };
    c.lock();
    // SAFETY: the semaphore is held; the buffer is never reallocated.
    unsafe { *p_pixels = (*c.surface.get()).as_mut_ptr().cast() };
    ptr::null_mut() // Picture identifier, not needed here.
}

#[cfg(feature = "vlc")]
/// VLC just rendered a video frame.
unsafe extern "C" fn unlock(data: *mut c_void, _id: *mut c_void, _p_pixels: *const *mut c_void) {
    // SAFETY: as in `lock`.
    let c = unsafe { &*(data as *const VideoContext) };
    c.frames.fetch_add(1, Ordering::Release);
    c.unlock();
}

#[cfg(feature = "vlc")]
/// VLC wants to display a video frame.
unsafe extern "C" fn display(_data: *mut c_void, _id: *mut c_void) {
    //Data to be displayed
}

#[cfg(feature = "vlc")]
/// The `VideoVlcComponent` part of a [`VideoComponent`].
pub struct VideoVlcComponent {
    media: *mut libvlc_media_t,
    media_player: *mut libvlc_media_player_t,
    context: Option<Box<VideoContext>>,
    /// `mTexture`: the texture the frames are uploaded into, created with
    /// the context.
    texture: Option<TextureRef>,
    /// `context.frames` at the last upload.
    uploaded_frames: u32,
    media_parsing: bool,
    /// Batocera's paused state (`isPaused`): the player is kept, its last
    /// picture shown.
    paused: bool,
    /// The media has an audio track that is not muted
    /// (`AudioManager::setVideoPlaying`).
    audible: bool,
}

#[cfg(feature = "vlc")]
impl VideoVlcComponent {
    fn player() -> Self {
        VideoVlcComponent {
            media: ptr::null_mut(),
            media_player: ptr::null_mut(),
            context: None,
            texture: None,
            uploaded_frames: 0,
            media_parsing: false,
            paused: false,
            audible: false,
        }
    }

    /// Batocera's `new VideoVlcComponent(window)` of the theme extras
    /// (`VideoComponent::new_extra`). libVLC is set up as the views set it
    /// up, so the screensaver's subtitles keep working whichever comes
    /// first.
    pub fn new_extra() -> VideoComponent {
        Self::setup_vlc(&super::video_component::get_title_path());
        VideoComponent::new_extra(Box::new(Self::player()))
    }

    /// `VideoVlcComponent(window, subtitles)`.
    pub fn new_component(subtitles: &str) -> VideoComponent {
        let player = Self::player();

        // Make sure VLC has been initialised
        Self::setup_vlc(subtitles);

        VideoComponent::new(Box::new(player))
    }

    /// `cleanupWorker`.
    fn cleanup_worker() {
        loop {
            let task = {
                let mut c = lock_cleanup();
                while c.queue.is_empty() && !c.exit {
                    c = CLEANUP_COND.wait(c).unwrap_or_else(PoisonError::into_inner);
                }
                match c.queue.pop_front() {
                    Some(task) => task,
                    None => break, // exit flag set and no remaining work
                }
            };
            // a task that panics must not end the worker: every later
            // player would be left unreleased (release builds abort on a
            // panic; this guards debug and test builds)
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)).is_err() {
                log::error!("VideoVlcComponent: a cleanup task panicked");
            }
        }
    }

    /// Waits up to `timeout` until the cleanup worker has run every task
    /// posted so far; true when it did (or when no worker runs: nothing
    /// queued would run anyway). The test lock calls it before it is
    /// released, so the players a test dropped are stopped, and the power
    /// saver resumed, while that test still owns the shared state.
    #[cfg(test)]
    pub(crate) fn wait_for_cleanup(timeout: std::time::Duration) -> bool {
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let mut c = lock_cleanup();
            if c.exit || c.thread.as_ref().is_none_or(|t| t.is_finished()) {
                return true;
            }
            c.queue.push_back(Box::new(move || {
                let _ = tx.send(());
            }));
        }
        CLEANUP_COND.notify_one();
        rx.recv_timeout(timeout).is_ok()
    }

    /// `postCleanupTask`: post a cleanup task to the shared background
    /// worker thread.
    fn post_cleanup_task(task: Box<dyn FnOnce() + Send>) {
        {
            let mut c = lock_cleanup();
            // Lazily start the persistent worker thread on first use
            // (ES's `sCleanupRunning` is "a worker is alive": ES starts one
            // once, and aborts when it cannot; here a failed start leaves
            // none, and the tests post tasks after `deinit()`, so a worker
            // is started whenever none is alive, or the tasks would never
            // run and their players leak)
            if c.thread.as_ref().is_none_or(|t| t.is_finished()) {
                c.exit = false;
                c.thread = std::thread::Builder::new()
                    .name("vlc-cleanup".into())
                    .spawn(Self::cleanup_worker)
                    .ok();
                // Thread is kept joinable — deinit() will join it on shutdown.
            }
            c.queue.push_back(task);
        }
        CLEANUP_COND.notify_one();
    }

    /// `deinit`: signal the cleanup worker to exit and wait for it to
    /// finish. Must be called after all VideoVlcComponent instances are
    /// destroyed.
    pub fn deinit() {
        // Signal the worker thread to exit once the queue is drained
        let thread = {
            let mut c = lock_cleanup();
            c.exit = true;
            c.thread.take()
        };
        CLEANUP_COND.notify_one();

        if let Some(thread) = thread {
            let _ = thread.join();
        }

        let vlc = VLC.swap(ptr::null_mut(), Ordering::SeqCst);
        if !vlc.is_null() {
            // SAFETY: the instance was created by libvlc_new.
            unsafe { libvlc_release(vlc) };
        }
    }

    /// `setupVLC`.
    pub fn setup_vlc(subtitles: &str) {
        // If VLC hasn't been initialised yet then do it now
        if VLC.load(Ordering::SeqCst).is_null() {
            let args = vlc_args(subtitles, &system_conf::get("vlc.commandline"));
            let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
            // SAFETY: argv holds valid C strings that outlive the call.
            let vlc = unsafe { libvlc_new(argv.len() as c_int, argv.as_ptr()) };
            VLC.store(vlc, Ordering::SeqCst);
        }
    }

    /// Whether libVLC could be initialised (`mVLC != NULL`).
    pub fn is_vlc_available() -> bool {
        !VLC.load(Ordering::SeqCst).is_null()
    }

    /// `resize`: calculates the correct mSize from our resizing information
    /// (set by setResize/setMaxSize). Used internally whenever the resizing
    /// parameters or texture change.
    fn resize(v: &mut VideoBase) {
        // ES: `if(!mTexture) return;` never returns, the texture always
        // exists.
        let texture_size = Vec2::new(v.video_width as f32, v.video_height as f32);

        if texture_size == Vec2::ZERO {
            return;
        }

        let size = resized(texture_size, v.target_size, v.target_is_max);
        v.base.set_size_raw(size);

        // mSize.y() should already be rounded
        // ES: mTexture->rasterizeAt(...) has no effect on a pixel texture.

        v.on_size_changed();
    }

    /// `setupContext`.
    fn setup_context(&mut self, v: &mut VideoBase) {
        if self.context.is_none() {
            // Create an RGBA surface to render the video into
            let (w, h) = (v.video_width, v.video_height);
            self.context = Some(Box::new(VideoContext {
                surface: UnsafeCell::new(vec![0u8; w as usize * h as usize * 4]),
                width: w,
                height: h,
                busy: Mutex::new(false),
                idle: Condvar::new(),
                frames: AtomicU32::new(0),
                valid: true,
            }));
            self.texture = Some(renderer::create_texture(
                TextureType::Rgba,
                true,
                false,
                w,
                h,
                None,
            ));
            self.uploaded_frames = 0;
            Self::resize(v);
        }
    }

    /// `freeContext`.
    #[allow(dead_code)]
    fn free_context(&mut self) {
        self.context = None;
        self.texture = None;
    }

    /// `handleParsing`: called each frame to check if async media parsing
    /// has completed; once done, extracts track info and starts playback.
    fn handle_parsing(&mut self, v: &mut VideoBase) {
        if !self.media_parsing || self.media.is_null() {
            return;
        }

        // Poll — not yet parsed, come back next frame
        // SAFETY: media is a live libVLC media.
        if unsafe { libvlc_media_get_parsed_status(self.media) } == 0 {
            return;
        }

        self.media_parsing = false;
        self.on_media_parsed(v);
    }

    /// `onMediaParsed`: second half of startVideo — runs after parsing
    /// finishes.
    fn on_media_parsed(&mut self, v: &mut VideoBase) {
        let mut tracks: *mut *mut libvlc_media_track_t = ptr::null_mut();
        let mut has_audio_track = false;
        // SAFETY: media is a live parsed media; tracks are released below.
        unsafe {
            let track_count = libvlc_media_tracks_get(self.media, &mut tracks);
            for track in 0..track_count as usize {
                let t = &**tracks.add(track);
                if t.i_type == LIBVLC_TRACK_AUDIO {
                    has_audio_track = true;
                } else if t.i_type == LIBVLC_TRACK_VIDEO && v.video_width == 0 {
                    v.video_width = (*t.video).i_width;
                    v.video_height = (*t.video).i_height;
                    if has_audio_track {
                        break;
                    }
                }
            }
            libvlc_media_tracks_release(tracks, track_count);
        }

        // Make sure we found a valid video track
        // ES bug fixed: the track's size (read from the file) sizes the
        // RGBA surface libVLC renders into, `width * height * 4` bytes, and
        // its pitch, `width * 4`: a size whose bytes overflow (32-bit
        // targets) gave a small surface libVLC wrote past. Such a video is
        // not played, like one without a video track. The sizes chosen
        // below are smaller or bounded (`linearSmooth`).
        if v.video_width > 0 && v.video_height > 0 && surface_fits(v.video_width, v.video_height) {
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
            // Batocera's OptimizeVideo: never decode above the screen or
            // the (smaller) drawn size
            if let Some((w, h)) = video::optimized_video_size(
                v.video_width,
                v.video_height,
                v.target_size,
                false,
                (renderer::get_screen_width(), renderer::get_screen_height()),
            ) {
                (v.video_width, v.video_height) = (w, h);
            }
            // Batocera's `linearSmooth` (a `GL_LINEAR` texture): pictures
            // magnified by libVLC's scaler, at the drawn size
            if v.linear_smooth
                && let Some((w, h)) = video::smooth_video_size(
                    v.video_width,
                    v.video_height,
                    v.target_size,
                    v.target_is_max,
                    v.target_is_min,
                )
            {
                (v.video_width, v.video_height) = (w, h);
            }
            power_saver::pause();
            self.setup_context(v);

            // Setup the media player
            // SAFETY: media is live; the context outlives the player (both
            // are released together by the cleanup task).
            unsafe {
                self.media_player = libvlc_media_player_new_from_media(self.media);

                self.set_mute_mode(v);

                libvlc_media_player_play(self.media_player);
                let ctx = self
                    .context
                    .as_deref()
                    .map_or(ptr::null(), |c| c as *const _);
                libvlc_video_set_callbacks(
                    self.media_player,
                    Some(lock),
                    Some(unlock),
                    Some(display),
                    ctx as *mut c_void,
                );
                let chroma = c"RGBA";
                libvlc_video_set_format(
                    self.media_player,
                    chroma.as_ptr(),
                    v.video_width,
                    v.video_height,
                    v.video_width * 4,
                );
            }

            // Update the playing state
            v.on_video_started();

            self.audible = has_audio_track && !is_muted(v.screensaver_mode, v.play_audio);
            if self.audible {
                video::notify_playing(true);
            }
        }
    }

    /// `setMuteMode`.
    fn set_mute_mode(&self, v: &VideoBase) {
        if is_muted(v.screensaver_mode, v.play_audio) {
            // SAFETY: media is live.
            unsafe { libvlc_media_add_option(self.media, c":no-audio".as_ptr()) };
        }
    }

    /// Uploads the frame libVLC rendered last, if it changed, with
    /// Batocera's `saturation` / `roundCorners` applied to it.
    fn upload_frame(&mut self, effects: Option<PictureEffects>) {
        let (Some(c), Some(texture)) = (self.context.as_deref(), &self.texture) else {
            return;
        };
        c.lock();
        let frames = c.frames.load(Ordering::Acquire);
        if frames != self.uploaded_frames {
            // SAFETY: the semaphore is held; libVLC renders the next frame
            // over the whole buffer.
            let surface = unsafe { &mut *c.surface.get() };
            if let Some(fx) = effects {
                fx.apply(surface, c.width as usize, c.height as usize);
            }
            renderer::update_texture(texture, 0, 0, c.width, c.height, surface);
            self.uploaded_frames = frames;
        }
        c.unlock();
    }
}

#[cfg(feature = "vlc")]
/// The arguments of `libvlc_new` in `setupVLC`, then Batocera's
/// `--no-video-title-show` and the space-separated tokens of the
/// `vlc.commandline` system setting.
fn vlc_args(subtitles: &str, command_line: &str) -> Vec<CString> {
    let mut args = vec![CString::from(c"--quiet")];
    if !subtitles.is_empty() {
        args.push(CString::from(c"--sub-file"));
        args.push(CString::new(subtitles).unwrap_or_default());
    }
    args.push(CString::from(c"--no-video-title-show"));
    args.extend(split_options(command_line));
    args
}

#[cfg(feature = "vlc")]
/// Batocera's `Utils::String::split(value, ' ')` of `vlc.commandline` and
/// `vlc.options`, as C strings (empty tokens skipped).
fn split_options(value: &str) -> impl Iterator<Item = CString> + '_ {
    value
        .split(' ')
        .filter(|t| !t.is_empty())
        .filter_map(|t| CString::new(t).ok())
}

#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
/// The mute condition of `setMuteMode` (shared with the FFmpeg player),
/// Batocera's: the element's `audio`, then `VideoAudio` outside the
/// screensaver and `ScreenSaverVideoMute` in it (ES also muted the
/// screensaver with `VideoAudio` off).
pub(crate) fn is_muted(screensaver_mode: bool, play_audio: bool) -> bool {
    !play_audio
        || (!screensaver_mode && !settings::get_bool("VideoAudio"))
        || (settings::get_bool("ScreenSaverVideoMute") && screensaver_mode)
}

#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
/// The size computation of `resize` (shared with the FFmpeg player).
pub(crate) fn resized(texture_size: Vec2, target_size: Vec2, target_is_max: bool) -> Vec2 {
    // SVG rasterization is determined by height (see SVGResource.cpp), and rasterization is done in terms of pixels
    // if rounding is off enough in the rasterization step (for images with extreme aspect ratios), it can cause cutoff when the aspect ratio breaks
    // so, we always make sure the resultant height is an integer to make sure cutoff doesn't happen, and scale width from that
    // (you'll see this scattered throughout the function)
    // this is probably not the best way, so if you're familiar with this problem and have a better solution, please make a pull request!
    // (Batocera commented the rounding out: not with its rendering)
    let round: fn(f32) -> f32 = if crate::core::renderer::batocera_rendering() {
        |x| x
    } else {
        math::round
    };
    let mut size;
    if target_is_max {
        size = texture_size;

        let resize_scale = Vec2::new(target_size.x / size.x, target_size.y / size.y);

        if resize_scale.x < resize_scale.y {
            size.x *= resize_scale.x;
            size.y *= resize_scale.x;
        } else {
            size.x *= resize_scale.y;
            size.y *= resize_scale.y;
        }

        // for SVG rasterization, always calculate width from rounded height (see comment above)
        size.y = round(size.y);
        size.x = (size.y / texture_size.y) * texture_size.x;
    } else {
        // if both components are set, we just stretch
        // if no components are set, we don't resize at all
        size = if target_size == Vec2::ZERO {
            texture_size
        } else {
            target_size
        };

        // if only one component is set, we resize in a way that maintains aspect ratio
        // for SVG rasterization, we always calculate width from rounded height (see comment above)
        if target_size.x == 0.0 && target_size.y != 0.0 {
            size.y = round(target_size.y);
            size.x = (size.y / texture_size.y) * texture_size.x;
        } else if target_size.x != 0.0 && target_size.y == 0.0 {
            size.y = round((target_size.x / texture_size.x) * texture_size.y);
            size.x = (size.y / texture_size.y) * texture_size.x;
        }
    }
    size
}

/// Whether a `width` x `height` RGBA surface, its size in bytes and its
/// pitch, fit in memory's address space and libVLC's `unsigned` pitch.
#[cfg_attr(not(feature = "vlc"), allow(dead_code))]
pub(crate) fn surface_fits(width: u32, height: u32) -> bool {
    crate::core::video::rgba_bytes(width, height).is_some() && width.checked_mul(4).is_some()
}

#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
/// The `VlcScreenSaverResolution` scaling of `onMediaParsed` (shared with
/// the FFmpeg player).
pub(crate) fn screensaver_video_size(
    video_width: u32,
    video_height: u32,
    resolution: &str,
    screen_width: i32,
    screen_height: i32,
) -> (u32, u32) {
    if resolution == "original" {
        return (video_width, video_height);
    }
    let mut scale = 1.0f32;
    if resolution == "low" {
        // 25% of screen resolution
        scale = 0.25;
    }
    if resolution == "medium" {
        // 50% of screen resolution
        scale = 0.5;
    }
    if resolution == "high" {
        // 75% of screen resolution
        scale = 0.75;
    }

    let resize_scale = Vec2::new(
        (screen_width as f32 / video_width as f32) * scale,
        (screen_height as f32 / video_height as f32) * scale,
    );

    if resize_scale.x < resize_scale.y {
        (
            (video_width as f32 * resize_scale.x) as u32,
            (video_height as f32 * resize_scale.x) as u32,
        )
    } else {
        (
            (video_width as f32 * resize_scale.y) as u32,
            (video_height as f32 * resize_scale.y) as u32,
        )
    }
}

#[cfg_attr(not(any(feature = "vlc", feature = "ffmpeg")), allow(dead_code))]
/// The quad of `render`, faded in from black, modulated by Batocera's
/// `color` (`0xFFFFFFFF`: ES's quad).
pub(crate) fn video_vertices(size: Vec2, fade_in: f32, color_shift: u32) -> [Vertex; 4] {
    let fade_in = (math::clamp(0.0, 1.0, fade_in) * 255.0) as u32;
    // Renderer::convertColor is the identity (ES colors are 0xRRGGBBAA).
    let mut color = (fade_in << 24) | (fade_in << 16) | (fade_in << 8) | 255;
    if color_shift != 0xFFFFFFFF {
        let channel = |shift: u32| (((color_shift >> shift) & 0xFF) * fade_in / 255) << shift;
        color = channel(24) | channel(16) | channel(8) | (color_shift & 0xFF);
    }
    let mut vertices = [
        Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), color),
        Vertex::new(Vec2::new(0.0, size.y), Vec2::new(0.0, 1.0), color),
        Vertex::new(Vec2::new(size.x, 0.0), Vec2::new(1.0, 0.0), color),
        Vertex::new(Vec2::new(size.x, size.y), Vec2::new(1.0, 1.0), color),
    ];

    // round vertices (Batocera commented the rounding out: not with its
    // rendering)
    if !crate::core::renderer::batocera_rendering() {
        for v in &mut vertices {
            v.pos = v.pos.round();
        }
    }
    vertices
}

#[cfg(feature = "vlc")]
impl VideoVlcComponent {
    /// `stopVideo`'s release of the media and the player. The player is
    /// stopped (on the cleanup thread) before the context libVLC renders
    /// into is freed.
    fn release_media(&mut self) {
        // If we were mid-parse with no player yet, cancel the parse on a background
        // thread so the blocking libvlc_media_parse_stop call doesn't stall the UI.
        if self.media_parsing && !self.media.is_null() {
            let media = SendPtr(self.media);
            self.media = ptr::null_mut();
            self.media_parsing = false;

            Self::post_cleanup_task(Box::new(move || {
                let media = media;
                // SAFETY: the task owns the media.
                unsafe {
                    libvlc_media_parse_stop(media.0);
                    libvlc_media_release(media.0);
                }
            }));
            return;
        }
        self.media_parsing = false;
        // Release the media player on a background thread so the blocking
        // libvlc_media_player_stop call doesn't freeze the UI.
        if !self.media_player.is_null() {
            let player = SendPtr(self.media_player);
            let media = SendPtr(self.media);
            let context = self.context.take();

            self.media_player = ptr::null_mut();
            self.media = ptr::null_mut();
            self.texture = None;

            Self::post_cleanup_task(Box::new(move || {
                let (player, media) = (player, media);
                // SAFETY: the task owns the player and the media; the
                // context is freed once the player is stopped.
                unsafe {
                    libvlc_media_player_stop(player.0);
                    libvlc_media_player_release(player.0);
                    libvlc_media_release(media.0);
                }
                drop(context);
                power_saver::resume();
            }));
        } else if !self.media.is_null() {
            // ES bug fixed: a parsed media without a video track gets no
            // player, and ES never released it (one libVLC media leaked per
            // such file shown).
            // SAFETY: the media is live and owned by this component.
            unsafe { libvlc_media_release(self.media) };
            self.media = ptr::null_mut();
        }
    }
}

#[cfg(feature = "vlc")]
impl Drop for VideoVlcComponent {
    /// `~VideoVlcComponent` (`stopVideo()`): libVLC's threads render into
    /// the context until the player is stopped, so a component dropped
    /// without `stop_video` still hands its player to the cleanup thread
    /// with the context, instead of freeing the context under it.
    fn drop(&mut self) {
        self.release_media();
    }
}

#[cfg(feature = "vlc")]
impl VideoPlayer for VideoVlcComponent {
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
            let vertices = v.picture_vertices();
            let picture = v.picture_transform(parent_trans);
            renderer::set_matrix(&picture);

            // Build a texture for the video frame
            if !self.paused {
                self.upload_frame(v.picture_effects());
            }
            if v.picture_hidden() {
                return;
            }

            // Render it (Batocera's video texture is `linear` with
            // `linearSmooth`), with its `<shader>`'s shapes
            v.draw_picture(&vertices, self.texture.as_ref(), v.linear_smooth);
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
            let vlc = VLC.load(Ordering::SeqCst);
            if !vlc.is_null() && !path.is_empty() {
                // Set the video that we are going to be playing so we don't attempt to restart it
                v.playing_video_path = v.video_path.clone();

                v.current_loop = 0;
                self.paused = false;

                // Open the media
                let Ok(c_path) = CString::new(path) else {
                    return;
                };
                // SAFETY: vlc is a live instance, c_path a valid C string.
                self.media = unsafe { libvlc_media_new_path(vlc, c_path.as_ptr()) };
                if !self.media.is_null() {
                    // Batocera: the `vlc.options` system setting
                    for option in split_options(&system_conf::get("vlc.options")) {
                        // SAFETY: media is live, option a valid C string.
                        unsafe { libvlc_media_add_option(self.media, option.as_ptr()) };
                    }
                    // Batocera: "If we have a playlist : most videos have a
                    // fader, skip it"
                    if v.start_time_us() > 0 {
                        // SAFETY: media is live, the option a C string.
                        unsafe { libvlc_media_add_option(self.media, c":start-time=0.7".as_ptr()) };
                    }
                    // Start async parse — we will poll for completion in handleParsing()
                    // SAFETY: media is live.
                    unsafe {
                        libvlc_media_parse_with_options(self.media, LIBVLC_MEDIA_FETCH_LOCAL, -1)
                    };
                    self.media_parsing = true;
                }
            }
        }
    }

    fn stop_video(&mut self, v: &mut VideoBase) {
        v.is_playing = false;
        v.start_delayed = false;
        v.playing_video_path.clear();
        self.paused = false;
        if std::mem::take(&mut self.audible) {
            video::notify_playing(false);
        }
        self.release_media();
    }

    fn handle_looping(&mut self, v: &mut VideoBase) {
        if v.is_playing && !self.media_player.is_null() {
            // SAFETY: the player is live.
            let state = unsafe { libvlc_media_player_get_state(self.media_player) };
            if state == LIBVLC_ENDED {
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
                // SAFETY: the player and media are live.
                unsafe {
                    //libvlc_media_player_set_position(mMediaPlayer, 0.0f);
                    libvlc_media_player_set_media(self.media_player, self.media);
                    libvlc_media_player_play(self.media_player);
                }
            }
        }
    }

    fn pause_video(&mut self, v: &mut VideoBase) {
        if !v.is_playing && !v.start_delayed {
            return;
        }
        v.is_playing = false;
        v.start_delayed = false;

        if self.media_player.is_null() || self.media.is_null() {
            self.stop_video(v);
            return;
        }
        // SAFETY: the player is live.
        unsafe { libvlc_media_player_set_pause(self.media_player, 1) };
        self.paused = true;
        power_saver::resume();
        if self.audible {
            video::notify_playing(false);
        }
    }

    fn resume_video(&mut self, v: &mut VideoBase) {
        if v.is_playing || !self.paused {
            return;
        }
        self.paused = false;
        v.is_playing = true;
        // SAFETY: a paused component keeps its live player.
        unsafe { libvlc_media_player_play(self.media_player) };
        power_saver::pause();
        if self.audible {
            video::notify_playing(true);
        }
    }

    fn is_paused(&self) -> bool {
        self.paused
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "vlc")]
    use crate::core::components::test_util::Recorder;
    use crate::core::components::video_component::tests::TestEnv;
    #[cfg(feature = "vlc")]
    use crate::core::gui_component::GuiComponent;
    #[cfg(feature = "vlc")]
    use crate::core::renderer::Pixels;

    #[test]
    fn resize_follows_es() {
        let tex = Vec2::new(320.0, 240.0);
        // max size: fit, height rounded, width from height
        assert_eq!(
            resized(tex, Vec2::new(100.0, 100.0), true),
            Vec2::new(100.0, 75.0)
        );
        assert_eq!(
            resized(tex, Vec2::new(400.0, 100.0), true),
            Vec2::new(100.0 / 240.0 * 320.0, 100.0)
        );
        // resize: stretch, none, one axis
        assert_eq!(
            resized(tex, Vec2::new(50.0, 60.0), false),
            Vec2::new(50.0, 60.0)
        );
        assert_eq!(resized(tex, Vec2::ZERO, false), tex);
        assert_eq!(
            resized(tex, Vec2::new(0.0, 120.4), false),
            Vec2::new(160.0, 120.0)
        );
        assert_eq!(
            resized(tex, Vec2::new(160.0, 0.0), false),
            Vec2::new(160.0, 120.0)
        );
    }

    #[test]
    fn screensaver_resolution_scales_to_the_screen() {
        assert_eq!(
            screensaver_video_size(640, 480, "original", 1280, 720),
            (640, 480)
        );
        // 50% of 720 = 360 lines, limited by height
        assert_eq!(
            screensaver_video_size(640, 480, "medium", 1280, 720),
            (480, 360)
        );
        assert_eq!(
            screensaver_video_size(640, 480, "low", 1280, 720),
            (240, 180)
        );
        assert_eq!(
            screensaver_video_size(640, 480, "high", 1280, 720),
            (720, 540)
        );
        // unknown values keep scale 1: fit to the screen
        assert_eq!(
            screensaver_video_size(640, 480, "foo", 1280, 720),
            (960, 720)
        );
    }

    #[test]
    fn track_sizes_whose_surface_overflows_are_not_played() {
        assert!(surface_fits(7680, 4320));
        // pitch past libVLC's unsigned
        assert!(!surface_fits(1 << 30, 1));
        // bytes past the address space (on 32-bit targets, 65536 x 65536
        // already)
        assert!(!surface_fits(u32::MAX, u32::MAX));
        assert_eq!(
            surface_fits(65536, 65536),
            cfg!(not(target_pointer_width = "32"))
        );
    }

    #[test]
    fn vertices_fade_from_black() {
        let v = video_vertices(Vec2::new(10.4, 20.6), 0.5, 0xFFFFFFFF);
        assert_eq!(v[0].col, 0x7F7F7FFF);
        assert_eq!(v[3].pos, Vec2::new(10.0, 21.0));
        assert_eq!(v[1].tex, Vec2::new(0.0, 1.0));
        assert_eq!(
            video_vertices(Vec2::ZERO, 3.0, 0xFFFFFFFF)[0].col,
            0xFFFFFFFF
        );
        // Batocera's `color` modulates the quad, faded the same way
        assert_eq!(
            video_vertices(Vec2::ZERO, 1.0, 0xFF000080)[0].col,
            0xFF000080
        );
        assert_eq!(
            video_vertices(Vec2::ZERO, 0.5, 0x80FF00FF)[0].col,
            0x3F7F00FF
        );
    }

    #[cfg(feature = "vlc")]
    #[test]
    fn vlc_arguments() {
        let a = vlc_args("", "");
        assert_eq!(
            a,
            vec![
                CString::from(c"--quiet"),
                CString::from(c"--no-video-title-show")
            ]
        );
        let a = vlc_args("/t.srt", " --avcodec-hw=none  --no-audio ");
        assert_eq!(a[1].to_str().unwrap(), "--sub-file");
        assert_eq!(a[2].to_str().unwrap(), "/t.srt");
        assert_eq!(a[3].to_str().unwrap(), "--no-video-title-show");
        assert_eq!(a[4].to_str().unwrap(), "--avcodec-hw=none");
        assert_eq!(a[5].to_str().unwrap(), "--no-audio");
        assert_eq!(a.len(), 6);
    }

    #[test]
    fn mute_mode() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", true);
        settings::set_bool("ScreenSaverVideoMute", true);
        assert!(!is_muted(false, true));
        assert!(is_muted(true, true));
        // the element's `audio`
        assert!(is_muted(false, false));
        settings::set_bool("ScreenSaverVideoMute", false);
        settings::set_bool("VideoAudio", false);
        assert!(is_muted(false, true));
        // Batocera: VideoAudio is the game list previews' setting only
        assert!(!is_muted(true, true));
        settings::set_bool("VideoAudio", true);
    }

    #[cfg(feature = "vlc")]
    fn fixture(name: &str) -> String {
        format!("{}/tests/fixtures/video/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// ES bug fixed: stopping releases a media that got no player (no
    /// video track). Skipped when libVLC cannot start.
    #[cfg(feature = "vlc")]
    #[test]
    fn stop_releases_a_media_without_player() {
        let _env = TestEnv::new();
        drop(VideoVlcComponent::new_component(""));
        let vlc = VLC.load(Ordering::SeqCst);
        if vlc.is_null() {
            eprintln!("libVLC unavailable, skipped");
            return;
        }
        let path = CString::new(fixture("green_64x48.avi")).unwrap();
        let mut p = VideoVlcComponent {
            // SAFETY: vlc is a live instance, path a valid C string.
            media: unsafe { libvlc_media_new_path(vlc, path.as_ptr()) },
            media_player: ptr::null_mut(),
            context: None,
            texture: None,
            uploaded_frames: 0,
            media_parsing: false,
            paused: false,
            audible: false,
        };
        assert!(!p.media.is_null());
        let mut v = VideoBase::new();
        p.stop_video(&mut v);
        assert!(p.media.is_null());
    }

    /// A player dropped while libVLC renders into its context (without
    /// `stop_video`) hands both to the cleanup thread, which stops the
    /// player before freeing the context.
    #[cfg(feature = "vlc")]
    #[test]
    fn a_player_dropped_while_playing_is_stopped_first() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        VideoVlcComponent::setup_vlc("");
        if !VideoVlcComponent::is_vlc_available() {
            eprintln!("libVLC unavailable, skipped");
            return;
        }
        let mut v = VideoBase::new();
        v.video_path = fixture("red_blue_64x48.mp4");
        let mut p = VideoVlcComponent::player();
        p.start_video(&mut v);
        let rendering = |p: &VideoVlcComponent| {
            p.context
                .as_ref()
                .is_some_and(|c| c.frames.load(Ordering::Acquire) > 0)
        };
        let start = std::time::Instant::now();
        while !rendering(&p) && start.elapsed().as_secs() < 10 {
            p.handle_parsing(&mut v);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(rendering(&p), "libVLC rendered no frame");
        drop(p);
        let (tx, rx) = std::sync::mpsc::channel();
        VideoVlcComponent::post_cleanup_task(Box::new(move || {
            let _ = tx.send(());
        }));
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .expect("the cleanup thread stopped the player");
        settings::set_bool("VideoAudio", true);
    }

    /// A cleanup task that panics leaves the worker running (it used to
    /// end it, and every later player was never released).
    #[cfg(feature = "vlc")]
    #[test]
    fn the_cleanup_worker_survives_a_panicking_task() {
        VideoVlcComponent::post_cleanup_task(Box::new(|| panic!("a failing cleanup task")));
        let (tx, rx) = std::sync::mpsc::channel();
        VideoVlcComponent::post_cleanup_task(Box::new(move || {
            let _ = tx.send(());
        }));
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .expect("the cleanup worker ran the next task");
    }

    /// The power saver resumed by the cleanup worker after a test dropped
    /// a player: the test lock waits for the worker before it is released,
    /// so the change is made while that test still owns the shared state
    /// (it used to panic when no test held the lock, ending the worker).
    #[cfg(feature = "vlc")]
    #[test]
    fn cleanup_tasks_end_before_the_test_lock_is_released() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            // a test thread, as the harness names them
            .name("video_vlc_component::tests::posting".into())
            .spawn(move || {
                let _lock = crate::core::test_lock::lock();
                VideoVlcComponent::post_cleanup_task(Box::new(move || {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let resumed = std::panic::catch_unwind(power_saver::resume).is_ok();
                    let _ = tx.send(resumed);
                }));
                // the thread ends with the task still running
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(10)),
            Ok(true)
        );
    }

    /// Plays a real clip through libVLC (skipped when libVLC cannot start,
    /// e.g. without its plugins).
    #[cfg(feature = "vlc")]
    #[test]
    fn plays_a_clip_through_libvlc() {
        let _env = TestEnv::new();
        settings::set_bool("VideoAudio", false);
        let rec = Recorder::install(64, 48);
        let mut c = VideoVlcComponent::new_component("");
        if !VideoVlcComponent::is_vlc_available() {
            eprintln!("libVLC unavailable, skipped");
            return;
        }
        c.set_resize(64.0, 48.0);
        c.set_video(&fixture("red_blue_64x48.mp4"));
        c.on_show();
        let start = std::time::Instant::now();
        let mut red = false;
        while start.elapsed().as_secs() < 10 && !red {
            c.update(16);
            c.render(&Transform::IDENTITY);
            let frame = rec.frame();
            if c.is_playing() {
                assert_eq!(c.video().video_size(), (64, 48));
                assert_eq!(c.get_size(), Vec2::new(64.0, 48.0));
                if let Some(tex) = frame.first().and_then(|cmd| cmd.texture.clone())
                    && let Pixels::Rgba(p) = &*tex.pixels()
                {
                    let px = p[p.len() / 2];
                    red = (px >> 16) & 0xFF > 200 && px & 0xFF < 60;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        assert!(red, "no red frame from libVLC");
        c.on_hide();
        assert!(!c.is_playing());
        settings::set_bool("VideoAudio", true);
    }
}
