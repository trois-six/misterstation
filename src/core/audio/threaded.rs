//! Callback-driven output device for backends without their own audio
//! thread (raw ALSA, MiSTer's `/dev/MrAudio`, the null device): what SDL's
//! audio thread does (`SDL_RunAudio`) for SDL's backends.
//!
//! A writer thread waits while the device is paused, otherwise calls the
//! [`MixCallback`] for `spec.samples` frames, pauses the device itself when
//! the callback says so (atomically with the callback, under the state
//! lock, like `SDL_PauseAudio(1)` from inside an SDL callback), converts
//! the chunk to the sink's rate and hands it to the [`PcmSink`]. All
//! buffers are allocated when the device opens; the loop allocates nothing.
//!
//! Sinks whose writes do not block until the hardware has room (MrAudio's
//! ring buffer, the null device) are paced on the monotonic clock, keeping
//! at most one chunk queued ahead of playback.
//!
//! Closing (dropping the device) does not wait for the thread: it finishes
//! the chunk it is writing, lets the queued audio play (`drain`) and exits;
//! the next [`open`] joins it first, so a device is never opened twice.

use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{AUDIO_S16LSB, AudioDevice, AudioSpec, AudioStatus, MixCallback};

/// Where the writer thread sends interleaved stereo S16 frames.
pub(crate) trait PcmSink: Send {
    /// Frames per second the sink plays.
    fn rate(&self) -> u32;
    /// Writes interleaved stereo frames; blocking sinks return once the
    /// hardware accepted them.
    fn write(&mut self, frames: &[i16]) -> io::Result<()>;
    /// Whether `write` returns immediately (the thread must pace itself).
    fn paced(&self) -> bool;
    /// Waits until the queued audio has played (before closing).
    fn drain(&mut self) {}
}

/// The null device: discards the samples, in real time.
pub(crate) struct NullSink {
    rate: u32,
}

impl NullSink {
    pub(crate) fn new(rate: u32) -> Self {
        Self { rate }
    }
}

impl PcmSink for NullSink {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn write(&mut self, _frames: &[i16]) -> io::Result<()> {
        Ok(())
    }
    fn paced(&self) -> bool {
        true
    }
}

/// Stateful linear-interpolation resampler for interleaved stereo S16
/// (device-side rate adaptation only; sounds themselves are converted with
/// SDL's resampler, see `cvt`).
pub(crate) struct LinearResampler {
    /// Input frames per output frame, 32.32 fixed point.
    step: u64,
    /// Position in the virtual sequence `[prev, input...]`, 32.32.
    pos: u64,
    prev: [i16; 2],
    out: Vec<i16>,
}

impl LinearResampler {
    pub(crate) fn new(in_rate: u32, out_rate: u32, max_in_frames: usize) -> Self {
        let step = ((in_rate as u64) << 32) / out_rate.max(1) as u64;
        let cap = max_in_frames * out_rate as usize / in_rate.max(1) as usize + 4;
        Self {
            step: step.max(1),
            pos: 1 << 32,
            prev: [0, 0],
            out: Vec::with_capacity(cap * 2),
        }
    }

    /// Resamples `input` (interleaved stereo); the result stays valid until
    /// the next call.
    pub(crate) fn process(&mut self, input: &[i16]) -> &[i16] {
        self.out.clear();
        let n = (input.len() / 2) as u64;
        if n == 0 {
            return &self.out;
        }
        let frame = |i: u64, c: usize| -> i32 {
            if i == 0 {
                self.prev[c] as i32
            } else {
                input[(i as usize - 1) * 2 + c] as i32
            }
        };
        while (self.pos >> 32) < n {
            let idx = self.pos >> 32;
            let frac = (self.pos & 0xFFFF_FFFF) as i64;
            for c in 0..2 {
                let a = frame(idx, c) as i64;
                let b = frame(idx + 1, c) as i64;
                self.out.push((a + (((b - a) * frac) >> 32)) as i16);
            }
            self.pos += self.step;
        }
        self.pos -= n << 32;
        self.prev = [input[input.len() - 2], input[input.len() - 1]];
        &self.out
    }
}

struct State {
    paused: bool,
    quit: bool,
}

struct Shared {
    state: Mutex<State>,
    cond: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The writer thread of the previously closed device, joined by [`open`].
static PENDING: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

fn join_pending() {
    let handle = PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(h) = handle {
        let _ = h.join();
    }
}

/// A device driven by a writer thread.
pub(crate) struct ThreadedDevice {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Opens a device on `sink` for `desired` (which must be S16LSB stereo,
/// the only format ES opens), paused like `SDL_OpenAudio`.
pub(crate) fn open(
    desired: &AudioSpec,
    callback: MixCallback,
    sink: Box<dyn PcmSink>,
) -> Result<Box<dyn AudioDevice>, String> {
    if desired.format != AUDIO_S16LSB
        || desired.channels != 2
        || desired.freq <= 0
        || desired.samples == 0
    {
        return Err("Unsupported audio format".into());
    }
    join_pending();

    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            paused: true,
            quit: false,
        }),
        cond: Condvar::new(),
    });
    let frames = desired.samples as usize;
    let freq = desired.freq as u32;
    let thread_shared = shared.clone();
    let thread = thread::Builder::new()
        .name("audio".into())
        .spawn(move || run(&thread_shared, callback, sink, frames, freq))
        .map_err(|e| e.to_string())?;
    Ok(Box::new(ThreadedDevice {
        shared,
        thread: Some(thread),
    }))
}

