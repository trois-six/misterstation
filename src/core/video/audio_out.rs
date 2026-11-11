//! Audio output of the FFmpeg player (new code). libVLC plays a video's
//! sound on its own output, beside ES's `AudioManager`, and a sound server
//! (PulseAudio, PipeWire) mixes the two. The FFmpeg player mixes them in
//! the process, so that both are heard on hardware that takes one stream
//! only:
//!
//! * with SDL (feature `sdl`): into `AudioManager`'s device
//!   ([`crate::core::audio_manager::attach_source`]), at its rate (44.1
//!   kHz), after its sounds; the device opens for the video when no sound
//!   or song holds it. A second SDL device opened the hardware a second
//!   time, which an ALSA `hw` device without a sound server refuses
//!   (`Device or resource busy`): the video or the music, whichever opened
//!   last, was silent;
//! * otherwise: a device of its own from
//!   [`crate::core::audio::open_audio`] at 48 kHz, which the native outputs
//!   (`/dev/MrAudio` on MiSTer, ALSA) mix with `AudioManager`'s in their
//!   one writer thread (`audio/threaded.rs`).
//!
//! The decoder thread fills an [`AudioRing`] (interleaved stereo S16 at
//! [`RATE`]); the output drains the ring of the video that claimed it
//! last, starting when its first picture is shown so that sound and
//! picture start together.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Output rate: `AudioManager`'s device, whose chunks the sound is mixed
/// into.
#[cfg(feature = "sdl")]
pub const RATE: i32 = crate::core::audio_manager::DEVICE_RATE;
/// Output rate: MiSTer's HPS audio runs at 48 kHz (no resampling there).
#[cfg(not(feature = "sdl"))]
pub const RATE: i32 = 48000;
/// Ring capacity, in stereo frames (2 s: containers interleave audio and
/// video in chunks of up to a second, and the decoder runs ahead of the
/// picture by its frame queue).
const CAPACITY_FRAMES: usize = RATE as usize * 2;
/// A playing ring that no output drained for this long (a device callback
/// stalled on the music's disk, an output lost) drops its oldest samples
/// instead of holding the decoder, so that the pictures go on.
const STALL: Duration = Duration::from_millis(500);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct RingState {
    buf: Box<[i16]>,
    read: usize,
    len: usize,
    started: bool,
    /// When [`AudioRing::start`] was called, until the next chunk.
    started_at: Option<Instant>,
    /// When an output last asked for samples (or the ring started).
    drained_at: Instant,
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
                started_at: None,
                drained_at: Instant::now(),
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
            let mut free = cap - s.len;
            if free == 0 && s.started && s.drained_at.elapsed() >= STALL {
                // nothing drains the playing ring: the oldest samples go
                let n = samples.len().min(cap);
                s.read = (s.read + n) % cap;
                s.len -= n;
                free = n;
            }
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
        s.started_at = None;
        self.space.notify_all();
    }

    /// Lets the output play the ring (the picture started).
    pub fn start(&self) {
        let mut s = lock(&self.state);
        let now = Instant::now();
        s.started = true;
        s.started_at = Some(now);
        s.drained_at = now;
    }

    /// Stops playing the ring, keeping what it holds (the video paused):
    /// [`AudioRing::start`] plays it again.
    pub fn pause(&self) {
        let mut s = lock(&self.state);
        s.started = false;
        s.started_at = None;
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

    /// Takes the samples of one output chunk `out` (S16LE stereo bytes),
    /// `put` writing them over the start of `out`; returns how many it
    /// took. With `sync`, the first chunk after [`AudioRing::start`] first
    /// drops the samples already due: the time since the start, plus one
    /// chunk (`out`'s length, the chunk the output plays before this one),
    /// so that the sound starts with the picture through an output whose
    /// chunks are long (`AudioManager`'s 4096 frames, 93 ms).
    fn drain(&self, out: &mut [u8], put: fn(&mut [u8], &[i16]), sync: bool) -> usize {
        let mut s = lock(&self.state);
        let now = Instant::now();
        s.drained_at = now;
        let started_at = s.started_at.take();
        if !s.started {
            return 0;
        }
        let cap = s.buf.len();
        let mut freed = false;
        if sync && let Some(at) = started_at {
            let elapsed_us = u64::try_from((now - at).as_micros()).unwrap_or(u64::MAX);
            let due = elapsed_us.saturating_mul(RATE as u64) / 1_000_000 + (out.len() / 4) as u64;
            let skip = usize::try_from(due.saturating_mul(2))
                .unwrap_or(usize::MAX)
                .min(s.len)
                & !1;
            s.read = (s.read + skip) % cap;
            s.len -= skip;
            freed = skip > 0;
        }
        let n = (out.len() / 2).min(s.len);
        let read = s.read;
        let first = n.min(cap - read);
        put(&mut out[..first * 2], &s.buf[read..read + first]);
        put(&mut out[first * 2..n * 2], &s.buf[..n - first]);
        s.read = (read + n) % cap;
        s.len -= n;
        if n > 0 || freed {
            self.space.notify_all();
        }
        n
    }

    /// Fills `out` (S16LE stereo bytes) from the ring, silence for the
    /// rest: the callback of an output of its own.
    #[cfg(any(not(feature = "sdl"), test))]
    pub(crate) fn pull(&self, out: &mut [u8]) {
        fn copy(dst: &mut [u8], src: &[i16]) {
            for (d, &v) in dst.as_chunks_mut::<2>().0.iter_mut().zip(src) {
                *d = v.to_le_bytes();
            }
        }
        let n = self.drain(out, copy, false);
        out[n * 2..].fill(0);
    }

    /// Mixes the ring into `out` (S16LE stereo bytes, a chunk of
    /// `AudioManager`'s device) as a sound is: `SDL_MixAudio` at full
    /// volume, a saturated add.
    #[cfg(any(feature = "sdl", test))]
    pub(crate) fn mix_into(&self, out: &mut [u8]) {
        fn add(dst: &mut [u8], src: &[i16]) {
            crate::core::audio::mix_samples_s16(dst, src, crate::core::audio::MIX_MAXVOLUME);
        }
        self.drain(out, add, true);
    }
}

