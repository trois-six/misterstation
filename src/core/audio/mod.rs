//! Audio platform layer (not an ES file): what ES gets from SDL2's audio
//! subsystem.
//!
//! * [`wave`]: `SDL_LoadWAV` (SDL 2.26 `SDL_wave.c`), decoding PCM, IEEE
//!   float, A-law, mu-law, MS ADPCM and IMA ADPCM files.
//! * [`cvt`]: `SDL_BuildAudioCVT` + `SDL_ConvertAudio` (SDL 2.26
//!   `SDL_audiocvt.c` / `SDL_audiotypecvt.c`), including SDL's bandlimited
//!   resampler, so sounds are converted to the same samples SDL produces.
//! * [`mix_audio_format`]: `SDL_MixAudioFormat` for `AUDIO_S16LSB`.
//! * Output devices behind [`AudioDevice`], opened by [`open_audio`] with a
//!   callback that pulls mixed samples, as `SDL_OpenAudio` does:
//!   * SDL2 audio (feature `sdl`), exactly ES's calls;
//!   * on Linux without SDL: Main_MiSTer's HPS audio buffer `/dev/MrAudio`
//!     when present (MiSTer), else the first ALSA PCM playback device
//!     through the kernel ioctls (no libasound);
//!   * a null device (clocked, discards samples) when no output exists.
//!
//!   The native outputs (all but SDL) are shared: every device opened is
//!   mixed into one hardware stream (see `threaded.rs`).
//!
//!   Each backend tells the callback when the chunk it fills will be heard
//!   ([`chunk_play_time`]): the FFmpeg player's sound and picture are
//!   synchronized on it.
//! * [`alsa_ctl`] (Linux): ALSA simple-mixer volume through the control
//!   ioctls, for `VolumeControl`.
//! * Batocera's background music (not in ES): [`music`] (streamed
//!   decoders), [`song_title`] (the name shown when a song starts),
//!   [`favorite_music`] (the favorite songs playlist).

pub mod cvt;
pub mod favorite_music;
pub mod music;
pub mod song_title;
pub mod wave;

#[cfg(target_os = "linux")]
pub mod alsa_ctl;
#[cfg(all(target_os = "linux", not(feature = "sdl")))]
mod alsa_pcm;
mod linear_resampler;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(all(target_os = "linux", not(feature = "sdl")))]
mod mraudio;
mod resampler_filter;
#[cfg(feature = "sdl")]
mod sdl;
#[cfg(feature = "sdl")]
pub use sdl::SdlOutput;
// SDL has its own audio thread: there only the tests use it.
#[cfg(any(not(feature = "sdl"), test))]
mod threaded;
// the video player's tests run its output on an exclusive fake sink
#[cfg(all(test, feature = "ffmpeg", not(feature = "sdl")))]
pub(crate) use threaded::{PcmSink, open as open_shared};

use std::cell::Cell;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

#[cfg(test)]
use crate::core::test_lock;

