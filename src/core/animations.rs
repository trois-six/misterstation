//! Port of `es-core/src/animations` (`Animation`, `AnimationController`,
//! `LambdaAnimation`).
//!
//! ES animations mutate their target through captured references (`this`,
//! `Transform4x4f&`, `float&`). Here the animated state is shared through
//! `Rc<Cell<_>>` / `Rc<RefCell<_>>` captured by the closure, which keeps the
//! "apply(t) writes somewhere else" design without borrowing the owner.

/// `Animation`.
pub trait Animation {
    fn get_duration(&self) -> i32;
    fn apply(&mut self, t: f32);
}

/// `LambdaAnimation`.
pub struct LambdaAnimation {
    function: Box<dyn FnMut(f32)>,
    duration: i32,
}

impl LambdaAnimation {
    pub fn new(function: impl FnMut(f32) + 'static, duration: i32) -> Self {
        Self {
            function: Box::new(function),
            duration,
        }
    }
}

impl Animation for LambdaAnimation {
    fn get_duration(&self) -> i32 {
        self.duration
    }

    fn apply(&mut self, t: f32) {
        (self.function)(t);
    }
}

pub type FinishedCallback = Box<dyn FnOnce()>;

/// `AnimationController`: runs an animation after a delay, optionally
/// reversed, and calls the finished callback when dropped (exactly like the
/// ES destructor does).
pub struct AnimationController {
    animation: Box<dyn Animation>,
    finished_callback: Option<FinishedCallback>,
    reverse: bool,
    time: i32,
    delay: i32,
}

impl AnimationController {
    pub fn new(
        animation: Box<dyn Animation>,
        delay: i32,
        finished_callback: Option<FinishedCallback>,
        reverse: bool,
    ) -> Self {
        Self {
            animation,
            finished_callback,
            reverse,
            time: -delay,
            delay,
        }
    }

    /// Returns true if the animation is complete.
    pub fn update(&mut self, delta_time: i32) -> bool {
        // (also while delayed: its first step shows at once)
        crate::core::frame_elision::request();
        self.time += delta_time;
        if self.time < 0 {
            // still in delay
            return false;
        }
        let t = (self.time as f32 / self.animation.get_duration() as f32).clamp(0.0, 1.0);
        self.animation.apply(if self.reverse { 1.0 - t } else { t });
        t == 1.0
    }

    pub fn is_reversed(&self) -> bool {
        self.reverse
    }

    pub fn get_time(&self) -> i32 {
        self.time
    }

    pub fn get_delay(&self) -> i32 {
        self.delay
    }

    pub fn get_animation(&self) -> &dyn Animation {
        self.animation.as_ref()
    }

    pub fn remove_finished_callback(&mut self) {
        self.finished_callback = None;
    }
}

impl Drop for AnimationController {
    fn drop(&mut self) {
        if let Some(cb) = self.finished_callback.take() {
            cb();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn delay_then_linear_progress_then_callback_on_drop() {
        let value = Rc::new(Cell::new(-1.0f32));
        let done = Rc::new(Cell::new(false));
        let (v, d) = (value.clone(), done.clone());
        let mut c = AnimationController::new(
            Box::new(LambdaAnimation::new(move |t| v.set(t), 100)),
            50,
            Some(Box::new(move || d.set(true))),
            false,
        );
        assert!(!c.update(40));
        assert_eq!(value.get(), -1.0);
        assert!(!c.update(60));
        assert_eq!(value.get(), 0.5);
        assert!(c.update(100));
        assert_eq!(value.get(), 1.0);
        assert!(!done.get());
        drop(c);
        assert!(done.get());
    }

    #[test]
    fn a_running_animation_asks_for_its_frames() {
        let mut c =
            AnimationController::new(Box::new(LambdaAnimation::new(|_| {}, 100)), 50, None, false);
        // during its delay too
        crate::core::frame_elision::clear_request();
        c.update(10);
        assert!(crate::core::frame_elision::is_requested());
        crate::core::frame_elision::clear_request();
        c.update(100);
        assert!(crate::core::frame_elision::is_requested());
    }

    #[test]
    fn reversed_runs_backwards() {
        let value = Rc::new(Cell::new(0.0f32));
        let v = value.clone();
        let mut c = AnimationController::new(
            Box::new(LambdaAnimation::new(move |t| v.set(t), 100)),
            0,
            None,
            true,
        );
        c.update(25);
        assert_eq!(value.get(), 0.75);
    }
}
