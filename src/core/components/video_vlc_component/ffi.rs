//! The libVLC 3 API ES uses (`<vlc/vlc.h>`), behind owning types: the
//! only unsafe code of the libVLC player.
//!
//! * [`Instance`] (`libvlc_instance_t`) is shared through an `Arc`: every
//!   [`Media`] holds a clone, so the instance is released
//!   (`libvlc_release`) only after the last media and player using it,
//!   whatever drops the global handle first (`VideoVlcComponent::deinit`).
//! * [`Media`] (`libvlc_media_t`) is released when dropped.
//! * [`Player`] (`libvlc_media_player_t`) owns its media and the
//!   [`VideoContext`] libVLC's threads render into. Dropping it hands a
//!   [`Teardown`] to `post_teardown` (the cleanup thread), which stops the
//!   player, releases it, then its media, and only then frees the context:
//!   libVLC never renders into freed memory, however the player is dropped.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::cell::UnsafeCell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

#[allow(non_camel_case_types)]
mod sys {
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

/// `libvlc_media_parse_flag_t::libvlc_media_fetch_local`.
pub const MEDIA_FETCH_LOCAL: c_int = 0x02;
/// `libvlc_state_t::libvlc_Ended`.
pub const STATE_ENDED: c_int = 6;

/// A libVLC instance (`libvlc_new`), released when the last `Arc` drops.
pub struct Instance(NonNull<sys::libvlc_instance_t>);

// SAFETY: libVLC instances may be used and released from any thread.
unsafe impl Send for Instance {}
// SAFETY: as above; every libVLC call taking an instance is thread-safe.
unsafe impl Sync for Instance {}

impl Instance {
    /// `libvlc_new(argc, argv)`; `None` when libVLC cannot start.
    pub fn new(args: &[CString]) -> Option<Arc<Self>> {
        let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        let argc = c_int::try_from(argv.len()).ok()?;
        // SAFETY: argv holds valid C strings that outlive the call.
        let raw = unsafe { sys::libvlc_new(argc, argv.as_ptr()) };
        NonNull::new(raw).map(|p| Arc::new(Self(p)))
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: created by libvlc_new; no media or player is left (each
        // holds an `Arc` of the instance).
        unsafe { sys::libvlc_release(self.0.as_ptr()) };
    }
}

/// What [`Media::tracks`] reports of each track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    Audio,
    /// A video track and its size.
    Video {
        width: u32,
        height: u32,
    },
    Other,
}

/// A libVLC media (`libvlc_media_new_path`), released when dropped.
pub struct Media {
    raw: NonNull<sys::libvlc_media_t>,
    /// The instance it was created by, kept alive as long as the media.
    _instance: Arc<Instance>,
}

// SAFETY: libVLC media may be used and released from any thread; the
// handle is owned.
unsafe impl Send for Media {}

impl Media {
    /// `libvlc_media_new_path`; `None` when libVLC returns no media.
    pub fn new_path(instance: &Arc<Instance>, path: &CStr) -> Option<Self> {
        // SAFETY: a live instance and a valid C string.
        let raw = unsafe { sys::libvlc_media_new_path(instance.0.as_ptr(), path.as_ptr()) };
        NonNull::new(raw).map(|raw| Self {
            raw,
            _instance: instance.clone(),
        })
    }

    /// `libvlc_media_add_option`.
    pub fn add_option(&self, option: &CStr) {
        // SAFETY: a live media and a valid C string.
        unsafe { sys::libvlc_media_add_option(self.raw.as_ptr(), option.as_ptr()) };
    }

    /// `libvlc_media_parse_with_options`.
    pub fn parse_with_options(&self, flags: c_int, timeout: c_int) -> c_int {
        // SAFETY: a live media.
        unsafe { sys::libvlc_media_parse_with_options(self.raw.as_ptr(), flags, timeout) }
    }

    /// `libvlc_media_parse_stop`.
    pub fn parse_stop(&self) {
        // SAFETY: a live media.
        unsafe { sys::libvlc_media_parse_stop(self.raw.as_ptr()) };
    }

    /// `libvlc_media_get_parsed_status`.
    pub fn parsed_status(&self) -> c_int {
        // SAFETY: a live media.
        unsafe { sys::libvlc_media_get_parsed_status(self.raw.as_ptr()) }
    }

