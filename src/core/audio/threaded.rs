//! Callback-driven output devices for backends without their own audio
//! thread (raw ALSA, MiSTer's `/dev/MrAudio`, the null device): what SDL's
//! audio thread does (`SDL_RunAudio`) for SDL's backends, plus the mixing
//! of several devices that a sound server does for SDL.
//!
//! One writer thread drives the hardware output; every device opened while
//! it runs is a *client* of it (ES's `AudioManager` device and the FFmpeg
//! video player's device play together, as they do through PulseAudio or
//! PipeWire with SDL; the MrAudio ring and an ALSA `hw` device take one
//! writer only). For each output chunk, the thread calls the
//! [`MixCallback`] of every playing client for `spec.samples` frames as
//! often as needed, pauses a client itself when its callback says so
//! (like `SDL_PauseAudio(1)` from inside an SDL callback), converts its
//! samples to the sink's rate, sums the clients with saturation and hands
//! the chunk to the [`PcmSink`]. Buffers are allocated when a client opens;
//! the loop allocates nothing once they reached their working size.
//!
//! The callbacks run without the state lock: the music's decodes its file
//! as it plays, and a stalled disk (USB, network share) must not stall the
//! UI thread that pauses, resumes or queries a device meanwhile. The
//! writer thread takes the clients' mixing state out of the shared state
//! for the chunk and puts it back after. A callback asking to pause does
//! not pause a device resumed while it ran (the sound that resumed it is
//! mixed by the next call), which is what SDL's device lock held around the
//! callback guarantees.
//!
//! Sinks whose writes do not block until the hardware has room (MrAudio's
//! ring buffer, the null device) are paced on the monotonic clock, keeping
//! at most one chunk queued ahead of playback, or less when the sink says
//! so ([`PcmSink::max_queued`]: MrAudio's FPGA plays faster above 16 KiB,
//! which would run it ahead of the clock).
//!
//! Each callback is told when the samples it produces will be heard
//! ([`super::chunk_play_time`]): the chunk's start (now plus the hardware's
//! delay for ALSA; the pacing clock's position for paced sinks) plus the
//! client's samples already queued before them.
//!
//! Closing the last client (dropping its device) does not wait for the
//! thread: it finishes the chunk it is writing, lets the queued audio play
//! (`drain`) and exits; the next [`open`] joins it first, so the hardware
//! is never opened twice. No thread exists while no device is open.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::linear_resampler::LinearResampler;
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
    /// The frames written that the hardware has not played yet, when it
    /// can tell (ALSA's delay).
    fn queued(&mut self) -> Option<usize> {
        None
    }
    /// For a paced sink: the most frames it should hold queued, when less
    /// than the default (one chunk queued ahead plus the chunk written).
    fn max_queued(&self) -> Option<usize> {
        None
    }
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

/// One opened device of the shared output.
struct Client {
    id: u64,
    /// `SDL_PauseAudio` state of this device.
    paused: bool,
    /// `pause(false)` calls so far: a callback asking to pause while one
    /// came in leaves the device playing.
    resumes: u64,
    /// The mixing state, out while the writer thread mixes the device.
    mixer: Option<Box<Mixer>>,
}

/// What the writer thread uses to mix a device (outside the state lock).
struct Mixer {
    callback: MixCallback,
    /// The callback's buffer (`spec.samples` frames of S16LE stereo).
    mix: Vec<u8>,
    /// The same as samples.
    pcm: Vec<i16>,
    /// To the sink's rate, when the device's rate differs.
    resampler: Option<LinearResampler>,
    /// Converted samples not written yet (interleaved stereo, sink rate).
    fifo: Vec<i16>,
}

impl Client {
    fn new(id: u64, callback: MixCallback, spec: &AudioSpec, sink_rate: u32, chunk: usize) -> Self {
        let frames = spec.samples as usize;
        let freq = spec.freq as u32;
        let converted = frames * sink_rate as usize / freq as usize + 4;
        Self {
            id,
            paused: true,
            resumes: 0,
            mixer: Some(Box::new(Mixer {
                callback,
                mix: vec![0u8; frames * 4],
                pcm: vec![0i16; frames * 2],
                resampler: (sink_rate != freq)
                    .then(|| LinearResampler::new(freq, sink_rate, frames)),
                fifo: Vec::with_capacity((chunk + converted) * 2),
            })),
        }
    }

