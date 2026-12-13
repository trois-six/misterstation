//! Storyboard playback for the `batocera` theme dialect (Batocera's
//! `StoryboardAnimator` and `StoryAnimation`, `es-core/src/anim`),
//! re-implemented from their behavior.
//!
//! An animator runs one [`Storyboard`] on one component: each animation
//! interpolates a property between `from` and `to` (missing ones are read
//! from the component when the animation starts), the initial values are
//! saved at the first update and restored by [`StoryboardAnimator::stop`].
//!
//! Cost: nothing while paused (the component holds an `Option` it tests
//! once per update). While running, the animator keeps the main loop
//! rendering ([`power_saver::hold`]) and sets the animated properties once
//! per frame; it releases the hold when the storyboard ends, so the screen
//! goes idle again.
//!
//! Batocera bug fixed: a storyboard containing a disabled animation never
//! ended (its count of finished animations never reached the total), which
//! kept the power saver paused forever; disabled animations count as
//! finished here.
//!
//! An infinite storyboard (`repeat="forever"`, or an enabled animation
//! repeating forever) never lets the screen go idle; it advances at most
//! 30 times per second ([`INFINITE_PERIOD_MS`]; Batocera at every frame):
//! the time of the frames in between is accumulated, and those frames
//! leave the display list unchanged, so the software renderer draws
//! nothing for them. Its first update (the initial values) is not
//! delayed.

use std::sync::Arc;

use super::theme_ext::{PropValue, Themed};
use crate::core::power_saver;
use crate::core::theme_data::{Animation, AnimationKind, Storyboard};

/// Frames longer than this are skipped (`elapsed > 500`).
const MAX_FRAME_MS: i32 = 500;

/// The shortest step of an infinite storyboard: every second refresh at
/// 60 Hz (30 Hz). Two refreshes are 33.3 ms, which the main loop's
/// integer ticks count as 32 to 34 ms (its wake-ups at the refreshes
/// jitter, and a loop paced by its 16-ms frame period counts 32): a step
/// of 33 ms then waited for a third refresh about every other step (20
/// steps a second, unevenly, on Alekfull-ARTFLIX's system view); 30 ms
/// leaves room for that and still never makes two steps a refresh apart.
pub const INFINITE_PERIOD_MS: i32 = 30;

/// `StoryAnimation`: one running animation.
#[derive(Debug, Clone)]
struct Story {
    /// Index in the storyboard's animations.
    anim: usize,
    repeat_count: i32,
    time: i32,
    reversed: bool,
    value: Option<PropValue>,
}

impl Story {
    fn new(anim: usize) -> Self {
        Self {
            anim,
            repeat_count: 0,
            time: 0,
            reversed: false,
            value: None,
        }
    }

    /// `StoryAnimation::update`: advances by `elapsed` and computes the
    /// value; false once the animation ended.
    fn update(
        &mut self,
        animation: &Animation,
        from: &Option<PropValue>,
        to: &Option<PropValue>,
        elapsed: i32,
    ) -> bool {
        if self.reversed {
            self.time -= elapsed;
        } else {
            self.time += elapsed;
        }

        let mut ended = false;
        let mut pseudo_end = false;

        if !self.reversed && self.time > animation.duration {
            if animation.auto_reverse {
                self.reversed = true;
                self.time = animation.duration;
            } else {
                pseudo_end = true;
                self.time = 0;
            }
        } else if self.reversed && self.time < 0 {
            self.time = 0;
            self.reversed = false;
            pseudo_end = true;
        }

        if pseudo_end {
            if animation.repeat == 1 {
                ended = true;
            } else if animation.repeat > 1 {
                self.repeat_count += 1;
                if self.repeat_count >= animation.repeat {
                    ended = true;
                } else {
                    self.time = 0;
                }
            }
        }

        if ended || animation.duration == 0 {
            self.value = compute(
                animation,
                from,
                to,
                if animation.auto_reverse { 0.0 } else { 1.0 },
            );
            return false;
        }

        let value = if self.time >= animation.duration {
            1.0
        } else {
            animation
                .easing
                .apply(self.time as f32 / animation.duration as f32)
        };
        self.value = compute(animation, from, to, value);
        !ended
    }
}

