//! Port of `es-core/src/components/AnimatedImageComponent.{h,cpp}`.

use super::image_component::ImageComponent;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::math::Transform;
use crate::core::resources::resource_manager;

/// `struct AnimationFrame`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimationFrame {
    pub path: &'static str,
    pub time: i32,
}

/// `struct AnimationDef` (`frameCount` is the slice length).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimationDef {
    pub frames: &'static [AnimationFrame],
    pub r#loop: bool,
}

/// `typedef std::pair<std::unique_ptr<ImageComponent>, int> ImageFrame`.
type ImageFrame = (ImageComponent, i32);

/// `class AnimatedImageComponent`.
pub struct AnimatedImageComponent {
    base: GuiComponentBase,

    frames: Vec<ImageFrame>,

    r#loop: bool,
    enabled: bool,
    frame_accumulator: i32,
    current_frame: usize,
}

impl Default for AnimatedImageComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimatedImageComponent {
    /// `AnimatedImageComponent(window)`.
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            frames: Vec::new(),
            r#loop: false,
            enabled: false,
            frame_accumulator: 0,
            current_frame: 0,
        }
    }

    /// `load`: no reference to def is kept after loading is complete.
    pub fn load(&mut self, def: &AnimationDef) {
        self.frames.clear();

        debug_assert!(!def.frames.is_empty());

        for (i, frame) in def.frames.iter().enumerate() {
            if !resource_manager::file_exists(frame.path) {
                log::error!("Missing animation frame {i} (\"{}\")", frame.path);
                continue;
            }

            let mut img = ImageComponent::new();
            let size = self.base.size();
            img.set_resize(size.x, size.y);
            img.set_image(frame.path, false);

            self.frames.push((img, frame.time));
        }

        self.r#loop = def.r#loop;

        self.current_frame = 0;
        self.frame_accumulator = 0;
        self.enabled = true;
    }

    /// `reset`: set to frame 0.
    #[cfg(test)]
    pub fn reset(&mut self) {
        self.current_frame = 0;
        self.frame_accumulator = 0;
    }

    /// The index of the frame being shown.
    #[cfg(test)]
    pub fn current_frame(&self) -> usize {
        self.current_frame
    }

    /// The number of loaded frames.
    #[cfg(test)]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }
}

impl GuiComponent for AnimatedImageComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        for (img, _) in &mut self.frames {
            img.set_resize(size.x, size.y);
        }
    }

    /// ES quirk: does not call `GuiComponent::update` (no animations or
    /// children are updated).
    fn update(&mut self, delta_time: i32) {
        if !self.enabled || self.frames.is_empty() {
            return;
        }

        self.frame_accumulator += delta_time;

        while self.frames[self.current_frame].1 <= self.frame_accumulator {
            self.current_frame += 1;

            if self.current_frame == self.frames.len() {
                if self.r#loop {
                    // restart
                    self.current_frame = 0;
                } else {
                    // done, stop at last frame
                    self.current_frame -= 1;
                    self.enabled = false;
                    break;
                }
            }

            // ES quirk: subtracts the duration of the frame just switched
            // to, not of the one that elapsed.
            self.frame_accumulator -= self.frames[self.current_frame].1;
        }
    }

    /// ES quirk: the frame transform is `getTransform() * trans` (the
    /// operands are swapped), there is no visibility check and children are
    /// not rendered.
    fn render(&mut self, trans: &Transform) {
        if !self.frames.is_empty() {
            let t = self.get_transform() * *trans;
            self.frames[self.current_frame].0.render(&t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static FRAMES: [AnimationFrame; 3] = [
        AnimationFrame {
            path: ":/busy_0.svg",
            time: 100,
        },
        AnimationFrame {
            path: ":/missing_frame.svg",
            time: 100,
        },
        AnimationFrame {
            path: ":/busy_1.svg",
            time: 50,
        },
    ];

    #[test]
    fn missing_frames_are_skipped_and_loop_advances() {
        let _lock = crate::core::test_lock::lock();
        let mut a = AnimatedImageComponent::new();
        a.set_size(16.0, 16.0);
        a.load(&AnimationDef {
            frames: &FRAMES,
            r#loop: true,
        });
        assert_eq!(a.frame_count(), 2);
        assert_eq!(a.frames[0].0.get_size().x, 16.0);
        a.update(99);
        assert_eq!(a.current_frame(), 0);
        // ES quirk: switching frames subtracts the duration of the *new*
        // frame, so the 50ms frame is skipped right away here.
        a.update(1);
        assert_eq!(a.current_frame(), 0);
        assert_eq!(a.frame_accumulator, -50);
        a.update(149);
        assert_eq!(a.current_frame(), 0);
        a.update(1);
        assert_eq!(a.frame_accumulator, -50);
        a.set_size(32.0, 32.0);
        assert_eq!(a.frames[1].0.get_size().y, 32.0);
    }

    #[test]
    fn non_looping_stops_at_last_frame() {
        let _lock = crate::core::test_lock::lock();
        let mut a = AnimatedImageComponent::new();
        a.load(&AnimationDef {
            frames: &FRAMES,
            r#loop: false,
        });
        a.update(1000);
        assert_eq!(a.current_frame(), 1);
        assert!(!a.enabled);
        a.reset();
        assert_eq!(a.current_frame(), 0);
        // disabled: update does nothing any more
        a.update(1000);
        assert_eq!(a.current_frame(), 0);
    }
}
