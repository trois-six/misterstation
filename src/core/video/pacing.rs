//! Frame pacing of the FFmpeg player (new code, no ES equivalent: libVLC
//! paces its own output).
//!
//! The decoder thread queues converted frames tagged with their
//! presentation timestamp (PTS, microseconds from the start of the file).
//! The UI thread, once per rendered frame, shows the newest queued frame
//! whose PTS has been reached by the playback clock. The clock starts when
//! the first frame is shown (`t0 = now - pts`) and restarts at each loop,
//! like libVLC starting a new playback. With sound, the clock then follows
//! the time the sound's PTS are heard ([`FramePacer::follow`]), as VLC's
//! and ffplay's pictures follow their audio clock: the output's latency and
//! any drift between the audio hardware and the system clock are taken in.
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
/// A clock farther than this from the sound's jumps to it (the start of a
/// playback, the output catching up after an underrun); a closer one moves
/// a quarter of the way per frame, so the picture never stutters for a
/// callback's jitter.
pub const FOLLOW_JUMP_US: i64 = 100_000;

/// How early a picture shown by the decoder thread itself is taken
/// (MiSTer's video layer, [`FramePacer::due_direct`]): the table written
/// then is applied at the core's next frame start, within a refresh; half
/// of one at 60 Hz centres the picture on its time.
pub const DIRECT_LEAD_US: i64 = 8_000;

/// UI frame intervals the presentation lead is measured from (25 to 500
/// frames a second); longer gaps are the UI not drawing the video.
const FRAME_INTERVAL_US: std::ops::RangeInclusive<i64> = 2_000..=40_000;

/// The playback clock and the choice of the frame to show.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FramePacer {
    /// Time (on the caller's monotonic microsecond clock) at which PTS 0
    /// is shown; `None` until the first frame.
    t0_us: Option<i64>,
    /// When [`FramePacer::due`] was last called.
    last_due_us: Option<i64>,
    /// The UI's frame interval (a running average): a picture taken at a
    /// frame is seen about one frame later (the end of the frame's render,
    /// the next vertical blank), so pictures are taken that much early.
    frame_us: i64,
}

