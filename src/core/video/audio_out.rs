//! Audio output of the FFmpeg player (no ES equivalent). libVLC plays a
//! video's sound on its own output, beside ES's `AudioManager`, and a sound
//! server (PulseAudio, PipeWire) mixes the two. The FFmpeg player mixes
//! them in the process, so that both are heard on hardware that takes one
//! stream only:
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
//! last, from when its first picture is shown.
//!
//! Sound and picture are synchronized on the sound as it is heard, as
//! VLC and ffplay do: the output tells each chunk when it will be heard
//! ([`crate::core::audio::chunk_play_time`]: two chunks of 93 ms after the
//! callback on SDL's ALSA backend, the queue of the native outputs); the
//! ring turns that into the time a PTS is heard ([`AudioRing::clock`]),
//! and the picture's clock follows it (`pacing.rs`). The first picture of
//! a playback waits for its sound (about 0.2 s through ES's 4096-frame
//! buffer, during the video's fade-in) instead of the sound's beginning
//! being dropped; after a pause, the sound waits for the picture.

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
/// video in chunks of up to a second, and the decoder keeps the sound
/// [`AHEAD_FRAMES`] ahead of what the output took).
const CAPACITY_FRAMES: usize = RATE as usize * 2;
/// The decoder reads the file ahead of the picture until the ring holds
/// this much sound (0.5 s): the output takes it up to its latency plus a
/// chunk (280 ms on SDL) before the picture shows it.
pub const AHEAD_FRAMES: usize = RATE as usize / 2;
/// A playing ring that no output drained for this long (a device callback
/// stalled on the music's disk, an output lost) drops its oldest samples
/// instead of holding the decoder, so that the pictures go on.
const STALL: Duration = Duration::from_millis(500);
/// A sound PTS this far from the ring's timeline (a gap, an overlap, a
/// sound starting after the picture) re-syncs it: about a picture at 25
/// fps, above the resampler's delay and the containers' rounding.
const RESYNC_US: i64 = 40_000;
/// Beyond this (a ring's worth), a PTS jump is a timestamp discontinuity,
/// not missing sound: the timeline moves to it instead of playing that
/// much silence.
const MAX_RESYNC_US: i64 = 2_000_000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Signed microseconds from `from` to `to`.
pub fn micros_between(from: Instant, to: Instant) -> i64 {
    match to.checked_duration_since(from) {
        Some(d) => i64::try_from(d.as_micros()).unwrap_or(i64::MAX),
        None => -i64::try_from((from - to).as_micros()).unwrap_or(i64::MAX),
    }
}

/// Frames at [`RATE`] in `us` microseconds (rounded down).
fn frames_in(us: i64) -> i64 {
    us.saturating_mul(i64::from(RATE)) / 1_000_000
}

/// Microseconds of `frames` frames at [`RATE`].
fn micros_of(frames: i64) -> i64 {
    frames.saturating_mul(1_000_000) / i64::from(RATE)
}

/// Where the sound of a playback is, for its picture (see
/// [`AudioRing::clock`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioClock {
    /// Not playing, or resuming (the sound joins the picture): the picture
    /// keeps its own clock.
    Idle,
    /// Started at this time; no chunk was mixed yet: the picture waits.
    Starting(Instant),
    /// The sound of `pts_us` is heard at `at`: the picture follows.
    Anchored { at: Instant, pts_us: i64 },
}

/// Chunks whose play time [`AudioClock::Anchored`] takes the earliest of.
const ANCHORS: usize = 8;

