//! The decoding thread of the FFmpeg player (new code).
//!
//! A [`Session`] is one playback of one file, shared between the UI
//! thread (the player component) and its decoder thread:
//!
//! 1. the thread opens and probes the file (libVLC's asynchronous media
//!    parsing): [`Phase::Opening`] then [`Phase::Opened`] with the video
//!    size, or [`Phase::Failed`]; a file with a video stream also gets the
//!    cues of the subtitle file beside it (libVLC's
//!    `sub-autodetect-file`, see [`Sidecar`]), read here rather than on
//!    the UI thread;
//! 2. the UI thread starts the playback ([`Session::play`]); the thread
//!    decodes, converts each picture to RGBA at the size the UI asked for
//!    and queues it, at most [`QUEUE_FRAMES`] ahead; audio goes to the
//!    player's [`AudioRing`]. With the picture queue full, the thread
//!    reads the file ahead for its sound (the video packets wait in the
//!    shim's queue) until the ring holds [`audio_out::AHEAD_FRAMES`]: the
//!    output takes the sound its latency ahead of the picture, and an
//!    interleaved file only has it that far ahead of the picture's
//!    packets;
//! 3. at the end of the file it reports [`Phase::Ended`] and waits for
//!    [`Session::restart`] (the UI thread loops like VLC's
//!    `handleLooping`) or for the stop.
//!
//! The pictures are shown on the clock of [`crate::core::video::pacing`],
//! which follows the sound as it is heard ([`AudioRing::clock`]): the
//! first picture of a playback waits for its sound (at most
//! [`AUDIO_WAIT`]), then the clock follows the sound's.
//!
//! Picture buffers are recycled through a free list: once the queue is
//! full, nothing is allocated any more (only a size change reallocates).
//!
//! On MiSTer with MiSTerStation's menu core, a session the player gave the
//! FPGA compositor's video layer ([`Session::set_fpga`]) copies each
//! picture's 4:2:0 planes into one of the compositor's buffers instead
//! (scaled down first only when they do not fit one), and queues that
//! buffer ([`FpgaPicture`]); a picture finding no free buffer within
//! [`SLOT_WAIT`] is converted to RGBA as usual.
//! Stopping never blocks the UI thread: it raises a flag and the thread
//! releases everything itself; [`deinit`] joins the threads at exit.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::audio_out::{self, AudioClock, AudioRing};
use super::ffmpeg_sys::{self, Decoded, Media, VideoInfo, Yuv420Layout};
use super::pacing::{FramePacer, PtsTracker};
use super::subtitles::{self, Cue, Sidecar};
use crate::app::mister::compositor::{Compositor, PictureInfo, PlaneLayout, Slot};
use crate::core::renderer::effects::PictureEffects;

/// Converted pictures queued ahead of the display.
pub const QUEUE_FRAMES: usize = 3;
/// libavcodec threads per video: the UI thread needs the other core of the
/// DE10-Nano.
const DECODE_THREADS: i32 = 2;
/// Resampled audio chunk, in stereo frames.
const AUDIO_CHUNK_FRAMES: usize = 4096;
/// How long the first picture of a playback waits for its sound to be
/// mixed (the output's first chunk); an output that takes longer plays
/// late, the picture goes on meanwhile.
const AUDIO_WAIT: Duration = Duration::from_millis(500);

/// How long a picture for the FPGA compositor waits for a free buffer (the
/// core frees one at each of its frames once a newer picture shows).
const SLOT_WAIT: Duration = Duration::from_millis(200);

/// Scaler and loop-filter choices: on the Cortex-A9 the fastest scaler and
/// skipping H.264's deblocking filter (as low-end VLC builds do) keep
/// 320x240 snaps in real time; elsewhere the defaults.
#[cfg(target_arch = "arm")]
const SWS_FLAGS: i32 = ffmpeg_sys::SWS_FAST_BILINEAR;
#[cfg(not(target_arch = "arm"))]
const SWS_FLAGS: i32 = ffmpeg_sys::SWS_BILINEAR;
const SKIP_LOOP_FILTER: bool = cfg!(target_arch = "arm");

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Perf-stats builds: the pictures' way from the decoder to the screen,
/// counted over all sessions and logged about once a second while a video
/// plays (`perf-video` lines of the log): pictures decoded, dropped late
/// by the decoder, converted to RGBA, copied into the FPGA compositor's
/// buffers, shown by the UI's frames (`taken`) or by the decoder thread
/// itself (`direct`), superseded (due together with a newer one), the
/// UI's calls finding the queue empty, the decoder thread's time decoding,
/// converting or copying, and waiting, and how late the pictures were
/// shown (the playback clock less their PTS, at the time they were taken).
#[cfg(feature = "perf-stats")]
pub(crate) mod stats {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::time::Instant;

    pub static DECODED: AtomicI64 = AtomicI64::new(0);
    pub static LATE: AtomicI64 = AtomicI64::new(0);
    pub static CONVERTED: AtomicI64 = AtomicI64::new(0);
    pub static FPGA: AtomicI64 = AtomicI64::new(0);
    pub static TAKEN: AtomicI64 = AtomicI64::new(0);
    pub static DIRECT: AtomicI64 = AtomicI64::new(0);
    pub static SUPERSEDED: AtomicI64 = AtomicI64::new(0);
    pub static CALLS: AtomicI64 = AtomicI64::new(0);
    pub static EMPTY: AtomicI64 = AtomicI64::new(0);
    pub static DECODE_US: AtomicI64 = AtomicI64::new(0);
    pub static CONVERT_US: AtomicI64 = AtomicI64::new(0);
    /// The decoder thread's own CPU time decoding and converting (without
    /// its waits for a core).
    pub static DECODE_CPU_US: AtomicI64 = AtomicI64::new(0);
    pub static CONVERT_CPU_US: AtomicI64 = AtomicI64::new(0);
    /// The UI thread's copies of pictures into the texture.
    pub static COPY_US: AtomicI64 = AtomicI64::new(0);
    pub static WAIT_US: AtomicI64 = AtomicI64::new(0);
    pub static LAG_US: AtomicI64 = AtomicI64::new(0);
    pub static LAG_MAX_US: AtomicI64 = AtomicI64::new(i64::MIN);
    static LAST_REPORT_US: AtomicI64 = AtomicI64::new(0);

    pub fn add(c: &AtomicI64, v: i64) {
        c.fetch_add(v, Ordering::Relaxed);
    }

    /// A picture shown (`counter`: [`TAKEN`] or [`DIRECT`]), `lag_us`
    /// after its time.
    pub fn shown(counter: &AtomicI64, lag_us: i64) {
        add(counter, 1);
        add(&LAG_US, lag_us);
        LAG_MAX_US.fetch_max(lag_us, Ordering::Relaxed);
    }

    fn take(c: &AtomicI64) -> i64 {
        c.swap(0, Ordering::Relaxed)
    }