/// `computeValue`: a sound has no `from` (empty until it plays).
fn compute(
    animation: &Animation,
    from: &Option<PropValue>,
    to: &Option<PropValue>,
    value: f32,
) -> Option<PropValue> {
    let empty = PropValue::Str(String::new());
    let from = from.as_ref().unwrap_or(&empty);
    let to = to.as_ref()?;
    if animation.kind == AnimationKind::Sound {
        return Some(if value >= 0.9999 {
            to.clone()
        } else {
            empty.clone()
        });
    }
    Some(Animation::interpolate(from, to, value))
}

/// `StoryboardAnimator`.
#[derive(Debug)]
pub struct StoryboardAnimator {
    storyboard: Arc<Storyboard>,
    /// `anim->enabled`, per animation (updated by binding passes).
    enabled: Vec<bool>,
    /// `from` / `to` once resolved (`ensureInitialValue`).
    from: Vec<Option<PropValue>>,
    to: Vec<Option<PropValue>>,
    current: Vec<Story>,
    finished: Vec<usize>,
    repeat_count: i32,
    current_time: i32,
    paused: bool,
    has_initial_properties: bool,
    initial_properties: Vec<(String, PropValue)>,
    disabled_properties: Vec<String>,
    /// The storyboard never ends (see [`INFINITE_PERIOD_MS`]).
    infinite: bool,
    /// Time not played yet by an infinite storyboard.
    pending: i32,
}

impl StoryboardAnimator {
    /// `StoryboardAnimator(comp, storyboard)`: created paused.
    pub fn new(storyboard: Arc<Storyboard>) -> Self {
        let enabled = storyboard.animations.iter().map(|a| a.enabled).collect();
        let from = storyboard
            .animations
            .iter()
            .map(|a| a.from.clone())
            .collect();
        let to = storyboard.animations.iter().map(|a| a.to.clone()).collect();
        let mut animator = Self {
            storyboard,
            enabled,
            from,
            to,
            current: Vec::new(),
            finished: Vec::new(),
            repeat_count: 0,
            current_time: 0,
            paused: true,
            has_initial_properties: false,
            initial_properties: Vec::new(),
            disabled_properties: Vec::new(),
            infinite: false,
            pending: 0,
        };
        animator.update_infinite();
        animator
    }

    /// Whether the storyboard, with its enabled animations, never ends.
    fn update_infinite(&mut self) {
        self.infinite = self.storyboard.repeat == 0
            || self
                .storyboard
                .animations
                .iter()
                .zip(&self.enabled)
                .any(|(a, enabled)| *enabled && a.repeat == 0);
    }

    /// Whether the storyboard never ends (its updates are capped at 30 per
    /// second).
    #[cfg(test)]
    pub fn is_infinite(&self) -> bool {
        self.infinite
    }

    /// `getName`: the storyboard's event.
    pub fn name(&self) -> &str {
        &self.storyboard.event
    }

    /// The storyboard played.
    pub fn storyboard(&self) -> &Arc<Storyboard> {
        &self.storyboard
    }

    /// `isRunning`.
    pub fn is_running(&self) -> bool {
        !self.paused
    }

    /// Sets an animation's `enabled` (the `enabled="{...}"` binding).
    pub fn set_enabled(&mut self, index: usize, enabled: bool) {
        if let Some(e) = self.enabled.get_mut(index) {
            *e = enabled;
        }
        self.update_infinite();
    }

    fn clear_stories(&mut self) {
        self.finished.clear();
        self.current.clear();
    }

    fn animation(&self, i: usize) -> &Animation {
        &self.storyboard.animations[i]
    }