impl FramePacer {
    pub const fn new() -> Self {
        Self {
            t0_us: None,
            last_due_us: None,
            frame_us: 0,
        }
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

    /// Moves the clock toward `t0_us`, the origin the sound says (when PTS
    /// 0 is heard): at once when farther than [`FOLLOW_JUMP_US`], a quarter
    /// of the way otherwise. Nothing before the clock started.
    pub fn follow(&mut self, t0_us: i64) {
        if let Some(t0) = &mut self.t0_us {
            let diff = t0_us - *t0;
            if diff.abs() > FOLLOW_JUMP_US {
                *t0 = t0_us;
            } else {
                *t0 += diff / 4;
            }
        }
    }

    /// The clock origin, once started.
    pub fn t0_us(&self) -> Option<i64> {
        self.t0_us
    }

    /// How early a frame is taken (the UI's frame interval, see
    /// `frame_us`).
    #[cfg(test)]
    pub fn lead_us(&self) -> i64 {
        self.frame_us
    }

    /// The playback position at `now_us`, once started.
    pub fn clock_us(&self, now_us: i64) -> Option<i64> {
        self.t0_us.map(|t0| now_us - t0)
    }

    /// Given the PTS of the queued frames in decoding order, returns how
    /// many of them to take off the queue at `now_us`, called once per UI
    /// frame: the last one taken is the frame to show, the others were
    /// superseded. The first frame of a playback is always due and starts
    /// the clock. A frame is taken one UI frame before its time (see
    /// `frame_us`), so that it is seen at its time.
    pub fn due(&mut self, now_us: i64, pts: impl IntoIterator<Item = i64>) -> usize {
        if let Some(last) = self.last_due_us.replace(now_us) {
            let interval = now_us - last;
            if FRAME_INTERVAL_US.contains(&interval) {
                self.frame_us = if self.frame_us == 0 {
                    interval
                } else {
                    self.frame_us + (interval - self.frame_us) / 8
                };
            }
        }
        let mut pts = pts.into_iter().peekable();
        let Some(&first) = pts.peek() else {
            return 0;
        };
        let t0 = *self.t0_us.get_or_insert(now_us - first);
        let clock = now_us - t0 + self.frame_us;
        pts.take_while(|&p| p <= clock).count()
    }

    /// [`due`](Self::due) for the pictures the decoder thread shows itself
    /// (MiSTer's video layer, between the UI's frames): how many of the
    /// queued frames to take off the queue at `now_us`, those whose time
    /// comes within [`DIRECT_LEAD_US`]. None before the clock started (the
    /// UI shows the first picture of a playback, which starts it); the
    /// UI's frame interval is left alone.
    #[must_use]
    pub fn due_direct(&self, now_us: i64, pts: impl IntoIterator<Item = i64>) -> usize {
        let Some(t0) = self.t0_us else {
            return 0;
        };
        let clock = now_us - t0 + DIRECT_LEAD_US;
        pts.into_iter().take_while(|&p| p <= clock).count()
    }

    /// When the frame with this PTS is due for [`due_direct`](Self::due_direct)
    /// (`None` before the clock started).
    #[must_use]
    pub fn direct_time_us(&self, pts_us: i64) -> Option<i64> {
        self.t0_us.map(|t0| t0 + pts_us - DIRECT_LEAD_US)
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
    fn the_clock_follows_the_sound() {
        let mut p = FramePacer::new();
        p.follow(1_000);
        assert_eq!(p.t0_us(), None, "nothing to follow before the start");
        assert_eq!(p.due(1_000_000, [0, 40_000]), 1);
        // the sound of PTS 0 is heard 186 ms later: the picture waits
        p.follow(1_186_000);
        assert_eq!(p.t0_us(), Some(1_186_000));
        assert_eq!(p.due(1_200_000, [40_000]), 0);
        assert_eq!(p.due(1_226_000, [40_000]), 1);
        // a few milliseconds off: a quarter of the way per frame
        p.follow(1_190_000);
        assert_eq!(p.t0_us(), Some(1_187_000));
        p.follow(1_190_000);
        assert_eq!(p.t0_us(), Some(1_187_750));
        for _ in 0..20 {
            p.follow(1_190_000);
        }
        assert!((1_189_990..=1_190_000).contains(&p.t0_us().unwrap()));
    }

    /// At 60 frames a second a picture is taken one frame (16.7 ms) before
    /// its time: it is seen at its time.
    #[test]
    fn pictures_are_taken_a_ui_frame_early() {
        let mut p = FramePacer::new();
        assert_eq!(p.due(0, [0, 1_000_000]), 1);
        let mut now = 0;
        for _ in 0..30 {
            now += 16_667;
            assert_eq!(p.due(now, [1_000_000]), 0);
        }
        assert!((16_600..=16_700).contains(&p.frame_us), "{}", p.frame_us);
        // a new playback, its second frame at 50 ms
        p.reset();
        assert_eq!(p.due(now + 16_667, [0, 50_000]), 1);
        assert_eq!(p.due(now + 33_334, [50_000]), 0);
        assert_eq!(p.due(now + 50_001, [50_000]), 1, "16.7 ms early");
        // the UI stopped drawing the video for a while: not a frame interval
        p.due(now + 3_000_000, [100_000]);
        assert!((16_600..=16_700).contains(&p.frame_us));
    }

    /// The decoder thread shows its pictures at their time, less the
    /// direct lead, once the UI's first picture started the clock; the
    /// UI's frame interval is not touched.
    #[test]
    fn pictures_shown_directly_are_due_at_their_time() {
        let mut p = FramePacer::new();
        // nothing before the UI showed the first picture
        assert_eq!(p.due_direct(1_000_000, [0, 33_333]), 0);
        assert_eq!(p.direct_time_us(33_333), None);
        assert_eq!(p.due(1_000_000, [0, 33_333]), 1);
        let frame_us = p.frame_us;
        // the next picture is due 8 ms before its time
        assert_eq!(p.direct_time_us(33_333), Some(1_025_333));
        assert_eq!(p.due_direct(1_025_332, [33_333, 66_667]), 0);
        assert_eq!(p.due_direct(1_025_333, [33_333, 66_667]), 1);
        // late (the decoder was busy): both, the newest is shown
        assert_eq!(p.due_direct(1_060_000, [33_333, 66_667]), 2);
        assert_eq!(p.frame_us, frame_us);
        // a pause moves it like the UI's
        p.shift(500_000);
        assert_eq!(p.due_direct(1_060_000, [33_333]), 0);
        assert_eq!(p.direct_time_us(33_333), Some(1_525_333));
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