    /// Logs and resets the counters once a second has passed since the
    /// last line (any thread).
    pub fn report() {
        static EPOCH: OnceLock<Instant> = OnceLock::new();
        let now = i64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_micros())
            .unwrap_or(i64::MAX);
        let last = LAST_REPORT_US.load(Ordering::Relaxed);
        if now - last < 1_000_000
            || LAST_REPORT_US
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
        let (taken, direct) = (take(&TAKEN), take(&DIRECT));
        let lag_max = LAG_MAX_US.swap(i64::MIN, Ordering::Relaxed);
        let r = &crate::core::perf_stats::raster::take;
        use crate::core::perf_stats::raster as pr;
        log::info!(
            "perf-video: ms {} decoded {} late {} converted {} fpga {} taken {} direct {} \
             superseded {} calls {} empty {} decode_ms {} convert_ms {} wait_ms {} \
             lag_avg_ms {:.1} lag_max_ms {:.1} decode_cpu_ms {} convert_cpu_ms {} copy_ms {} \
             core_frames {} core_ms {} upload_wait_ms {} upload_ms {} upload_kb {} area_kpx {} \
             changed_kpx {} unknown {} partial {}",
            (now - last) / 1000,
            take(&DECODED),
            take(&LATE),
            take(&CONVERTED),
            take(&FPGA),
            taken,
            direct,
            take(&SUPERSEDED),
            take(&CALLS),
            take(&EMPTY),
            take(&DECODE_US) / 1000,
            take(&CONVERT_US) / 1000,
            take(&WAIT_US) / 1000,
            take(&LAG_US) as f64 / 1000.0 / (taken + direct).max(1) as f64,
            if lag_max == i64::MIN {
                0.0
            } else {
                lag_max as f64 / 1000.0
            },
            take(&DECODE_CPU_US) / 1000,
            take(&CONVERT_CPU_US) / 1000,
            take(&COPY_US) / 1000,
            r(&pr::FRAMES),
            r(&pr::BUSY_US) / 1000,
            r(&pr::UPLOAD_WAIT_US) / 1000,
            r(&pr::UPLOAD_WRITE_US) / 1000,
            r(&pr::UPLOAD_BYTES) / 1024,
            r(&pr::AREA_PX) / 1000,
            r(&pr::CHANGED_PX) / 1000,
            r(&pr::UNKNOWN),
            r(&pr::PARTIAL),
        );
    }
}

/// While a picture shown by the decoder thread itself waits for its
/// sound to start, how often the thread looks again.
const DIRECT_RETRY_US: i64 = 10_000;

/// What [`Session::direct_step`] found.
enum Direct {
    /// Nothing to show now, nor a time to look again: the UI's frames show
    /// the pictures, or none is queued.
    Idle,
    /// The next picture is due then (the session's microsecond clock).
    At(i64),
    /// The picture to show now (the older due ones were dropped).
    Show(Frame),
}

/// Where a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Opening,
    Opened(VideoInfo),
    /// No video stream could be opened.
    Failed,
    Playing,
    /// End of the file reached (`libvlc_Ended`).
    Ended,
    /// Decoding failed mid-way (`libvlc_Error`: not looped).
    Error,
}

/// A picture in a buffer of MiSTer's FPGA compositor (freed when dropped
/// unless shown).
pub struct FpgaPicture {
    pub slot: Slot,
    pub info: PictureInfo,
}

impl std::fmt::Debug for FpgaPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FpgaPicture")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// The FPGA compositor's video layer, given to a session by its player.
#[derive(Clone)]
pub struct FpgaTarget {
    pub comp: Arc<Compositor>,
    pub owner: u64,
}

/// A converted picture.
#[derive(Debug)]
pub struct Frame {
    pub pts_us: i64,
    pub width: u32,
    pub height: u32,
    /// RGBA bytes, `width * height` words of them; native-endian
    /// `0xAARRGGBB` texels with `argb` (which the UI thread may swap into
    /// its texture instead of copying them, the texture's previous texels
    /// coming back here: `renderer::swap_texture_argb`).
    pub data: Vec<u32>,
    /// Every texel is opaque (`argb` without effects: the converter writes
    /// an opaque alpha); false when unknown.
    pub opaque: bool,
    /// `data` holds the renderer's texels (`0xAARRGGBB`, uploaded without
    /// reordering their bytes): every picture without effects or with
    /// effects on the alpha alone (the rounded corners); the others work
    /// on RGBA bytes.
    pub argb: bool,
    /// The picture is in the FPGA compositor's buffer instead (`data` is
    /// empty).
    pub fpga: Option<FpgaPicture>,
}

struct Play {
    ring: Option<Arc<AudioRing>>,
}

struct State {
    phase: Phase,
    play: Option<Play>,
    /// Pending loop restart; `false` drops the audio.
    restart: Option<bool>,
    out_size: (u32, u32),
    /// Where each playback starts (Batocera's `:start-time` of its
    /// playlists): what comes before is decoded, not shown nor heard.
    start_us: i64,
    /// Batocera's `saturation` / `roundCorners`, applied to each picture
    /// after its conversion (on this thread).
    effects: Option<PictureEffects>,
    ready: VecDeque<Frame>,
    free: Vec<Vec<u32>>,
    pacer: FramePacer,
    /// When the playback was paused (Batocera's `pauseVideo`): the clock
    /// stands still until [`Session::resume`].
    paused_at: Option<i64>,
    /// The playback's sound, whose clock the pictures follow.
    audio: Option<Arc<AudioRing>>,
    /// The cues of the subtitle file beside the media, read before
    /// [`Phase::Opened`] ([`Session::open_with`]).
    sidecar_cues: Vec<Cue>,
    /// The FPGA compositor the pictures go to (MiSTer).
    fpga: Option<FpgaTarget>,
    /// The thread shows the compositor's pictures itself, at their time
    /// ([`Session::set_direct`]).
    direct: bool,
}

/// One playback of one file.
pub struct Session {
    state: Mutex<State>,
    cond: Condvar,
    quit: AtomicBool,
    epoch: Instant,
    /// Tests: the decoder thread's returns from its waits for commands.
    #[cfg(test)]
    wakeups: std::sync::atomic::AtomicUsize,
}

/// The decoder threads not joined yet, each with its session (to stop a
/// session still playing at exit).
static THREADS: Mutex<Vec<(JoinHandle<()>, std::sync::Weak<Session>)>> = Mutex::new(Vec::new());

impl Session {
    /// Starts opening `path` on a new decoder thread.
    #[cfg(test)]
    pub fn open(path: &str) -> Arc<Session> {
        Self::open_with(path, Sidecar::Off)
    }

