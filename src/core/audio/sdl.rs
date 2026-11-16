//! SDL2 audio output (feature `sdl`): ES's exact calls, through the raw
//! bindings: `SDL_InitSubSystem(SDL_INIT_AUDIO)`, `SDL_OpenAudio(&spec,
//! NULL)` (legacy device 1, so SDL converts to the hardware format),
//! `SDL_PauseAudio`, `SDL_GetAudioStatus`, `SDL_CloseAudio`,
//! `SDL_QuitSubSystem`.
//!
//! The mix callback runs on SDL's audio thread under SDL's device lock;
//! when it returns `false` the device is paused from inside the callback
//! with `SDL_PauseAudio(1)`, as ES's `mixAudio` does.
//!
//! The callback is told when its chunk will be heard
//! ([`super::chunk_play_time`]): SDL has no call for it, so it is the
//! callback's time plus two chunks. SDL's ALSA backend opens the hardware
//! with a period of `samples` frames and two periods
//! (`ALSA_set_buffer_size`) and calls the callback as soon as a write has
//! returned, that is with the buffer full: the new chunk is heard after
//! those two periods (measured on a Raspberry Pi 4: an 8192-frame buffer
//! for ES's 4096-frame spec). ffplay assumes the same of every SDL
//! backend. A callback that runs late (scheduling) only makes the estimate
//! later than the truth, never earlier.
//!
//! [`SdlOutput`] is the other kind of SDL device: one of its own
//! (`SDL_OpenAudioDevice`), mixed with device 1 by the system's sound
//! server. The FFmpeg player's sound and the screen reader's speech play
//! on one each. Every SDL audio call of the program is in this module.

#![allow(unsafe_code)]

use std::ffi::CStr;
use std::os::raw::{c_int, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use sdl2::sys;

use super::{AudioDevice, AudioSpec, AudioStatus, MixCallback};

/// The callback of the open device (one device at a time, like device 1).
static CALLBACK: Mutex<Option<MixCallback>> = Mutex::new(None);
/// The open device's output latency, in microseconds: what plays before a
/// chunk the callback fills (see the module's doc).
static LATENCY_US: AtomicU64 = AtomicU64::new(0);

/// The latency of an SDL device of `samples` frames per callback at
/// `freq`: two chunks.
fn latency_us(samples: u16, freq: c_int) -> u64 {
    match u64::try_from(freq) {
        Ok(freq) if freq > 0 => 2 * u64::from(samples) * 1_000_000 / freq,
        _ => 0,
    }
}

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
    let latency = Duration::from_micros(LATENCY_US.load(Ordering::Relaxed));
    super::set_chunk_play_time(Instant::now() + latency);
    let still_playing =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(buf))).unwrap_or(false);
    if !still_playing {
        // no. pause audio till a Sound::play() wakes us up
        // SAFETY: SDL's device lock is recursive; ES does this in its callback.
        unsafe { sys::SDL_PauseAudio(1) };
    }
}

struct SdlDevice;

pub(super) fn open_audio(
    desired: &AudioSpec,
    callback: MixCallback,
) -> Result<Box<dyn AudioDevice>, String> {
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
    if unsafe { sys::SDL_OpenAudio(&raw mut spec, std::ptr::null_mut()) } < 0 {
        return Err(sdl_error());
    }
    // SDL converts to the desired spec: the callback gets its chunks
    LATENCY_US.store(latency_us(spec.samples, spec.freq), Ordering::Relaxed);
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

/// The callback of an [`SdlOutput`]: `userdata` is its boxed
/// [`MixCallback`]. A callback that has nothing to play (returns `false`)
/// or panics leaves silence.
unsafe extern "C" fn output_callback(userdata: *mut c_void, stream: *mut u8, len: c_int) {
    if stream.is_null() || len <= 0 {
        return;
    }
    // SAFETY: `userdata` is the `Box<MixCallback>` of the `SdlOutput`
    // whose device calls this, alive until `SDL_CloseAudioDevice` returned
    // (in its `Drop`), after which SDL no longer calls it.
    let callback = unsafe { *userdata.cast::<MixCallback>() };
    // SAFETY: SDL hands a buffer of `len` writable bytes.
    let buf = unsafe { std::slice::from_raw_parts_mut(stream, len as usize) };
    let playing =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(buf))).unwrap_or(false);
    if !playing {
        buf.fill(0);
    }
}