    /// Whether the client has something to play.
    fn active(&self) -> bool {
        !self.paused || self.mixer.as_ref().is_some_and(|m| !m.fifo.is_empty())
    }
}

/// A client's mixer taken out for a chunk: its id, its `resumes` and its
/// pause state when taken.
struct Taken {
    id: u64,
    resumes: u64,
    paused: bool,
    mixer: Box<Mixer>,
}

impl Mixer {
    /// Calls the callback until `want` samples are queued or the device
    /// pauses itself; returns whether it is paused. The chunk the samples
    /// go to starts playing at `chunk_at`, at `rate` frames per second.
    fn pull(&mut self, want: usize, mut paused: bool, chunk_at: Instant, rate: u32) -> bool {
        while self.fifo.len() < want && !paused {
            // what the callback produces plays after the queued samples
            let queued = (self.fifo.len() / 2) as u64 * 1_000_000 / u64::from(rate.max(1));
            super::set_chunk_play_time(chunk_at + Duration::from_micros(queued));
            if !(self.callback)(&mut self.mix) {
                // no. pause audio till a Sound::play() wakes us up
                paused = true;
            }
            for (s, b) in self.pcm.iter_mut().zip(self.mix.as_chunks::<2>().0) {
                *s = i16::from_le_bytes([b[0], b[1]]);
            }
            match self.resampler.as_mut() {
                Some(r) => self.fifo.extend_from_slice(r.process(&self.pcm)),
                None => self.fifo.extend_from_slice(&self.pcm),
            }
        }
        paused
    }
}

struct State {
    clients: Vec<Client>,
    quit: bool,
}

/// The output the writer thread drives.
struct Output {
    state: Mutex<State>,
    cond: Condvar,
}

impl Output {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The running output: shared state, sink rate, chunk size, thread.
struct Running {
    output: Arc<Output>,
    rate: u32,
    chunk: usize,
    thread: JoinHandle<()>,
}

/// The running output, if any device is open.
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
/// The writer thread of the previously closed output, joined by [`open`].
static PENDING: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
/// Client ids.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn join_pending() {
    let handle = lock(&PENDING).take();
    if let Some(h) = handle {
        let _ = h.join();
    }
}

/// A device: a client of the shared output.
pub(crate) struct ThreadedDevice {
    output: Arc<Output>,
    id: u64,
}

/// Opens a device for `desired` (which must be S16LSB stereo, the only
/// format opened here), paused like `SDL_OpenAudio`. When no output runs,
/// `make_sink` opens the hardware and the writer thread starts, with
/// output chunks of `desired.samples` frames at `desired.freq` converted to
/// the sink's rate; otherwise the device joins the running output.
pub(crate) fn open(
    desired: &AudioSpec,
    callback: MixCallback,
    make_sink: impl FnOnce() -> Result<Box<dyn PcmSink>, String>,
) -> Result<Box<dyn AudioDevice>, String> {
    Ok(Box::new(open_client(desired, callback, make_sink)?))
}

fn open_client(
    desired: &AudioSpec,
    callback: MixCallback,
    make_sink: impl FnOnce() -> Result<Box<dyn PcmSink>, String>,
) -> Result<ThreadedDevice, String> {
    if desired.format != AUDIO_S16LSB
        || desired.channels != 2
        || desired.freq <= 0
        || desired.samples == 0
    {
        return Err("Unsupported audio format".into());
    }

    let mut running = lock(&RUNNING);
    if running.is_none() {
        join_pending();
        let sink = make_sink()?;
        let rate = sink.rate();
        let chunk = (desired.samples as usize * rate as usize).div_ceil(desired.freq as usize);
        let output = Arc::new(Output {
            state: Mutex::new(State {
                clients: Vec::new(),
                quit: false,
            }),
            cond: Condvar::new(),
        });
        let thread_output = output.clone();
        let thread = thread::Builder::new()
            .name("audio".into())
            .spawn(move || run(&thread_output, sink, chunk))
            .map_err(|e| e.to_string())?;
        *running = Some(Running {
            output,
            rate,
            chunk,
            thread,
        });
    }
    let Some(r) = running.as_ref() else {
        unreachable!("output started above")
    };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let client = Client::new(id, callback, desired, r.rate, r.chunk);
    r.output.lock().clients.push(client);
    Ok(ThreadedDevice {
        output: r.output.clone(),
        id,
    })
}