fn run(
    shared: &Shared,
    callback: MixCallback,
    mut sink: Box<dyn PcmSink>,
    frames: usize,
    freq: u32,
) {
    let mut mix = vec![0u8; frames * 4];
    let mut pcm = vec![0i16; frames * 2];
    let rate = sink.rate();
    let mut resampler = (rate != freq).then(|| LinearResampler::new(freq, rate, frames));
    let paced = sink.paced();
    // (start of the stream, frames written since)
    let mut clock: Option<(Instant, u64)> = None;
    let mut failed = false;

    loop {
        {
            let mut st = shared.lock();
            while st.paused && !st.quit {
                st = shared.cond.wait(st).unwrap_or_else(PoisonError::into_inner);
            }
            if st.quit {
                break;
            }
            if !callback(&mut mix) {
                // no. pause audio till a Sound::play() wakes us up
                st.paused = true;
            }
        }

        for (s, b) in pcm.iter_mut().zip(mix.chunks_exact(2)) {
            *s = i16::from_le_bytes([b[0], b[1]]);
        }
        let out: &[i16] = match resampler.as_mut() {
            Some(r) => r.process(&pcm),
            None => &pcm,
        };
        let out_frames = (out.len() / 2) as u64;

        if paced || failed {
            let now = Instant::now();
            match clock {
                Some((start, written)) => {
                    let played = (now - start).as_secs_f64() * rate as f64;
                    if (written as f64) < played {
                        // underrun (or resumed after a pause): restart the clock
                        clock = Some((now, 0));
                    } else {
                        // keep one chunk of headroom queued
                        let ahead = written as f64 - played;
                        if ahead > out_frames as f64 {
                            thread::sleep(Duration::from_secs_f64(
                                (ahead - out_frames as f64) / rate as f64,
                            ));
                        }
                    }
                }
                None => clock = Some((now, 0)),
            }
        }
        if !failed {
            if let Err(e) = sink.write(out) {
                log::error!("Audio output error: {e}");
                // keep the device clocked so sounds still advance and end
                failed = true;
            }
        }
        if let Some((_, written)) = clock.as_mut() {
            *written += out_frames;
        }
    }

    if !failed {
        sink.drain();
    }
}

impl AudioDevice for ThreadedDevice {
    fn pause(&mut self, pause_on: bool) {
        let mut st = self.shared.lock();
        st.paused = pause_on;
        drop(st);
        self.shared.cond.notify_all();
    }

    fn status(&self) -> AudioStatus {
        if self.shared.lock().paused {
            AudioStatus::Paused
        } else {
            AudioStatus::Playing
        }
    }
}

impl Drop for ThreadedDevice {
    fn drop(&mut self) {
        self.shared.lock().quit = true;
        self.shared.cond.notify_all();
        if let Some(t) = self.thread.take() {
            *PENDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn linear_resampler_is_continuous_across_chunks() {
        let mut r = LinearResampler::new(1, 2, 4);
        let a: Vec<i16> = r.process(&[100, -100, 200, -200]).to_vec();
        // virtual [prev 0, 100, 200]: starts at 100, halfway points
        assert_eq!(a, [100, -100, 150, -150]);
        let b: Vec<i16> = r.process(&[400, -400]).to_vec();
        assert_eq!(b, [200, -200, 300, -300]);
    }

    #[test]
    fn linear_resampler_output_length_tracks_the_ratio() {
        let mut r = LinearResampler::new(44100, 48000, 4096);
        let input = vec![0i16; 4096 * 2];
        let mut total = 0;
        for _ in 0..100 {
            total += r.process(&input).len() / 2;
        }
        let expected = 409600.0 * 48000.0 / 44100.0;
        assert!((total as f64 - expected).abs() < 2.0, "{total}");
    }

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    fn two_chunks(stream: &mut [u8]) -> bool {
        stream.fill(1);
        CALLS.fetch_add(1, Ordering::SeqCst) == 0
    }

    #[test]
    fn device_pauses_itself_when_the_callback_says_so() {
        let spec = AudioSpec {
            freq: 44100,
            format: AUDIO_S16LSB,
            channels: 2,
            samples: 64,
            ..AudioSpec::default()
        };
        let mut dev = open(&spec, two_chunks, Box::new(NullSink::new(48000))).unwrap();
        assert_eq!(dev.status(), AudioStatus::Paused);
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);
        dev.pause(false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while dev.status() != AudioStatus::Paused && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(dev.status(), AudioStatus::Paused);
        assert_eq!(CALLS.load(Ordering::SeqCst), 2);
        drop(dev);
        join_pending();

        let bad = AudioSpec {
            channels: 1,
            ..spec
        };
        assert!(open(&bad, two_chunks, Box::new(NullSink::new(1))).is_err());
    }
}