    /// [`open`](Self::open), the thread also reading the cues of the
    /// subtitle file `sidecar` finds beside a media with a video stream
    /// ([`sidecar_cues`](Self::sidecar_cues)).
    pub fn open_with(path: &str, sidecar: Sidecar) -> Arc<Session> {
        let session = Arc::new(Session {
            state: Mutex::new(State {
                phase: Phase::Opening,
                play: None,
                restart: None,
                out_size: (0, 0),
                start_us: 0,
                effects: None,
                ready: VecDeque::with_capacity(QUEUE_FRAMES + 1),
                free: Vec::with_capacity(QUEUE_FRAMES + 2),
                pacer: FramePacer::new(),
                paused_at: None,
                audio: None,
                sidecar_cues: Vec::new(),
                fpga: None,
                direct: false,
            }),
            cond: Condvar::new(),
            quit: AtomicBool::new(false),
            epoch: Instant::now(),
            #[cfg(test)]
            wakeups: std::sync::atomic::AtomicUsize::new(0),
        });
        let s = session.clone();
        let path = path.to_owned();
        let spawned = std::thread::Builder::new()
            .name("video-decoder".into())
            .spawn(move || run(&s, &path, sidecar));
        let mut threads = lock(&THREADS);
        // reap the threads of finished sessions
        let mut i = 0;
        while i < threads.len() {
            if threads[i].0.is_finished() {
                let _ = threads.swap_remove(i).0.join();
            } else {
                i += 1;
            }
        }
        match spawned {
            Ok(handle) => threads.push((handle, Arc::downgrade(&session))),
            Err(e) => {
                log::error!("Video: unable to start the decoder thread: {e}");
                lock(&session.state).phase = Phase::Failed;
            }
        }
        session
    }

    pub fn phase(&self) -> Phase {
        lock(&self.state).phase
    }

    /// Takes the cues of the subtitle file beside the media (empty before
    /// [`Phase::Opened`], or when none was found).
    pub fn take_sidecar_cues(&self) -> Vec<Cue> {
        std::mem::take(&mut lock(&self.state).sidecar_cues)
    }

    /// Starts decoding, converting pictures to `width`x`height`; audio
    /// goes to `ring` when given.
    pub fn play(&self, width: u32, height: u32, ring: Option<Arc<AudioRing>>) {
        let mut s = lock(&self.state);
        s.out_size = (width.max(1), height.max(1));
        s.audio.clone_from(&ring);
        s.play = Some(Play { ring });
        s.phase = Phase::Playing;
        self.cond.notify_all();
    }

    /// Starts each playback (and each loop) `start_us` microseconds into
    /// the file: the pictures and sounds before are decoded and dropped
    /// (libVLC's `:start-time`, which decodes from the key frame before
    /// it too). Set before [`play`](Self::play).
    pub fn set_start_us(&self, start_us: i64) {
        lock(&self.state).start_us = start_us.max(0);
    }

    /// Changes the size pictures are converted to (from the next one).
    pub fn set_output_size(&self, width: u32, height: u32) {
        lock(&self.state).out_size = (width.max(1), height.max(1));
    }

    /// The size pictures are converted to.
    pub fn output_size(&self) -> (u32, u32) {
        lock(&self.state).out_size
    }

    /// Sets the effects applied to the pictures converted from now on.
    pub fn set_effects(&self, effects: Option<PictureEffects>) {
        lock(&self.state).effects = effects;
    }

    /// The effects applied to the pictures.
    pub fn effects(&self) -> Option<PictureEffects> {
        lock(&self.state).effects
    }

    /// Sends the next pictures to the FPGA compositor's video layer
    /// (`None`: converted to RGBA again).
    pub fn set_fpga(&self, target: Option<FpgaTarget>) {
        lock(&self.state).fpga = target;
        self.cond.notify_all();
    }

    /// MiSTer: whether this thread shows the pictures in the FPGA
    /// compositor's buffers itself, each at its time
    /// ([`Compositor::present`]), instead of the UI taking them at its
    /// frames ([`show_due_frame`](Self::show_due_frame)). The player turns
    /// it on while the layer shows the video through the key of the last
    /// rendered frame and nothing else of the video changes the frame
    /// (`needs_frame`): the UI's frames, held on several refreshes by
    /// slow frames elsewhere on the screen, then no longer set the
    /// picture rate. The thread turns it off when a picture cannot be
    /// shown so (the last table does not show the video): the UI's next
    /// frame places it.
    pub fn set_direct(&self, direct: bool) {
        let mut s = lock(&self.state);
        if s.direct != direct {
            s.direct = direct;
            self.cond.notify_all();
        }
    }

    /// Drops the sound (its output could not be opened again): the clock
    /// is the pictures' own, and the thread decodes no more sound.
    pub fn drop_audio(&self) {
        lock(&self.state).audio = None;
        self.cond.notify_all();
    }

    /// Plays the file again from the start (loop); `keep_audio == false`
    /// drops the sound. The pictures still queued are not shown any more
    /// ([`show_due_frame`](Self::show_due_frame)).
    pub fn restart(&self, keep_audio: bool) {
        let mut s = lock(&self.state);
        if !keep_audio {
            s.audio = None;
        }
        s.restart = Some(keep_audio);
        s.phase = Phase::Playing;
        self.cond.notify_all();
    }

    /// Pauses the playback: the clock stops; the thread fills its queue
    /// and waits.
    pub fn pause(&self) {
        let now = self.now_us();
        let mut s = lock(&self.state);
        if s.paused_at.is_none() {
            s.paused_at = Some(now);
        }
    }

    /// Resumes a paused playback where it stopped.
    pub fn resume(&self) {
        let now = self.now_us();
        let mut s = lock(&self.state);
        if let Some(at) = s.paused_at.take() {
            s.pacer.shift(now - at);
        }
        self.cond.notify_all();
    }

    /// Stops the thread; it releases the file and the decoders itself.
    pub fn stop(&self) {
        self.quit.store(true, Ordering::Relaxed);
        let _g = lock(&self.state);
        self.cond.notify_all();
    }

    fn now_us(&self) -> i64 {
        self.epoch.elapsed().as_micros() as i64
    }

    /// Takes the picture to show now, if a new one is due: `show` gets it
    /// (and may take its FPGA buffer), and its buffer goes back to the
    /// decoder. Returns whether a picture was shown (the first one starts
    /// the playback clock).
    pub fn show_due_frame(&self, show: impl FnOnce(&mut Frame)) -> bool {
        let frame = {
            let mut s = lock(&self.state);
            // Quality fix: a restart the thread has not taken yet left the
            // previous loop's pictures queued, due on the previous loop's
            // clock: one shown made the player start the sound
            // (`ring.start`), which the thread's restart then stopped
            // (`AudioRing::clear`): the loop played without sound, and the
            // ring, never started again, held the decoder once full. None
            // is due until the thread dropped them.
            if s.restart.is_some() {
                return false;
            }
            let now = self.now_us();
            let s = &mut *s;
            if !self.sync_clock(s) {
                return false;
            }
            // MiSTer: the decoder thread shows the compositor's pictures
            // itself (the first one of a playback, which starts the clock,
            // is the UI's)
            if s.direct
                && s.pacer.t0_us().is_some()
                && s.ready.front().is_some_and(|f| f.fpga.is_some())
            {
                return false;
            }
            let n = s.pacer.due(now, s.ready.iter().map(|f| f.pts_us));
            #[cfg(feature = "perf-stats")]
            {
                stats::add(&stats::CALLS, 1);
                if s.ready.is_empty() {
                    stats::add(&stats::EMPTY, 1);
                }
                if let (Some(f), Some(clock)) = (
                    n.checked_sub(1).and_then(|i| s.ready.get(i)),
                    s.pacer.clock_us(now),
                ) {
                    stats::shown(&stats::TAKEN, clock - f.pts_us);
                    stats::add(&stats::SUPERSEDED, n as i64 - 1);
                }
                stats::report();
            }
            if n == 0 {
                return false;
            }
            for _ in 1..n {
                if let Some(f) = s.ready.pop_front() {
                    s.free.push(f.data);
                }
            }
            s.ready.pop_front()
        };
        let Some(mut frame) = frame else {
            return false;
        };
        show(&mut frame);
        let mut s = lock(&self.state);
        s.free.push(frame.data);
        self.cond.notify_all();
        true
    }