    fn is_disabled(&self, prop: &str) -> bool {
        self.disabled_properties.iter().any(|p| p == prop)
    }

    /// `reset(atTime, resetInitialProperties)`: (re)starts the storyboard
    /// at `at_time`.
    pub fn reset(&mut self, comp: &mut dyn Themed, at_time: i32, reset_initial_properties: bool) {
        if self.paused {
            power_saver::hold();
            self.paused = false;
        }

        self.current_time = at_time;
        self.pending = 0;
        self.clear_stories();

        if at_time > 0 {
            for i in 0..self.storyboard.animations.len() {
                let a = self.animation(i);
                if self.enabled[i] && a.begin + a.duration <= at_time {
                    self.finished.push(i);
                }
            }
            self.add_new_animations(comp);
        } else {
            // Make sure sound is always reset
            comp.set_property("sound", &PropValue::Str(String::new()));

            if self.has_initial_properties && reset_initial_properties {
                for (name, value) in &self.initial_properties {
                    if self.is_disabled(name) {
                        continue;
                    }
                    let assigned_at_zero =
                        at_time == 0
                            && self.storyboard.animations.iter().enumerate().any(|(i, a)| {
                                self.enabled[i] && a.begin == 0 && &a.property == name
                            });
                    if !assigned_at_zero {
                        comp.set_property(name, value);
                    }
                }
            }

            for i in 0..self.storyboard.animations.len() {
                if self.enabled[i] && self.animation(i).begin == 0 {
                    self.current.push(Story::new(i));
                }
            }
        }
    }

    /// `stop`: pauses and restores the initial values.
    pub fn stop(&mut self, comp: &mut dyn Themed) {
        self.pause();
        for (name, value) in &self.initial_properties {
            if !self.is_disabled(name) {
                comp.set_property(name, value);
            }
        }
        self.clear_stories();
    }

    /// `pause`.
    pub fn pause(&mut self) {
        if !self.paused {
            power_saver::release();
            self.paused = true;
        }
    }

    /// `clearInitialProperties`.
    pub fn clear_initial_properties(&mut self) {
        self.initial_properties.clear();
    }

    /// `addNewAnimations`: starts the animations whose `begin` passed.
    fn add_new_animations(&mut self, comp: &mut dyn Themed) {
        for i in 0..self.storyboard.animations.len() {
            if !self.enabled[i] {
                continue;
            }
            if self.current.iter().any(|s| s.anim == i) || self.finished.contains(&i) {
                continue;
            }
            if self.current_time >= self.animation(i).begin {
                // ensureInitialValue
                if self.from[i].is_none() || self.to[i].is_none() {
                    let initial = comp.get_property(&self.storyboard.animations[i].property);
                    if self.from[i].is_none() {
                        self.from[i] = initial.clone();
                    }
                    if self.to[i].is_none() {
                        self.to[i] = initial;
                    }
                }
                self.current.push(Story::new(i));
            }
        }
    }