thread_local! {
    /// See [`chunk_play_time`]; set by the backend on its audio thread.
    static CHUNK_PLAY_TIME: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// When the first frame of the chunk the running [`MixCallback`] fills
/// will be heard (not in SDL): the callback's time plus what the output
/// still has to play before it (SDL's buffer, the ALSA delay, the frames
/// queued in MrAudio's ring...), as its backend estimates it. Outside a
/// callback, or from a backend that does not know (the tests' fake
/// devices), now.
pub fn chunk_play_time() -> Instant {
    CHUNK_PLAY_TIME.get().unwrap_or_else(Instant::now)
}

/// Sets what [`chunk_play_time`] returns on this thread, for the callback
/// called next.
pub(crate) fn set_chunk_play_time(at: Instant) {
    CHUNK_PLAY_TIME.set(Some(at));
}

/// `SDL_AudioFormat`.
pub type AudioFormat = u16;

/// `SDL_AUDIO_MASK_BITSIZE`.
pub const AUDIO_MASK_BITSIZE: AudioFormat = 0xFF;
/// `SDL_AUDIO_MASK_DATATYPE`.
pub const AUDIO_MASK_DATATYPE: AudioFormat = 1 << 8;
/// `SDL_AUDIO_MASK_ENDIAN`.
pub const AUDIO_MASK_ENDIAN: AudioFormat = 1 << 12;
/// `SDL_AUDIO_MASK_SIGNED`.
pub const AUDIO_MASK_SIGNED: AudioFormat = 1 << 15;

pub const AUDIO_U8: AudioFormat = 0x0008;
pub const AUDIO_S8: AudioFormat = 0x8008;
pub const AUDIO_U16LSB: AudioFormat = 0x0010;
pub const AUDIO_S16LSB: AudioFormat = 0x8010;
pub const AUDIO_U16MSB: AudioFormat = 0x1010;
pub const AUDIO_S16MSB: AudioFormat = 0x9010;
/// `AUDIO_U16` is `AUDIO_U16LSB`.
pub const AUDIO_U16: AudioFormat = AUDIO_U16LSB;
/// `AUDIO_S16` is `AUDIO_S16LSB`.
pub const AUDIO_S16: AudioFormat = AUDIO_S16LSB;
pub const AUDIO_S32LSB: AudioFormat = 0x8020;
pub const AUDIO_S32MSB: AudioFormat = 0x9020;
/// `AUDIO_S32` is `AUDIO_S32LSB`.
pub const AUDIO_S32: AudioFormat = AUDIO_S32LSB;
pub const AUDIO_F32LSB: AudioFormat = 0x8120;
pub const AUDIO_F32MSB: AudioFormat = 0x9120;
/// `AUDIO_F32` is `AUDIO_F32LSB`.
pub const AUDIO_F32: AudioFormat = AUDIO_F32LSB;
/// `AUDIO_S16SYS`: every supported target is little-endian.
pub const AUDIO_S16SYS: AudioFormat = AUDIO_S16LSB;
/// `AUDIO_S32SYS`.
pub const AUDIO_S32SYS: AudioFormat = AUDIO_S32LSB;
/// `AUDIO_F32SYS`.
pub const AUDIO_F32SYS: AudioFormat = AUDIO_F32LSB;

/// `SDL_AUDIO_BITSIZE`.
pub const fn audio_bitsize(x: AudioFormat) -> u16 {
    x & AUDIO_MASK_BITSIZE
}
/// `SDL_AUDIO_ISFLOAT`.
pub const fn audio_is_float(x: AudioFormat) -> bool {
    x & AUDIO_MASK_DATATYPE != 0
}
/// `SDL_AUDIO_ISBIGENDIAN`.
pub const fn audio_is_big_endian(x: AudioFormat) -> bool {
    x & AUDIO_MASK_ENDIAN != 0
}
/// `SDL_AUDIO_ISSIGNED`.
#[cfg(test)]
pub const fn audio_is_signed(x: AudioFormat) -> bool {
    x & AUDIO_MASK_SIGNED != 0
}

/// `SDL_SilenceValueForFormat`.
pub fn silence_value_for_format(format: AudioFormat) -> u8 {
    match format {
        // !!! FIXME: 0x80 isn't perfect for U16, but we can't fit 0x8000 in a
        // byte. We just have to live with this.
        AUDIO_U8 | AUDIO_U16LSB | AUDIO_U16MSB => 0x80,
        _ => 0x00,
    }
}

/// `SDL_AudioSpec` without the callback (passed to [`open_audio`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AudioSpec {
    /// DSP frequency -- samples per second.
    pub freq: i32,
    /// Audio data format.
    pub format: AudioFormat,
    /// Number of channels: 1 mono, 2 stereo.
    pub channels: u8,
    /// Audio buffer silence value (calculated).
    pub silence: u8,
    /// Audio buffer size in sample frames (total samples divided by channel
    /// count).
    pub samples: u16,
    /// Audio buffer size in bytes (calculated).
    pub size: u32,
}

/// `SDL_AudioStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioStatus {
    Stopped,
    Playing,
    Paused,
}

/// `SDL_MIX_MAXVOLUME`.
pub const MIX_MAXVOLUME: i32 = 128;

/// The audio callback: fills `stream` (in the opened spec's format) and
/// returns `false` to have the device pause itself, which is what ES's
/// `mixAudio` does with `SDL_PauseAudio(1)` from inside the callback. The
/// pause takes effect atomically with the callback, as with SDL (whose
/// callback runs under the device lock).
///
/// Called on the device's thread; must not allocate or block.
pub type MixCallback = fn(&mut [u8]) -> bool;

/// An opened output device (`SDL_OpenAudio`'s device 1). Dropping it is
/// `SDL_CloseAudio`.
pub trait AudioDevice: Send {
    /// `SDL_PauseAudio`.
    fn pause(&mut self, pause_on: bool);
    /// `SDL_GetAudioStatus` while the device is open.
    fn status(&self) -> AudioStatus;
}

