//! The quality of the frames drawn while the screen moves (MiSTerStation,
//! not in ES; the owner's decision "Quality while the screen moves" of
//! 2026-11-29, Q1 and Q2 of a performance study, not published).
//!
//! A full-screen motion that the FPGA's pages do not take (see `page`) is
//! drawn by the software renderer, at 1080p on the DE10-Nano: 4 to 10
//! million pixel-layers a frame. Until this module the motion rule
//! (`half`) drew all of it at 960x540 (P1080-6). The renderer now steps
//! down only as far as the frames need to fit two refreshes (30 frames a
//! second at 60 Hz), one rung of this ladder at a time:
//!
//! 1. [`Rung::Native`]: the frame as a still screen draws it (ES's
//!    pixels).
//! 2. [`Rung::Nearest`] (Q2): the quads that move (a command at the same
//!    place of the list as in the frame before, with the same texture, at
//!    another position) take the nearest texel instead of `GL_LINEAR`; the
//!    others keep their filter. `GL_LINEAR` costs 16 to 40 ns a pixel on
//!    the DE10-Nano, the nearest loops 10 to 14 (measured).
//! 3. [`Rung::Axis`] (Q1): the above at half the resolution along the
//!    motion's axis only (960x1080 for a horizontal motion, 1920x540 for a
//!    vertical one), which the menu core scales 2x along that axis.
//! 4. [`Rung::Half`]: the 960x540 frames of P1080-6, as before.
//! 5. [`Rung::HalfNearest`]: the same with the moving quads on the
//!    nearest texel, as Q1 and Q2 do, for the frames the 960x540 ones do
//!    not fit either (carbon's carousel inside the Sinden border on the
//!    DE10-Nano, 2026-12-05: 26.5 ms of work at 960x540, 21 ms with the
//!    nearest texel, 20 to 30 frames a second).
//!
//! **Which rung.** From the frame times the pacing measures (the
//! surface's [`Surface::frame_time`](super::Surface::frame_time): each
//! frame's own time and the refresh period, P1080-5). The budget is two
//! refreshes with the pacing's 10 % margin. A frame's time at one rung
//! gives an estimate of the others: a fixed part ([`FIXED`], the work
//! of a frame that does not scale with its pixels) and the rest scaled by
//! the rungs' costs ([`COST`]). Both are estimates, to measure on the
//! DE10-Nano.
//!
//! * **Down** as soon as [`DOWN_RUN`] frames in a row miss the budget: to
//!   the best rung the last one's estimates fit, the 960x540 frames when
//!   none does.
//! * **Up** one rung after [`UP_FRAMES`] frames in a row whose estimate
//!   one rung up fits; a try that comes back down within [`TRIAL_FRAMES`]
//!   frames makes the next wait four times longer (up to [`UP_MAX`]), as
//!   the pacing's tries of one refresh less.
//! * **A motion starts** at the rung the last one ended at (its first
//!   frame's time is not a measure: the program waited for the key that
//!   started it), the 960x540 frames before any motion was measured, and
//!   whenever the surface measures nothing (no pacing: the frames are
//!   drawn as before).
//!
//! Still frames, and the frame that ends a motion, are always exact.
//!
//! **Free when unused**: a few counters; nothing allocated.

use std::time::Duration;

/// How a frame of a full-screen motion is drawn (see the module
/// documentation), from the best to the cheapest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) enum Rung {
    /// As a still frame (ES's pixels).
    Native,
    /// The moving quads with the nearest texel (Q2).
    Nearest,
    /// Q2 at half the resolution along the motion's axis (Q1).
    Axis,
    /// At half the size both ways (P1080-6).
    #[default]
    Half,
    /// [`Rung::Half`] with the moving quads on the nearest texel.
    HalfNearest,
}

impl Rung {
    const ALL: [Self; 5] = [
        Self::Native,
        Self::Nearest,
        Self::Axis,
        Self::Half,
        Self::HalfNearest,
    ];

    /// The rung's share of a native frame's pixel work, in percent
    /// (estimated): Q2 is the study's 62 to 75 % of the themes it measured
    /// (carbon-batocera 45 to 28 ms, Alekfull-ARTFLIX 62 to 42,
    /// art-book-next 80 to 60), Q1 half of Q2's pixels and copy plus the
    /// box filter's columns, the 960x540 frames a quarter of the pixels
    /// with the 2x2 box filter, and a fifth less with the nearest texel
    /// (measured on the DE10-Nano: carbon's carousel 26.5 to 21 ms).
    fn cost(self) -> u32 {
        COST[self as usize]
    }