    /// `libvlc_media_tracks_get`: calls `f` with each track in order
    /// until it returns `false`, then `libvlc_media_tracks_release`.
    pub fn tracks(&self, mut f: impl FnMut(Track) -> bool) {
        let mut tracks: *mut *mut sys::libvlc_media_track_t = ptr::null_mut();
        // SAFETY: a live media; `tracks` receives an array of `count`
        // valid track pointers, read until it is released (once) at the
        // end.
        let count = unsafe { sys::libvlc_media_tracks_get(self.raw.as_ptr(), &raw mut tracks) };
        if tracks.is_null() {
            return;
        }
        // SAFETY: `count` entries of the array.
        let list = unsafe { std::slice::from_raw_parts(tracks, count as usize) };
        for &t in list {
            // SAFETY: each entry points to a track, valid until the release.
            let t = unsafe { &*t };
            let track = match t.i_type {
                sys::LIBVLC_TRACK_AUDIO => Track::Audio,
                sys::LIBVLC_TRACK_VIDEO => {
                    // SAFETY: the `video` member of a video track's union
                    // points to its `libvlc_video_track_t`.
                    let video = unsafe { &*t.video };
                    Track::Video {
                        width: video.i_width,
                        height: video.i_height,
                    }
                }
                _ => Track::Other,
            };
            if !f(track) {
                break;
            }
        }
        // SAFETY: the array libvlc_media_tracks_get returned, released once.
        unsafe { sys::libvlc_media_tracks_release(tracks, count) };
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        // SAFETY: the media is owned and released once; a player using it
        // holds this `Media` and is released first.
        unsafe { sys::libvlc_media_release(self.raw.as_ptr()) };
    }
}

/// `VideoContext`: the buffer libVLC renders into, and its mutex.
pub struct VideoContext {
    /// Written by libVLC's threads through the pointer the `lock` callback
    /// returns, read by the UI thread, each with the semaphore held.
    surface: UnsafeCell<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    /// ES's `SDL_mutex`, held from libVLC's `lock` callback to its
    /// `unlock` callback (two calls, so no guard can span them): a binary
    /// semaphore, `true` while a thread holds the surface.
    busy: Mutex<bool>,
    /// Signaled when `busy` becomes `false`.
    idle: Condvar,
    /// Frames rendered so far (incremented by `unlock`).
    frames: AtomicU32,
    pub valid: bool,
}

// SAFETY: the surface is only accessed with the semaphore held (by
// libVLC's threads between lock/unlock and by `with_surface`).
unsafe impl Sync for VideoContext {}

impl VideoContext {
    /// A black `width` x `height` RGBA surface.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            surface: UnsafeCell::new(vec![0u8; width as usize * height as usize * 4]),
            width,
            height,
            busy: Mutex::new(false),
            idle: Condvar::new(),
            frames: AtomicU32::new(0),
            valid: true,
        }
    }

    /// Frames libVLC rendered so far.
    pub fn frames(&self) -> u32 {
        self.frames.load(Ordering::Acquire)
    }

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

    /// Runs `f` on the surface and the frames rendered so far, with the
    /// semaphore held: libVLC does not write the surface meanwhile.
    pub fn with_surface<R>(&self, f: impl FnOnce(&mut [u8], u32) -> R) -> R {
        self.lock();
        // SAFETY: the semaphore is held, so no libVLC thread writes the
        // surface and no other reference to it exists.
        let surface = unsafe { &mut *self.surface.get() };
        let r = f(surface, self.frames());
        self.unlock();
        r
    }
}

/// VLC prepares to render a video frame.
unsafe extern "C" fn lock(data: *mut c_void, p_pixels: *mut *mut c_void) -> *mut c_void {
    // SAFETY: `data` is the VideoContext registered with the callbacks,
    // alive until the player is stopped (`Teardown`).
    let c = unsafe { &*data.cast_const().cast::<VideoContext>() };
    c.lock();
    // SAFETY: once the semaphore is held, the surface is libVLC's until
    // `unlock`; the buffer is never reallocated.
    let pixels = unsafe { (*c.surface.get()).as_mut_ptr() };
    // SAFETY: `p_pixels` is libVLC's out pointer.
    unsafe { *p_pixels = pixels.cast() };
    ptr::null_mut() // Picture identifier, not needed here.
}

/// VLC just rendered a video frame.
unsafe extern "C" fn unlock(data: *mut c_void, _id: *mut c_void, _p_pixels: *const *mut c_void) {
    // SAFETY: as in `lock`.
    let c = unsafe { &*(data as *const VideoContext) };
    c.frames.fetch_add(1, Ordering::Release);
    c.unlock();
}