/// `SDL_MixAudioFormat(dst, src, AUDIO_S16LSB, len, volume)`: adds `src`
/// to `dst` with saturation; `src` is scaled by `volume / 128` first. Odd
/// trailing bytes are ignored, as `len /= 2` does in SDL.
pub fn mix_audio_format_s16lsb(dst: &mut [u8], src: &[u8], volume: i32) {
    if volume == 0 {
        return;
    }
    let max_audioval = i16::MAX as i32;
    let min_audioval = i16::MIN as i32;
    for (d, s) in dst
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<2>().0)
    {
        let mut src1 = i16::from_le_bytes([s[0], s[1]]);
        // ADJUST_VOLUME: (s * v) / SDL_MIX_MAXVOLUME, stored back in a Sint16
        src1 = ((src1 as i32 * volume) / MIX_MAXVOLUME) as i16;
        let src2 = i16::from_le_bytes([d[0], d[1]]);
        let mut dst_sample = src1 as i32 + src2 as i32;
        if dst_sample > max_audioval {
            dst_sample = max_audioval;
        } else if dst_sample < min_audioval {
            dst_sample = min_audioval;
        }
        d.copy_from_slice(&(dst_sample as i16).to_le_bytes());
    }
}

/// [`mix_audio_format_s16lsb`] with `src` as samples (the music, decoded
/// to samples).
pub fn mix_samples_s16(dst: &mut [u8], src: &[i16], volume: i32) {
    if volume == 0 {
        return;
    }
    for (d, &s) in dst.as_chunks_mut::<2>().0.iter_mut().zip(src) {
        // ADJUST_VOLUME: (s * v) / SDL_MIX_MAXVOLUME, stored back in a Sint16
        let src1 = ((s as i32 * volume) / MIX_MAXVOLUME) as i16;
        let src2 = i16::from_le_bytes([d[0], d[1]]);
        let dst_sample = (src1 as i32 + src2 as i32).clamp(i16::MIN as i32, i16::MAX as i32);
        d.copy_from_slice(&(dst_sample as i16).to_le_bytes());
    }
}

/// `SDL_MixAudioFormat` for the formats ES's device uses (`AUDIO_S16LSB`).
/// Other formats are not used by ES and are not mixed.
pub fn mix_audio_format(dst: &mut [u8], src: &[u8], format: AudioFormat, len: u32, volume: i32) {
    let len = (len as usize).min(dst.len()).min(src.len());
    if format == AUDIO_S16LSB {
        mix_audio_format_s16lsb(&mut dst[..len], &src[..len], volume);
    }
}

/// Opens a device; used to replace the real backends in tests.
pub type DeviceFactory = fn(&AudioSpec, MixCallback) -> Result<Box<dyn AudioDevice>, String>;

static FACTORY_OVERRIDE: Mutex<Option<DeviceFactory>> = Mutex::new(None);

/// Replaces the output backend selection of [`open_audio`] (tests, or a
/// front end that brings its own output). `None` restores it.
#[cfg(test)]
pub fn set_device_factory(factory: Option<DeviceFactory>) {
    test_lock::assert_held("audio::set_device_factory");
    *FACTORY_OVERRIDE
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = factory;
}

/// The device factory, saved and restored by the test lock.
#[cfg(test)]
pub(crate) type TestState = Option<DeviceFactory>;

#[cfg(test)]
pub(crate) fn test_state() -> TestState {
    factory_override()
}

#[cfg(test)]
pub(crate) fn restore_test_state(factory: TestState) {
    *FACTORY_OVERRIDE
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = factory;
}