    /// Moves the playback clock to the sound's, when it has one; false
    /// while the first picture waits for its sound.
    fn sync_clock(&self, s: &mut State) -> bool {
        if s.paused_at.is_some() {
            return true;
        }
        let Some(ring) = &s.audio else {
            return true;
        };
        match ring.clock() {
            // the clock follows the sound
            AudioClock::Anchored { at, pts_us } => {
                let t0 = audio_out::micros_between(self.epoch, at) - pts_us;
                s.pacer.follow(t0);
                true
            }
            // the first picture waits for its sound
            AudioClock::Starting(since) => {
                s.pacer.t0_us().is_none() || since.elapsed() >= AUDIO_WAIT
            }
            AudioClock::Idle => true,
        }
    }

    /// MiSTer, [`set_direct`](Self::set_direct): the picture this thread
    /// shows now, or when to look again.
    fn direct_step(&self, s: &mut State) -> Direct {
        if !s.direct || s.fpga.is_none() || s.paused_at.is_some() || s.restart.is_some() {
            return Direct::Idle;
        }
        let now = self.now_us();
        if !self.sync_clock(s) {
            return Direct::At(now + DIRECT_RETRY_US);
        }
        let n = s.pacer.due_direct(now, s.ready.iter().map(|f| f.pts_us));
        if n == 0 {
            // the next picture's time, when it is the compositor's
            return match s.ready.front() {
                Some(f) if f.fpga.is_some() => s
                    .pacer
                    .direct_time_us(f.pts_us)
                    .map_or(Direct::Idle, Direct::At),
                _ => Direct::Idle,
            };
        }
        // (a picture converted to RGBA is the UI's)
        if s.ready.get(n - 1).is_none_or(|f| f.fpga.is_none()) {
            return Direct::Idle;
        }
        for _ in 1..n {
            if let Some(f) = s.ready.pop_front() {
                #[cfg(feature = "perf-stats")]
                stats::add(&stats::SUPERSEDED, 1);
                s.free.push(f.data);
            }
        }
        s.ready.pop_front().map_or(Direct::Idle, Direct::Show)
    }

    /// When the playback clock shows PTS 0, once the first picture was
    /// shown (the origin a resumed sound aligns to).
    pub fn clock_origin(&self) -> Option<Instant> {
        let t0 = lock(&self.state).pacer.t0_us()?;
        let d = Duration::from_micros(t0.unsigned_abs());
        if t0 >= 0 {
            self.epoch.checked_add(d)
        } else {
            self.epoch.checked_sub(d)
        }
    }

    /// The playback position, once the first picture was shown.
    pub fn clock_us(&self) -> Option<i64> {
        let s = lock(&self.state);
        // paused: the position it stopped at
        let now = s.paused_at.unwrap_or_else(|| self.now_us());
        s.pacer.clock_us(now)
    }

    /// Waits until the session leaves [`Phase::Opening`] (tests).
    #[cfg(test)]
    pub fn wait_opened(&self, timeout: Duration) -> Phase {
        let deadline = Instant::now() + timeout;
        let mut s = lock(&self.state);
        while s.phase == Phase::Opening && Instant::now() < deadline {
            s = self
                .cond
                .wait_timeout(s, Duration::from_millis(10))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        s.phase
    }

    /// The decoder thread's returns from its waits for commands (tests).
    #[cfg(test)]
    pub fn wakeups(&self) -> usize {
        self.wakeups.load(Ordering::Relaxed)
    }

    /// Number of queued pictures (tests).
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        lock(&self.state).ready.len()
    }
}

