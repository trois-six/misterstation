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
//! Hysteresis: `n` goes up as soon as a quarter of the recent frames need
//! more (one slow frame alone is just late), and down only after
//! [`DOWN_FRAMES`] frames in a row fit in one refresh less with a margin.
//! Frames slower than [`MAX_REFRESHES`] (and the first frame after the
//! program was idle) are published at once, as without pacing.

use std::time::Duration;

/// The refresh period assumed until the core's frame counter measured it
/// (60 Hz).
const DEFAULT_PERIOD: Duration = Duration::from_micros(16_683);
/// The most refreshes a frame is held for: slower frames are shown as soon
/// as they are ready.
pub(super) const MAX_REFRESHES: u32 = 4;
/// The frames the choice of `n` looks back at.
const WINDOW: usize = 8;
/// Frames in a row that fit in one refresh less before `n` goes down.
const DOWN_FRAMES: u32 = 8;
/// A frame fits in `k` refreshes when it takes at most this share of them
/// (in tenths): a frame ending right at a blank keeps its `n`.
const FIT_TENTHS: u32 = 9;
/// Output frames between two measurements of the refresh period.
const PERIOD_FRAMES: u32 = 120;

/// The refreshes `busy` takes (rounded up, at least one).
fn refreshes(busy: Duration, period: Duration) -> u32 {
    let p = period.as_nanos().max(1);
    u32::try_from(busy.as_nanos().div_ceil(p))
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
    /// The refreshes the last frames needed (a ring; one each at first).
    needs: [u32; WINDOW],
    pos: usize,
    /// Frames in a row that fit in `n - 1` refreshes.
    below: u32,
    period: Duration,
    /// The output frame the last flip is shown from, and when its table
    /// was written.
    last: Option<(u32, Duration)>,
    /// The start of the current period measurement.
    sample: Option<(u32, Duration)>,
}

impl Default for Pacer {
    fn default() -> Self {
        Self {
            n: 1,
            needs: [1; WINDOW],
            pos: 0,
            below: 0,
            period: DEFAULT_PERIOD,
            last: None,
            sample: None,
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
        let (shown, at) = self.last?;
        // the frame's own time: from the last table to now, the flip's
        // wait taken out
        let busy = now.saturating_sub(at).saturating_sub(waited);
        let needed = refreshes(busy, self.period);
        if needed > MAX_REFRESHES {
            // the program was idle, or the frame is too slow to pace
            self.below = 0;
            return None;
        }
        self.needs[self.pos] = needed;
        self.pos = (self.pos + 1) % WINDOW;
        let mut sorted = self.needs;
        sorted.sort_unstable();
        // up when a quarter of the recent frames (two of eight) need more
        let wanted = sorted[WINDOW * 3 / 4];
        if wanted > self.n {
            self.n = wanted;
            self.below = 0;
        } else if self.n > 1
            && busy.as_nanos() * 10
                <= self.period.as_nanos() * u128::from((self.n - 1) * FIT_TENTHS)
        {
            self.below += 1;
            if self.below >= DOWN_FRAMES {
                self.n -= 1;
                self.below = 0;
            }
        } else {
            self.below = 0;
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

    /// A frame went out without a flip (page 0, the core applying no
    /// table): the next one is not paced against it.
    pub(super) fn reset(&mut self) {
        self.last = None;
        self.below = 0;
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