struct RingState {
    buf: Box<[i16]>,
    read: usize,
    len: usize,
    started: bool,
    /// When [`AudioRing::start`] was called.
    started_at: Instant,
    /// After [`AudioRing::resume`]: the picture's clock origin (when its
    /// PTS 0 is shown), which the next chunk aligns the sound to.
    sync_to: Option<Instant>,
    /// The timeline: a PTS (the first frame pushed's, moved by a
    /// discontinuity), and the frames since then up to the ring's head
    /// (the next frame mixed). `None` until a frame is pushed.
    timeline: Option<(i64, i64)>,
    /// Frames the timeline went past while the ring had none (the decoder
    /// late): the next ones pushed are dropped, too late to be heard.
    debt: usize,
    /// Frames of silence to play before the head (the sound waits for the
    /// picture after a resume, or starts after it).
    silence: usize,
    /// Frames of silence before the first frame pushed, when the sound
    /// starts after the playback's start: played from [`AudioRing::start`].
    lead: usize,
    /// The last chunks mixed: when each is heard and its first PTS.
    anchors: [(Instant, i64); ANCHORS],
    n_anchors: usize,
    next_anchor: usize,
    /// When an output last asked for samples (or the ring started).
    drained_at: Instant,
    closed: bool,
}

impl RingState {
    /// PTS of the frame at the head of the ring.
    fn head_us(&self) -> Option<i64> {
        self.timeline.map(|(base, frames)| base + micros_of(frames))
    }

    /// Drops up to `frames` frames from the head; returns how many.
    fn skip(&mut self, frames: usize) -> usize {
        let n = (frames * 2).min(self.len);
        self.read = (self.read + n) % self.buf.len();
        self.len -= n;
        n / 2
    }

    fn forget_anchors(&mut self) {
        self.n_anchors = 0;
        self.next_anchor = 0;
    }

    fn record_anchor(&mut self, at: Instant, pts_us: i64) {
        self.anchors[self.next_anchor] = (at, pts_us);
        self.next_anchor = (self.next_anchor + 1) % ANCHORS;
        self.n_anchors = (self.n_anchors + 1).min(ANCHORS);
    }
}

/// A bounded queue of interleaved stereo samples, allocated once, with the
/// timeline of the sound it plays.
///
/// The ring knows the PTS of its head (from the first frame pushed after
/// [`AudioRing::clear`], then frame by frame, the PTS pushed later
/// keeping it in sync: [`AudioRing::push_from`]) and, for every chunk an
/// output takes, when that chunk will be heard
/// ([`crate::core::audio::chunk_play_time`]): [`AudioRing::clock`] gives the
/// player's picture the time at which a PTS is heard, and the picture
/// follows it.
///
/// The timeline never stops while the ring plays: a chunk the decoder did
/// not fill in time is completed with silence and the frames that should
/// have been there are dropped when they arrive (late sound is not played
/// late, as VLC drops late audio blocks), so a slow decoder costs sound,
/// never sync.
pub struct AudioRing {
    state: Mutex<RingState>,
    space: Condvar,
}

impl AudioRing {
    pub fn new() -> Arc<Self> {
        let now = Instant::now();
        Arc::new(Self {
            state: Mutex::new(RingState {
                buf: vec![0i16; CAPACITY_FRAMES * 2].into_boxed_slice(),
                read: 0,
                len: 0,
                started: false,
                started_at: now,
                sync_to: None,
                timeline: None,
                debt: 0,
                silence: 0,
                lead: 0,
                anchors: [(now, 0); ANCHORS],
                n_anchors: 0,
                next_anchor: 0,
                drained_at: now,
                closed: false,
            }),
            space: Condvar::new(),
        })
    }

    /// [`push_from`](Self::push_from) without a playback start: the first
    /// PTS pushed is the timeline's origin.
    #[cfg(test)]
    pub fn push(&self, samples: &[i16], pts_us: i64, quit: &AtomicBool) -> bool {
        self.push_from(samples, pts_us, None, quit)
    }