fn run(output: &Output, mut sink: Box<dyn PcmSink>, chunk: usize) {
    let mut out = vec![0i16; chunk * 2];
    let rate = sink.rate();
    let paced = sink.paced();
    // a paced sink is written in pieces of `piece` frames, each once at
    // most `ahead` frames are left to play
    let (piece, ahead) = match sink.max_queued() {
        Some(max) => (max.div_ceil(2).clamp(1, chunk), max / 2),
        None => (chunk, chunk),
    };
    // (start of the stream, frames written since)
    let mut clock: Option<(Instant, u64)> = None;
    let mut failed = false;
    let mut taken: Vec<Taken> = Vec::new();

    loop {
        {
            let mut st = output.lock();
            while !st.quit && !st.clients.iter().any(Client::active) {
                st = output.cond.wait(st).unwrap_or_else(PoisonError::into_inner);
            }
            if st.quit {
                break;
            }
            for client in st.clients.iter_mut() {
                if let Some(mixer) = client.mixer.take() {
                    taken.push(Taken {
                        id: client.id,
                        resumes: client.resumes,
                        paused: client.paused,
                        mixer,
                    });
                }
            }
        }
        let chunk_at = chunk_play_time(sink.as_mut(), paced || failed, clock, rate);
        // the callbacks run without the lock (see the module's doc)
        out.fill(0);
        for t in taken.iter_mut() {
            let m = &mut t.mixer;
            t.paused = m.pull(out.len(), t.paused, chunk_at, rate);
            let n = m.fifo.len().min(out.len());
            for (o, &s) in out.iter_mut().zip(&m.fifo[..n]) {
                *o = o.saturating_add(s);
            }
            m.fifo.drain(..n);
        }
        {
            let mut st = output.lock();
            for t in taken.drain(..) {
                // a client closed meanwhile is dropped
                if let Some(c) = st.clients.iter_mut().find(|c| c.id == t.id) {
                    // paused by its callback, unless resumed meanwhile
                    if t.paused && c.resumes == t.resumes {
                        c.paused = true;
                    }
                    c.mixer = Some(t.mixer);
                }
            }
        }

        for part in out.chunks(piece * 2) {
            if paced || failed {
                pace(&mut clock, rate, ahead as u64);
            }
            if !failed && let Err(e) = sink.write(part) {
                log::error!("Audio output error: {e}");
                // keep the device clocked so sounds still advance and end
                failed = true;
            }
            if let Some((_, written)) = clock.as_mut() {
                *written += (part.len() / 2) as u64;
            }
        }
    }

    if !failed {
        sink.drain();
    }
}

/// When the first frame of the chunk about to be mixed will be heard: after
/// what the hardware still holds (ALSA's delay), or at the pacing clock's
/// position (`clock`: start of the stream and frames written since), never
/// before now.
fn chunk_play_time(
    sink: &mut dyn PcmSink,
    clocked: bool,
    clock: Option<(Instant, u64)>,
    rate: u32,
) -> Instant {
    let now = Instant::now();
    let rate = u64::from(rate.max(1));
    if let Some(queued) = sink.queued() {
        return now + Duration::from_micros(queued as u64 * 1_000_000 / rate);
    }
    match clock {
        Some((start, written)) if clocked => {
            (start + Duration::from_micros(written * 1_000_000 / rate)).max(now)
        }
        _ => now,
    }
}