/// An SDL audio device of its own (`SDL_OpenAudioDevice`, not the legacy
/// device 1 that `AudioManager` uses), with the audio subsystem
/// initialized for as long as it is open. It opens paused; dropping it
/// closes it (waiting for its callback) and releases the subsystem.
pub struct SdlOutput {
    id: sys::SDL_AudioDeviceID,
    /// The callback's `userdata`; freed after the device is closed.
    _callback: Box<MixCallback>,
}

impl SdlOutput {
    /// Opens the default output with exactly `desired`'s format (SDL
    /// converts to the hardware's), `callback` filling its buffers on
    /// SDL's audio thread.
    pub fn open(desired: &AudioSpec, callback: MixCallback) -> Result<Self, String> {
        init_subsystem()?;
        let callback = Box::new(callback);
        let spec = sys::SDL_AudioSpec {
            freq: desired.freq,
            format: desired.format,
            channels: desired.channels,
            silence: 0,
            samples: desired.samples,
            padding: 0,
            size: 0,
            callback: Some(output_callback),
            userdata: std::ptr::from_ref::<MixCallback>(&callback)
                .cast_mut()
                .cast(),
        };
        // SAFETY: a valid spec whose `userdata` lives in the returned value
        // until the device is closed; a NULL obtained spec lets SDL convert.
        let id = unsafe {
            sys::SDL_OpenAudioDevice(
                std::ptr::null(),
                0,
                &raw const spec,
                std::ptr::null_mut(),
                0,
            )
        };
        if id == 0 {
            let e = sdl_error();
            quit_subsystem();
            return Err(e);
        }
        Ok(Self {
            id,
            _callback: callback,
        })
    }

    /// `SDL_PauseAudioDevice`.
    pub fn pause(&mut self, pause_on: bool) {
        // SAFETY: plain SDL call on the device opened by `open`.
        unsafe { sys::SDL_PauseAudioDevice(self.id, c_int::from(pause_on)) };
    }
}

impl Drop for SdlOutput {
    fn drop(&mut self) {
        // SAFETY: closes the device opened by `open`, waiting for its
        // callback, before `_callback` is freed.
        unsafe { sys::SDL_CloseAudioDevice(self.id) };
        quit_subsystem();
    }
}

/// Characterization against the real SDL (run with `--features
/// sdl-bundled`, SDL 2.26.4): the WAV loader and the converter must give
/// byte-identical results.
#[cfg(test)]
mod tests {
    use super::super::wave::test_util::{s16, wav};
    use super::super::{AUDIO_S16, cvt, wave};
    use super::*;