    /// `update`: advances by `elapsed` ms and sets the animated
    /// properties; false once the storyboard ended (it is then paused).
    pub fn update(&mut self, comp: &mut dyn Themed, elapsed: i32) -> bool {
        if self.paused || elapsed > MAX_FRAME_MS {
            return true;
        }

        // MiSTerStation: an infinite storyboard advances at most 30 times
        // per second (not before its initial values are set)
        let elapsed = if self.infinite && self.has_initial_properties {
            self.pending += elapsed;
            if self.pending < INFINITE_PERIOD_MS {
                return true;
            }
            std::mem::take(&mut self.pending)
        } else {
            elapsed
        };

        if !self.has_initial_properties {
            self.has_initial_properties = true;

            for i in 0..self.storyboard.animations.len() {
                let a = &self.storyboard.animations[i];
                // Sound is always initially empty
                if self.enabled[i]
                    && a.kind != AnimationKind::Sound
                    && let Some(v) = comp.get_property(&a.property)
                    && !self
                        .initial_properties
                        .iter()
                        .any(|(n, _)| n == &a.property)
                {
                    self.initial_properties.push((a.property.clone(), v));
                }
            }

            for i in 0..self.storyboard.animations.len() {
                let a = &self.storyboard.animations[i];
                if a.begin != 0 || !self.enabled[i] {
                    continue;
                }
                let sound = a.kind == AnimationKind::Sound;
                let current = || {
                    if sound {
                        Some(PropValue::Str(String::new()))
                    } else {
                        comp.get_property(&a.property)
                    }
                };
                if self.to[i].is_none() {
                    self.to[i] = current();
                }
                if self.from[i].is_none() {
                    self.from[i] = current();
                } else if !self.is_disabled(&a.property) {
                    let from = self.from[i].clone().expect("checked");
                    let prop = a.property.clone();
                    comp.set_property(&prop, &from);
                }
            }
        }

        self.current_time += elapsed;

        self.add_new_animations(comp);

        let mut i = self.current.len();
        while i > 0 {
            i -= 1;
            let anim_index = self.current[i].anim;
            let animation = &self.storyboard.animations[anim_index];
            let ended = !self.current[i].update(
                animation,
                &self.from[anim_index],
                &self.to[anim_index],
                elapsed,
            );

            if !self.is_disabled(&animation.property)
                && let Some(value) = &self.current[i].value
            {
                comp.set_property(&animation.property, value);
            }

            if ended {
                if animation.kind == AnimationKind::Sound {
                    comp.set_property("sound", &PropValue::Str(String::new()));
                }
                let story = self.current.remove(i);
                self.finished.push(story.anim);
            }
        }

        // Batocera bug fixed: disabled animations count as finished
        let disabled = self.enabled.iter().filter(|e| !**e).count();
        if self.finished.len() + disabled >= self.storyboard.animations.len() {
            if self.storyboard.repeat == 1 {
                self.clear_stories();
                self.pause();
                return false;
            } else if self.storyboard.repeat > 0 {
                self.repeat_count += 1;
                if self.repeat_count >= self.storyboard.repeat {
                    self.clear_stories();
                    self.pause();
                    return false;
                }
            }

            // it's a repeat
            let at = self.storyboard.repeat_at;
            self.reset(comp, at, at == 0);
            return true;
        }

        true
    }
}

