//! Audio output of the FFmpeg player (new code). libVLC plays a video's
//! sound on its own output, beside ES's `AudioManager`; the FFmpeg player
//! does the same with a second output device opened while a video with
//! sound plays:
//!
//! * with SDL (feature `sdl`): its own SDL device
//!   (`SDL_OpenAudioDevice`), mixed with `AudioManager`'s by the system's
//!   sound server, as VLC's output is;
//! * otherwise [`crate::core::audio::open_audio`]'s native outputs:
//!   `/dev/MrAudio` on MiSTer, else the first ALSA PCM device. An ALSA
//!   `hw` device is exclusive, like with VLC on such a system: while the
//!   video plays, `AudioManager` cannot open it and its sounds are lost
//!   (it releases the device whenever no sound plays, see `PowerSaver`).
//!
//! The decoder thread fills an [`AudioRing`] (interleaved stereo S16 at
//! [`RATE`]); the device callback drains the ring of the video that
//! claimed the output last, starting when its first picture is shown so
//! that sound and picture start together.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Output rate: MiSTer's HPS audio runs at 48 kHz (no resampling there).
pub const RATE: i32 = 48000;
/// Ring capacity, in stereo frames (2 s: containers interleave audio and
/// video in chunks of up to a second, and the decoder runs ahead of the
/// picture by its frame queue).
const CAPACITY_FRAMES: usize = RATE as usize * 2;
/// Device buffer, in frames.
const DEVICE_SAMPLES: u16 = 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct RingState {
    buf: Box<[i16]>,
    read: usize,
    len: usize,
    started: bool,
    closed: bool,
}

/// A bounded queue of interleaved stereo samples, allocated once.
pub struct AudioRing {
    state: Mutex<RingState>,
    space: Condvar,
}

impl AudioRing {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(RingState {
                buf: vec![0i16; CAPACITY_FRAMES * 2].into_boxed_slice(),
                read: 0,
                len: 0,
                started: false,
                closed: false,
            }),
            space: Condvar::new(),
        })
    }

    /// Appends `samples`, waiting while the ring is full. Returns `false`
    /// when the ring was closed or `quit` set meanwhile.
    pub fn push(&self, mut samples: &[i16], quit: &AtomicBool) -> bool {
        let mut s = lock(&self.state);
        while !samples.is_empty() {
            if s.closed || quit.load(Ordering::Relaxed) {
                return false;
            }
            let cap = s.buf.len();
            let free = cap - s.len;
            if free == 0 {
                s = self
                    .space
                    .wait_timeout(s, Duration::from_millis(20))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                continue;
            }
            let n = free.min(samples.len());
            let mut write = (s.read + s.len) % cap;
            for &v in &samples[..n] {
                s.buf[write] = v;
                write += 1;
                if write == cap {
                    write = 0;
                }
            }
            s.len += n;
            samples = &samples[n..];
        }
        true
    }

    /// Drops the queued samples and waits for [`AudioRing::start`] again
    /// (loop restart).
    pub fn clear(&self) {
        let mut s = lock(&self.state);
        s.read = 0;
        s.len = 0;
        s.started = false;
        self.space.notify_all();
    }

    /// Lets the device play the ring (the picture started).
    pub fn start(&self) {
        lock(&self.state).started = true;
    }

    /// Stops playing the ring, keeping what it holds (the video paused):
    /// [`AudioRing::start`] plays it again.
    pub fn pause(&self) {
        lock(&self.state).started = false;
    }

    /// Wakes and fails pending pushes (the player stops).
    pub fn close(&self) {
        lock(&self.state).closed = true;
        self.space.notify_all();
    }

    /// Queued samples.
    pub fn len(&self) -> usize {
        lock(&self.state).len
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fills `out` (S16LE stereo bytes) from the ring, silence for the
    /// rest.
    pub(crate) fn pull(&self, out: &mut [u8]) {
        let mut s = lock(&self.state);
        let wanted = out.len() / 2;
        let n = if s.started { wanted.min(s.len) } else { 0 };
        let cap = s.buf.len();
        let mut read = s.read;
        for chunk in out.as_chunks_mut::<2>().0.iter_mut().take(n) {
            chunk.copy_from_slice(&s.buf[read].to_le_bytes());
            read += 1;
            if read == cap {
                read = 0;
            }
        }
        s.read = read;
        s.len -= n;
        out[n * 2..].fill(0);
        if n > 0 {
            self.space.notify_all();
        }
    }
}

/// The ring the device plays.
static CURRENT: Mutex<Option<Arc<AudioRing>>> = Mutex::new(None);
/// The open output.
static DEVICE: Mutex<Option<Output>> = Mutex::new(None);

/// The device callback: plays the current ring.
fn mix(stream: &mut [u8]) -> bool {
    let ring = lock(&CURRENT).clone();
    match ring {
        Some(ring) => ring.pull(stream),
        None => stream.fill(0),
    }
    true
}

/// Opens the output (if needed) and makes it play `ring`. Returns `false`
/// when no output could be opened (the video then plays without sound).
pub fn claim(ring: &Arc<AudioRing>) -> bool {
    let mut device = lock(&DEVICE);
    if device.is_none() {
        match Output::open() {
            Ok(out) => *device = Some(out),
            Err(e) => {
                log::error!("Video audio: unable to open an audio output: {e}");
                return false;
            }
        }
    }
    *lock(&CURRENT) = Some(ring.clone());
    true
}