    /// Appends `samples`, whose first frame has the PTS `pts_us` (negative
    /// when unknown), waiting while the ring is full. Returns `false` when
    /// the ring was closed or `quit` set meanwhile.
    ///
    /// The PTS keeps the timeline in sync, as libVLC's audio output does
    /// (it plays silence for missing sound and drops the sound already
    /// played): the first one, past the playback's start `start_us`, is
    /// heard after that much silence (a file whose sound starts after its
    /// picture); a later one past where the timeline is gets silence
    /// first (a gap in the sound), one before it drops what was already
    /// played (an overlap), beyond [`RESYNC_US`]. A jump past
    /// [`MAX_RESYNC_US`] is a timestamp discontinuity: the timeline moves
    /// to it.
    pub fn push_from(
        &self,
        mut samples: &[i16],
        pts_us: i64,
        start_us: Option<i64>,
        quit: &AtomicBool,
    ) -> bool {
        let mut s = lock(&self.state);
        let mut gap = 0;
        match s.timeline {
            None => {
                let pts = pts_us.max(0);
                s.timeline = Some((pts, 0));
                let lead = start_us.map_or(0, |start| pts - start);
                if lead > RESYNC_US && lead <= MAX_RESYNC_US {
                    let lead = frames_in(lead) as usize;
                    if s.started {
                        s.silence += lead;
                    } else {
                        s.lead = lead;
                    }
                }
            }
            Some((base, frames)) if pts_us >= 0 => {
                // where the next frame pushed is on the timeline
                let pushed = frames + (s.len / 2) as i64 - s.debt as i64;
                let drift = pts_us - (base + micros_of(pushed));
                if drift.abs() > MAX_RESYNC_US {
                    s.debt = 0;
                    let queued = micros_of(frames + (s.len / 2) as i64);
                    s.timeline = Some((pts_us - queued, frames));
                } else if drift > RESYNC_US {
                    // a gap: what is already late of it is not played
                    let missing = frames_in(drift) as usize;
                    let late = s.debt.min(missing);
                    s.debt -= late;
                    gap = missing - late;
                } else if drift < -RESYNC_US {
                    // an overlap: dropped as the sound too late
                    s.debt += frames_in(-drift) as usize;
                }
            }
            Some(_) => {}
        }
        // too late to be heard
        let late = s.debt.min(samples.len() / 2);
        s.debt -= late;
        samples = &samples[late * 2..];
        if gap > 0 {
            let Some(guard) = self.append(s, None, gap * 2, quit) else {
                return false;
            };
            s = guard;
        }
        let n = samples.len();
        self.append(s, Some(samples), n, quit).is_some()
    }