    /// One rung better, if any.
    fn up(self) -> Option<Self> {
        match self {
            Self::Native => None,
            Self::Nearest => Some(Self::Native),
            Self::Axis => Some(Self::Nearest),
            Self::Half => Some(Self::Axis),
            Self::HalfNearest => Some(Self::Half),
        }
    }
}

/// [`Rung::cost`] of each rung (estimated, see there).
const COST: [u32; 5] = [100, 70, 40, 25, 20];

/// The part of a frame's time that does not scale with its pixels: ES's
/// update, the display list, its comparison, the table (the study's 3.5
/// ms per-frame constant, estimated).
const FIXED: Duration = Duration::from_micros(3_500);

/// Frames in a row over the budget that step down.
const DOWN_RUN: u32 = 2;
/// Frames in a row whose estimate one rung up fits before that rung is
/// tried...
const UP_FRAMES: u32 = 8;
/// ... four times more after each failed try, up to this.
const UP_MAX: u32 = 128;
/// A try that holds this many frames succeeded.
const TRIAL_FRAMES: u32 = 8;
/// The budget: two refreshes, of which this share (in tenths: the
/// pacing's margin).
const FIT_TENTHS: u32 = 9;

/// The rung of the motion's frames, from their times (see the module
/// documentation).
#[derive(Debug)]
pub(super) struct Ladder {
    /// The rung of the next frame of the motion.
    rung: Rung,
    /// Frames in a row over the budget.
    over: u32,
    /// Frames in a row whose estimate one rung up fits.
    fit: u32,
    /// [`fit`](Self::fit) frames a try up needs.
    wait: u32,
    /// Frames since a try up, while it is judged.
    trial: Option<u32>,
    /// Tests and benches: the rung of every motion frame.
    #[cfg(test)]
    forced: Option<Rung>,
}

impl Default for Ladder {
    fn default() -> Self {
        Self {
            rung: Rung::Half,
            over: 0,
            fit: 0,
            wait: UP_FRAMES,
            trial: None,
            #[cfg(test)]
            forced: None,
        }
    }
}

/// The budget of a frame: two refreshes of `period` with the margin.
fn budget(period: Duration) -> Duration {
    period * 2 * FIT_TENTHS / 10
}

/// The time a frame that took `busy` at `from` would take at `to`
/// (estimated: [`FIXED`] plus the rest scaled by the rungs' costs).
fn estimate(busy: Duration, from: Rung, to: Rung) -> Duration {
    let scaled = busy.saturating_sub(FIXED);
    FIXED + scaled * to.cost() / from.cost()
}

impl Ladder {
    /// The rung of the motion's next frame.
    pub(super) fn rung(&self) -> Rung {
        #[cfg(test)]
        if let Some(rung) = self.forced {
            return rung;
        }
        #[cfg(feature = "perf-stats")]
        if let Some(rung) = perf_rung() {
            return rung;
        }
        self.rung
    }

    /// A motion starts: at the rung the last one ended at (see the module
    /// documentation), its counters afresh.
    pub(super) fn start(&mut self) {
        self.over = 0;
        self.fit = 0;
        self.trial = None;
    }

    /// A frame of the motion drawn at `drawn` took `busy`, the refresh
    /// period being `period` (the pacing's measures): the rung of the next
    /// frames.
    pub(super) fn frame(&mut self, drawn: Rung, busy: Duration, period: Duration) {
        // (a frame measured at another rung than the current one: a switch
        // the counters do not judge)
        if drawn != self.rung {
            return;
        }
        let budget = budget(period);
        if busy > budget {
            self.fit = 0;
            self.over += 1;
            if self.over < DOWN_RUN {
                return;
            }
            self.over = 0;
            let best = Rung::ALL
                .into_iter()
                .filter(|&r| r > drawn)
                .find(|&r| estimate(busy, drawn, r) <= budget)
                .unwrap_or(Rung::HalfNearest);
            if self.trial.take().is_some() {
                // the try of one rung up failed
                self.wait = (self.wait * 4).min(UP_MAX);
            }
            self.rung = best.max(drawn);
            return;
        }
        self.over = 0;
        if let Some(t) = &mut self.trial {
            *t += 1;
            if *t >= TRIAL_FRAMES {
                self.trial = None;
                self.wait = UP_FRAMES;
            }
        }
        let Some(up) = drawn.up() else {
            return;
        };
        if estimate(busy, drawn, up) <= budget {
            self.fit += 1;
        } else {
            self.fit = 0;
        }
        if self.fit >= self.wait {
            self.fit = 0;
            self.rung = up;
            self.trial = Some(0);
        }
    }

