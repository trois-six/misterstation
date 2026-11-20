//! The pacer against a simulated core: output frames every `period`, a
//! table written during frame `f` used from frame `f + 1`, the next frame's
//! copy waiting until the previous table is used (the page flip).

use super::*;

const PERIOD: Duration = DEFAULT_PERIOD;

struct Sim {
    pacer: Pacer,
    period: Duration,
    /// Simulated time.
    t: Duration,
    /// The frame the last table is used from.
    shown: Option<u32>,
    /// The output frames each frame was shown from, and when each loop
    /// iteration (ES's update) started.
    shown_at: Vec<u32>,
    updates: Vec<Duration>,
}

impl Sim {
    fn new(period: Duration) -> Self {
        Self {
            pacer: Pacer::default(),
            period,
            t: Duration::ZERO,
            shown: None,
            shown_at: Vec::new(),
            updates: Vec::new(),
        }
    }

    fn frame(&self) -> u32 {
        (self.t.as_nanos() / self.period.as_nanos()) as u32
    }

    /// The time the counter reads `f` (a few microseconds after the blank).
    fn at(&self, f: u32) -> Duration {
        self.period * f + Duration::from_micros(5)
    }

    /// One loop iteration: update and draw for `work`, the flip's wait, the
    /// pacing's hold, the table written.
    fn run(&mut self, work: Duration) {
        self.updates.push(self.t);
        self.t += work;
        let ready = self.t;
        if let Some(s) = self.shown {
            self.t = self.t.max(self.at(s));
        }
        let waited = self.t - ready;
        if let Some(target) = self.pacer.plan(self.frame(), self.t, waited)
            && !reached(self.frame(), target)
        {
            self.t = self.at(target);
        }
        self.pacer.published(self.frame(), self.t);
        let shown = self.frame() + 1;
        self.shown = Some(shown);
        self.shown_at.push(shown);
    }

    /// Refreshes between the frames shown, from frame `from` on.
    fn intervals(&self, from: usize) -> Vec<u32> {
        self.shown_at[from..]
            .windows(2)
            .map(|w| w[1] - w[0])
            .collect()
    }
}

fn ms(v: f64) -> Duration {
    Duration::from_secs_f64(v / 1000.0)
}

/// The plan's example: 20-ms frames showed alternately for one and two
/// refreshes; paced, every frame shows for two, and ES's update runs every
/// two refreshes too (the time its animations see advance is the time the
/// frames are shown apart).
#[test]
fn twenty_ms_frames_show_steadily_every_two_refreshes() {
    let mut sim = Sim::new(PERIOD);
    for _ in 0..200 {
        sim.run(ms(20.0));
    }
    assert!(
        sim.intervals(10).iter().all(|&i| i == 2),
        "{:?}",
        sim.intervals(10)
    );
    assert_eq!(sim.pacer.refreshes(), 2);
    for w in sim.updates[10..].windows(2) {
        let d = w[1] - w[0];
        assert!(d.abs_diff(PERIOD * 2) < Duration::from_micros(10), "{d:?}");
    }
}

/// Frames around one refresh (15 and 18 ms in turn) settle on two
/// refreshes and stay there.
#[test]
fn frames_around_one_refresh_do_not_oscillate() {
    let mut sim = Sim::new(PERIOD);
    for i in 0..400 {
        sim.run(ms(if i % 2 == 0 { 15.0 } else { 18.0 }));
    }
    assert!(
        sim.intervals(10).iter().all(|&i| i == 2),
        "{:?}",
        sim.intervals(10)
    );
}

/// Fast frames are not held; one slow frame alone (over two refreshes) is
/// late, it does not change the pace.
#[test]
fn a_single_slow_frame_does_not_change_the_pace() {
    let mut sim = Sim::new(PERIOD);
    for i in 0..100 {
        sim.run(ms(if i == 50 { 40.0 } else { 10.0 }));
    }
    assert_eq!(sim.pacer.refreshes(), 1);
    let late = sim.intervals(1).iter().filter(|&&i| i != 1).count();
    assert_eq!(late, 1, "{:?}", sim.intervals(1));
}

/// Faster frames bring the pace down only after eight of them in a row.
#[test]
fn faster_frames_bring_the_pace_down_after_a_while() {
    let mut sim = Sim::new(PERIOD);
    for _ in 0..50 {
        sim.run(ms(22.0));
    }
    assert_eq!(sim.pacer.refreshes(), 2);
    for i in 0..DOWN_FRAMES {
        assert_eq!(sim.pacer.refreshes(), 2, "after {i} fast frames");
        sim.run(ms(9.0));
    }
    assert_eq!(sim.pacer.refreshes(), 1);
    // and back up when frames slow down again (two of eight)
    sim.run(ms(22.0));
    assert_eq!(sim.pacer.refreshes(), 1);
    sim.run(ms(22.0));
    assert_eq!(sim.pacer.refreshes(), 2);
}

/// The first frame after the program was idle, and frames slower than
/// the most refreshes paced, go out at once; the pace is kept.
#[test]
fn idle_and_slow_frames_are_published_at_once() {
    let mut p = Pacer::default();
    let mut t = Duration::ZERO;
    let frame = |t: Duration| (t.as_nanos() / PERIOD.as_nanos()) as u32;
    // nothing published yet
    assert_eq!(p.plan(0, t, Duration::ZERO), None);
    for _ in 0..20 {
        p.published(frame(t), t);
        t += ms(25.0);
        let _ = p.plan(frame(t), t, Duration::ZERO);
    }
    assert_eq!(p.refreshes(), 2);
    p.published(frame(t), t);
    t += Duration::from_secs(1);
    assert_eq!(p.plan(frame(t), t, Duration::ZERO), None);
    p.published(frame(t), t);
    t += ms(150.0);
    assert_eq!(p.plan(frame(t), t, Duration::ZERO), None);
    assert_eq!(p.refreshes(), 2);
    // a frame that went out without a flip: the next one is not paced
    p.reset();
    t += ms(25.0);
    assert_eq!(p.plan(frame(t), t, Duration::ZERO), None);
}

/// A 50 Hz output: the period is measured from the counter, and 30-ms
/// frames then show steadily every two refreshes (25 fps).
#[test]
fn the_refresh_period_is_measured_from_the_counter() {
    let fifty = Duration::from_millis(20);
    let mut sim = Sim::new(fifty);
    for _ in 0..300 {
        sim.run(ms(30.0));
    }
    assert!(sim.pacer.period().abs_diff(fifty) < Duration::from_micros(50));
    assert!(
        sim.intervals(150).iter().all(|&i| i == 2),
        "{:?}",
        sim.intervals(150)
    );
    // a counter that restarts (a new core instance) keeps the period
    let mut p = Pacer::default();
    p.measure(1000, Duration::ZERO);
    p.measure(5, Duration::from_millis(10));
    p.measure(
        5 + PERIOD_FRAMES,
        Duration::from_millis(10) + fifty * PERIOD_FRAMES,
    );
    assert!(p.period.abs_diff(fifty) < Duration::from_micros(50));
}

#[test]
fn counters_compare_across_the_wrap() {
    assert!(reached(5, 5));
    assert!(reached(6, 5));
    assert!(!reached(4, 5));
    assert!(reached(2, u32::MAX - 1));
    assert!(!reached(u32::MAX - 1, 2));
}