/// The decoder thread.
fn run(s: &Session, path: &str, sidecar: Sidecar) {
    let Some(mut media) = Media::open(path, DECODE_THREADS, SKIP_LOOP_FILTER, SWS_FLAGS) else {
        lock(&s.state).phase = Phase::Failed;
        s.cond.notify_all();
        return;
    };
    {
        let info = media.info();
        // only a video that will play: libVLC reads its subtitles when the
        // input starts
        let cues = if info.width > 0 && info.height > 0 && !s.quit.load(Ordering::Relaxed) {
            subtitles::sidecar_cues(std::path::Path::new(path), sidecar)
        } else {
            Vec::new()
        };
        let mut st = lock(&s.state);
        st.sidecar_cues = cues;
        st.phase = Phase::Opened(info);
        s.cond.notify_all();
    }

    // Wait for the playback to start (or the stop)
    let play = {
        let mut st = lock(&s.state);
        loop {
            if s.quit.load(Ordering::Relaxed) {
                return;
            }
            if let Some(p) = st.play.take() {
                break p;
            }
            // (`play` and `stop` notify: nothing to poll through the
            // theme's start delay)
            st = s.cond.wait(st).unwrap_or_else(PoisonError::into_inner);
            #[cfg(test)]
            s.wakeups.fetch_add(1, Ordering::Relaxed);
        }
    };
    let mut ring = play.ring;
    if ring.is_some() && !media.enable_audio(audio_out::RATE) {
        ring = None;
    }
    // (perf-stats builds: `MISTERSTATION_PERF_OFF=video-two-pass` scales
    // and converts in libswscale's one pass, the board's comparison)
    #[cfg(feature = "perf-stats")]
    media.set_one_pass(crate::core::perf_stats::off("video-two-pass"));

    let mut audio = vec![0i16; AUDIO_CHUNK_FRAMES * 2];
    // the planes scaled for the FPGA compositor (allocated at the first
    // picture that needs it)
    let mut yuv = Vec::new();
    let mut pts = PtsTracker::default();
    let mut dropped = 0u32;
    // reading ahead for the sound found nothing more to read
    let mut blocked = false;

    while !s.quit.load(Ordering::Relaxed) {
        // Commands, and room in the queue (or in the sound's ring)
        #[cfg(feature = "perf-stats")]
        let waited = Instant::now();
        let (out_size, effects, start_us, want_video, fpga) = {
            let mut st = lock(&s.state);
            loop {
                if s.quit.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(keep_audio) = st.restart.take() {
                    media.rewind();
                    while let Some(f) = st.ready.pop_front() {
                        st.free.push(f.data);
                    }
                    st.pacer.reset();
                    pts.reset();
                    dropped = 0;
                    blocked = false;
                    if !keep_audio {
                        ring = None;
                    }
                    if let Some(r) = &ring {
                        r.clear();
                    }
                }
                // the sound dropped by the player (`drop_audio`)
                if st.audio.is_none() {
                    ring = None;
                }
                // MiSTer: the compositor's pictures shown at their time
                let mut wake = None;
                match s.direct_step(&mut st) {
                    Direct::Show(mut frame) => {
                        let target = st.fpga.clone();
                        drop(st);
                        if let (Some(t), Some(p)) = (target, frame.fpga.take()) {
                            let info = p.info;
                            if let Err(slot) = t.comp.present(t.owner, p.slot, info) {
                                frame.fpga = Some(FpgaPicture { slot, info });
                            }
                        }
                        st = lock(&s.state);
                        if frame.fpga.is_some() {
                            // not shown: the UI's frames take it
                            st.direct = false;
                            st.ready.push_front(frame);
                        } else {
                            #[cfg(feature = "perf-stats")]
                            if let Some(clock) = st.pacer.clock_us(s.now_us()) {
                                stats::shown(&stats::DIRECT, clock - frame.pts_us);
                                stats::report();
                            }
                            st.free.push(frame.data);
                        }
                        continue;
                    }
                    Direct::At(us) => wake = Some(us),
                    Direct::Idle => {}
                }
                let ended = matches!(st.phase, Phase::Ended | Phase::Error);
                if !ended && st.ready.len() < QUEUE_FRAMES {
                    blocked = false;
                    break (st.out_size, st.effects, st.start_us, true, st.fpga.clone());
                }
                // the pictures are queued: the sound ahead of them
                let sound_wanted = ring
                    .as_ref()
                    .is_some_and(|r| r.len() < audio_out::AHEAD_FRAMES * 2);
                if !ended && !blocked && sound_wanted {
                    break (st.out_size, st.effects, st.start_us, false, None);
                }
                // The sound's reader does not signal this condition: while
                // it plays, the ring is looked at again every 50 ms. Every
                // other change notifies (a command, a picture taken), so a
                // paused (the ring paused too), ended or silent playback,
                // or one waiting for room for its pictures, sleeps until
                // one.
                let polling = ring.is_some() && !ended && !blocked && st.paused_at.is_none();
                // (and the next picture shown here, at its time)
                let timeout = [
                    polling.then_some(Duration::from_millis(50)),
                    wake.map(|us| Duration::from_micros((us - s.now_us()).max(0).unsigned_abs())),
                ]
                .into_iter()
                .flatten()
                .min();
                st = match timeout {
                    Some(t) => {
                        s.cond
                            .wait_timeout(st, t)
                            .unwrap_or_else(PoisonError::into_inner)
                            .0
                    }
                    None => s.cond.wait(st).unwrap_or_else(PoisonError::into_inner),
                };
                #[cfg(test)]
                s.wakeups.fetch_add(1, Ordering::Relaxed);
            }
        };

        #[cfg(feature = "perf-stats")]
        let (decode_start, decode_cpu) = {
            stats::add(&stats::WAIT_US, waited.elapsed().as_micros() as i64);
            (Instant::now(), crate::core::perf_stats::thread_cpu_us())
        };
        let decoded = media.next(want_video);
        #[cfg(feature = "perf-stats")]
        if matches!(decoded, Decoded::Video { .. }) {
            stats::add(&stats::DECODE_US, decode_start.elapsed().as_micros() as i64);
            stats::add(
                &stats::DECODE_CPU_US,
                (crate::core::perf_stats::thread_cpu_us() - decode_cpu) as i64,
            );
        }
        match decoded {
            Decoded::Video {
                pts_us,
                duration_us,
            } => {
                let pts_us = pts.next(pts_us, duration_us);
                #[cfg(feature = "perf-stats")]
                stats::add(&stats::DECODED, 1);
                // before the start time: decoded only (the clock starts at
                // the first picture shown)
                if pts_us < start_us {
                    continue;
                }
                let mut buf = {
                    let mut st = lock(&s.state);
                    // nothing is late while the clock stands still
                    let t0 = st.pacer.t0_us().filter(|_| st.paused_at.is_none());
                    if FramePacer::is_late(t0, s.now_us(), pts_us, dropped) {
                        #[cfg(feature = "perf-stats")]
                        stats::add(&stats::LATE, 1);
                        dropped += 1;
                        continue;
                    }
                    st.free.pop().unwrap_or_default()
                };
                dropped = 0;
                // MiSTer: the planes into the FPGA compositor's buffer
                #[cfg(feature = "perf-stats")]
                let (convert_start, convert_cpu) =
                    (Instant::now(), crate::core::perf_stats::thread_cpu_us());
                if let Some(t) = &fpga {
                    if let Some(p) = fpga_picture(&mut media, t, &mut yuv, s) {
                        #[cfg(feature = "perf-stats")]
                        {
                            stats::add(&stats::FPGA, 1);
                            stats::add(
                                &stats::CONVERT_US,
                                convert_start.elapsed().as_micros() as i64,
                            );
                        }
                        let mut st = lock(&s.state);
                        st.free.push(buf);
                        st.ready.push_back(Frame {
                            pts_us,
                            width: p.info.layout.width,
                            height: p.info.layout.height,
                            data: Vec::new(),
                            argb: true,
                            opaque: true,
                            fpga: Some(p),
                        });
                        continue;
                    }
                    if s.quit.load(Ordering::Relaxed) {
                        return;
                    }
                }
                let (w, h) = out_size;
                // only grows: no allocation once the buffers exist (a size
                // whose bytes don't fit is not converted)
                let len = super::rgba_bytes(w, h);
                buf.resize(len.unwrap_or(0) / 4, 0);
                // the renderer's own texels, which the UI thread copies
                // without reordering their bytes, unless an effect works
                // on RGBA bytes (the rounded corners change the alpha
                // byte alone, which either layout has)
                let argb = effects.is_none_or(|fx| fx.alpha_only());
                let ok = len.is_some() && media.convert(&mut buf, w, h, argb);
                let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut buf);
                match effects {
                    Some(fx) if ok && argb => fx.apply_alpha(bytes, w as usize, h as usize),
                    Some(fx) if ok => fx.apply(bytes, w as usize, h as usize),
                    _ => {}
                }
                #[cfg(feature = "perf-stats")]
                {
                    stats::add(&stats::CONVERTED, 1);
                    stats::add(
                        &stats::CONVERT_US,
                        convert_start.elapsed().as_micros() as i64,
                    );
                    stats::add(
                        &stats::CONVERT_CPU_US,
                        (crate::core::perf_stats::thread_cpu_us() - convert_cpu) as i64,
                    );
                }
                let mut st = lock(&s.state);
                if ok {
                    st.ready.push_back(Frame {
                        pts_us,
                        width: w,
                        height: h,
                        data: buf,
                        argb,
                        opaque: effects.is_none(),
                        fpga: None,
                    });
                } else {
                    st.free.push(buf);
                }
            }
            Decoded::Audio { pts_us } => {
                // (a sound without a time plays)
                if let Some(r) = &ring
                    && (pts_us < 0 || pts_us >= start_us)
                {
                    let mut fresh = true;
                    // the frame's PTS is its first chunk's (it starts the
                    // ring's timeline, then keeps it in sync)
                    let mut chunk_pts = pts_us;
                    loop {
                        let n = media.audio(&mut audio, fresh);
                        fresh = false;
                        if n > 0 {
                            let pts = std::mem::replace(&mut chunk_pts, -1);
                            if !r.push_from(&audio[..n * 2], pts, Some(start_us), &s.quit) {
                                break;
                            }
                        }
                        if n < AUDIO_CHUNK_FRAMES {
                            break;
                        }
                    }
                }
            }
            Decoded::Eof => {
                lock(&s.state).phase = Phase::Ended;
            }
            Decoded::Blocked => blocked = true,
            Decoded::Error(e) => {
                log::error!("Video: decoding {path} failed ({e})");
                lock(&s.state).phase = Phase::Error;
            }
        }
    }
}