    /// Tests and benches: every motion frame at `rung` (`None`: chosen
    /// from the frame times).
    #[cfg(test)]
    pub(super) fn force(&mut self, rung: Option<Rung>) {
        self.forced = rung;
    }
}

/// `perf-stats` builds: every motion frame at the rung
/// `MISTERSTATION_PERF_RUNG` names (`native`, `nearest`, `axis`, `half`,
/// `halfnearest`),
/// to measure each rung on the board; unset (or anything else): the
/// ladder chooses.
#[cfg(feature = "perf-stats")]
fn perf_rung() -> Option<Rung> {
    static RUNG: std::sync::OnceLock<Option<Rung>> = std::sync::OnceLock::new();
    *RUNG.get_or_init(
        || match std::env::var("MISTERSTATION_PERF_RUNG").as_deref() {
            Ok("native") => Some(Rung::Native),
            Ok("nearest") => Some(Rung::Nearest),
            Ok("axis") => Some(Rung::Axis),
            Ok("half") => Some(Rung::Half),
            Ok("halfnearest") => Some(Rung::HalfNearest),
            _ => None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_micros(16_667);

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// A ladder at `rung`.
    fn at(rung: Rung) -> Ladder {
        Ladder {
            rung,
            ..Ladder::default()
        }
    }

    #[test]
    fn a_motion_starts_at_half_size_until_one_was_measured() {
        let mut l = Ladder::default();
        l.start();
        assert_eq!(l.rung(), Rung::Half);
    }

    #[test]
    fn the_budget_is_two_refreshes_with_the_pacing_margin() {
        assert_eq!(budget(PERIOD), ms(30) + Duration::from_nanos(600));
        // 50 Hz: 36 ms
        assert_eq!(budget(ms(20)), ms(36));
    }

    #[test]
    fn estimates_scale_what_is_not_fixed() {
        // 3.5 ms fixed, 40 ms of pixels at native: 28 at Q2, 16 at Q1,
        // 10 at 960x540
        let native = ms(43) + Duration::from_micros(500);
        assert_eq!(
            estimate(native, Rung::Native, Rung::Nearest),
            ms(31) + Duration::from_micros(500)
        );
        assert_eq!(
            estimate(native, Rung::Native, Rung::Axis),
            ms(19) + Duration::from_micros(500)
        );
        assert_eq!(
            estimate(native, Rung::Native, Rung::Half),
            ms(13) + Duration::from_micros(500)
        );
        // a frame shorter than the fixed part
        assert_eq!(estimate(ms(2), Rung::Half, Rung::Native), FIXED);
    }

    #[test]
    fn two_frames_over_the_budget_step_down_to_the_best_fit() {
        let mut l = at(Rung::Native);
        // one slow frame is an outlier
        l.frame(Rung::Native, ms(45), PERIOD);
        assert_eq!(l.rung(), Rung::Native);
        l.frame(Rung::Native, ms(20), PERIOD);
        l.frame(Rung::Native, ms(45), PERIOD);
        assert_eq!(l.rung(), Rung::Native);
        // 45 ms native: Q2's estimate 32.5 misses 30, Q1's 20.1 fits
        l.frame(Rung::Native, ms(45), PERIOD);
        assert_eq!(l.rung(), Rung::Axis);
        // a frame of the old rung (drawn before the switch) is not judged
        l.frame(Rung::Native, ms(90), PERIOD);
        l.frame(Rung::Native, ms(90), PERIOD);
        assert_eq!(l.rung(), Rung::Axis);
        // nothing fits: 960x540 with the nearest texel
        let mut l = at(Rung::Native);
        for _ in 0..2 {
            l.frame(Rung::Native, ms(200), PERIOD);
        }
        assert_eq!(l.rung(), Rung::HalfNearest);
        // and it stays there
        for _ in 0..4 {
            l.frame(Rung::HalfNearest, ms(60), PERIOD);
        }
        assert_eq!(l.rung(), Rung::HalfNearest);
    }

    #[test]
    fn half_size_frames_over_the_budget_take_the_nearest_texel() {
        // carbon's carousel inside the Sinden border on the DE10-Nano:
        // 33 ms at 960x540 (with the copy), 27.2 estimated with the
        // nearest texel
        let mut l = at(Rung::Half);
        for _ in 0..DOWN_RUN {
            l.frame(Rung::Half, ms(33), PERIOD);
        }
        assert_eq!(l.rung(), Rung::HalfNearest);
        // 15 ms there: 18.2 at 960x540, fits; one rung up after the wait
        for _ in 0..UP_FRAMES {
            l.frame(Rung::HalfNearest, ms(15), PERIOD);
        }
        assert_eq!(l.rung(), Rung::Half);
    }

    #[test]
    fn frames_with_room_step_up_one_rung_after_a_wait() {
        let mut l = at(Rung::Half);
        // 12 ms at 960x540: 17.3 at Q1, fits
        for _ in 0..UP_FRAMES - 1 {
            l.frame(Rung::Half, ms(12), PERIOD);
        }
        assert_eq!(l.rung(), Rung::Half);
        l.frame(Rung::Half, ms(12), PERIOD);
        assert_eq!(l.rung(), Rung::Axis);
        // 17 ms at Q1: 26.9 at Q2, fits
        for _ in 0..UP_FRAMES {
            l.frame(Rung::Axis, ms(17), PERIOD);
        }
        assert_eq!(l.rung(), Rung::Nearest);
        // 27 ms at Q2: 37.1 native, does not
        for _ in 0..3 * UP_FRAMES {
            l.frame(Rung::Nearest, ms(27), PERIOD);
        }
        assert_eq!(l.rung(), Rung::Nearest);
        // a frame that does not fit one rung up restarts the count
        let mut l = at(Rung::Half);
        for k in 0..2 * UP_FRAMES {
            let busy = if k == UP_FRAMES / 2 { ms(25) } else { ms(12) };
            l.frame(Rung::Half, busy, PERIOD);
        }
        assert_eq!(l.rung(), Rung::Axis);
    }

    #[test]
    fn a_failed_try_waits_four_times_longer() {
        let mut l = at(Rung::Half);
        for _ in 0..UP_FRAMES {
            l.frame(Rung::Half, ms(12), PERIOD);
        }
        assert_eq!(l.rung(), Rung::Axis);
        // Q1 is slower than estimated: back down
        l.frame(Rung::Axis, ms(40), PERIOD);
        l.frame(Rung::Axis, ms(40), PERIOD);
        assert_eq!(l.rung(), Rung::Half);
        for _ in 0..4 * UP_FRAMES - 1 {
            l.frame(Rung::Half, ms(12), PERIOD);
        }
        assert_eq!(l.rung(), Rung::Half);
        l.frame(Rung::Half, ms(12), PERIOD);
        assert_eq!(l.rung(), Rung::Axis);
        // a try that holds resets the wait
        for _ in 0..TRIAL_FRAMES {
            l.frame(Rung::Axis, ms(25), PERIOD);
        }
        assert_eq!(l.rung(), Rung::Axis);
        assert_eq!(l.wait, UP_FRAMES);
        // the wait is bounded
        let mut l = at(Rung::Half);
        for _ in 0..10 {
            l.trial = Some(0);
            l.rung = Rung::Axis;
            l.frame(Rung::Axis, ms(100), PERIOD);
            l.frame(Rung::Axis, ms(100), PERIOD);
        }
        assert_eq!(l.wait, UP_MAX);
    }

    #[test]
    fn a_new_motion_keeps_the_rung_and_forgets_the_counters() {
        let mut l = at(Rung::Native);
        l.frame(Rung::Native, ms(45), PERIOD);
        l.start();
        // (the slow frame before is forgotten)
        l.frame(Rung::Native, ms(45), PERIOD);
        assert_eq!(l.rung(), Rung::Native);
        l.frame(Rung::Native, ms(45), PERIOD);
        assert_eq!(l.rung(), Rung::Axis);
        l.start();
        assert_eq!(l.rung(), Rung::Axis);
    }

    #[test]
    fn a_forced_rung_wins() {
        let mut l = at(Rung::Native);
        l.force(Some(Rung::Axis));
        assert_eq!(l.rung(), Rung::Axis);
        l.force(None);
        assert_eq!(l.rung(), Rung::Native);
    }
}