/// The ring the output plays.
static CURRENT: Mutex<Option<Arc<AudioRing>>> = Mutex::new(None);
/// The open output.
static DEVICE: Mutex<Option<Output>> = Mutex::new(None);

/// Opens the output (if needed) and makes it play `ring`. Returns `false`
/// when no output could be opened (the video then plays without sound).
pub fn claim(ring: &Arc<AudioRing>) -> bool {
    let mut device = lock(&DEVICE);
    // set first: the output's first chunk plays it
    *lock(&CURRENT) = Some(ring.clone());
    if device.is_none() {
        match Output::open() {
            Ok(out) => *device = Some(out),
            Err(e) => {
                *lock(&CURRENT) = None;
                log::error!("Video audio: unable to open an audio output: {e}");
                return false;
            }
        }
    }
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
    use super::{CURRENT, lock};
    use crate::core::audio_manager;

    /// What `AudioManager`'s device callback mixes: the current ring.
    fn mix(stream: &mut [u8]) {
        let ring = lock(&CURRENT).clone();
        if let Some(ring) = ring {
            ring.mix_into(stream);
        }
    }

    /// The video's sound attached to `AudioManager`'s device while the
    /// output lives.
    pub struct Output;

    impl Output {
        pub fn open() -> Result<Self, String> {
            // ES bug fixed: a second output beside AudioManager's (VLC's,
            // then a second SDL device here) relied on a sound server to
            // mix the two; without one an ALSA hw device opens once, and
            // the video or the music, whichever opened last, was silent.
            // The video's sound is mixed into AudioManager's device.
            if audio_manager::attach_source(mix) {
                Ok(Self)
            } else {
                Err("no sound device".into())
            }
        }
    }

    impl Drop for Output {
        fn drop(&mut self) {
            audio_manager::detach_source();
        }
    }
}

