//! Even frame pacing with two UI pages (P1080-5, MiSTer's menu core).
//!
//! With page flips, a frame is shown from the first output frame after its
//! table is written. Frames that take between one and two refreshes (20 to
//! 30 ms at 1080p) were then shown alternately for one and two refreshes
//! (17, 33, 17, 33 ms...), while ES's animations, which are time-based,
//! advanced by the same 20 ms each frame: the motion judders. The pacer
//! holds each table until the output frame `n` refreshes after the one the
//! previous frame was shown from, `n` chosen from the recent frame times:
//! a 20-ms frame then shows steadily for two refreshes (30 fps).
//!
//! The main loop runs a frame once the previous one is published: held to
//! the same grid, it runs every `n` refreshes too, so the time ES's update
//! sees advance (the ticks between two loop iterations) equals the time
//! the frames are shown apart.
//!
//! Choosing `n` (steady, but never locked low; the last [`WINDOW`] frames'
//! own times):
//!
//! * **Up** when the [`UP_FRAMES`]th slowest frame of the window (about a
//!   third of them) needs more refreshes, or the last [`UP_RUN`] frames in
//!   a row all do: a sustained need. Isolated spikes (a one-off load, the
//!   first frame of an animation, a switch between full- and half-size
//!   frames, the two or three first frames of each step of a held
//!   carousel) are outliers that only show late.
//! * **Down** as soon as the last [`DOWN_RUN`] frames in a row fit in fewer
//!   refreshes with a 10 % margin (a frame ending right at a blank does not
//!   make it oscillate; the older frames are then forgotten), or when all
//!   but [`DOWN_SLOW`] frames of a full window fit (a heavy tail does not
//!   hold the pace). `n` can come down to 1 (no hold) in one step.
//! * **Probe**: a frame that is shown longer covers more change and takes
//!   longer, so the work measured at `n` can stay just above `n - 1`
//!   refreshes although it fits there. And slow frames that come in bursts
//!   (the first frames of each step of a held carousel) are as many in a
//!   second at any pace, but a larger share of the window at a slower one.
//!   When the typical slow frame is within [`PROBE_REACH`] % of `n - 1`
//!   refreshes, or when the frames that need more than `n - 1` are too few
//!   for the refreshes they span to raise the pace at `n - 1`, `n - 1` is
//!   tried after [`PROBE_FRAMES`] frames at `n` ([`BURST_WAIT`] times
//!   sooner for bursts, once the window is full, until a try fails); a
//!   try that goes back up
//!   within [`TRIAL_FRAMES`] frames makes that wait four times longer (up
//!   to [`PROBE_MAX`]).
//! * Frames slower than [`MAX_REFRESHES`] are published at once, as without
//!   pacing, and do not count. One of [`IDLE_REFRESHES`] or more (the
//!   program was idle in between, or loaded a new screen) starts afresh:
//!   no hold, the window emptied.

use std::time::Duration;

/// The refresh period assumed until the core's frame counter measured it
/// (60 Hz).
const DEFAULT_PERIOD: Duration = Duration::from_micros(16_683);
/// The most refreshes a frame is held for: slower frames are shown as soon
/// as they are ready.
pub(super) const MAX_REFRESHES: u32 = 4;
/// A frame this many refreshes apart from the last one follows an idle
/// program (or a new screen's load): the pacing starts afresh.
const IDLE_REFRESHES: u32 = 8;
/// The frames the choice of `n` looks back at.
const WINDOW: usize = 16;
/// `n` goes up to what the window's `UP_FRAMES`th slowest frame needs.
const UP_FRAMES: usize = 5;
/// ... or to what the last `UP_RUN` frames in a row all need (more than a
/// held carousel's step has slow frames).
const UP_RUN: usize = 4;
/// `n` comes down when the last `DOWN_RUN` frames in a row fit with the
/// margin...
const DOWN_RUN: usize = 6;
/// ... or when no more than `DOWN_SLOW` frames of a full window need more.
const DOWN_SLOW: usize = 2;
/// A frame fits in `k` refreshes with the margin when it takes at most this
/// share of them (in tenths).
const FIT_TENTHS: u32 = 9;
/// A try of `n - 1` when the window's `UP_FRAMES`th slowest frame takes at
/// most this share of `n - 1` refreshes (in percent).
const PROBE_REACH: u32 = 115;
/// Frames at `n` before the first try of `n - 1`...
const PROBE_FRAMES: u32 = 30;
/// ... four times more after each failed try, up to this.
const PROBE_MAX: u32 = 480;
/// A try for bursts of slow frames comes this many times sooner, until one
/// fails.
const BURST_WAIT: u32 = 4;
/// A try that holds this many frames succeeded.
const TRIAL_FRAMES: u32 = 16;
/// Output frames between two measurements of the refresh period.
const PERIOD_FRAMES: u32 = 120;