impl Drop for StoryboardAnimator {
    fn drop(&mut self) {
        self.pause();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::theme_ext::tests::Probe;
    use crate::core::theme_data::{AnimationValue, Easing};

    fn fade(from: Option<f32>, to: f32, duration: i32) -> Animation {
        Animation {
            property: "opacity".to_owned(),
            kind: AnimationKind::Float,
            from: from.map(AnimationValue::Float),
            to: Some(AnimationValue::Float(to)),
            duration,
            easing: Easing::Linear,
            ..Default::default()
        }
    }

    fn storyboard(animations: Vec<Animation>, repeat: i32) -> Arc<Storyboard> {
        Arc::new(Storyboard {
            event: String::new(),
            repeat,
            repeat_at: 0,
            animations,
        })
    }

    #[test]
    fn plays_once_and_releases_the_power_saver() {
        let _lock = crate::core::test_lock::lock();
        let mut c = Probe::default();
        let mut a = StoryboardAnimator::new(storyboard(vec![fade(Some(0.0), 1.0, 100)], 1));
        assert!(!a.is_running());
        // paused: nothing happens
        assert!(a.update(&mut c, 16));
        assert_eq!(c.opacity, 1.0);
        a.reset(&mut c, 0, true);
        assert!(a.is_running());
        assert!(a.update(&mut c, 50));
        assert!((c.opacity - 0.5).abs() < 1e-6, "{}", c.opacity);
        // ends at `to`
        assert!(!a.update(&mut c, 60));
        assert_eq!(c.opacity, 1.0);
        assert!(!a.is_running());
    }

    #[test]
    fn missing_from_is_read_from_the_component_and_stop_restores() {
        let _lock = crate::core::test_lock::lock();
        let mut c = Probe {
            opacity: 0.2,
            ..Probe::default()
        };
        let mut a = StoryboardAnimator::new(storyboard(vec![fade(None, 1.0, 100)], 0));
        a.reset(&mut c, 0, true);
        a.update(&mut c, 50);
        assert!((c.opacity - 0.6).abs() < 1e-5, "{}", c.opacity);
        a.stop(&mut c);
        assert_eq!(c.opacity, 0.2);
        assert!(!a.is_running());
    }

    #[test]
    fn long_frames_are_skipped_and_infinite_storyboards_loop() {
        let _lock = crate::core::test_lock::lock();
        let mut c = Probe::default();
        let mut a = StoryboardAnimator::new(storyboard(vec![fade(Some(0.0), 1.0, 100)], 0));
        a.reset(&mut c, 0, true);
        a.update(&mut c, 600);
        assert_eq!(c.opacity, 1.0, "skipped");
        for _ in 0..20 {
            assert!(a.update(&mut c, 30));
        }
        assert!(a.is_running());
        drop(a);
    }

    #[test]
    fn infinite_storyboards_advance_at_most_30_times_per_second() {
        let _lock = crate::core::test_lock::lock();
        let mut c = Probe::default();
        let mut a = StoryboardAnimator::new(storyboard(vec![fade(Some(0.0), 1.0, 1000)], 0));
        assert!(a.is_infinite());
        a.reset(&mut c, 0, true);
        // the first update is not delayed
        a.update(&mut c, 16);
        assert!((c.opacity - 0.016).abs() < 1e-5, "{}", c.opacity);
        // 16 ms: still under 30
        a.update(&mut c, 16);
        assert!((c.opacity - 0.016).abs() < 1e-5, "{}", c.opacity);
        // the accumulated 32 ms (two 60 Hz frame periods) are played at once
        a.update(&mut c, 16);
        assert!((c.opacity - 0.048).abs() < 1e-5, "{}", c.opacity);
        // every second frame: 16 ms held, then 32 played
        a.update(&mut c, 16);
        assert!((c.opacity - 0.048).abs() < 1e-5, "{}", c.opacity);
        a.update(&mut c, 16);
        assert!((c.opacity - 0.080).abs() < 1e-5, "{}", c.opacity);
        // a storyboard that ends is not capped
        let mut once = StoryboardAnimator::new(storyboard(vec![fade(Some(0.0), 1.0, 1000)], 1));
        assert!(!once.is_infinite());
        once.reset(&mut c, 0, true);
        once.update(&mut c, 16);
        once.update(&mut c, 16);
        assert!((c.opacity - 0.032).abs() < 1e-5, "{}", c.opacity);
        // an animation repeating forever makes the storyboard infinite,
        // unless it is disabled
        let mut forever = fade(Some(0.0), 1.0, 100);
        forever.repeat = 0;
        let mut b = StoryboardAnimator::new(storyboard(vec![forever], 1));
        assert!(b.is_infinite());
        b.set_enabled(0, false);
        assert!(!b.is_infinite());
    }

    /// The main loop on a 60 Hz display that paces its frames (MiSTer's
    /// menu core: a frame that changes nothing ends on the next refresh,
    /// `renderer::wait_refresh`): a frame starts on a refresh, up to a
    /// millisecond late (the loop's wake-up), and ES's ticks are the
    /// clock's whole milliseconds; a step's frame takes 13 ms, then a
    /// frame that changes nothing starts at once and ends on the next
    /// refresh. `update` gives each frame's elapsed ticks to the animation
    /// and says whether it stepped. Returns the refreshes between the
    /// steps, over 600 refreshes (10 s).
    fn refreshes_between_steps(mut update: impl FnMut(i32) -> bool) -> Vec<u32> {
        // (times in microseconds)
        let refresh = 16_667;
        // (a deterministic jitter, 0 to 1 ms)
        let mut seed = 0x2545_F491_u32;
        let mut jitter = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % 1000
        };
        let ticks = |t: u32| i32::try_from(t / 1000).expect("10 s");
        let (mut t, mut last_ticks, mut last_step) = (0_u32, 0, None);
        let mut gaps = Vec::new();
        loop {
            let r = t / refresh;
            if r >= 600 {
                return gaps;
            }
            let stepped = update(ticks(t) - last_ticks);
            last_ticks = ticks(t);
            if stepped {
                if let Some(prev) = last_step {
                    gaps.push(r - prev);
                }
                last_step = Some(r);
                // the step's frame, then a frame that changes nothing at
                // once
                t += 13_000;
                assert!(!update(ticks(t) - last_ticks), "two steps 13 ms apart");
                last_ticks = ticks(t);
            }
            // ends on the next refresh
            t = (r + 1) * refresh + jitter();
        }
    }