/// MiSTer: copies the decoded picture's planes into a buffer of the FPGA
/// compositor: as they are when they fit one and the core can shrink them
/// to where they are drawn, else scaled down
/// ([`Compositor::picture_size`]) through `scratch`. `None` when no
/// buffer freed in time, no size of the picture fits one, the layer went
/// to software, the session stops, or the copy failed: the picture is then
/// converted to RGBA as usual.
fn fpga_picture(
    media: &mut Media,
    t: &FpgaTarget,
    scratch: &mut Vec<u8>,
    s: &Session,
) -> Option<FpgaPicture> {
    let slot = wait_for_slot(t, s)?;
    let size = match media.yuv420() {
        Some(y) if t.comp.picture_size(t.owner, y.width, y.height) == Some((y.width, y.height)) => {
            let layout = PlaneLayout::new(y.width, y.height);
            for (i, &(plane, stride)) in y.planes.iter().enumerate() {
                if !slot.write_plane(&layout, i, plane, stride) {
                    return None;
                }
            }
            return Some(FpgaPicture {
                slot,
                info: PictureInfo {
                    layout,
                    full_range: y.full_range,
                },
            });
        }
        Some(y) => (y.width, y.height),
        None => {
            let info = media.info();
            (info.width.max(1) as u32, info.height.max(1) as u32)
        }
    };
    let (w, h) = t.comp.picture_size(t.owner, size.0, size.1)?;
    let layout = PlaneLayout::new(w, h);
    let planes = Yuv420Layout {
        width: w,
        height: h,
        stride_y: layout.stride_y as usize,
        stride_c: layout.stride_c as usize,
    };
    if !media.convert_yuv420(scratch, planes) {
        return None;
    }
    let (luma, chroma) = planes.plane_bytes()?;
    let parts = [
        (&scratch[..luma], planes.stride_y),
        (&scratch[luma..luma + chroma], planes.stride_c),
        (&scratch[luma + chroma..luma + 2 * chroma], planes.stride_c),
    ];
    for (i, (plane, stride)) in parts.into_iter().enumerate() {
        if !slot.write_plane(&layout, i, plane, stride) {
            return None;
        }
    }
    // libswscale wrote limited range
    Some(FpgaPicture {
        slot,
        info: PictureInfo {
            layout,
            full_range: false,
        },
    })
}

/// A free buffer of the compositor, waiting up to [`SLOT_WAIT`] (the core
/// frees one per frame) while the session plays into it.
fn wait_for_slot(t: &FpgaTarget, s: &Session) -> Option<Slot> {
    let deadline = Instant::now() + SLOT_WAIT;
    loop {
        if let Some(slot) = t.comp.acquire_slot(t.owner) {
            return Some(slot);
        }
        let st = lock(&s.state);
        let ours = st.fpga.as_ref().is_some_and(|f| f.owner == t.owner);
        if !ours || s.quit.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return None;
        }
        let _ = s.cond.wait_timeout(st, Duration::from_millis(4));
    }
}

/// Waits for the decoder threads of stopped sessions (at exit, like
/// `VideoVlcComponent::deinit` joins its cleanup thread).
///
/// A session still playing is stopped first: its thread would otherwise
/// wait for the frames nobody takes any more and the join would never end
/// (quitting with a video on screen hung).
pub fn deinit() {
    let threads = std::mem::take(&mut *lock(&THREADS));
    stop_and_join(threads);
}

