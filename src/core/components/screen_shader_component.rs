//! The `screenshader` element of the `batocera` theme dialect (Batocera's
//! `PostProcessShaderComponent`): a post-process effect over a screen
//! region.
//!
//! Not an ES file; re-implemented from Batocera's behavior. Batocera copies
//! the region into a texture and runs the shader on it every frame. Here
//! the pointwise bundled shaders (`grayscale`, `negative`, `scanlines`)
//! become a screen effect the renderer folds into the copy of the dirty
//! area to the display ([`renderer::push_screen_effect`]): a static screen
//! costs nothing, a changing one a few operations per changed pixel. The
//! others (`crt`, `pixelate`, `blur`, custom GLSL) are not rendered by the
//! software renderer, like Batocera's own GL 2.1 renderer.
//!
//! Deviation: the effect applies to everything drawn in the region, also
//! what is drawn above the element.

use std::rc::Rc;

use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer::{self, Rect, effects::ScreenEffect};
use crate::core::theme_data::{ThemeData, ThemeElement};

/// `PostProcessShaderComponent`.
#[derive(Default)]
pub struct ScreenShaderComponent {
    base: GuiComponentBase,
    ext: Option<Box<ThemeExt>>,
    shader_path: String,
    parameters: Vec<(String, String)>,
    /// The software rendering of the shader (`None`: not rendered).
    effect: Option<ScreenEffect>,
}

impl ScreenShaderComponent {
    pub fn new() -> Self {
        Self::default()
    }

    /// The effect drawn.
    pub fn effect(&self) -> Option<ScreenEffect> {
        self.effect
    }

    fn update_effect(&mut self) {
        self.effect = ScreenEffect::from_shader(&self.shader_path, &self.parameters);
        if self.effect.is_none() && !self.shader_path.is_empty() {
            log::debug!(
                "screenshader: \"{}\" is not rendered by the software renderer",
                self.shader_path
            );
        }
    }
}

impl GuiComponent for ScreenShaderComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        theme_ext::update_storyboard(self, delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let Some(effect) = self.effect else {
            return;
        };
        let size = self.base.size();
        let pre = self.ext.as_ref().map_or(*parent_trans, |e| {
            e.pre_transform(parent_trans, size, self.base.scale)
        });
        let trans = pre * self.get_transform();
        let a = trans.apply(Vec3::ZERO);
        let b = trans.apply(Vec3::new(size.x, size.y, 0.0));
        let (x0, y0) = (a.x.min(b.x).round() as i32, a.y.min(b.y).round() as i32);
        let (x1, y1) = (a.x.max(b.x).round() as i32, a.y.max(b.y).round() as i32);
        let mut rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
        if let Some(ext) = &self.ext {
            let c = ext.clip_rect;
            if c.z > 0.0 && c.w > 0.0 {
                rect = rect.intersect(&Rect::new(c.x as i32, c.y as i32, c.z as i32, c.w as i32));
            }
        }
        renderer::push_screen_effect(rect, effect);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);
        let Some(elem) = theme.get_element(view, element, "screenshader") else {
            return;
        };
        let scale = self.base.parent_size_or_screen();
        self.apply_element(theme, elem, properties, scale);
        theme_ext::apply_shared(self, theme, elem, properties);
    }
}

impl Themed for ScreenShaderComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }
    fn theme_type(&self) -> &'static str {
        "screenshader"
    }

    fn get_property(&self, name: &str) -> Option<PropValue> {
        if name == "path" {
            return Some(PropValue::Str(self.shader_path.clone()));
        }
        if !matches!(name, "pos" | "size" | "zIndex" | "visible") {
            if let Some((_, v)) = self.parameters.iter().find(|(n, _)| n == name) {
                return Some(PropValue::Str(v.clone()));
            }
        }
        theme_ext::get_shared_property(self, name)
    }

    fn set_property(&mut self, name: &str, value: &PropValue) {
        match (name, value) {
            ("path", PropValue::Str(s)) => {
                self.shader_path = s.clone();
                self.update_effect();
            }
            (n, PropValue::Str(s)) if !matches!(n, "pos" | "size" | "zIndex" | "visible") => {
                match self.parameters.iter_mut().find(|(p, _)| p == n) {
                    Some((_, v)) => *v = s.clone(),
                    None => self.parameters.push((n.to_owned(), s.clone())),
                }
                self.update_effect();
            }
            _ => theme_ext::set_shared_property(self, name, value),
        }
    }

    fn apply_element(&mut self, _: &Rc<ThemeData>, elem: &ThemeElement, _: u32, _: Vec2) {
        if elem.has("path") {
            self.shader_path = elem.get_string("path").to_owned();
        }
        self.parameters = elem
            .dyn_properties()
            .filter(|(n, _)| !matches!(*n, "pos" | "path" | "size" | "zIndex" | "visible"))
            .map(|(n, p)| (n.to_owned(), p.s.clone()))
            .collect();
        self.update_effect();
    }
}

fn make() -> ComponentRef {
    gui_component::make(ScreenShaderComponent::new())
}

/// Registers `screenshader`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<ScreenShaderComponent>("screenshader", make);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::renderer::software::{SoftwareBackend, Surface};
    use std::cell::RefCell;

    #[derive(Clone, Default)]
    struct Probe(Rc<RefCell<(Vec<u32>, Vec<Rect>)>>);

    impl Surface for Probe {
        fn present(&mut self, frame: &[u32], _: i32, _: i32, dirty: Rect) {
            let mut p = self.0.borrow_mut();
            p.0 = frame.to_vec();
            p.1.push(dirty);
        }
    }

    #[test]
    fn grayscale_region_is_applied_at_present_only() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::register_theme_extras();
        let (w, h) = (16, 8);
        let probe = Probe::default();
        renderer::init(
            renderer::Geometry {
                window_width: w,
                window_height: h,
                screen_width: w,
                screen_height: h,
                ..Default::default()
            },
            Box::new(SoftwareBackend::new(w, h, Box::new(probe.clone()))),
        );
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <screenshader name="gray"><pos>0 0</pos><size>0.5 1</size>
                   <path>:/shaders/grayscale.glsl</path></screenshader>
               </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "detailed");
        assert_eq!(extras.len(), 1);
        let frame = |with_effect: bool| {
            renderer::draw_rect(0.0, 0.0, w as f32, h as f32, 0xFF0000FF, 0xFF0000FF);
            if with_effect {
                extras[0].borrow_mut().render(&Transform::IDENTITY);
            }
            renderer::swap_buffers();
        };
        frame(true);
        let px = |x: usize| probe.0.borrow().0[x] & 0xFFFFFF;
        assert_eq!(px(1), 0x4C4C4C, "grayscale inside");
        assert_eq!(px(12), 0xFF0000, "red outside");
        // a static frame presents nothing
        frame(true);
        assert_eq!(probe.0.borrow().1.len(), 1);
        // removing the effect repaints its region
        frame(false);
        assert_eq!(probe.0.borrow().1.len(), 2);
        assert_eq!(px(1), 0xFF0000);
        drop(renderer::deinit());
    }
}
