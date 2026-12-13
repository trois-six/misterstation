//! The pacer against a simulated core: output frames every `period`, a
//! table written during frame `f` used from frame `f + 1`, the next frame's
//! copy waiting until the previous table is used (the page flip).
//!
//! The traces of the board measurements (2026-11-21) are replayed against
//! the pacer and against the rule it replaced ([`Legacy`]: up as soon as
//! two of the last eight frames need more, down after eight frames in a
//! row fit in one refresh less with a 10 % margin), and their frame rates
//! and steadiness compared.

use super::*;

const PERIOD: Duration = DEFAULT_PERIOD;

/// What the simulation drives: the pacer, or the rule it replaced.
trait Pace {
    fn plan(&mut self, frame: u32, now: Duration, waited: Duration) -> Option<u32>;
    fn published(&mut self, frame: u32, now: Duration);
}

impl Pace for Pacer {
    fn plan(&mut self, frame: u32, now: Duration, waited: Duration) -> Option<u32> {
        Pacer::plan(self, frame, now, waited)
    }
    fn published(&mut self, frame: u32, now: Duration) {
        Pacer::published(self, frame, now);
    }
}

/// The previous rule (P1080-5 as first measured on the board), the
/// reference the new one is compared with.
struct Legacy {
    n: u32,
    needs: [u32; 8],
    pos: usize,
    below: u32,
    last: Option<(u32, Duration)>,
}

impl Default for Legacy {
    fn default() -> Self {
        Self {
            n: 1,
            needs: [1; 8],
            pos: 0,
            below: 0,
            last: None,
        }
    }
}

impl Pace for Legacy {
    fn plan(&mut self, _frame: u32, now: Duration, waited: Duration) -> Option<u32> {
        let (shown, at) = self.last?;
        let busy = now.saturating_sub(at).saturating_sub(waited);
        let needed = refreshes(busy, PERIOD);
        if needed > MAX_REFRESHES {
            self.below = 0;
            return None;
        }
        self.needs[self.pos] = needed;
        self.pos = (self.pos + 1) % 8;
        let mut sorted = self.needs;
        sorted.sort_unstable();
        let need = sorted[6];
        if need > self.n {
            self.n = need;
            self.below = 0;
        } else if self.n > 1
            && busy.as_nanos() * 10 <= PERIOD.as_nanos() * u128::from((self.n - 1) * 9)
        {
            self.below += 1;
            if self.below >= 8 {
                self.n -= 1;
                self.below = 0;
            }
        } else {
            self.below = 0;
        }
        (self.n > 1).then(|| shown.wrapping_add(self.n - 1))
    }
    fn published(&mut self, frame: u32, now: Duration) {
        self.last = Some((frame.wrapping_add(1), now));
    }
}

struct Sim<P: Pace> {
    pacer: P,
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

impl<P: Pace + Default> Sim<P> {
    fn new(period: Duration) -> Self {
        Self {
            pacer: P::default(),
            period,
            t: Duration::ZERO,
            shown: None,
            shown_at: Vec::new(),
            updates: Vec::new(),
        }
    }
}

impl<P: Pace> Sim<P> {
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
        self.run_with(|_| work);
    }