/// Stops the sessions still alive, then joins their threads.
fn stop_and_join(threads: Vec<(JoinHandle<()>, std::sync::Weak<Session>)>) {
    for (_, session) in &threads {
        if let Some(session) = session.upgrade() {
            session.stop();
        }
    }
    for (t, _) in threads {
        let _ = t.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        format!("{}/tests/fixtures/video/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn rgba_at(f: &Frame, x: u32, y: u32) -> [u8; 4] {
        let data: &[u8] = bytemuck::cast_slice(&f.data);
        let i = ((y * f.width + x) * 4) as usize;
        let b = [data[i], data[i + 1], data[i + 2], data[i + 3]];
        if f.argb {
            let [a, r, g, b] = u32::from_ne_bytes(b).to_be_bytes();
            [r, g, b, a]
        } else {
            b
        }
    }

    #[test]
    fn convert_refuses_sizes_whose_bytes_overflow() {
        let path = fixture("red_blue_64x48.mp4");
        let mut media = Media::open(&path, 1, SKIP_LOOP_FILTER, SWS_FLAGS).expect("open");
        while !matches!(media.next(true), Decoded::Video { .. }) {}
        let mut dst = Vec::new();
        // 65536 x 65536 x 4 is 0 in 32-bit arithmetic: never "large enough"
        assert!(!media.convert(&mut dst, 65536, 65536, false));
        assert!(!media.convert(&mut dst, u32::MAX, 1, false));
        dst.resize(32 * 24 * 4, 0);
        assert!(media.convert(&mut dst, 32, 24, false));
    }

    /// A picture scaled to another size goes in two passes (the planes
    /// scaled, then converted): the colors of libswscale's one pass, at
    /// most a few levels apart (its rounding of the planes), at any size,
    /// to either texel layout.
    #[test]
    fn a_scaled_picture_converts_in_two_passes_to_the_one_pass_colors() {
        let path = fixture("red_blue_64x48.mp4");
        let mut media = Media::open(&path, 1, SKIP_LOOP_FILTER, SWS_FLAGS).expect("open");
        while !matches!(media.next(true), Decoded::Video { .. }) {}
        for (w, h) in [(37, 23), (64, 48), (100, 75), (16, 16)] {
            for argb in [false, true] {
                let mut two = vec![0u8; w * h * 4];
                let mut one = two.clone();
                media.set_one_pass(false);
                assert!(media.convert(&mut two, w as u32, h as u32, argb));
                media.set_one_pass(true);
                assert!(media.convert(&mut one, w as u32, h as u32, argb));
                let worst = two.iter().zip(&one).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(worst <= Some(6), "{w}x{h} argb {argb}: {worst:?}");
            }
        }
    }

    /// A video whose only effect is rounded corners is converted to the
    /// renderer's texels (no reordering on the UI thread), its corners'
    /// alpha cut as the RGBA path cuts it.
    #[test]
    fn rounded_corners_alone_keep_the_renderers_texels() {
        let s = Session::open(&fixture("red_blue_64x48.mp4"));
        assert!(matches!(
            s.wait_opened(crate::test_support::WAIT),
            Phase::Opened(_)
        ));
        let fx = PictureEffects {
            saturation: 1.0,
            corner: crate::core::math::Vec2::new(0.25, 0.25),
            tint: crate::core::renderer::effects::ImageTint::None,
            crop: crate::core::math::Vec2::ZERO,
            pixelate: crate::core::math::Vec2::ZERO,
        };
        s.set_effects(Some(fx));
        s.play(32, 24, None);
        let deadline = Instant::now() + crate::test_support::WAIT;
        let mut seen = None;
        while seen.is_none() && Instant::now() < deadline {
            s.show_due_frame(|f| {
                seen = Some((f.argb, rgba_at(f, 0, 0), rgba_at(f, 16, 12)));
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        let (argb, corner, middle) = seen.expect("no frame");
        assert!(argb);
        assert_eq!(corner[3], 0);
        assert!(middle[0] > 200 && middle[3] == 255, "{middle:?}");
        s.stop();
    }

    #[test]
    fn missing_file_fails() {
        let s = Session::open("/nonexistent/file.mp4");
        assert_eq!(s.wait_opened(crate::test_support::WAIT), Phase::Failed);
    }

    #[test]
    fn a_session_still_playing_is_stopped_at_exit() {
        // a playing session whose frames nobody takes: its thread waits for
        // a free frame; joining it must not hang
        let s = Session::open(&fixture("red_blue_64x48.mp4"));
        let Phase::Opened(_) = s.wait_opened(crate::test_support::WAIT) else {
            panic!("not opened: {:?}", s.phase());
        };
        s.play(32, 24, None);
        std::thread::sleep(Duration::from_millis(200));
        let mine: Vec<_> = {
            let mut threads = lock(&THREADS);
            let i = threads
                .iter()
                .position(|(_, w)| w.upgrade().is_some_and(|w| Arc::ptr_eq(&w, &s)))
                .expect("its thread");
            vec![threads.swap_remove(i)]
        };
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            stop_and_join(mine);
            let _ = done_tx.send(());
        });
        assert!(
            done_rx.recv_timeout(Duration::from_secs(30)).is_ok(),
            "the decoder thread was not stopped"
        );
    }

    #[test]
    fn decodes_scales_paces_and_loops() {
        let s = Session::open(&fixture("red_blue_64x48.mp4"));
        let Phase::Opened(info) = s.wait_opened(crate::test_support::WAIT) else {
            panic!("not opened: {:?}", s.phase());
        };
        assert_eq!((info.width, info.height, info.has_audio), (64, 48, 1));
        assert!((1_900_000..=2_100_000).contains(&info.duration_us));

        // decode at half size, no audio
        s.play(32, 24, None);
        let deadline = Instant::now() + crate::test_support::WAIT;
        let mut first: Option<[u8; 4]> = None;
        while first.is_none() && Instant::now() < deadline {
            s.show_due_frame(|f| {
                assert_eq!((f.width, f.height, f.data.len()), (32, 24, 32 * 24));
                assert_eq!(f.pts_us, 0);
                first = Some(rgba_at(f, 16, 12));
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        let px = first.expect("no first frame");
        assert!(px[0] > 200 && px[2] < 60 && px[3] == 255, "not red: {px:?}");

        // the queue is bounded
        std::thread::sleep(Duration::from_millis(100));
        assert!(s.queued() <= QUEUE_FRAMES);

        // the second half is blue, shown about one second in
        let mut blue_at = None;
        let mut last_pts = 0;
        while blue_at.is_none() && Instant::now() < deadline {
            s.show_due_frame(|f| {
                assert!(f.pts_us > last_pts);
                last_pts = f.pts_us;
                let px = rgba_at(f, 16, 12);
                if px[2] > 200 && px[0] < 60 {
                    blue_at = Some(f.pts_us);
                }
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        let blue_at = blue_at.expect("no blue frame");
        assert_eq!(blue_at, 1_000_000);
        // taken at most one UI frame early (the pacer's lead, measured
        // from this loop's 5 ms sleeps, longer on a loaded machine), so
        // that it is seen at its time: the sleep since does not always
        // make up for it
        let clock = s.clock_us().unwrap();
        let lead = lock(&s.state).pacer.lead_us();
        assert!(lead <= 40_000, "lead: {lead}");
        assert!(
            clock + lead >= 1_000_000,
            "shown early: {clock} (lead {lead})"
        );

        // runs to the end, then waits for a restart
        while s.phase() != Phase::Ended && Instant::now() < deadline {
            s.show_due_frame(|_| {});
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(s.phase(), Phase::Ended);
        s.restart(false);
        let mut restarted = false;
        while !restarted && Instant::now() < deadline {
            restarted = s.show_due_frame(|f| assert_eq!(f.pts_us, 0));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(restarted);
        assert!(s.clock_us().unwrap() < 500_000);

        // a size change applies to the next pictures
        s.set_output_size(64, 48);
        let mut big = false;
        while !big && Instant::now() < deadline {
            s.show_due_frame(|f| big = f.width == 64);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(big);
        s.stop();
    }

    #[test]
    fn a_start_time_skips_the_beginning_of_each_playback() {
        let s = Session::open(&fixture("red_blue_64x48.mp4"));
        assert!(matches!(
            s.wait_opened(crate::test_support::WAIT),
            Phase::Opened(_)
        ));
        // Batocera's playlists start 0.7 s in; here 1 s: the blue half
        s.set_start_us(1_000_000);
        let ring = AudioRing::new();
        ring.start();
        s.play(16, 12, Some(ring.clone()));
        // (a safety net: each pass waits for the decoder, not for a time)
        let deadline = Instant::now() + crate::test_support::WAIT;
        for pass in 0..2 {
            let mut first = None;
            while first.is_none() && Instant::now() < deadline {
                s.show_due_frame(|f| first = Some((f.pts_us, rgba_at(f, 8, 6))));
                std::thread::sleep(Duration::from_millis(5));
            }
            let (pts, px) = first.expect("no first frame");
            assert_eq!(pts, 1_000_000, "pass {pass}");
            assert!(px[2] > 200 && px[0] < 60, "not blue: {px:?}");
            // the clock starts there
            assert!(s.clock_us().unwrap() >= 1_000_000);
            while s.phase() != Phase::Ended && Instant::now() < deadline {
                s.show_due_frame(|_| {});
                let mut buf = vec![0u8; 4096];
                let n = ring.len().min(buf.len() / 2);
                ring.pull(&mut buf[..n * 2]);
                std::thread::sleep(Duration::from_millis(5));
            }
            // looped: from the start time again (the pictures of this loop
            // still queued are not shown any more)
            s.restart(true);
        }
        s.stop();
    }

    #[test]
    fn audio_reaches_the_ring() {
        let s = Session::open(&fixture("red_blue_64x48.mp4"));
        assert!(matches!(
            s.wait_opened(crate::test_support::WAIT),
            Phase::Opened(_)
        ));
        let ring = AudioRing::new();
        ring.start();
        s.play(16, 12, Some(ring.clone()));
        let deadline = Instant::now() + crate::test_support::WAIT;
        let mut pulled = 0;
        let mut buf = vec![0u8; 4096];
        while s.phase() != Phase::Ended && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            // keep the picture queue moving, and play the sound
            s.show_due_frame(|_| {});
            let n = ring.len().min(buf.len() / 2);
            ring.pull(&mut buf[..n * 2]);
            pulled += n;
        }
        assert_eq!(s.phase(), Phase::Ended);
        // 2 s of 22.05 kHz mono resampled to the output's rate, stereo
        let samples = pulled + ring.len();
        let expected = 4 * audio_out::RATE as usize;
        assert!(
            (expected * 94 / 100..=expected * 104 / 100).contains(&samples),
            "{samples} samples"
        );
        s.stop();
    }

    /// With its picture queue full, the decoder reads the file ahead for
    /// the sound: the output takes it its latency ahead of the picture.
    #[test]
    fn the_sound_is_read_ahead_of_the_pictures() {
        let s = Session::open(&fixture("red_blue_64x48.mp4"));
        assert!(matches!(
            s.wait_opened(crate::test_support::WAIT),
            Phase::Opened(_)
        ));
        let ring = AudioRing::new();
        s.play(16, 12, Some(ring.clone()));
        let deadline = Instant::now() + crate::test_support::WAIT;
        while (s.queued() < QUEUE_FRAMES || ring.len() < audio_out::AHEAD_FRAMES * 2)
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        // no picture taken: three queued, half a second of sound
        assert_eq!(s.queued(), QUEUE_FRAMES);
        assert!(ring.len() >= audio_out::AHEAD_FRAMES * 2, "{}", ring.len());
        // and no more than that much ahead
        std::thread::sleep(Duration::from_millis(100));
        assert!(ring.len() < audio_out::AHEAD_FRAMES * 2 + 2 * 8192);
        assert_eq!(s.queued(), QUEUE_FRAMES);
        s.stop();
    }

    #[test]
    fn mpeg4_avi() {
        let s = Session::open(&fixture("green_64x48.avi"));
        let Phase::Opened(info) = s.wait_opened(crate::test_support::WAIT) else {
            panic!("not opened");
        };
        assert_eq!((info.width, info.height, info.has_audio), (64, 48, 0));
        s.play(64, 48, None);
        let deadline = Instant::now() + crate::test_support::WAIT;
        let mut px = None;
        while px.is_none() && Instant::now() < deadline {
            s.show_due_frame(|f| px = Some(rgba_at(f, 32, 24)));
            std::thread::sleep(Duration::from_millis(5));
        }
        let px = px.expect("no frame");
        assert!(px[1] > 100 && px[0] < 60 && px[2] < 60, "not green: {px:?}");
        s.stop();
    }

    /// Decode and conversion cost per picture of the clip in
    /// `MS_VIDEO_BENCH` (single-threaded decoding, with this target's
    /// scaler and loop-filter settings):
    /// Fills the stack below the caller with words reading as FFmpeg's
    /// `AV_CHANNEL_ORDER_CUSTOM` (2): an uninitialized `AVChannelLayout`
    /// there is a custom layout whose map pointer is garbage.
    #[inline(never)]
    fn poison_stack() {
        let words = [2u32; 8192];
        std::hint::black_box(&words);
    }

    /// The shim's input layout is zeroed before `av_channel_layout_copy`,
    /// which uninits (frees the map of) its destination first: on the
    /// DE10-Nano the stack's garbage crashed the decoder thread in `free`
    /// (SIGSEGV) when a video with sound opened.
    #[test]
    fn enabling_the_sound_over_a_dirty_stack() {
        let path = fixture("red_blue_64x48.mp4");
        for _ in 0..4 {
            let mut media = Media::open(&path, 1, SKIP_LOOP_FILTER, SWS_FLAGS).expect("open");
            assert_ne!(media.info().has_audio, 0);
            poison_stack();
            assert!(media.enable_audio(audio_out::RATE));
        }
    }

    /// `MS_VIDEO_BENCH=clip.mp4 cargo test --release --features ffmpeg
    /// bench_decode -- --ignored --nocapture`: the decode, the sound, and
    /// the conversion of each picture to the sizes `MS_VIDEO_BENCH_SIZES`
    /// lists (`WxH` RGBA bytes, `WxHa` the renderer's `0xAARRGGBB`
    /// texels, either followed by `1` for libswscale's one pass; the
    /// video's size and half of it by default). A video without sound is
    /// timed without it.
    #[test]
    #[ignore]
    fn bench_decode() {
        let Ok(path) = std::env::var("MS_VIDEO_BENCH") else {
            return;
        };
        let mut media = Media::open(&path, 1, SKIP_LOOP_FILTER, SWS_FLAGS).expect("open");
        let info = media.info();
        let (w, h) = (info.width as u32, info.height as u32);
        if info.has_audio != 0 {
            assert!(media.enable_audio(audio_out::RATE));
        }
        let sizes: Vec<(u32, u32, bool, bool)> = match std::env::var("MS_VIDEO_BENCH_SIZES") {
            Ok(list) => list
                .split(',')
                .filter_map(|s| {
                    let one = s.ends_with('1');
                    let s = s.trim_end_matches('1');
                    let argb = s.ends_with('a');
                    let (sw, sh) = s.trim_end_matches('a').split_once('x')?;
                    Some((sw.parse().ok()?, sh.parse().ok()?, argb, one))
                })
                .collect(),
            Err(_) => vec![(w, h, false, false), (w / 2, h / 2, false, false)],
        };
        let mut bufs: Vec<Vec<u8>> = sizes
            .iter()
            .map(|&(w, h, _, _)| vec![0u8; (w * h * 4) as usize])
            .collect();
        let mut audio = vec![0i16; AUDIO_CHUNK_FRAMES * 2];
        let (mut frames, mut decode, mut audio_t) = (0u32, Duration::ZERO, Duration::ZERO);
        let mut convert = vec![Duration::ZERO; sizes.len()];
        loop {
            let t = Instant::now();
            let d = media.next(true);
            let dt = t.elapsed();
            match d {
                Decoded::Video { .. } => {
                    decode += dt;
                    frames += 1;
                    for (i, &(w, h, argb, one)) in sizes.iter().enumerate() {
                        media.set_one_pass(one);
                        let t = Instant::now();
                        assert!(media.convert(&mut bufs[i], w, h, argb));
                        convert[i] += t.elapsed();
                    }
                }
                Decoded::Audio { .. } => {
                    let t = Instant::now();
                    media.audio(&mut audio, true);
                    audio_t += dt + t.elapsed();
                }
                _ => break,
            }
        }
        let per = |d: Duration| d.as_secs_f64() * 1000.0 / f64::from(frames);
        let converts: Vec<String> = sizes
            .iter()
            .zip(&convert)
            .map(|(&(w, h, argb, one), &d)| {
                let kind = if argb { "ARGB" } else { "RGBA" };
                let pass = if one { " one pass" } else { "" };
                format!("{kind} {w}x{h}{pass} {:.3} ms", per(d))
            })
            .collect();
        eprintln!(
            "{path}: {w}x{h}, {frames} pictures, per picture: decode {:.3} ms, {}, audio {:.3} ms",
            per(decode),
            converts.join(", "),
            per(audio_t)
        );
    }
}