#[cfg(not(feature = "sdl"))]
mod output {
    use super::{CURRENT, lock};
    use crate::core::audio::{self, AUDIO_S16, AudioDevice, AudioSpec};

    /// Device buffer, in frames.
    const DEVICE_SAMPLES: u16 = 1024;

    /// The device callback: plays the current ring.
    fn mix(stream: &mut [u8]) -> bool {
        let ring = lock(&CURRENT).clone();
        match ring {
            Some(ring) => ring.pull(stream),
            None => stream.fill(0),
        }
        true
    }

    /// A native output from [`audio::open_audio`], kept open while the
    /// output lives.
    pub struct Output {
        _device: Box<dyn AudioDevice>,
    }

    impl Output {
        pub fn open() -> Result<Self, String> {
            let spec = AudioSpec {
                freq: super::RATE,
                format: AUDIO_S16,
                channels: 2,
                samples: DEVICE_SAMPLES,
                ..AudioSpec::default()
            };
            let mut device = audio::open_audio(&spec, mix)?;
            device.pause(false);
            Ok(Self { _device: device })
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

    fn i16_to_bytes(v: &[i16]) -> Vec<u8> {
        v.iter().flat_map(|s| s.to_le_bytes()).collect()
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

    /// A playing ring that nothing drains drops its oldest samples instead
    /// of blocking the decoder; a ring not started yet keeps waiting.
    #[test]
    fn a_playing_ring_nothing_drains_drops_its_oldest_samples() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        let ramp: Vec<i16> = (0..CAPACITY_FRAMES * 2)
            .map(|i| (i % 1000) as i16)
            .collect();
        assert!(ring.push(&ramp, &quit));
        ring.start();
        lock(&ring.state).drained_at = Instant::now()
            .checked_sub(STALL * 2)
            .expect("monotonic clock past the stall time");
        let start = Instant::now();
        assert!(ring.push(&[-1, -2], &quit));
        assert!(start.elapsed() < STALL, "did not wait for an output");
        assert_eq!(ring.len(), CAPACITY_FRAMES * 2);
        let mut out = [0u8; 4];
        ring.pull(&mut out);
        // the first frame went
        assert_eq!(bytes_to_i16(&out), [2, 3]);

        // drained recently: it waits (until closed here)
        let r2 = ring.clone();
        assert!(ring.push(&[5, 6], &quit));
        let t = std::thread::spawn(move || r2.push(&[7, 8], &AtomicBool::new(false)));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!t.is_finished());
        ring.close();
        assert!(!t.join().unwrap());
    }

    /// Mixed into a device chunk: a saturated add, after dropping what is
    /// already due at the first chunk (one chunk at least).
    #[test]
    fn mixing_adds_the_ring_and_starts_with_the_picture() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        let ramp: Vec<i16> = (0..20_000).map(|i| i as i16).collect();
        assert!(ring.push(&ramp, &quit));

        // not started: the chunk is left as is
        let mut out = i16_to_bytes(&[100; 8]);
        ring.mix_into(&mut out);
        assert_eq!(bytes_to_i16(&out), [100; 8]);
        assert_eq!(ring.len(), 20_000);

        ring.start();
        let mut out = i16_to_bytes(&[100, -100, 32767, -32768, 0, 0, 0, 0]);
        ring.mix_into(&mut out);
        let got = bytes_to_i16(&out);
        // the samples due: at least this 4-frame chunk
        let skipped = (got[4] - 4) as usize;
        assert!(skipped >= 8 && skipped.is_multiple_of(2), "{skipped}");
        let s = skipped as i16;
        assert_eq!(
            got,
            [
                100 + s,
                -100 + s + 1,
                32767,
                -32768 + s + 3,
                s + 4,
                s + 5,
                s + 6,
                s + 7
            ]
        );
        assert_eq!(ring.len(), 20_000 - skipped - 8);
        // then contiguous, nothing dropped
        let mut out = [0u8; 8];
        ring.mix_into(&mut out);
        assert_eq!(bytes_to_i16(&out), [s + 8, s + 9, s + 10, s + 11]);

