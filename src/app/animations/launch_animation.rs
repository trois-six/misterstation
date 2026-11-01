//! Port of `es-app/src/animations/LaunchAnimation.h`.
//!
//! ES passes the camera and the fade by reference (`Transform4x4f&`,
//! `float&`); here they are `Rc<Cell<_>>`s shared with their owner (the
//! `ViewController`), see `docs/ARCHITECTURE.md`.

// let's look at the game launch effect:
// -move camera to center on point P (interpolation method: linear)
// -zoom camera to factor Z via matrix scale (interpolation method: exponential)
// -fade screen to black at rate F (interpolation method: exponential)

// How the animation gets constructed from the example of implementing the game launch effect:
// 1. Current parameters are retrieved through a get() call
//    ugliness:
//		-have to have a way to get a reference to the animation
//      -requires additional implementation in some parent object, potentially AnimationController
// 2. ViewController is passed in LaunchAnimation constructor, applies state through setters
//    ugliness:
//      -effect only works for ViewController
// 3. Pass references to ViewController variables - LaunchAnimation(mCameraPos, mFadePerc, target)
//    ugliness:
//      -what if ViewController is deleted? --> AnimationController class handles that
//      -no callbacks for changes...but that works well with this style of update, so I think it's okay
// 4. Use callbacks to set variables
//    ugliness:
//      -boilerplate as hell every time

// #3 wins
// can't wait to see how this one bites me in the ass

use std::cell::Cell;
use std::rc::Rc;

use crate::core::animations::Animation;
use crate::core::math::{self, Transform, Vec2, Vec3};
use crate::core::renderer;

/// `class LaunchAnimation`.
pub struct LaunchAnimation {
    camera_start: Transform,
    target: Vec3,
    duration: i32,

    camera_out: Rc<Cell<Transform>>,
    fade_out: Rc<Cell<f32>>,
}

impl LaunchAnimation {
    /// `LaunchAnimation(camera, fade, target, duration)`: target is a
    /// centerpoint.
    pub fn new(
        camera: &Rc<Cell<Transform>>,
        fade: &Rc<Cell<f32>>,
        target: Vec3,
        duration: i32,
    ) -> Self {
        Self {
            camera_start: camera.get(),
            target,
            duration,
            camera_out: camera.clone(),
            fade_out: fade.clone(),
        }
    }
}

impl Animation for LaunchAnimation {
    fn get_duration(&self) -> i32 {
        self.duration
    }

    fn apply(&mut self, t: f32) {
        let mut camera_out = Transform::IDENTITY;

        let zoom = math::lerp(1.0, 4.25, t * t);
        camera_out.scale(zoom);

        let sw = renderer::get_screen_width() as f32 / zoom;
        let sh = renderer::get_screen_height() as f32 / zoom;

        let start_point = Vec2::from(-self.camera_start.translation())
            + Vec2::new(
                renderer::get_screen_width() as f32 / 2.0,
                renderer::get_screen_height() as f32 / 2.0,
            );
        let center_point = Vec2::lerp(
            start_point,
            Vec2::from(self.target),
            math::smoother_step(0.0, 1.0, t),
        );

        camera_out.translate(Vec3::new(
            (sw / 2.0) - center_point.x,
            (sh / 2.0) - center_point.y,
            0.0,
        ));
        self.camera_out.set(camera_out);

        self.fade_out.set(math::lerp(0.0, 1.0, t * t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooms_on_the_target_and_fades_out() {
        renderer::set_screen_size(1280, 720);
        let mut start = Transform::IDENTITY;
        start.set_translation(Vec3::new(-1280.0, -1440.0, 0.0));
        let camera = Rc::new(Cell::new(start));
        let fade = Rc::new(Cell::new(0.0));
        // target: the center of the second gamelist, offset by (100, 50)
        let target = Vec3::new(1280.0 + 740.0, 1440.0 + 410.0, 0.0);
        let mut a = LaunchAnimation::new(&camera, &fade, target, 1500);
        assert_eq!(a.get_duration(), 1500);

        // t = 0: the camera of the view, no fade
        a.apply(0.0);
        assert_eq!(camera.get(), start);
        assert_eq!(fade.get(), 0.0);

        // t = 0.5: zoom 1 + 3.25 * 0.25, smootherstep(0.5) = 0.5
        a.apply(0.5);
        let zoom = 1.8125f32;
        let c = camera.get();
        assert_eq!(c.m[0], zoom);
        assert_eq!(c.m[5], zoom);
        let center = Vec2::new(1280.0 + 640.0 + 50.0, 1440.0 + 360.0 + 25.0);
        let expected = Vec3::new(
            (640.0 / zoom - center.x) * zoom,
            (360.0 / zoom - center.y) * zoom,
            0.0,
        );
        let tr = c.translation();
        assert!((tr.x - expected.x).abs() < 1e-2, "{tr:?} {expected:?}");
        assert!((tr.y - expected.y).abs() < 1e-2, "{tr:?} {expected:?}");
        assert_eq!(fade.get(), 0.25);

        // t = 1: zoom 4.25 centered on the target, black
        a.apply(1.0);
        let c = camera.get();
        assert_eq!(c.m[0], 4.25);
        // the target lands on the screen center
        let p = c * target;
        assert!((p.x - 640.0).abs() < 1e-2 && (p.y - 360.0).abs() < 1e-2);
        assert_eq!(fade.get(), 1.0);
    }
}