    /// One loop iteration whose work depends on the time ES's update sees
    /// advance (the change the frame covers).
    fn run_with(&mut self, work: impl FnOnce(Duration) -> Duration) {
        let dt = self
            .updates
            .last()
            .map_or(self.period, |&u| self.t.saturating_sub(u));
        self.updates.push(self.t);
        self.t += work(dt);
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

    /// Nothing presented for `d` (a still screen).
    fn idle(&mut self, d: Duration) {
        self.t += d;
    }

    /// Refreshes between the frames shown, from frame `from` on.
    fn intervals(&self, from: usize) -> Vec<u32> {
        self.shown_at[from..]
            .windows(2)
            .map(|w| w[1] - w[0])
            .collect()
    }

    /// Frames per second and steadiness (the share of frames shown as long
    /// as the one before) from frame `from` on.
    fn rate(&self, from: usize) -> Rate {
        let iv = self.intervals(from);
        let refreshes: u32 = iv.iter().sum();
        let same = iv.windows(2).filter(|w| w[0] == w[1]).count();
        let count = |n: usize| f64::from(u32::try_from(n).unwrap());
        Rate {
            fps: count(iv.len()) / (self.period * refreshes).as_secs_f64(),
            steady: count(same) / count(iv.len() - 1),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Rate {
    fps: f64,
    steady: f64,
}

fn ms(v: f64) -> Duration {
    Duration::from_secs_f64(v / 1000.0)
}

/// A reproducible frame-time generator (xorshift64).
struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        f64::from(u32::try_from(self.0 >> 32).unwrap()) / 4_294_967_296.0
    }
    fn ms(&mut self, lo: f64, hi: f64) -> Duration {
        ms(lo + (hi - lo) * self.unit())
    }
    /// carbon-2021's half-size carousel frames: 40 ms median, a quarter
    /// above 45 ms, an eighth above 50 ms (four refreshes).
    fn carbon(&mut self) -> Duration {
        match self.unit() {
            u if u < 0.5 => self.ms(34.0, 40.0),
            u if u < 0.75 => self.ms(40.0, 45.0),
            u if u < 0.87 => self.ms(45.0, 50.0),
            _ => self.ms(50.0, 64.0),
        }
    }
}

/// An Artflix-like perpetual animation: 12 to 17 ms of work for a frame
/// one refresh after the last, 3 ms more per extra refresh it covers (a
/// paced frame covers more change).
fn artflix(rng: &mut Rng, dt: Duration) -> Duration {
    let extra = (dt.as_secs_f64() / PERIOD.as_secs_f64() - 1.0).max(0.0);
    rng.ms(12.0, 17.0) + ms(3.0 * extra)
}

/// The same trace replayed against the pacer and the previous rule.
fn both(mut trace: impl FnMut(&mut dyn FnMut(Step))) -> (Rate, Rate, Vec<u32>, Vec<u32>) {
    fn replay<P: Pace + Default>(trace: &mut impl FnMut(&mut dyn FnMut(Step))) -> (Rate, Vec<u32>) {
        let mut sim = Sim::<P>::new(PERIOD);
        let mut from = 0;
        trace(&mut |step| match step {
            Step::Work(f) => sim.run_with(f),
            Step::Idle(d) => sim.idle(d),
            Step::Measure => from = sim.shown_at.len(),
        });
        (sim.rate(from.max(1) - 1), sim.intervals(from.max(1) - 1))
    }
    let (new, new_iv) = replay::<Pacer>(&mut trace);
    let (old, old_iv) = replay::<Legacy>(&mut trace);
    eprintln!("new: {new:?}\nold: {old:?}");
    (new, old, new_iv, old_iv)
}

enum Step<'a> {
    Work(&'a mut dyn FnMut(Duration) -> Duration),
    Idle(Duration),
    /// The rates are measured from the next frame on.
    Measure,
}

/// Steps `count` frames of the work `f` (given the time ES's update sees
/// advance).
fn frames(step: &mut dyn FnMut(Step), count: usize, mut f: impl FnMut(Duration) -> Duration) {
    for _ in 0..count {
        step(Step::Work(&mut f));
    }
}

/// The plan's example: 20-ms frames showed alternately for one and two
/// refreshes; paced, every frame shows for two, and ES's update runs every
/// two refreshes too (the time its animations see advance is the time the
/// frames are shown apart).
#[test]
fn twenty_ms_frames_show_steadily_every_two_refreshes() {
    let mut sim = Sim::<Pacer>::new(PERIOD);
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
/// refreshes and stay there, but for the tries of one refresh less (a
/// paced frame may take longer than it would unpaced): a few frames each,
/// ever rarer.
#[test]
fn frames_around_one_refresh_do_not_oscillate() {
    let mut sim = Sim::<Pacer>::new(PERIOD);
    for i in 0..1000 {
        sim.run(ms(if i % 2 == 0 { 15.0 } else { 18.0 }));
    }
    let iv = sim.intervals(10);
    // the runs of frames not shown for two refreshes: where they start
    let tries: Vec<usize> = (0..iv.len())
        .filter(|&i| iv[i] != 2 && (i == 0 || iv[i - 1] == 2))
        .collect();
    assert_eq!(tries.len(), 3, "{iv:?}");
    assert!(iv.iter().filter(|&&i| i != 2).count() <= 3 * 8, "{iv:?}");
    // 30, 120 and 480 frames at two refreshes before each try
    assert!(
        tries[1] - tries[0] > 120 && tries[2] - tries[1] > 480,
        "{tries:?}"
    );
}

/// Fast frames are not held; slow frames alone (two in a row, or four
/// apart in sixteen) are late, they do not change the pace.
#[test]
fn isolated_slow_frames_do_not_change_the_pace() {
    let mut sim = Sim::<Pacer>::new(PERIOD);
    for i in 0..100 {
        let slow = i == 50 || i == 51 || (i >= 70 && i % 4 == 0 && i < 86);
        sim.run(ms(if slow { 40.0 } else { 10.0 }));
        assert_eq!(sim.pacer.refreshes(), 1, "frame {i}");
    }
    let late = sim.intervals(1).iter().filter(|&&i| i != 1).count();
    assert_eq!(late, 6, "{:?}", sim.intervals(1));
}

/// A sustained need goes up after three frames in a row; faster frames
/// bring the pace down after six frames in a row, straight to what they
/// need; and back up when frames slow down again.
#[test]
fn the_pace_follows_sustained_changes_quickly() {
    let mut sim = Sim::<Pacer>::new(PERIOD);
    for i in 0..UP_RUN {
        assert_eq!(sim.pacer.refreshes(), 1, "after {i} slow frames");
        sim.run(ms(40.0));
    }
    // the first frame is published at once, not counted
    sim.run(ms(40.0));
    assert_eq!(sim.pacer.refreshes(), 3);
    for _ in 0..50 {
        sim.run(ms(40.0));
    }
    for i in 0..DOWN_RUN {
        assert_eq!(sim.pacer.refreshes(), 3, "after {i} fast frames");
        sim.run(ms(9.0));
    }
    assert_eq!(sim.pacer.refreshes(), 1);
    for i in 0..UP_RUN {
        assert_eq!(sim.pacer.refreshes(), 1, "after {i} slow frames");
        sim.run(ms(22.0));
    }
    assert_eq!(sim.pacer.refreshes(), 2);
}

/// A heavy tail does not hold the pace: frames that mostly fit in three
/// refreshes, a few in four, come back to three (the previous rule needed
/// eight frames in a row with a 10 % margin).
#[test]
fn a_heavy_tail_does_not_hold_the_pace() {
    let mut sim = Sim::<Pacer>::new(PERIOD);
    for _ in 0..20 {
        sim.run(ms(55.0));
    }
    assert_eq!(sim.pacer.refreshes(), 4);
    // 40 to 48 ms (none fits three refreshes with the margin) and one
    // frame in eight at 55 ms
    for i in 0..40 {
        sim.run(ms(if i % 8 == 0 {
            55.0
        } else {
            40.0 + f64::from(i % 8)
        }));
    }
    assert_eq!(sim.pacer.refreshes(), 3);
}

/// The first frame after the program was idle, and frames slower than
/// the most refreshes paced, go out at once; a slow frame keeps the pace,
/// an idle program starts afresh.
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
    // a 90-ms frame: too slow to pace, the pace kept
    p.published(frame(t), t);
    t += ms(90.0);
    assert_eq!(p.plan(frame(t), t, Duration::ZERO), None);
    assert_eq!(p.refreshes(), 2);
    // a second of idleness: no hold any more
    p.published(frame(t), t);
    t += Duration::from_secs(1);
    assert_eq!(p.plan(frame(t), t, Duration::ZERO), None);
    assert_eq!(p.refreshes(), 1);
    // a frame that went out without a flip: the next one is not paced
    p.reset();
    t += ms(25.0);
    assert_eq!(p.plan(frame(t), t, Duration::ZERO), None);
}

/// Frames that change nothing, each ending on a refresh (an animation's
/// frames between two of its steps), are not the next frame's work: its
/// own time starts at the last wait's end ([`Pacer::refreshed`]), while
/// the frame comes within the refreshes paced. Counting their few
/// milliseconds each made 8-ms steps look like two refreshes' work, and
/// the pace went up. A frame further from the last one (a list's step
/// after a pause) is not paced, as before.
#[test]
fn frames_after_waits_for_a_refresh_are_timed_from_the_wait() {
    let frame = |t: Duration| u32::try_from(t.as_nanos() / PERIOD.as_nanos()).unwrap();
    let mut p = Pacer::default();
    let mut t = Duration::ZERO;
    let _ = p.plan(0, t, Duration::ZERO);
    p.published(frame(t), t);
    for unchanged in [1, 2, 3].into_iter().cycle().take(60) {
        // frames of 3 ms that change nothing, each waiting for the next
        // refresh, then a step's frame of 8 ms
        for _ in 0..unchanged {
            t += ms(3.0);
            t = PERIOD * (frame(t) + 1);
            p.refreshed(t);
        }
        t += ms(8.0);
        let _ = p.plan(frame(t), t, Duration::ZERO);
        assert_eq!(p.take_measured().map(|(busy, _)| busy), Some(ms(8.0)));
        p.published(frame(t), t);
    }
    assert_eq!(p.refreshes(), 1);
    // a frame without such a wait is timed from the last table, as before
    t += ms(20.0);
    let _ = p.plan(frame(t), t, Duration::ZERO);
    assert_eq!(p.take_measured().map(|(busy, _)| busy), Some(ms(20.0)));
    p.published(frame(t), t);
    // six refreshes after the last frame: not paced, as before
    let last = t;
    for _ in 0..6 {
        t += ms(3.0);
        t = PERIOD * (frame(t) + 1);
        p.refreshed(t);
    }
    t += ms(8.0);
    assert_eq!(p.plan(frame(t), t, Duration::ZERO), None);
    assert_eq!(p.take_measured().map(|(busy, _)| busy), t.checked_sub(last));
    assert_eq!(p.refreshes(), 1);
}

/// Each frame's own time is given once to the renderer's quality ladder
/// (the slow frames too, but not the wait of an idle program).
#[test]
fn frame_times_are_taken_once() {
    let mut p = Pacer::default();
    let mut t = Duration::ZERO;
    let frame = |t: Duration| u32::try_from(t.as_nanos() / PERIOD.as_nanos()).unwrap();
    let _ = p.plan(0, t, Duration::ZERO);
    assert_eq!(p.take_measured(), None);
    p.published(frame(t), t);
    t += Duration::from_millis(25);
    let _ = p.plan(frame(t), t, Duration::from_millis(3));
    // (the wait for the core to leave the page taken out)
    assert_eq!(p.take_measured(), Some((Duration::from_millis(22), PERIOD)));
    assert_eq!(p.take_measured(), None);
    // a frame too slow to pace is measured
    p.published(frame(t), t);
    t += Duration::from_millis(90);
    let _ = p.plan(frame(t), t, Duration::ZERO);
    assert_eq!(p.take_measured(), Some((Duration::from_millis(90), PERIOD)));
    // an idle program is not
    p.published(frame(t), t);
    t += Duration::from_secs(1);
    let _ = p.plan(frame(t), t, Duration::ZERO);
    assert_eq!(p.take_measured(), None);
}

/// A 50 Hz output: the period is measured from the counter, and 30-ms
/// frames then show steadily every two refreshes (25 fps).
#[test]
fn the_refresh_period_is_measured_from_the_counter() {
    let fifty = Duration::from_millis(20);
    let mut sim = Sim::<Pacer>::new(fifty);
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

/// carbon-2021's half-size carousel (board: 40 ms median, a quarter above
/// 45 ms, landing on four refreshes, 15 fps): three refreshes, about
/// 20 fps, as steady.
#[test]
fn trace_carbon_carousel_lands_on_three_refreshes() {
    let (new, old, iv, _) = both(|step| {
        let mut rng = Rng(1);
        frames(step, 50, |_| ms(40.0));
        step(Step::Measure);
        frames(step, 600, |_| Rng::carbon(&mut rng));
    });
    assert!(new.fps > 18.5 && old.fps < 17.0, "{new:?} {old:?}");
    assert!(new.steady >= old.steady, "{new:?} {old:?}");
    let threes = iv.iter().filter(|&&i| i == 3).count();
    assert!(threes * 10 > iv.len() * 8, "{iv:?}");
}

/// A menu animation (2 to 5 ms of work a frame) after one 90-ms frame:
/// opened after the carousel (the idle in between), or after a slow load
/// and a slow first frame (50 and 40 ms): held for three or four
/// refreshes, then fewer, eight frames each (the board's 15-20 fps), now
/// 60 fps from the first frame.
#[test]
fn trace_menu_animation_after_a_slow_frame_runs_at_sixty() {
    for split in [false, true] {
        let (new, old, iv, _) = both(|step| {
            let mut rng = Rng(4);
            if split {
                frames(step, 1, |_| ms(3.0));
                step(Step::Idle(Duration::from_secs(1)));
                frames(step, 1, |_| ms(3.0));
                frames(step, 1, |_| ms(50.0));
                frames(step, 1, |_| ms(40.0));
            } else {
                frames(step, 60, |_| Rng::carbon(&mut rng));
                step(Step::Idle(Duration::from_secs(1)));
                frames(step, 1, |_| ms(3.0));
                frames(step, 1, |_| ms(90.0));
            }
            step(Step::Measure);
            frames(step, 18, |_| rng.ms(2.0, 5.0));
        });
        assert!(iv.iter().all(|&i| i == 1), "{split}: {iv:?}");
        assert!(new.fps > 59.0 && old.fps < 30.0, "{split}: {new:?} {old:?}");
    }
}

/// An Artflix-like perpetual animation (12 to 17 ms a frame, more when
/// paced): the previous rule locked it on two refreshes (or more) for
/// good; the pacer stays at, or comes back to, one refresh (60 fps), also
/// after a slower opening burst (24 to 30 ms) raised the pace.
#[test]
fn trace_perpetual_animation_is_not_locked_low() {
    for burst in [0, 12] {
        let (new, old, _, _) = both(|step| {
            let mut rng = Rng(2);
            frames(step, burst, |_| rng.ms(24.0, 30.0));
            frames(step, 50, |dt| artflix(&mut rng, dt));
            step(Step::Measure);
            frames(step, 2000, |dt| artflix(&mut rng, dt));
        });
        assert!(new.fps > 57.0 && old.fps < 31.0, "{burst}: {new:?} {old:?}");
        assert!(new.steady >= 0.98, "{burst}: {new:?}");
    }
}

/// A list scrolling at 4 to 8 ms a frame with one frame in ten at 30 ms
/// (a cover loaded): the previous rule paced it on two refreshes after two
/// close slow frames; those are now late frames at 60 fps.
#[test]
fn trace_list_with_occasional_slow_frames_stays_at_sixty() {
    let (new, old, _, _) = both(|step| {
        let mut rng = Rng(3);
        step(Step::Measure);
        frames(step, 600, |_| {
            if rng.unit() < 0.1 {
                ms(30.0)
            } else {
                rng.ms(4.0, 8.0)
            }
        });
    });
    assert!(new.fps > 57.0 && old.fps < 50.0, "{new:?} {old:?}");
    assert!(new.steady >= old.steady, "{new:?} {old:?}");
}

/// Steadiness is kept where frames really need more: half the frames at
/// 18 to 22 ms, half at 8 to 12, stay paced on two refreshes (not shown
/// alternately for one and two).
#[test]
fn trace_half_slow_frames_stay_paced() {
    let (new, old, iv, _) = both(|step| {
        let mut rng = Rng(7);
        frames(step, 50, |_| ms(20.0));
        step(Step::Measure);
        frames(step, 1000, |_| {
            if rng.unit() < 0.5 {
                rng.ms(18.0, 22.0)
            } else {
                rng.ms(8.0, 12.0)
            }
        });
    });
    let twos = iv.iter().filter(|&&i| i == 2).count();
    assert!(twos * 10 > iv.len() * 9, "{iv:?}");
    assert!(
        new.steady > 0.95 && new.fps < old.fps + 2.0,
        "{new:?} {old:?}"
    );
}

/// carbon-batocera's held carousel on the core's rasterizer: 13 to 15.5 ms
/// a frame (the core's 14 ms draw), and at each step (every 200 ms) two
/// frames of 20 to 28 ms (the new system's texts and logos), or two or
/// three, one step in five with a 60 to 90 ms frame instead. Three slow
/// frames in a row no longer raise the pace, and once raised (the opening
/// burst, two steps close together), the step frames, as many a second at
/// any pace but a larger share of the window at two refreshes, no longer
/// hold it there (a try of one refresh, sooner than the others): with
/// three-frame steps, the previous rule's 32.9 fps (e68ffb94, the same
/// trace) is 42.8 (34.8 with the longer run alone); with two-frame steps,
/// 54.8 and 55.5.
#[test]
fn trace_carbon_batocera_carousel_comes_back_to_one_refresh() {
    for threes in [false, true] {
        let (new, old, iv, _) = both(|step| {
            let mut rng = Rng(5);
            frames(step, 10, |_| rng.ms(25.0, 30.0));
            step(Step::Measure);
            let mut clock = Duration::ZERO;
            let mut steps = 0;
            let mut slow = 0;
            frames(step, 1500, |dt| {
                clock += dt;
                if clock >= ms(200.0) {
                    clock -= ms(200.0);
                    steps += 1;
                    slow = if threes && rng.unit() < 0.5 { 3 } else { 2 };
                    if steps % 5 == 0 {
                        slow = 0;
                        return rng.ms(60.0, 90.0);
                    }
                }
                if slow > 0 {
                    slow -= 1;
                    rng.ms(20.0, 28.0)
                } else {
                    rng.ms(13.0, 15.5)
                }
            });
        });
        let count = |k| iv.iter().filter(|&&i| i == k).count();
        eprintln!(
            "{threes}: intervals {:?}",
            (1..=5).map(count).collect::<Vec<_>>()
        );
        assert!(
            new.fps > if threes { 40.0 } else { 50.0 },
            "{new:?} {old:?}"
        );
    }
}