/// Waits until at most `ahead` frames written are left to play on the
/// pacing clock (`clock`: start of the stream, frames written since);
/// restarts the clock after an underrun or a pause.
fn pace(clock: &mut Option<(Instant, u64)>, rate: u32, ahead: u64) {
    let now = Instant::now();
    match *clock {
        Some((start, written)) => {
            let played = (now - start).as_secs_f64() * f64::from(rate);
            if (written as f64) < played {
                // underrun (or resumed after a pause): restart the clock
                *clock = Some((now, 0));
            } else {
                let queued = written as f64 - played;
                if queued > ahead as f64 {
                    thread::sleep(Duration::from_secs_f64(
                        (queued - ahead as f64) / f64::from(rate),
                    ));
                }
            }
        }
        None => *clock = Some((now, 0)),
    }
}

impl AudioDevice for ThreadedDevice {
    fn pause(&mut self, pause_on: bool) {
        let mut st = self.output.lock();
        if let Some(c) = st.clients.iter_mut().find(|c| c.id == self.id) {
            c.paused = pause_on;
            if !pause_on {
                c.resumes += 1;
            }
        }
        drop(st);
        self.output.cond.notify_all();
    }

    fn status(&self) -> AudioStatus {
        let st = self.output.lock();
        match st.clients.iter().find(|c| c.id == self.id) {
            Some(c) if !c.paused => AudioStatus::Playing,
            _ => AudioStatus::Paused,
        }
    }
}

impl Drop for ThreadedDevice {
    fn drop(&mut self) {
        let mut running = lock(&RUNNING);
        let mut st = self.output.lock();
        st.clients.retain(|c| c.id != self.id);
        let last = st.clients.is_empty();
        if last {
            st.quit = true;
        }
        drop(st);
        if last {
            self.output.cond.notify_all();
            if let Some(r) = running.take() {
                *lock(&PENDING) = Some(r.thread);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    fn two_chunks(stream: &mut [u8]) -> bool {
        stream.fill(1);
        CALLS.fetch_add(1, Ordering::SeqCst) == 0
    }

    fn wait_paused(dev: &dyn AudioDevice) {
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || dev.status()
                == AudioStatus::Paused),
            "the device did not pause"
        );
    }

    #[test]
    fn device_pauses_itself_when_the_callback_says_so() {
        let _guard = crate::core::test_lock::lock();
        let spec = AudioSpec {
            freq: 44100,
            format: AUDIO_S16LSB,
            channels: 2,
            samples: 64,
            ..AudioSpec::default()
        };
        let mut dev = open(&spec, two_chunks, || Ok(Box::new(NullSink::new(48000)))).unwrap();
        assert_eq!(dev.status(), AudioStatus::Paused);
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);
        dev.pause(false);
        wait_paused(dev.as_ref());
        assert_eq!(dev.status(), AudioStatus::Paused);
        assert_eq!(CALLS.load(Ordering::SeqCst), 2);
        drop(dev);
        join_pending();

        let bad = AudioSpec {
            channels: 1,
            ..spec
        };
        assert!(open(&bad, two_chunks, || Ok(Box::new(NullSink::new(1)))).is_err());
    }

    static SLOW_ENTERED: AtomicBool = AtomicBool::new(false);
    static SLOW_RELEASE: AtomicBool = AtomicBool::new(false);
    static SLOW_LEFT: AtomicBool = AtomicBool::new(false);
    static SLOW_CALLS: AtomicUsize = AtomicUsize::new(0);

    /// Blocks (a read from a stalled disk) until released (60 s at most),
    /// then asks to pause.
    fn slow(stream: &mut [u8]) -> bool {
        stream.fill(0);
        SLOW_CALLS.fetch_add(1, Ordering::SeqCst);
        SLOW_ENTERED.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(60);
        while !SLOW_RELEASE.load(Ordering::SeqCst) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        SLOW_LEFT.store(true, Ordering::SeqCst);
        false
    }