    /// Writes `count` samples, from `samples` or silence, waiting while
    /// the ring is full; `None` when the ring was closed or `quit` set
    /// meanwhile.
    fn append<'a>(
        &'a self,
        mut s: MutexGuard<'a, RingState>,
        samples: Option<&[i16]>,
        count: usize,
        quit: &AtomicBool,
    ) -> Option<MutexGuard<'a, RingState>> {
        let mut done = 0;
        while done < count {
            if s.closed || quit.load(Ordering::Relaxed) {
                return None;
            }
            let cap = s.buf.len();
            let mut free = cap - s.len;
            if free == 0 && s.started && s.drained_at.elapsed() >= STALL {
                // nothing drains the playing ring: the oldest samples go
                let n = s.skip((count - done).min(cap) / 2);
                if let Some((_, frames)) = s.timeline.as_mut() {
                    *frames += n as i64;
                }
                free = n * 2;
            }
            if free == 0 {
                s = self
                    .space
                    .wait_timeout(s, Duration::from_millis(20))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                continue;
            }
            let n = free.min(count - done);
            let write = (s.read + s.len) % cap;
            let first = n.min(cap - write);
            match samples {
                Some(v) => {
                    s.buf[write..write + first].copy_from_slice(&v[done..done + first]);
                    s.buf[..n - first].copy_from_slice(&v[done + first..done + n]);
                }
                None => {
                    s.buf[write..write + first].fill(0);
                    s.buf[..n - first].fill(0);
                }
            }
            s.len += n;
            done += n;
        }
        Some(s)
    }

    /// Drops the queued samples and the timeline, and waits for
    /// [`AudioRing::start`] again (loop restart).
    pub fn clear(&self) {
        let mut s = lock(&self.state);
        s.read = 0;
        s.len = 0;
        s.started = false;
        s.sync_to = None;
        s.timeline = None;
        s.debt = 0;
        s.silence = 0;
        s.lead = 0;
        s.forget_anchors();
        self.space.notify_all();
    }

    /// Lets the output play the ring from its head (the playback's first
    /// picture is shown): the picture waits for the sound
    /// ([`AudioClock::Starting`]), then follows it.
    pub fn start(&self) {
        let mut s = lock(&self.state);
        let now = Instant::now();
        s.started = true;
        s.started_at = now;
        s.sync_to = None;
        // the sound starting after the picture
        s.silence = std::mem::take(&mut s.lead);
        s.forget_anchors();
        s.drained_at = now;
    }

    /// Plays the ring again after [`AudioRing::pause`], the picture's
    /// clock showing PTS 0 at `origin`: the next chunk aligns the sound to
    /// the picture (silence first, or the sound already due dropped), which
    /// keeps its clock meanwhile.
    pub fn resume(&self, origin: Instant) {
        let mut s = lock(&self.state);
        s.started = true;
        s.started_at = Instant::now();
        s.sync_to = Some(origin);
        s.silence = 0;
        s.forget_anchors();
        s.drained_at = s.started_at;
    }

    /// Stops playing the ring, keeping what it holds (the video paused):
    /// [`AudioRing::resume`] plays it again.
    pub fn pause(&self) {
        let mut s = lock(&self.state);
        s.started = false;
        s.sync_to = None;
        s.forget_anchors();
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

    /// Where the sound is, for the picture: the earliest play time of the
    /// last chunks mixed (a callback that ran late, or a chunk mixed while
    /// the output was filling its buffer, is heard earlier than estimated,
    /// never later).
    pub fn clock(&self) -> AudioClock {
        let s = lock(&self.state);
        if !s.started || s.sync_to.is_some() {
            return AudioClock::Idle;
        }
        if s.n_anchors == 0 {
            return AudioClock::Starting(s.started_at);
        }
        let origin = |&(at, pts): &(Instant, i64)| micros_between(s.started_at, at) - pts;
        let (at, pts_us) = s.anchors[..s.n_anchors]
            .iter()
            .min_by_key(|a| origin(a))
            .copied()
            .unwrap_or((s.started_at, 0));
        AudioClock::Anchored { at, pts_us }
    }

    /// Takes the samples of one output chunk `out` (S16LE stereo bytes)
    /// heard from `play_at`, `put` writing them into `out` (after the
    /// silence the sound waits with, left as it is).
    fn drain(&self, out: &mut [u8], put: fn(&mut [u8], &[i16]), play_at: Instant) {
        let mut s = lock(&self.state);
        s.drained_at = Instant::now();
        if !s.started {
            return;
        }
        let chunk = out.len() / 4;
        let mut freed = false;
        // the first chunk after a resume: the sound joins the picture
        if let Some(origin) = s.sync_to.take()
            && let Some(head) = s.head_us()
        {
            let lag = frames_in(micros_between(origin, play_at) - head);
            if lag > 0 {
                let lag = lag as usize;
                let n = s.skip(lag);
                s.debt += lag - n;
                if let Some((_, frames)) = s.timeline.as_mut() {
                    *frames += lag as i64;
                }
                freed = n > 0;
            } else {
                s.silence = lag.unsigned_abs() as usize;
            }
        }
        // nothing pushed yet: no timeline to follow
        let Some(head) = s.head_us() else { return };
        // the chunk starts all the silence left before the head (more
        // than a chunk's after a long pause, or before a late sound)
        let pending = s.silence;
        let silence = pending.min(chunk);
        s.silence -= silence;
        s.record_anchor(play_at, head - micros_of(pending as i64));

        let cap = s.buf.len();
        let n = ((chunk - silence) * 2).min(s.len);
        let read = s.read;
        let first = n.min(cap - read);
        let out = &mut out[silence * 4..];
        put(&mut out[..first * 2], &s.buf[read..read + first]);
        put(&mut out[first * 2..n * 2], &s.buf[..n - first]);
        s.read = (read + n) % cap;
        s.len -= n;
        // what the decoder did not provide in time is dropped when it comes
        let missing = chunk - silence - n / 2;
        s.debt += missing;
        if let Some((_, frames)) = s.timeline.as_mut() {
            *frames += (chunk - silence) as i64;
        }
        if n > 0 || freed {
            self.space.notify_all();
        }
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
        out.fill(0);
        self.drain(out, copy, crate::core::audio::chunk_play_time());
    }

    /// Mixes the ring into `out` (S16LE stereo bytes, a chunk of
    /// `AudioManager`'s device) as a sound is: `SDL_MixAudio` at full
    /// volume, a saturated add.
    #[cfg(any(feature = "sdl", test))]
    pub(crate) fn mix_into(&self, out: &mut [u8]) {
        fn add(dst: &mut [u8], src: &[i16]) {
            crate::core::audio::mix_samples_s16(dst, src, crate::core::audio::MIX_MAXVOLUME);
        }
        self.drain(out, add, crate::core::audio::chunk_play_time());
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
    // Closing does not wait for a callback in progress: it may mix the
    // ring once more (it holds its own `Arc`, taken from CURRENT, which no
    // later callback finds); DEVICE is released before the output drops.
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
        assert!(ring.push(&[1, 2, 3, 4], 0, &quit));
        let mut out = [0xAAu8; 8];
        ring.pull(&mut out);
        assert_eq!(bytes_to_i16(&out), [0, 0, 0, 0]);
        ring.start();
        let mut out = [0u8; 12];
        ring.pull(&mut out);
        assert_eq!(bytes_to_i16(&out), [1, 2, 3, 4, 0, 0]);
        assert!(ring.is_empty());

        // fill to the brim across the wrap point (the frame missing from
        // the chunk above is dropped first: too late)
        let big = vec![7i16; CAPACITY_FRAMES * 2 + 2];
        assert!(ring.push(&big, -1, &quit));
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
        assert!(ring.push(&vec![0i16; CAPACITY_FRAMES * 2], 0, &quit));
        let r2 = ring.clone();
        let t = std::thread::spawn(move || r2.push(&[1, 2], -1, &AtomicBool::new(false)));
        std::thread::sleep(Duration::from_millis(50));
        ring.close();
        assert!(!t.join().unwrap());
        quit.store(true, Ordering::Relaxed);
        assert!(!ring.push(&[1], -1, &quit));
    }

    /// A playing ring that nothing drains drops its oldest samples instead
    /// of blocking the decoder (its timeline moves past them); a ring not
    /// started yet keeps waiting.
    #[test]
    fn a_playing_ring_nothing_drains_drops_its_oldest_samples() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        let ramp: Vec<i16> = (0..CAPACITY_FRAMES * 2)
            .map(|i| (i % 1000) as i16)
            .collect();
        assert!(ring.push(&ramp, 0, &quit));
        ring.start();
        lock(&ring.state).drained_at = Instant::now()
            .checked_sub(STALL * 2)
            .expect("monotonic clock past the stall time");
        let start = Instant::now();
        assert!(ring.push(&[-1, -2], -1, &quit));
        assert!(start.elapsed() < STALL, "did not wait for an output");
        assert_eq!(ring.len(), CAPACITY_FRAMES * 2);
        assert_eq!(lock(&ring.state).head_us(), Some(micros_of(1)));
        let mut out = [0u8; 4];
        ring.pull(&mut out);
        // the first frame went
        assert_eq!(bytes_to_i16(&out), [2, 3]);

        // drained recently: it waits (until closed here)
        let r2 = ring.clone();
        assert!(ring.push(&[5, 6], -1, &quit));
        let t = std::thread::spawn(move || r2.push(&[7, 8], -1, &AtomicBool::new(false)));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!t.is_finished());
        ring.close();
        assert!(!t.join().unwrap());
    }

    fn copy(dst: &mut [u8], src: &[i16]) {
        for (d, &v) in dst.as_chunks_mut::<2>().0.iter_mut().zip(src) {
            *d = v.to_le_bytes();
        }
    }

    /// Mixed into a device chunk: a saturated add, from the first frame
    /// pushed (nothing dropped at the start: the picture waits).
    #[test]
    fn mixing_adds_the_ring_from_its_start() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        let ramp: Vec<i16> = (0..20_000).map(|i| i as i16).collect();
        assert!(ring.push(&ramp, 0, &quit));

        // not started: the chunk is left as is
        let mut out = i16_to_bytes(&[100; 8]);
        ring.mix_into(&mut out);
        assert_eq!(bytes_to_i16(&out), [100; 8]);
        assert_eq!(ring.len(), 20_000);

        ring.start();
        let mut out = i16_to_bytes(&[100, -100, 32767, -32768, 0, 0, 0, 0]);
        ring.mix_into(&mut out);
        assert_eq!(bytes_to_i16(&out), [100, -99, 32767, -32765, 4, 5, 6, 7]);
        let mut out = [0u8; 8];
        ring.mix_into(&mut out);
        assert_eq!(bytes_to_i16(&out), [8, 9, 10, 11]);
        assert_eq!(ring.len(), 20_000 - 12);
    }

    /// The clock: the picture waits once started, then gets when a PTS is
    /// heard, from the earliest chunk of the last ones (a late callback
    /// overestimates).
    #[test]
    fn the_clock_says_when_a_pts_is_heard() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        assert_eq!(ring.clock(), AudioClock::Idle);
        // the first frame's PTS is the timeline's origin
        assert!(ring.push(&vec![1i16; 48_000], 500_000, &quit));
        ring.start();
        assert!(matches!(ring.clock(), AudioClock::Starting(_)));

        let t = Instant::now() + Duration::from_secs(1);
        let chunk = 1000usize;
        let dur = Duration::from_micros(micros_of(chunk as i64) as u64);
        let mut out = vec![0u8; chunk * 4];
        ring.drain(&mut out, copy, t);
        assert_eq!(
            ring.clock(),
            AudioClock::Anchored {
                at: t,
                pts_us: 500_000
            }
        );
        // the next chunk's callback ran 5 ms late: the first one still rules
        ring.drain(&mut out, copy, t + dur + Duration::from_millis(5));
        assert_eq!(
            ring.clock(),
            AudioClock::Anchored {
                at: t,
                pts_us: 500_000
            }
        );
        // one heard 3 ms earlier than the first said
        ring.drain(&mut out, copy, t + dur * 2 - Duration::from_millis(3));
        assert_eq!(
            ring.clock(),
            AudioClock::Anchored {
                at: t + dur * 2 - Duration::from_millis(3),
                pts_us: 500_000 + micros_of(2 * chunk as i64)
            }
        );
        // paused, cleared: nothing to follow
        ring.pause();
        assert_eq!(ring.clock(), AudioClock::Idle);
        ring.start();
        ring.clear();
        assert_eq!(ring.clock(), AudioClock::Idle);
    }

    /// What the decoder did not provide in time is silence, and dropped
    /// when it comes: the timeline goes on.
    #[test]
    fn late_sound_is_dropped_not_played_late() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        assert!(ring.push(&[1, 1, 2, 2], 0, &quit));
        ring.start();
        let t = Instant::now();
        let mut out = vec![0u8; 5 * 4];
        ring.drain(&mut out, copy, t);
        assert_eq!(bytes_to_i16(&out), [1, 1, 2, 2, 0, 0, 0, 0, 0, 0]);
        // frames 2 to 4 came too late
        assert!(ring.push(&[3, 3, 4, 4, 5, 5, 6, 6, 7, 7], -1, &quit));
        let mut out = vec![0u8; 2 * 4];
        ring.drain(&mut out, copy, t);
        assert_eq!(bytes_to_i16(&out), [6, 6, 7, 7]);
        assert_eq!(lock(&ring.state).head_us(), Some(micros_of(7)));
    }

    /// Stereo frames `from..from + n` of a ramp (each frame's two samples
    /// its index modulo 1000, plus 1: never silence).
    fn ramp(from: usize, n: usize) -> Vec<i16> {
        (from..from + n)
            .flat_map(|i| [(i % 1000 + 1) as i16; 2])
            .collect()
    }

    /// A sound starting after the playback's start is heard after that
    /// much silence, and the picture follows the playback's start, as
    /// libVLC plays it (Q-3); within the tolerance, it starts at once.
    #[test]
    fn a_sound_starting_late_is_preceded_by_silence() {
        let quit = AtomicBool::new(false);
        let ring = AudioRing::new();
        assert!(ring.push_from(&ramp(1, 100), 1_000_000, Some(0), &quit));
        ring.start();
        assert_eq!(lock(&ring.state).silence, frames_in(1_000_000) as usize);
        let t = Instant::now() + Duration::from_secs(1);
        let mut out = vec![0x55u8; 100 * 4];
        ring.drain(&mut out, copy, t);
        assert!(out.iter().all(|&b| b == 0x55), "silence first");
        assert_eq!(ring.clock(), AudioClock::Anchored { at: t, pts_us: 0 });
        assert_eq!(ring.len(), 200);

        // pushed after the start
        ring.clear();
        ring.start();
        assert!(ring.push_from(&ramp(1, 10), 1_500_000, Some(1_000_000), &quit));
        assert_eq!(lock(&ring.state).silence, frames_in(500_000) as usize);

        // within the tolerance, or from the start time: no silence
        for (pts, start) in [(30_000, 0), (1_000_000, 1_000_000)] {
            ring.clear();
            assert!(ring.push_from(&ramp(1, 10), pts, Some(start), &quit));
            ring.start();
            assert_eq!(lock(&ring.state).silence, 0);
            assert_eq!(lock(&ring.state).head_us(), Some(pts));
        }
    }

    /// A later PTS keeps the timeline in sync (Q-3): a gap in the sound is
    /// played as silence, an overlap dropped, a jump past the ring's
    /// length moves the timeline; within the tolerance nothing changes.
    #[test]
    fn later_pts_keep_the_timeline_in_sync() {
        let quit = AtomicBool::new(false);
        let next = micros_of(1000);

        // within the tolerance
        let ring = AudioRing::new();
        assert!(ring.push(&ramp(0, 1000), 0, &quit));
        assert!(ring.push(&ramp(1000, 10), next + 30_000, &quit));
        assert_eq!(ring.len(), 1010 * 2);

        // a gap of 100 ms: silence, then the sound
        let ring = AudioRing::new();
        assert!(ring.push(&ramp(0, 1000), 0, &quit));
        assert!(ring.push(&ramp(1000, 10), next + 100_000, &quit));
        let gap = frames_in(100_000) as usize;
        assert_eq!(ring.len(), (1000 + gap + 10) * 2);
        ring.start();
        let mut out = vec![0u8; (1000 + gap + 1) * 4];
        ring.drain(&mut out, copy, Instant::now());
        let got = bytes_to_i16(&out);
        assert_eq!(got[999 * 2], 1000);
        assert!(got[1000 * 2..(1000 + gap) * 2].iter().all(|&v| v == 0));
        assert_eq!(got[(1000 + gap) * 2], 1, "the ramp's frame 1000");
        assert_eq!(
            lock(&ring.state).head_us(),
            Some(micros_of((1000 + gap + 1) as i64))
        );

        // an overlap of 100 ms: what was already pushed is dropped
        let ring = AudioRing::new();
        assert!(ring.push(&ramp(0, 10_000), 0, &quit));
        let overlap = frames_in(100_000) as usize;
        let later = ramp(10_000 - overlap, 2 * overlap);
        assert!(ring.push(&later, micros_of(10_000) - 100_000, &quit));
        assert_eq!(ring.len(), (10_000 + overlap) * 2);
        ring.start();
        let mut out = vec![0u8; 10_001 * 4];
        ring.drain(&mut out, copy, Instant::now());
        assert_eq!(bytes_to_i16(&out)[10_000 * 2], 1, "frame 10000");
        assert_eq!(bytes_to_i16(&out)[9_999 * 2], 1000);

        // a discontinuity: no silence, the timeline moves
        let ring = AudioRing::new();
        assert!(ring.push(&ramp(0, 1000), 0, &quit));
        assert!(ring.push(&ramp(1000, 10), 10_000_000, &quit));
        assert_eq!(ring.len(), 1010 * 2);
        let head = lock(&ring.state).head_us().unwrap();
        assert!((head - (10_000_000 - next)).abs() <= 1, "{head}");
    }

    /// After a pause the sound joins the picture: silence while it is
    /// ahead, its due part dropped while it is behind.
    #[test]
    fn a_resumed_sound_joins_the_picture() {
        let ring = AudioRing::new();
        let quit = AtomicBool::new(false);
        let ramp: Vec<i16> = (0..20_000).map(|i| i as i16).collect();
        assert!(ring.push(&ramp, 0, &quit));
        ring.start();
        let chunk = 100usize;
        let mut out = vec![0u8; chunk * 4];
        let t = Instant::now() + Duration::from_secs(1);
        ring.drain(&mut out, copy, t);
        ring.pause();

        // the picture is 50 frames behind the head (frame 100) at `t`
        let origin = t - Duration::from_micros(micros_of(50) as u64);
        ring.resume(origin);
        assert_eq!(ring.clock(), AudioClock::Idle, "the picture goes on");
        let mut out = vec![0x55u8; chunk * 4];
        ring.drain(&mut out, copy, t);
        let got = bytes_to_i16(&out);
        // (frame counts rounded through microseconds)
        let silent = got.iter().take_while(|&&v| v == 0x5555).count() / 2;
        assert!((49..=51).contains(&silent), "{silent}");
        assert_eq!(got[silent * 2], 200);
        let AudioClock::Anchored { at, pts_us } = ring.clock() else {
            panic!("anchored")
        };
        assert_eq!(at, t);
        assert!((micros_between(origin, at) - pts_us).abs() <= 23);

        // behind: what is due is dropped
        ring.pause();
        let late = t - Duration::from_millis(100);
        ring.resume(late);
        let mut out = vec![0u8; chunk * 4];
        ring.drain(&mut out, copy, t);
        let AudioClock::Anchored { at, pts_us } = ring.clock() else {
            panic!("anchored")
        };
        assert!((micros_between(late, at) - pts_us).abs() <= 23);
        assert!(bytes_to_i16(&out)[0] > 200);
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
        assert!(ring.push(&[2000; 4000], 0, &AtomicBool::new(false)));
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
        assert!(ring.push(&[2000; 48_000], 0, &quit));
        ring.start();
        let deadline = Instant::now() + crate::test_support::WAIT;
        while !lock(&WRITTEN).contains(&3000) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        release(&ring);
        sound.stop();
        crate::core::audio_manager::deinit();
        assert!(lock(&WRITTEN).contains(&3000), "the sound and the video's");
    }
}