        // a resume drops what is due again; a pull never does
        ring.pause();
        ring.start();
        let mut out = [0u8; 4];
        ring.pull(&mut out);
        assert_eq!(bytes_to_i16(&out), [s + 12, s + 13]);
    }

    /// The feature's point: on an output that refuses a second open (an
    /// ALSA `hw` device without a sound server), a video's sound and
    /// `AudioManager`'s sounds play together, mixed into its one device.
    #[cfg(feature = "sdl")]
    #[test]
    fn video_sound_and_sounds_share_an_exclusive_output() {
        use crate::core::audio_manager::tests as am;
        use crate::core::sound::Sound;

        let _guard = am::setup_exclusive();
        let dir = tempfile::tempdir().unwrap();
        let sound = Sound::get(&am::write_wav(&dir, "s.wav", &[1000; 2000]));
        sound.play();
        let opens = *lock(&am::FAKE_OPENS);

        let ring = AudioRing::new();
        assert!(claim(&ring), "mixed into the open device");
        assert_eq!(*lock(&am::FAKE_OPENS), opens, "no second open");
        assert!(ring.push(&[2000; 4000], &AtomicBool::new(false)));
        ring.start();
        let out = am::run_callback(64);
        assert_eq!(out, [3000; 32], "the sound and the video's");

        // the sound ended: the video's alone keeps the device playing
        sound.stop();
        let out = am::run_callback(64);
        assert_eq!(out, [2000; 32]);
        assert_eq!(
            crate::core::audio_manager::get_audio_status(),
            crate::core::audio::AudioStatus::Playing
        );

        release(&ring);
        let out = am::run_callback(64);
        assert_eq!(out, [0; 32]);
        crate::core::audio_manager::deinit();
    }

    /// The same with the native outputs: the video's device joins the
    /// writer thread `AudioManager`'s opened, which mixes them.
    #[cfg(not(feature = "sdl"))]
    #[test]
    fn video_sound_and_sounds_share_an_exclusive_output() {
        use crate::core::audio::{self, AudioDevice, AudioSpec, MixCallback, PcmSink};
        use crate::core::audio_manager::tests as am;
        use crate::core::sound::Sound;

        static OPEN: AtomicBool = AtomicBool::new(false);
        static WRITTEN: Mutex<Vec<i16>> = Mutex::new(Vec::new());

        /// A paced sink refusing a second open, recording what it plays.
        struct Exclusive;
        impl PcmSink for Exclusive {
            fn rate(&self) -> u32 {
                48000
            }
            fn write(&mut self, frames: &[i16]) -> std::io::Result<()> {
                lock(&WRITTEN).extend_from_slice(frames);
                Ok(())
            }
            fn paced(&self) -> bool {
                true
            }
        }
        impl Drop for Exclusive {
            fn drop(&mut self) {
                OPEN.store(false, Ordering::SeqCst);
            }
        }
        fn open(spec: &AudioSpec, cb: MixCallback) -> Result<Box<dyn AudioDevice>, String> {
            audio::open_shared(spec, cb, || {
                if OPEN.swap(true, Ordering::SeqCst) {
                    return Err("Device or resource busy".into());
                }
                Ok(Box::new(Exclusive))
            })
        }

        let _guard = am::setup();
        audio::set_device_factory(Some(open));
        let dir = tempfile::tempdir().unwrap();
        // 2 s of sound
        let sound = Sound::get(&am::write_wav(&dir, "s.wav", &[1000; 176_400]));
        sound.play();

        let ring = AudioRing::new();
        assert!(claim(&ring), "a client of the running output");
        let quit = AtomicBool::new(false);
        assert!(ring.push(&[2000; 48_000], &quit));
        ring.start();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !lock(&WRITTEN).contains(&3000) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        release(&ring);
        sound.stop();
        crate::core::audio_manager::deinit();
        assert!(lock(&WRITTEN).contains(&3000), "the sound and the video's");
    }
}