    #[test]
    fn a_stalled_callback_does_not_block_the_controls() {
        let _guard = crate::core::test_lock::lock();
        let spec = AudioSpec {
            freq: 44100,
            format: AUDIO_S16LSB,
            channels: 2,
            samples: 64,
            ..AudioSpec::default()
        };
        let mut dev = open(&spec, slow, || Ok(Box::new(NullSink::new(44100)))).unwrap();
        dev.pause(false);
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || SLOW_ENTERED
                .load(Ordering::SeqCst)),
            "the callback was not called"
        );
        // the callback is stalled: querying and resuming the device don't
        // wait for it (they would return only once it left)
        assert_eq!(dev.status(), AudioStatus::Playing);
        dev.pause(false);
        assert!(!SLOW_LEFT.load(Ordering::SeqCst), "waited for the callback");
        SLOW_RELEASE.store(true, Ordering::SeqCst);
        // the callback asked to pause, but the device was resumed while it
        // ran: it is called once more, and pauses then
        wait_paused(dev.as_ref());
        assert_eq!(dev.status(), AudioStatus::Paused);
        assert_eq!(SLOW_CALLS.load(Ordering::SeqCst), 2);
        drop(dev);
        join_pending();
    }

    /// A paced sink recording what it is given.
    struct Capture(Arc<Mutex<Vec<i16>>>);

    impl PcmSink for Capture {
        fn rate(&self) -> u32 {
            44100
        }
        fn write(&mut self, frames: &[i16]) -> io::Result<()> {
            lock(&self.0).extend_from_slice(frames);
            Ok(())
        }
        fn paced(&self) -> bool {
            true
        }
    }

    static A_CALLS: AtomicUsize = AtomicUsize::new(0);
    static B_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn fill(stream: &mut [u8], v: i16) {
        for c in stream.as_chunks_mut::<2>().0 {
            c.copy_from_slice(&v.to_le_bytes());
        }
    }

    /// Three chunks of 30000, then pauses.
    fn loud(stream: &mut [u8]) -> bool {
        fill(stream, 30000);
        A_CALLS.fetch_add(1, Ordering::SeqCst) < 2
    }

    /// Five chunks of 5000 (half the size of `loud`'s), then pauses.
    fn quiet(stream: &mut [u8]) -> bool {
        fill(stream, 5000);
        B_CALLS.fetch_add(1, Ordering::SeqCst) < 4
    }

    #[test]
    fn devices_share_one_output_and_are_mixed() {
        let _guard = crate::core::test_lock::lock();
        let written = Arc::new(Mutex::new(Vec::new()));
        let sink_written = written.clone();
        let spec = |samples| AudioSpec {
            freq: 44100,
            format: AUDIO_S16LSB,
            channels: 2,
            samples,
            ..AudioSpec::default()
        };
        let a = open_client(&spec(64), loud, move || Ok(Box::new(Capture(sink_written)))).unwrap();
        let b = open_client(&spec(32), quiet, || panic!("the output is shared")).unwrap();
        assert!(lock(&RUNNING).is_some());

        // both start within the same chunk
        {
            let mut st = a.output.lock();
            for c in st.clients.iter_mut() {
                c.paused = false;
                c.resumes += 1;
            }
        }
        a.output.cond.notify_all();
        wait_paused(&a);
        wait_paused(&b);
        // the last chunks queued are written after the pauses
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || lock(&written).len()
                >= 3 * 128),
            "the last chunks were not written"
        );
        drop(a);
        assert!(lock(&RUNNING).is_some(), "b still uses the output");
        drop(b);
        assert!(lock(&RUNNING).is_none());
        join_pending();

        let out = lock(&written).clone();
        // 3 chunks of 64 frames: loud + quiet saturated, the quiet device
        // (5 chunks of 32 frames) ends in the middle of the third
        assert_eq!(out.len(), 3 * 128);
        assert!(out[..320].iter().all(|&s| s == i16::MAX), "saturated sum");
        assert!(out[320..].iter().all(|&s| s == 30000));
        assert_eq!(A_CALLS.load(Ordering::SeqCst), 3);
        assert_eq!(B_CALLS.load(Ordering::SeqCst), 5);
    }

    /// A sink whose hardware still holds `0` frames.
    struct Delayed(usize);

    impl PcmSink for Delayed {
        fn rate(&self) -> u32 {
            44100
        }
        fn write(&mut self, _frames: &[i16]) -> io::Result<()> {
            Ok(())
        }
        fn paced(&self) -> bool {
            false
        }
        fn queued(&mut self) -> Option<usize> {
            Some(self.0)
        }
    }

    /// A chunk is heard after what the hardware holds, or at the pacing
    /// clock's position, never before now.
    #[test]
    fn a_chunk_is_heard_after_what_the_output_holds() {
        let before = Instant::now();
        let at = chunk_play_time(&mut Delayed(4410), false, None, 44100);
        assert!(at >= before + Duration::from_millis(100));
        assert!(at < Instant::now() + Duration::from_millis(100));

        let mut null = NullSink::new(48000);
        let start = Instant::now();
        // 2 s written since the start: heard 2 s after it
        let at = chunk_play_time(&mut null, true, Some((start, 96_000)), 48000);
        assert_eq!(at, start + Duration::from_secs(2));
        // an old clock (underrun): now
        let old = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        let before = Instant::now();
        let at = chunk_play_time(&mut null, true, Some((old, 0)), 48000);
        assert!(at >= before && at <= Instant::now());
        // a blocking sink that cannot tell: now
        let before = Instant::now();
        let at = chunk_play_time(&mut null, false, Some((start, 96_000)), 48000);
        assert!(at >= before && at <= Instant::now());
    }

    static HEARD: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

    fn record_play_time(stream: &mut [u8]) -> bool {
        stream.fill(0);
        lock(&HEARD).push(super::super::chunk_play_time());
        true
    }

    /// Each call of a callback is told when its samples will be heard:
    /// after the chunk's start and the samples it queued before.
    #[test]
    fn each_callback_hears_after_what_it_queued() {
        let spec = AudioSpec {
            freq: 44100,
            format: AUDIO_S16LSB,
            channels: 2,
            samples: 100,
            ..AudioSpec::default()
        };
        let mut client = Client::new(1, record_play_time, &spec, 44100, 250);
        let mixer = client.mixer.as_mut().unwrap();
        let at = Instant::now() + Duration::from_secs(1);
        lock(&HEARD).clear();
        assert!(!mixer.pull(250 * 2, false, at, 44100));
        let us = |frames: u64| Duration::from_micros(frames * 1_000_000 / 44100);
        assert_eq!(*lock(&HEARD), [at, at + us(100), at + us(200)]);
        // 50 frames left over: the next chunk's samples come after them
        mixer.fifo.drain(..250 * 2);
        lock(&HEARD).clear();
        assert!(!mixer.pull(100 * 2, false, at, 44100));
        assert_eq!(*lock(&HEARD), [at + us(50)]);
    }

    /// A paced sink recording the size of its writes, which wants at most
    /// 100 frames queued.
    struct Limited(Arc<Mutex<Vec<usize>>>);

    impl PcmSink for Limited {
        fn rate(&self) -> u32 {
            44100
        }
        fn write(&mut self, frames: &[i16]) -> io::Result<()> {
            lock(&self.0).push(frames.len() / 2);
            Ok(())
        }
        fn paced(&self) -> bool {
            true
        }
        fn max_queued(&self) -> Option<usize> {
            Some(100)
        }
    }

    static LIMITED_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn four_chunks(stream: &mut [u8]) -> bool {
        stream.fill(0);
        LIMITED_CALLS.fetch_add(1, Ordering::SeqCst) < 3
    }

    /// A sink that wants less than a chunk queued (MrAudio) is written in
    /// pieces of half that, so that it never holds more.
    #[test]
    fn a_sink_with_a_queue_limit_is_written_in_pieces() {
        let _guard = crate::core::test_lock::lock();
        let writes = Arc::new(Mutex::new(Vec::new()));
        let sink_writes = writes.clone();
        let spec = AudioSpec {
            freq: 44100,
            format: AUDIO_S16LSB,
            channels: 2,
            samples: 441,
            ..AudioSpec::default()
        };
        let mut dev = open(&spec, four_chunks, move || {
            Ok(Box::new(Limited(sink_writes)))
        })
        .unwrap();
        dev.pause(false);
        wait_paused(dev.as_ref());
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || lock(&writes)
                .iter()
                .sum::<usize>()
                >= 4 * 441),
            "not all chunks were written"
        );
        drop(dev);
        join_pending();
        let writes = lock(&writes).clone();
        assert_eq!(writes.iter().sum::<usize>(), 4 * 441);
        assert!(writes.iter().all(|&n| n <= 50), "{writes:?}");
    }
}