/// The refreshes `busy` takes (rounded up, at least one).
fn refreshes(busy: Duration, period: Duration) -> u32 {
    let p = period.as_nanos().max(1);
    u32::try_from(busy.as_nanos().div_ceil(p))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// The refreshes `busy` fits in with the margin.
fn refreshes_with_margin(busy: Duration, period: Duration) -> u32 {
    let p = (period.as_nanos() * u128::from(FIT_TENTHS)).max(1);
    u32::try_from((busy.as_nanos() * 10).div_ceil(p))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Whether the frame counter `frame` reached `target` (wrapping).
pub(super) fn reached(frame: u32, target: u32) -> bool {
    frame.wrapping_sub(target) as i32 >= 0
}

/// The pacing state of one display (see the module docs). Times are
/// monotonic durations from any fixed origin.
#[derive(Debug)]
pub(super) struct Pacer {
    /// Refreshes each frame is shown for (1: no pacing).
    n: u32,
    /// The last frames' own times (a ring: the newest at `pos - 1`, `len`
    /// of them valid).
    times: [Duration; WINDOW],
    pos: usize,
    len: usize,
    /// Frames since `n` last changed.
    since: u32,
    /// Frames at `n` before a try of `n - 1`.
    probe_every: u32,
    /// Frames into a try of `n - 1`.
    trial: Option<u32>,
    period: Duration,
    /// The output frame the last flip is shown from, and when its table
    /// was written.
    last: Option<(u32, Duration)>,
    /// The start of the current period measurement.
    sample: Option<(u32, Duration)>,
    /// The last frame's own time, until [`take_measured`](Self::take_measured)
    /// takes it (the software renderer's quality while the screen moves).
    measured: Option<Duration>,
    /// When the main loop last ended a wait for a refresh after a frame
    /// that changed nothing ([`refreshed`](Self::refreshed)), since the
    /// last frame planned.
    restart: Option<Duration>,
}

impl Default for Pacer {
    fn default() -> Self {
        Self {
            n: 1,
            times: [Duration::ZERO; WINDOW],
            pos: 0,
            len: 0,
            since: 0,
            probe_every: PROBE_FRAMES,
            trial: None,
            period: DEFAULT_PERIOD,
            last: None,
            sample: None,
            measured: None,
            restart: None,
        }
    }
}

impl Pacer {
    /// Refreshes each frame is shown for now.
    #[cfg(test)]
    pub(super) fn refreshes(&self) -> u32 {
        self.n
    }

    /// The refresh period as measured.
    #[cfg(test)]
    pub(super) fn period(&self) -> Duration {
        self.period
    }

    /// A frame is ready to be published (copied into its page) at `now`,
    /// the core's frame counter reading `frame`, after `waited` for the
    /// core to leave its page (not the frame's own time): the counter
    /// value to wait for before writing its table (the table is then used
    /// from the next output frame on), `None` to write it at once.
    pub(super) fn plan(&mut self, frame: u32, now: Duration, waited: Duration) -> Option<u32> {
        self.measure(frame, now);
        self.measured = None;
        let restart = self.restart.take();
        let (shown, at) = self.last?;
        // the frame's own time: from the last table to now, the flip's
        // wait taken out; or, when that is no more than the refreshes
        // paced, from the end of the last wait for a refresh after a frame
        // that changed nothing (the loop's frames before it are not this
        // frame's work: an animation's frames between two of its steps).
        // A frame further from the last one (a list's step after a pause)
        // is not paced, as before
        let since_table = now.saturating_sub(at).saturating_sub(waited);
        let busy = match restart {
            Some(r) if r > at && refreshes(since_table, self.period) <= MAX_REFRESHES => {
                now.saturating_sub(r).saturating_sub(waited)
            }
            _ => since_table,
        };
        let needed = refreshes(busy, self.period);
        // (a frame after an idle program measures the wait, not the work)
        self.measured = (needed < IDLE_REFRESHES).then_some(busy);
        if needed > MAX_REFRESHES {
            if needed >= IDLE_REFRESHES {
                // the program was idle: start afresh
                *self = Self {
                    period: self.period,
                    last: self.last,
                    sample: self.sample,
                    ..Self::default()
                };
            }
            // too slow to pace: shown at once, not counted
            return None;
        }
        self.times[self.pos] = busy;
        self.pos = (self.pos + 1) % WINDOW;
        self.len = (self.len + 1).min(WINDOW);
        self.since = self.since.saturating_add(1);
        let mut sorted = [Duration::ZERO; WINDOW];
        for (slot, t) in sorted.iter_mut().zip(self.recent_times()) {
            *slot = t;
        }
        let sorted = &mut sorted[..self.len];
        // slowest first
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let need = self.wanted(sorted);
        if need > self.n {
            if self.trial.take().is_some() {
                // the try of one refresh less failed
                self.probe_every = (self.probe_every * 4).min(PROBE_MAX);
            }
            self.set(need);
        } else if let Some(k) = self.lower(sorted) {
            self.trial = None;
            self.set(k);
        } else if self.probe_due(sorted) {
            // try one refresh less, judged on its own frames
            self.set(self.n - 1);
            self.len = 0;
            self.trial = Some(0);
        }
        if let Some(t) = &mut self.trial {
            *t += 1;
            if *t > TRIAL_FRAMES {
                self.trial = None;
                self.probe_every = PROBE_FRAMES;
            }
        }
        // shown from `n` frames after the last one: its table written
        // during the frame before
        (self.n > 1).then(|| shown.wrapping_add(self.n - 1))
    }

    /// The frame's table was written at `now`, the counter reading `frame`:
    /// it is shown from the next output frame.
    pub(super) fn published(&mut self, frame: u32, now: Duration) {
        self.last = Some((frame.wrapping_add(1), now));
    }

    /// The own time of the last frame [`plan`](Self::plan) measured, and
    /// the refresh period, once: `None` when no frame was measured since
    /// the last call, or the last one followed an idle program.
    pub(super) fn take_measured(&mut self) -> Option<(Duration, Duration)> {
        self.measured.take().map(|busy| (busy, self.period))
    }

    /// The main loop waited for a refresh after a frame that changed
    /// nothing, until `now`: the next frame starts there (its own time is
    /// measured from it, see [`plan`](Self::plan)).
    pub(super) fn refreshed(&mut self, now: Duration) {
        self.restart = Some(now);
    }

    /// A frame went out without a flip (page 0, the core applying no
    /// table): the next one is not paced against it.
    pub(super) fn reset(&mut self) {
        self.last = None;
        self.measured = None;
        self.restart = None;
    }

    /// The valid frame times, newest first.
    fn recent_times(&self) -> impl Iterator<Item = Duration> + '_ {
        (1..=self.len).map(|i| self.times[(self.pos + WINDOW - i) % WINDOW])
    }

    fn set(&mut self, n: u32) {
        self.n = n;
        self.since = 0;
    }

    /// The refreshes the recent frames need (at least `n`'s if they do not
    /// need more): the window's `UP_FRAMES`th slowest (in proportion while
    /// it is not full), or a run of `UP_RUN` frames that all need more.
    fn wanted(&self, sorted: &[Duration]) -> u32 {
        let mut wanted = self.n;
        // the same share of a window not full yet (a try of `n - 1`, the
        // frames after an idle program), at least `UP_RUN` frames
        let count = (self.len * UP_FRAMES).div_ceil(WINDOW).max(UP_RUN);
        if let Some(&t) = sorted.get(count - 1) {
            wanted = wanted.max(refreshes(t, self.period));
        }
        if self.len >= UP_RUN {
            let run = self
                .recent_times()
                .take(UP_RUN)
                .map(|t| refreshes(t, self.period))
                .min()
                .unwrap_or(1);
            wanted = wanted.max(run);
        }
        wanted
    }

    /// The lower `n` the recent frames allow, if any: the last `DOWN_RUN`
    /// frames all fit with the margin (the older ones then forgotten), or
    /// all but `DOWN_SLOW` frames of a full window fit.
    fn lower(&mut self, sorted: &[Duration]) -> Option<u32> {
        let mut k = self.n;
        if self.len == WINDOW {
            k = k.min(refreshes(sorted[DOWN_SLOW], self.period));
        }
        let mut run = false;
        if self.len >= DOWN_RUN {
            let slowest = self.recent_times().take(DOWN_RUN).max().unwrap_or_default();
            let fit = refreshes_with_margin(slowest, self.period);
            if fit < k {
                k = fit;
                run = true;
            }
        }
        if k >= self.n {
            return None;
        }
        if run {
            self.len = DOWN_RUN;
        }
        Some(k)
    }

    /// Whether to try `n - 1`: held long enough at `n`, and the window's
    /// `UP_FRAMES`th slowest frame within `PROBE_REACH` % of `n - 1`
    /// refreshes, or its frames that need more than `n - 1` refreshes too
    /// few for the refreshes they span to raise the pace at `n - 1`.
    fn probe_due(&self, sorted: &[Duration]) -> bool {
        let Some(&t) = sorted.get(UP_FRAMES - 1) else {
            return false;
        };
        if self.n <= 1 {
            return false;
        }
        let k = self.n - 1;
        if t.as_nanos() * 100 <= self.period.as_nanos() * u128::from(k * PROBE_REACH) {
            return self.since >= self.probe_every;
        }
        // as many slow frames a second at `k` (a burst at each step of a
        // held carousel): `WINDOW` frames span `WINDOW * k` refreshes there,
        // these `len` frames `len * n` here; tried sooner until a try
        // fails (then as the others)
        let slow = sorted
            .iter()
            .filter(|&&t| refreshes(t, self.period) > k)
            .count();
        let wait = if self.probe_every == PROBE_FRAMES {
            PROBE_FRAMES / BURST_WAIT
        } else {
            self.probe_every
        };
        self.len == WINDOW
            && self.since >= wait
            && slow * WINDOW * (k as usize) < UP_FRAMES * self.len * (self.n as usize)
    }

    /// The refresh period from the frame counter's progress.
    fn measure(&mut self, frame: u32, now: Duration) {
        match self.sample {
            Some((f0, t0)) if frame.wrapping_sub(f0) >= PERIOD_FRAMES => {
                let frames = frame.wrapping_sub(f0);
                let p = now.saturating_sub(t0) / frames;
                // 24 to 120 Hz; anything else (a counter that restarted:
                // a new core instance) keeps the last value
                if (Duration::from_micros(8_300)..=Duration::from_micros(41_700)).contains(&p) {
                    self.period = p;
                }
                self.sample = Some((frame, now));
            }
            Some((f0, _)) if frame.wrapping_sub(f0) > u32::MAX / 2 => {
                self.sample = Some((frame, now));
            }
            Some(_) => {}
            None => self.sample = Some((frame, now)),
        }
    }
}

#[cfg(test)]
mod tests;