/// VLC wants to display a video frame.
unsafe extern "C" fn display(_data: *mut c_void, _id: *mut c_void) {
    //Data to be displayed
}

/// A libVLC media player (`libvlc_media_player_new_from_media`) with its
/// media and the context its video callbacks render into. Dropping it
/// hands a [`Teardown`] to `post_teardown`.
pub struct Player {
    teardown: Option<Teardown>,
}

impl Player {
    /// `libvlc_media_player_new_from_media(media)`, the player rendering
    /// into `context` once [`set_callbacks`](Self::set_callbacks) is
    /// called. `Err(media)` when libVLC returns no player.
    pub fn new(media: Media, context: Arc<VideoContext>) -> Result<Self, Media> {
        // SAFETY: a live media.
        let raw = unsafe { sys::libvlc_media_player_new_from_media(media.raw.as_ptr()) };
        let Some(raw) = NonNull::new(raw) else {
            return Err(media);
        };
        Ok(Self {
            teardown: Some(Teardown {
                raw,
                media: Some(media),
                context: Some(context),
            }),
        })
    }

    fn parts(&self) -> &Teardown {
        self.teardown.as_ref().expect("taken only by drop")
    }

    fn raw(&self) -> *mut sys::libvlc_media_player_t {
        self.parts().raw.as_ptr()
    }

    /// The player's media.
    pub fn media(&self) -> &Media {
        self.parts().media.as_ref().expect("taken only by drop")
    }

    /// `libvlc_media_player_play`.
    pub fn play(&self) {
        // SAFETY: a live player.
        unsafe { sys::libvlc_media_player_play(self.raw()) };
    }

    /// `libvlc_media_player_set_pause`.
    pub fn set_pause(&self, pause: bool) {
        // SAFETY: a live player.
        unsafe { sys::libvlc_media_player_set_pause(self.raw(), c_int::from(pause)) };
    }

    /// `libvlc_media_player_get_state`.
    pub fn state(&self) -> c_int {
        // SAFETY: a live player.
        unsafe { sys::libvlc_media_player_get_state(self.raw()) }
    }

    /// `libvlc_media_player_set_media(player, its own media)`: rewinds.
    pub fn set_own_media(&self) {
        // SAFETY: a live player and its live media.
        unsafe { sys::libvlc_media_player_set_media(self.raw(), self.media().raw.as_ptr()) };
    }

    /// `libvlc_video_set_callbacks` with the player's context.
    pub fn set_callbacks(&self) {
        let ctx = self
            .parts()
            .context
            .as_ref()
            .map_or(ptr::null(), Arc::as_ptr);
        // SAFETY: a live player; the context outlives it (the teardown
        // stops the player before dropping its `Arc` of the context).
        unsafe {
            sys::libvlc_video_set_callbacks(
                self.raw(),
                Some(lock),
                Some(unlock),
                Some(display),
                ctx.cast_mut().cast(),
            );
        }
    }

    /// `libvlc_video_set_format`, with a pitch of `width * 4`.
    pub fn set_format(&self, chroma: &CStr, width: u32, height: u32) {
        // SAFETY: a live player and a valid C string.
        unsafe {
            sys::libvlc_video_set_format(
                self.raw(),
                chroma.as_ptr(),
                width,
                height,
                width.saturating_mul(4),
            );
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(t) = self.teardown.take() {
            super::post_teardown(t);
        }
    }
}

/// A dropped [`Player`] on its way to the cleanup thread: dropping it
/// stops the player (`libvlc_media_player_stop`, which may block), then
/// releases the player, then the media, then frees the context.
pub struct Teardown {
    raw: NonNull<sys::libvlc_media_player_t>,
    media: Option<Media>,
    context: Option<Arc<VideoContext>>,
}

// SAFETY: libVLC players may be stopped and released from any thread; the
// handle is owned. The context is `Sync` and its `Arc` `Send`.
unsafe impl Send for Teardown {}

impl Drop for Teardown {
    fn drop(&mut self) {
        // SAFETY: the player is owned and live.
        unsafe { sys::libvlc_media_player_stop(self.raw.as_ptr()) };
        // SAFETY: the player is owned and released once, after it stopped:
        // libVLC's threads no longer use the context.
        unsafe { sys::libvlc_media_player_release(self.raw.as_ptr()) };
        drop(self.media.take());
        drop(self.context.take());
    }
}
