//! SDL2 audio output (feature `sdl`): ES's exact calls, through the raw
//! bindings: `SDL_InitSubSystem(SDL_INIT_AUDIO)`, `SDL_OpenAudio(&spec,
//! NULL)` (legacy device 1, so SDL converts to the hardware format),
//! `SDL_PauseAudio`, `SDL_GetAudioStatus`, `SDL_CloseAudio`,
//! `SDL_QuitSubSystem`.
//!
//! The mix callback runs on SDL's audio thread under SDL's device lock;
//! when it returns `false` the device is paused from inside the callback
//! with `SDL_PauseAudio(1)`, as ES's `mixAudio` does.

use std::ffi::CStr;
use std::os::raw::{c_int, c_void};
use std::sync::{Mutex, PoisonError};

use sdl2::sys;

use super::{AudioDevice, AudioSpec, AudioStatus, MixCallback};

/// The callback of the open device (one device at a time, like device 1).
static CALLBACK: Mutex<Option<MixCallback>> = Mutex::new(None);

fn sdl_error() -> String {
    // SAFETY: SDL_GetError returns a valid NUL-terminated string.
    unsafe { CStr::from_ptr(sys::SDL_GetError()) }
        .to_string_lossy()
        .into_owned()
}

pub(super) fn init_subsystem() -> Result<(), String> {
    // SAFETY: plain SDL call.
    if unsafe { sys::SDL_InitSubSystem(sys::SDL_INIT_AUDIO) } != 0 {
        return Err(sdl_error());
    }
    Ok(())
}

pub(super) fn quit_subsystem() {
    // SAFETY: plain SDL call; reference counted by SDL.
    unsafe { sys::SDL_QuitSubSystem(sys::SDL_INIT_AUDIO) };
}

unsafe extern "C" fn mix_audio(_unused: *mut c_void, stream: *mut u8, len: c_int) {
    let cb = *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(cb) = cb else { return };
    if stream.is_null() || len <= 0 {
        return;
    }
    // SAFETY: SDL hands a buffer of `len` writable bytes.
    let buf = unsafe { std::slice::from_raw_parts_mut(stream, len as usize) };
    let still_playing = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(buf))).unwrap_or(false);
    if !still_playing {
        // no. pause audio till a Sound::play() wakes us up
        // SAFETY: SDL's device lock is recursive; ES does this in its callback.
        unsafe { sys::SDL_PauseAudio(1) };
    }
}

struct SdlDevice;

pub(super) fn open_audio(desired: &AudioSpec, callback: MixCallback) -> Result<Box<dyn AudioDevice>, String> {
    *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner) = Some(callback);
    let mut spec = sys::SDL_AudioSpec {
        freq: desired.freq,
        format: desired.format,
        channels: desired.channels,
        silence: 0,
        samples: desired.samples,
        padding: 0,
        size: 0,
        callback: Some(mix_audio),
        userdata: std::ptr::null_mut(),
    };
    // SAFETY: valid spec; obtained == NULL lets SDL convert.
    if unsafe { sys::SDL_OpenAudio(&mut spec, std::ptr::null_mut()) } < 0 {
        return Err(sdl_error());
    }
    Ok(Box::new(SdlDevice))
}

impl AudioDevice for SdlDevice {
    fn pause(&mut self, pause_on: bool) {
        // SAFETY: plain SDL call.
        unsafe { sys::SDL_PauseAudio(c_int::from(pause_on)) };
    }

    fn status(&self) -> AudioStatus {
        // SAFETY: plain SDL call.
        match unsafe { sys::SDL_GetAudioStatus() } {
            sys::SDL_AudioStatus::SDL_AUDIO_PLAYING => AudioStatus::Playing,
            sys::SDL_AudioStatus::SDL_AUDIO_PAUSED => AudioStatus::Paused,
            _ => AudioStatus::Stopped,
        }
    }
}

impl Drop for SdlDevice {
    fn drop(&mut self) {
        // SAFETY: plain SDL call; waits for the audio thread.
        unsafe { sys::SDL_CloseAudio() };
    }
}