/// Stops playing `ring` and closes the output if `ring` was the one it
/// played.
pub fn release(ring: &Arc<AudioRing>) {
    let mut device = lock(&DEVICE);
    {
        let mut current = lock(&CURRENT);
        if !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, ring)) {
            return;
        }
        *current = None;
    }
    // Closing waits for the callback, which takes CURRENT (not DEVICE).
    let out = device.take();
    drop(device);
    drop(out);
}

#[cfg(feature = "sdl")]
mod output {
    use std::ffi::{CStr, c_int, c_void};

    use sdl2::sys;

    unsafe extern "C" fn callback(_userdata: *mut c_void, stream: *mut u8, len: c_int) {
        if stream.is_null() || len <= 0 {
            return;
        }
        // SAFETY: SDL hands a buffer of `len` writable bytes.
        let buf = unsafe { std::slice::from_raw_parts_mut(stream, len as usize) };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::mix(buf)));
    }

    /// An SDL audio device of its own (not the legacy device 1 that
    /// `AudioManager` uses).
    pub struct Output(sys::SDL_AudioDeviceID);

    impl Output {
        pub fn open() -> Result<Self, String> {
            // SAFETY: plain SDL calls; the subsystem is reference counted.
            unsafe {
                if sys::SDL_InitSubSystem(sys::SDL_INIT_AUDIO) != 0 {
                    return Err(CStr::from_ptr(sys::SDL_GetError())
                        .to_string_lossy()
                        .into_owned());
                }
                let spec = sys::SDL_AudioSpec {
                    freq: super::RATE,
                    format: crate::core::audio::AUDIO_S16 as sys::SDL_AudioFormat,
                    channels: 2,
                    silence: 0,
                    samples: super::DEVICE_SAMPLES,
                    padding: 0,
                    size: 0,
                    callback: Some(callback),
                    userdata: std::ptr::null_mut(),
                };
                let id =
                    sys::SDL_OpenAudioDevice(std::ptr::null(), 0, &spec, std::ptr::null_mut(), 0);
                if id == 0 {
                    let e = CStr::from_ptr(sys::SDL_GetError())
                        .to_string_lossy()
                        .into_owned();
                    sys::SDL_QuitSubSystem(sys::SDL_INIT_AUDIO);
                    return Err(e);
                }
                sys::SDL_PauseAudioDevice(id, 0);
                Ok(Self(id))
            }
        }
    }

    impl Drop for Output {
        fn drop(&mut self) {
            // SAFETY: closes the device opened above (waits for its
            // callback).
            unsafe {
                sys::SDL_CloseAudioDevice(self.0);
                sys::SDL_QuitSubSystem(sys::SDL_INIT_AUDIO);
            }
        }
    }
}

#[cfg(not(feature = "sdl"))]
mod output {
    use crate::core::audio::{self, AUDIO_S16, AudioDevice, AudioSpec};

    /// A native output from [`audio::open_audio`].
    pub struct Output(#[allow(dead_code)] Box<dyn AudioDevice>);

    impl Output {
        pub fn open() -> Result<Self, String> {
            let spec = AudioSpec {
                freq: super::RATE,
                format: AUDIO_S16,
                channels: 2,
                samples: super::DEVICE_SAMPLES,
                ..AudioSpec::default()
            };
            let mut device = audio::open_audio(&spec, super::mix)?;
            device.pause(false);
            Ok(Self(device))
        }
    }
}

use output::Output;

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes_to_i16(b: &[u8]) -> Vec<i16> {
        b.as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    #[test]
    fn ring_plays_only_once_started_and_wraps() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        assert!(ring.push(&[1, 2, 3, 4], &quit));
        let mut out = [0xAAu8; 8];
        ring.pull(&mut out);
        assert_eq!(bytes_to_i16(&out), [0, 0, 0, 0]);
        ring.start();
        let mut out = [0u8; 12];
        ring.pull(&mut out);
        assert_eq!(bytes_to_i16(&out), [1, 2, 3, 4, 0, 0]);
        assert!(ring.is_empty());

        // fill to the brim across the wrap point
        let big = vec![7i16; CAPACITY_FRAMES * 2];
        assert!(ring.push(&big, &quit));
        assert_eq!(ring.len(), CAPACITY_FRAMES * 2);
        let mut out = vec![0u8; 8];
        ring.pull(&mut out);
        assert_eq!(bytes_to_i16(&out), [7, 7, 7, 7]);
        ring.clear();
        assert!(ring.is_empty());
    }

    #[test]
    fn a_full_ring_blocks_until_closed() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        assert!(ring.push(&vec![0i16; CAPACITY_FRAMES * 2], &quit));
        let r2 = ring.clone();
        let t = std::thread::spawn(move || r2.push(&[1, 2], &AtomicBool::new(false)));
        std::thread::sleep(Duration::from_millis(50));
        ring.close();
        assert!(!t.join().unwrap());
        quit.store(true, Ordering::Relaxed);
        assert!(!ring.push(&[1], &quit));
    }
}