    fn sdl_load(bytes: &[u8]) -> Result<(u16, u8, i32, Vec<u8>), String> {
        // SAFETY: SDL_RWFromConstMem over a live slice; the returned buffer
        // is freed with SDL_FreeWAV.
        unsafe {
            let rw = sys::SDL_RWFromConstMem(bytes.as_ptr().cast(), bytes.len() as c_int);
            let mut spec: sys::SDL_AudioSpec = std::mem::zeroed();
            let mut buf: *mut u8 = std::ptr::null_mut();
            let mut len: u32 = 0;
            if sys::SDL_LoadWAV_RW(rw, 1, &raw mut spec, &raw mut buf, &raw mut len).is_null() {
                return Err(sdl_error());
            }
            let data = if buf.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(buf, len as usize).to_vec()
            };
            sys::SDL_FreeWAV(buf);
            Ok((spec.format, spec.channels, spec.freq, data))
        }
    }

    fn sdl_convert(format: u16, channels: u8, freq: i32, data: &[u8]) -> Vec<u8> {
        // SAFETY: the buffer is len * len_mult bytes, 16-byte aligned like
        // malloc's, as SDL requires.
        unsafe {
            let mut cvt: sys::SDL_AudioCVT = std::mem::zeroed();
            if sys::SDL_BuildAudioCVT(&raw mut cvt, format, channels, freq, AUDIO_S16, 2, 44100) < 0
            {
                return data.to_vec();
            }
            cvt.len = data.len() as c_int;
            let mut buf = vec![0u8; (cvt.len * cvt.len_mult).max(1) as usize + 16];
            let off = buf.as_ptr().align_offset(16);
            buf[off..off + data.len()].copy_from_slice(data);
            cvt.buf = buf.as_mut_ptr().add(off);
            assert_eq!(sys::SDL_ConvertAudio(&raw mut cvt), 0);
            buf[off..off + cvt.len_cvt as usize].to_vec()
        }
    }

    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (x >> 16) as u8
            })
            .collect()
    }

    /// The reference is SDL 2.26 (what `sdl-bundled` builds and what
    /// RetroPie ships). Other SDL2 releases, or sdl2-compat on SDL3 as on
    /// current Debian, resample and convert differently.
    fn linked_sdl_is_reference() -> bool {
        let mut v = sys::SDL_version {
            major: 0,
            minor: 0,
            patch: 0,
        };
        // SAFETY: SDL_GetVersion only writes the struct it is given.
        unsafe { sys::SDL_GetVersion(&raw mut v) };
        if (v.major, v.minor) == (2, 26) {
            return true;
        }
        eprintln!(
            "skipped: linked SDL {}.{}.{} is not the SDL 2.26 reference",
            v.major, v.minor, v.patch
        );
        false
    }

    #[test]
    fn wav_loading_and_conversion_match_sdl() {
        if !linked_sdl_is_reference() {
            return;
        }
        let mut f32data = Vec::new();
        for (i, b) in noise(4000, 9).chunks(2).enumerate() {
            let v = (b[0] as f32 - 128.0) / 100.0 * if i % 3 == 0 { 1.5 } else { 0.7 };
            f32data.extend_from_slice(&v.to_le_bytes());
        }
        let cases: Vec<Vec<u8>> = vec![
            wav(1, 2, 44100, 16, 4, &noise(8000, 1)),
            wav(1, 1, 44100, 16, 2, &noise(6002, 2)),
            wav(1, 1, 22050, 16, 2, &noise(5000, 3)),
            wav(1, 2, 48000, 16, 4, &noise(9600, 4)),
            wav(1, 1, 11025, 8, 1, &noise(3001, 5)),
            wav(1, 2, 32000, 24, 6, &noise(6000, 6)),
            wav(1, 2, 96000, 32, 8, &noise(8000, 7)),
            wav(3, 1, 44100, 32, 4, &f32data),
            wav(3, 2, 16000, 32, 8, &f32data),
            wav(7, 1, 8000, 8, 1, &noise(1000, 8)),
            wav(6, 2, 8000, 8, 2, &noise(1000, 10)),
            wav(1, 4, 44100, 16, 8, &noise(4000, 11)),
            wav(1, 6, 22050, 16, 12, &noise(6000, 12)),
            wav(
                1,
                2,
                44100,
                16,
                4,
                &s16(&[32767, -32768, 0, 1, -1, 16384, -16384, 3]),
            ),
        ];
        for (i, file) in cases.iter().enumerate() {
            let ours = wave::load_wav_rw(std::io::Cursor::new(file.clone())).unwrap();
            let (format, channels, freq, data) = sdl_load(file).unwrap();
            assert_eq!(
                (ours.spec.format, ours.spec.channels, ours.spec.freq),
                (format, channels, freq),
                "case {i}"
            );
            assert_eq!(ours.data, data, "case {i} data");

            let converted = match cvt::build_audio_cvt(format, channels, freq, AUDIO_S16, 2, 44100)
            {
                Ok(c) => c.convert(&ours.data),
                Err(_) => ours.data.clone(),
            };
            let expected = sdl_convert(format, channels, freq, &data);
            assert_eq!(converted.len(), expected.len(), "case {i} length");
            let mismatch = converted.iter().zip(&expected).position(|(a, b)| a != b);
            if let Some(m) = mismatch {
                let w = |b: &[u8]| -> Vec<i16> {
                    b.as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| i16::from_le_bytes([c[0], c[1]]))
                        .collect()
                };
                let lo = m.saturating_sub(16) & !1;
                let hi = (m + 32).min(converted.len()) & !1;
                eprintln!(
                    "ours {:?}\nsdl  {:?}",
                    w(&converted[lo..hi]),
                    w(&expected[lo..hi])
                );
                let diffs = converted
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<2>().0)
                    .filter(|(a, b)| a != b)
                    .count();
                let maxd = w(&converted)
                    .iter()
                    .zip(w(&expected))
                    .map(|(a, b)| (*a as i32 - b as i32).abs())
                    .max();
                eprintln!("{diffs} differing samples, max diff {maxd:?}");
            }
            assert_eq!(mismatch, None, "case {i} converted samples");
        }
    }

    fn adpcm_file(tag: u16, channels: u16, block_align: u16, extra: &[u8], data: &[u8]) -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&tag.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&22050u32.to_le_bytes());
        fmt.extend_from_slice(&11100u32.to_le_bytes());
        fmt.extend_from_slice(&block_align.to_le_bytes());
        fmt.extend_from_slice(&4u16.to_le_bytes());
        fmt.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        fmt.extend_from_slice(extra);
        wave::test_util::riff(&[(b"fmt ", fmt), (b"data", data.to_vec())])
    }

    #[test]
    fn adpcm_matches_sdl() {
        // IMA ADPCM stereo, 256-byte blocks, 3.5 blocks (truncated tail)
        let mut ima = noise(256 * 3 + 128, 21);
        for block in ima.chunks_mut(256) {
            block[2] %= 89;
            block[6] %= 89;
        }
        let ima_file = adpcm_file(0x11, 2, 256, &249u16.to_le_bytes(), &ima);

        // MS ADPCM stereo, 256-byte blocks
        let mut extra = Vec::new();
        extra.extend_from_slice(&244u16.to_le_bytes());
        extra.extend_from_slice(&7u16.to_le_bytes());
        for c in [
            256i16, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232,
        ] {
            extra.extend_from_slice(&c.to_le_bytes());
        }
        let mut ms = noise(256 * 3, 22);
        for block in ms.chunks_mut(256) {
            block[0] %= 7;
            block[1] %= 7;
        }
        let ms_file = adpcm_file(0x02, 2, 256, &extra, &ms);

        for file in [ima_file, ms_file] {
            let ours = wave::load_wav_rw(std::io::Cursor::new(file.clone())).unwrap();
            let (format, channels, freq, data) = sdl_load(&file).unwrap();
            assert_eq!(
                (ours.spec.format, ours.spec.channels, ours.spec.freq),
                (format, channels, freq)
            );
            assert_eq!(ours.data.len(), data.len());
            assert!(ours.data == data);
        }
    }

    static OUTPUT_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn count_output_calls(buf: &mut [u8]) -> bool {
        buf.fill(0x55);
        // the second buffer has nothing to play: silence
        OUTPUT_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0
    }

    /// An `SdlOutput` (on SDL's dummy driver) runs its callback once
    /// resumed, and closes on drop.
    #[test]
    fn an_output_device_runs_its_callback() {
        let _lock = crate::core::test_lock::lock();
        sdl2::hint::set_with_priority("SDL_AUDIODRIVER", "dummy", &sdl2::hint::Hint::Override);
        let spec = AudioSpec {
            freq: 22050,
            format: super::super::AUDIO_S16,
            channels: 2,
            samples: 512,
            ..AudioSpec::default()
        };
        let mut out = match SdlOutput::open(&spec, count_output_calls) {
            Ok(out) => out,
            Err(e) => {
                crate::test_support::skip(
                    "sdl-audio",
                    format_args!("no SDL dummy audio driver ({e})"),
                );
                return;
            }
        };
        out.pause(false);
        let start = std::time::Instant::now();
        while OUTPUT_CALLS.load(std::sync::atomic::Ordering::SeqCst) < 2
            && start.elapsed() < std::time::Duration::from_secs(5)
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drop(out);
        assert!(OUTPUT_CALLS.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    }

    #[test]
    fn wav_errors_match_sdl() {
        let cases: Vec<Vec<u8>> = vec![
            b"RIFX\0\0\0\0WAVE".to_vec(),
            wav(1, 1, 8000, 12, 2, &[0; 4]),
            wav(0x55, 1, 8000, 16, 2, &[0; 4]),
            wav(1, 0, 8000, 16, 2, &[0; 4]),
            wav(1, 2, 8000, 16, 8, &[0; 4]),
        ];
        for file in cases {
            let ours = wave::load_wav_rw(std::io::Cursor::new(file.clone())).unwrap_err();
            assert_eq!(ours, sdl_load(&file).unwrap_err());
        }
    }

    /// ES's spec (4096 frames at 44.1 kHz) is heard two chunks after its
    /// callback: 185.8 ms.
    #[test]
    fn the_latency_is_two_chunks() {
        assert_eq!(latency_us(4096, 44100), 185_759);
        assert_eq!(latency_us(1024, 48000), 42_666);
        assert_eq!(latency_us(4096, 0), 0);
    }
}
