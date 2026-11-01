//! Port of `es-app/src/animations/MoveCameraAnimation.h`.
//!
//! ES passes the camera by reference (`Transform4x4f&`); here the animated
//! camera is an `Rc<Cell<Transform>>` shared with its owner (the
//! `ViewController`), see `docs/ARCHITECTURE.md`.

use std::cell::Cell;
use std::rc::Rc;

use crate::core::animations::Animation;
use crate::core::math::{Transform, Vec3};

/// `class MoveCameraAnimation`.
pub struct MoveCameraAnimation {
    camera_start: Transform,
    target: Vec3,

    camera_out: Rc<Cell<Transform>>,
}

impl MoveCameraAnimation {
    /// `MoveCameraAnimation(camera, target)`.
    pub fn new(camera: &Rc<Cell<Transform>>, target: Vec3) -> Self {
        Self {
            camera_start: camera.get(),
            target,
            camera_out: camera.clone(),
        }
    }
}

impl Animation for MoveCameraAnimation {
    fn get_duration(&self) -> i32 {
        400
    }

    fn apply(&mut self, t: f32) {
        let t = t - 1.0;
        let mut camera = self.camera_out.get();
        camera.set_translation(-Vec3::lerp(
            -self.camera_start.translation(),
            self.target,
            t * t * t + 1.0, /*cubic ease out*/
        ));
        self.camera_out.set(camera);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_out_cubically_towards_the_negated_target() {
        let mut start = Transform::IDENTITY;
        start.scale(2.0);
        start.set_translation(Vec3::new(-100.0, -50.0, 0.0));
        let camera = Rc::new(Cell::new(start));
        let mut a = MoveCameraAnimation::new(&camera, Vec3::new(300.0, 50.0, 0.0));
        assert_eq!(a.get_duration(), 400);

        a.apply(0.0);
        assert_eq!(camera.get().translation(), Vec3::new(-100.0, -50.0, 0.0));
        // t = 0.5: (t - 1)^3 + 1 = 0.875
        a.apply(0.5);
        assert_eq!(camera.get().translation(), Vec3::new(-275.0, -50.0, 0.0));
        a.apply(1.0);
        assert_eq!(camera.get().translation(), Vec3::new(-300.0, -50.0, 0.0));
        // only the translation is written
        assert_eq!(camera.get().m[0], 2.0);
    }
}