    /// An infinite storyboard steps on every second refresh of a 60 Hz
    /// display whose frames are paced ([`refreshes_between_steps`]): 30
    /// steps a second, evenly.
    #[test]
    fn infinite_storyboards_step_every_second_refresh() {
        let _lock = crate::core::test_lock::lock();
        let mut c = Probe::default();
        let mut a = StoryboardAnimator::new(storyboard(vec![fade(Some(0.0), 1.0, 100_000)], 0));
        a.reset(&mut c, 0, true);
        let gaps = refreshes_between_steps(|elapsed| {
            let before = c.opacity;
            a.update(&mut c, elapsed);
            (c.opacity - before).abs() > f32::EPSILON
        });
        assert!(gaps.len() > 290, "{}", gaps.len());
        assert!(gaps.iter().all(|&g| g == 2), "{gaps:?}");
        // a step of 33 ms (before) waited for a third refresh now and then
        let mut pending = 0;
        let gaps = refreshes_between_steps(|elapsed| {
            pending += elapsed;
            (pending >= 33).then(|| pending = 0).is_some()
        });
        assert!(gaps.iter().filter(|&&g| g == 3).count() > 10, "{gaps:?}");
    }

    #[test]
    fn disabled_animations_count_as_finished() {
        let _lock = crate::core::test_lock::lock();
        let mut c = Probe::default();
        let mut disabled = fade(Some(0.0), 1.0, 100);
        disabled.property = "scale".to_owned();
        disabled.enabled = false;
        let mut a =
            StoryboardAnimator::new(storyboard(vec![fade(Some(0.0), 1.0, 50), disabled], 1));
        a.reset(&mut c, 0, true);
        assert!(a.update(&mut c, 30));
        // Batocera never ended here
        assert!(!a.update(&mut c, 30));
        assert!(!a.is_running());
    }

    #[test]
    fn auto_reverse_and_delayed_begin() {
        let _lock = crate::core::test_lock::lock();
        let mut c = Probe::default();
        let mut anim = fade(Some(0.0), 1.0, 100);
        anim.auto_reverse = true;
        anim.begin = 50;
        let mut a = StoryboardAnimator::new(storyboard(vec![anim], 1));
        a.reset(&mut c, 0, true);
        a.update(&mut c, 40);
        assert_eq!(c.opacity, 1.0, "not begun");
        a.update(&mut c, 20); // starts: time 20
        assert!((c.opacity - 0.2).abs() < 1e-5, "{}", c.opacity);
        a.update(&mut c, 100); // reversed at 100
        a.update(&mut c, 50);
        assert!((c.opacity - 0.5).abs() < 1e-5, "{}", c.opacity);
        a.update(&mut c, 60);
        assert_eq!(c.opacity, 0.0, "auto-reverse ends at `from`");
    }
}
