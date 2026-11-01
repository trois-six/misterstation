//! Frame pacing of the FFmpeg player (new code, no ES equivalent: libVLC
//! paces its own output).
//!
//! The decoder thread queues converted frames tagged with their
//! presentation timestamp (PTS, microseconds from the start of the file).
//! The UI thread, once per rendered frame, shows the newest queued frame
//! whose PTS has been reached by the playback clock. The clock starts when
//! the first frame is shown (`t0 = now - pts`) and restarts at each loop,
//! like libVLC starting a new playback.
//!
//! The decoder skips the conversion of frames that are already too late to
//! be shown, so a CPU that cannot keep up (the DE10-Nano with a large
//! video) drops frames but keeps the timing, as VLC does, instead of
//! drifting behind the audio.

/// Frames later than this behind the clock are not converted.
pub const LATE_TOLERANCE_US: i64 = 40_000;
/// The decoder never drops more than this many frames in a row, so the
/// picture keeps moving when even decoding is slower than real time.
pub const MAX_CONSECUTIVE_DROPS: u32 = 4;

/// The playback clock and the choice of the frame to show.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FramePacer {
    /// Time (on the caller's monotonic microsecond clock) at which PTS 0
    /// is shown; `None` until the first frame.
    t0_us: Option<i64>,
}

impl FramePacer {
    pub const fn new() -> Self {
        Self { t0_us: None }
    }

    /// Forgets the clock: the next frame shown starts it again (loop).
    pub fn reset(&mut self) {
        self.t0_us = None;
    }

    /// Moves the clock origin `delta_us` later: the playback stood still
    /// that long (pause).
    pub fn shift(&mut self, delta_us: i64) {
        if let Some(t0) = &mut self.t0_us {
            *t0 += delta_us;
        }
    }

    /// The clock origin, once started.
    pub fn t0_us(&self) -> Option<i64> {
        self.t0_us
    }

    /// The playback position at `now_us`, once started.
    pub fn clock_us(&self, now_us: i64) -> Option<i64> {
        self.t0_us.map(|t0| now_us - t0)
    }

    /// Given the PTS of the queued frames in decoding order, returns how
    /// many of them to take off the queue at `now_us`: the last one taken
    /// is the frame to show, the others were superseded. The first frame of
    /// a playback is always due and starts the clock.
    pub fn due(&mut self, now_us: i64, pts: impl IntoIterator<Item = i64>) -> usize {
        let mut pts = pts.into_iter().peekable();
        let Some(&first) = pts.peek() else {
            return 0;
        };
        let t0 = *self.t0_us.get_or_insert(now_us - first);
        let clock = now_us - t0;
        pts.take_while(|&p| p <= clock).count()
    }

    /// Whether the decoder should drop a frame with this PTS instead of
    /// converting it, `dropped` being the number of frames it dropped in a
    /// row just before.
    pub fn is_late(t0_us: Option<i64>, now_us: i64, pts_us: i64, dropped: u32) -> bool {
        match t0_us {
            Some(t0) => dropped < MAX_CONSECUTIVE_DROPS && pts_us + LATE_TOLERANCE_US < now_us - t0,
            None => false,
        }
    }
}

/// Fills in missing timestamps: FFmpeg reports none for some frames of
/// some containers (AVI without index...). Such a frame is shown one frame
/// duration after the previous one.
#[derive(Debug, Default, Clone, Copy)]
pub struct PtsTracker {
    last_pts_us: Option<i64>,
}

impl PtsTracker {
    pub fn reset(&mut self) {
        self.last_pts_us = None;
    }

    /// `pts_us` is negative when unknown; `duration_us` is the frame
    /// duration (0 when unknown, then 40 ms is assumed).
    pub fn next(&mut self, pts_us: i64, duration_us: i64) -> i64 {
        let duration = if duration_us > 0 { duration_us } else { 40_000 };
        let pts = if pts_us >= 0 {
            pts_us
        } else {
            self.last_pts_us.map_or(0, |p| p + duration)
        };
        self.last_pts_us = Some(pts);
        pts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_frame_starts_the_clock() {
        let mut p = FramePacer::new();
        assert_eq!(p.due(5_000_000, []), 0);
        assert_eq!(p.t0_us(), None);
        // first queued frame has PTS 0.1 s: shown now, clock = 0.1 s
        assert_eq!(p.due(5_000_000, [100_000, 200_000]), 1);
        assert_eq!(p.t0_us(), Some(4_900_000));
        assert_eq!(p.clock_us(5_000_000), Some(100_000));
    }

    #[test]
    fn a_pause_shifts_the_clock() {
        let mut p = FramePacer::new();
        p.shift(1_000);
        assert_eq!(p.t0_us(), None, "nothing to shift before the start");
        assert_eq!(p.due(1_000_000, [0, 100_000]), 1);
        // paused 2 s at 1.05 s: on resume the position is still 50 ms
        p.shift(2_000_000);
        assert_eq!(p.clock_us(3_050_000), Some(50_000));
        assert_eq!(p.due(3_050_000, [100_000]), 0);
        assert_eq!(p.due(3_100_000, [100_000]), 1);
    }

    #[test]
    fn frames_are_shown_at_their_pts_and_late_ones_superseded() {
        let mut p = FramePacer::new();
        assert_eq!(p.due(0, [0, 100_000, 200_000]), 1);
        // 50 ms later: next frame (100 ms) not due yet
        assert_eq!(p.due(50_000, [100_000, 200_000]), 0);
        assert_eq!(p.due(100_000, [100_000, 200_000]), 1);
        // a long UI stall: both remaining frames are due, the newest wins
        assert_eq!(p.due(450_000, [200_000, 300_000, 500_000]), 2);
    }

    #[test]
    fn reset_restarts_the_clock_at_the_next_frame() {
        let mut p = FramePacer::new();
        assert_eq!(p.due(0, [0]), 1);
        p.reset();
        assert_eq!(p.due(9_000_000, [0, 40_000]), 1);
        assert_eq!(p.clock_us(9_040_000), Some(40_000));
    }

    #[test]
    fn lateness_drops_a_bounded_number_of_frames() {
        assert!(!FramePacer::is_late(None, 10_000_000, 0, 0));
        // clock at 1 s: a frame at 0.9 s is late, one at 0.97 s is not
        assert!(FramePacer::is_late(Some(0), 1_000_000, 900_000, 0));
        assert!(!FramePacer::is_late(Some(0), 1_000_000, 970_000, 0));
        assert!(!FramePacer::is_late(
            Some(0),
            1_000_000,
            900_000,
            MAX_CONSECUTIVE_DROPS
        ));
    }

    #[test]
    fn missing_timestamps_follow_the_previous_frame() {
        let mut t = PtsTracker::default();
        assert_eq!(t.next(-1, 0), 0);
        assert_eq!(t.next(-1, 100_000), 100_000);
        assert_eq!(t.next(500_000, 100_000), 500_000);
        assert_eq!(t.next(-1, 0), 540_000);
        t.reset();
        assert_eq!(t.next(-1, 0), 0);
    }
}