fn factory_override() -> Option<DeviceFactory> {
    *FACTORY_OVERRIDE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// `SDL_InitSubSystem(SDL_INIT_AUDIO)`. Only the SDL backend has anything
/// to initialize.
pub fn init_subsystem() -> Result<(), String> {
    if factory_override().is_some() {
        return Ok(());
    }
    #[cfg(feature = "sdl")]
    {
        sdl::init_subsystem()
    }
    #[cfg(not(feature = "sdl"))]
    {
        Ok(())
    }
}

/// `SDL_QuitSubSystem(SDL_INIT_AUDIO)`.
pub fn quit_subsystem() {
    #[cfg(feature = "sdl")]
    if factory_override().is_none() {
        sdl::quit_subsystem();
    }
}

/// `SDL_OpenAudio(desired, NULL)`: opens the output with exactly the
/// `desired` format (any conversion to the hardware format is the
/// backend's business) and paused.
///
/// Backend selection, in order:
/// 1. the factory set with [`set_device_factory`];
/// 2. SDL2 (feature `sdl`), as ES; its errors are returned as is;
/// 3. Linux: `/dev/MrAudio` (MiSTer HPS audio) when it exists;
/// 4. Linux: the first ALSA PCM playback device (`/dev/snd/pcmC*D*p`,
///    card 0 device 0 first); an existing device that cannot be opened or
///    configured is an error;
/// 5. the null device, when there is no output at all.
pub fn open_audio(
    desired: &AudioSpec,
    callback: MixCallback,
) -> Result<Box<dyn AudioDevice>, String> {
    if let Some(factory) = factory_override() {
        return factory(desired, callback);
    }
    #[cfg(feature = "sdl")]
    {
        sdl::open_audio(desired, callback)
    }
    #[cfg(not(feature = "sdl"))]
    {
        open_native(desired, callback)
    }
}

/// A native device: a client of the shared output (see [`threaded`]),
/// which opens the hardware when it is not running yet.
#[cfg(not(feature = "sdl"))]
fn open_native(desired: &AudioSpec, callback: MixCallback) -> Result<Box<dyn AudioDevice>, String> {
    threaded::open(desired, callback, || native_sink(desired))
}

/// The hardware output: MrAudio, else the first ALSA PCM device, else the
/// null device.
#[cfg(not(feature = "sdl"))]
fn native_sink(desired: &AudioSpec) -> Result<Box<dyn threaded::PcmSink>, String> {
    #[cfg(target_os = "linux")]
    {
        if mraudio::available() {
            return Ok(Box::new(mraudio::MrAudioSink::open()?));
        }
        if let Some(path) = alsa_pcm::find_playback_device() {
            return Ok(Box::new(alsa_pcm::AlsaSink::open(
                &path,
                desired.freq as u32,
                desired.samples as u32,
            )?));
        }
    }
    log::warn!("No audio output device found, sounds are discarded");
    Ok(Box::new(threaded::NullSink::new(desired.freq as u32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s16(v: &[i16]) -> Vec<u8> {
        v.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn to_i16(b: &[u8]) -> Vec<i16> {
        b.as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    #[test]
    fn format_macros_match_sdl() {
        assert_eq!(audio_bitsize(AUDIO_S16LSB), 16);
        assert_eq!(audio_bitsize(AUDIO_F32MSB), 32);
        assert!(audio_is_float(AUDIO_F32LSB) && !audio_is_float(AUDIO_S32LSB));
        assert!(audio_is_big_endian(AUDIO_S16MSB) && !audio_is_big_endian(AUDIO_S16LSB));
        assert!(audio_is_signed(AUDIO_S8) && !audio_is_signed(AUDIO_U8));
        assert_eq!(silence_value_for_format(AUDIO_U8), 0x80);
        assert_eq!(silence_value_for_format(AUDIO_S16LSB), 0);
    }

    #[test]
    fn mix_saturates_like_sdl_mixaudio() {
        let mut dst = s16(&[0, 100, 30000, -30000, i16::MAX, i16::MIN, -1]);
        let src = s16(&[5, -200, 10000, -10000, 1, -1, 1]);
        mix_audio_format_s16lsb(&mut dst, &src, MIX_MAXVOLUME);
        assert_eq!(to_i16(&dst), [5, -100, 32767, -32768, 32767, -32768, 0]);
    }

    #[test]
    fn mix_volume_scaling_truncates_toward_zero() {
        // (s * v) / 128 with C integer division
        let mut dst = s16(&[0, 0, 0, 0]);
        let src = s16(&[3, -3, 32767, -32768]);
        mix_audio_format_s16lsb(&mut dst, &src, 64);
        assert_eq!(to_i16(&dst), [1, -1, 16383, -16384]);
        // volume 0 leaves dst untouched
        let mut dst = s16(&[7]);
        mix_audio_format_s16lsb(&mut dst, &s16(&[1000]), 0);
        assert_eq!(to_i16(&dst), [7]);
        // volume above SDL_MIX_MAXVOLUME wraps in the Sint16 like SDL
        let mut dst = s16(&[0]);
        mix_audio_format_s16lsb(&mut dst, &s16(&[20000]), 256);
        assert_eq!(to_i16(&dst), [(40000i32 as i16)]);
    }

    #[test]
    fn mix_ignores_odd_byte_and_other_formats() {
        let mut dst = vec![0u8; 3];
        mix_audio_format(&mut dst, &[1, 0, 9], AUDIO_S16LSB, 3, 128);
        assert_eq!(dst, [1, 0, 0]);
        let mut dst = vec![0u8; 2];
        mix_audio_format(&mut dst, &[1, 0], AUDIO_U8, 2, 128);
        assert_eq!(dst, [0, 0]);
    }
}
