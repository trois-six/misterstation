//! The `stackpanel` element of the `batocera` theme dialect (Batocera's
//! `StackPanelComponent`): themed children laid out one after the other,
//! horizontally or vertically, optionally from the end.
//!
//! Not an ES file; re-implemented from Batocera's behavior. The layout runs
//! when the theme is applied, when the size changes and after a binding
//! pass, never per frame.

use std::rc::Rc;

use super::image_component::ImageComponent;
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2};
use crate::core::theme_data::{ThemeData, ThemeElement};

/// `StackPanelComponent`.
pub struct StackPanelComponent {
    base: GuiComponentBase,
    ext: Option<Box<ThemeExt>>,
    horizontal: bool,
    reverse: bool,
    separator: f32,
}

impl Default for StackPanelComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl StackPanelComponent {
    pub fn new() -> Self {
        let mut ext = ThemeExt::new("stackpanel");
        ext.clip_children = true;
        Self {
            base: GuiComponentBase::new(),
            ext: Some(Box::new(ext)),
            horizontal: true,
            reverse: false,
            separator: 0.0,
        }
    }

    fn children(&self) -> Vec<ComponentRef> {
        self.ext.as_ref().map_or(Vec::new(), |e| e.children.clone())
    }

    /// `performLayout`.
    pub fn perform_layout(&mut self) {
        let size = self.base.size();
        let mut pos: f32 = if self.reverse {
            if self.horizontal { size.x } else { size.y }
        } else {
            0.0
        };
        let mut aligned = false;

        for child in self.children() {
            let mut c = child.borrow_mut();
            if !c.is_visible() {
                continue;
            }
            let max_size = c
                .as_any()
                .downcast_ref::<ImageComponent>()
                .is_some_and(ImageComponent::target_is_max);
            let is_image = c.as_any().is::<ImageComponent>();
            let is_text = theme_ext::as_themed_ref(&*c).is_some_and(|t| {
                matches!(
                    t.theme_type(),
                    "text" | "clock" | "batteryText" | "datetime"
                )
            });
            let origin = c.get_origin();

            if self.horizontal {
                let mut sz = c.get_size().x;
                let mut was_aligned = aligned;
                if !was_aligned {
                    if self.reverse && pos - sz < 0.0 {
                        was_aligned = true;
                        sz = pos.max(0.0);
                    } else if !self.reverse && pos + sz >= size.x {
                        was_aligned = true;
                        sz = (size.x - pos).max(0.0);
                    }
                }
                if is_image && max_size {
                    let w = c.get_size().x;
                    if let Some(img) = c.as_any_mut().downcast_mut::<ImageComponent>() {
                        img.set_max_size(w, size.y);
                    }
                } else if is_text {
                    c.set_size(0.0, size.y);
                    let w = sz.min(c.get_size().x);
                    c.set_size(w, size.y);
                    if was_aligned && c.get_size().x < sz {
                        was_aligned = false;
                    }
                } else if c.get_size() != Vec2::new(sz, size.y) {
                    c.set_size(sz, size.y);
                }
                aligned |= was_aligned;

                let cs = c.get_size();
                let p = c.get_position();
                let child_pos = if self.reverse {
                    pos - cs.x + cs.x * origin.x
                } else {
                    pos + cs.x * origin.x
                };
                if is_image && max_size {
                    c.set_position(child_pos, p.y - cs.y * origin.y + size.y * origin.y, 0.0);
                } else {
                    c.set_position(child_pos, p.y, 0.0);
                }
                if cs.x > 0.0 {
                    if self.reverse {
                        pos -= cs.x + self.separator;
                    } else {
                        pos += cs.x + self.separator;
                    }
                }
            } else {
                if is_image && max_size {
                    let h = c.get_size().y;
                    if let Some(img) = c.as_any_mut().downcast_mut::<ImageComponent>() {
                        img.set_max_size(size.x, h);
                    }
                } else if c.get_size() != Vec2::new(size.x, c.get_size().y) {
                    let h = c.get_size().y;
                    c.set_size(size.x, h);
                }
                let cs = c.get_size();
                let p = c.get_position();
                let child_pos = if self.reverse {
                    pos - cs.y + cs.y * origin.y
                } else {
                    pos + cs.y * origin.y
                };
                if is_image && max_size {
                    // Batocera quirk kept: the reversed vertical layout
                    // aligns with the height
                    let across = if self.reverse { size.y } else { size.x };
                    c.set_position(p.x - cs.x * origin.x + across * origin.x, child_pos, 0.0);
                } else {
                    c.set_position(p.x, child_pos, 0.0);
                }
                if cs.y > 0.0 {
                    if self.reverse {
                        pos -= cs.y + self.separator;
                    } else {
                        pos += cs.y + self.separator;
                    }
                }
            }
        }
    }
}

impl GuiComponent for StackPanelComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.perform_layout();
    }

    /// `update`: re-lays out when a child's size changed.
    fn update(&mut self, delta_time: i32) {
        let size_of = |s: &Self| {
            s.children()
                .iter()
                .map(|c| c.borrow())
                .filter(|c| c.is_visible())
                .fold(Vec2::ZERO, |acc, c| acc + c.get_size())
        };
        let before = size_of(self);
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        theme_ext::update_storyboard(self, delta_time);
        if let Some(ext) = &self.ext {
            theme_ext::update_children(ext, delta_time);
        }
        if size_of(self) != before {
            self.perform_layout();
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let size = self.base.size();
        let ext = self.ext.as_ref().expect("always set");
        let pre = ext.pre_transform(parent_trans, size, self.base.scale);
        let trans = pre * self.get_transform();
        if let Some(ext) = &self.ext {
            theme_ext::render_children(ext, &trans, size);
        }
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        for c in self.children() {
            c.borrow_mut().set_opacity(opacity);
        }
    }

    fn on_show(&mut self) {
        theme_ext::on_show(self);
    }

    fn on_hide(&mut self) {
        theme_ext::on_hide(self);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);
        let Some(elem) = theme.get_element(view, element, "stackpanel") else {
            return;
        };
        let scale = self.base.parent_size_or_screen();
        theme_ext::apply_shared(self, theme, elem, properties);
        self.apply_element(theme, elem, properties, scale);
    }
}

impl Themed for StackPanelComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }
    fn theme_type(&self) -> &'static str {
        "stackpanel"
    }

    fn get_property(&self, name: &str) -> Option<PropValue> {
        match name {
            "orientation" => Some(PropValue::Str(
                if self.horizontal {
                    "horizontal"
                } else {
                    "vertical"
                }
                .to_owned(),
            )),
            "reverse" => Some(PropValue::Bool(self.reverse)),
            "separator" => Some(PropValue::Float(self.separator)),
            _ => theme_ext::get_shared_property(self, name),
        }
    }

    fn apply_element(&mut self, _: &Rc<ThemeData>, elem: &ThemeElement, _: u32, scale: Vec2) {
        if elem.has("orientation") {
            self.horizontal = elem.get_string("orientation") != "vertical";
        }
        if elem.has("reverse") {
            self.reverse = elem.get_bool("reverse");
        }
        if elem.has("separator") {
            self.separator = elem.get_float("separator");
            if self.separator > 0.0 && self.separator < 1.0 {
                self.separator *= if self.horizontal { scale.y } else { scale.x };
            }
        }
        self.perform_layout();
    }

    fn on_bindings_updated(&mut self) {
        self.perform_layout();
    }
}

fn make() -> ComponentRef {
    gui_component::make(StackPanelComponent::new())
}

/// Registers `stackpanel`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<StackPanelComponent>("stackpanel", make);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::math::Vec3;

    #[test]
    fn horizontal_and_reversed_layouts() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <stackpanel name="row">
                   <pos>0 0</pos><size>0.5 0.1</size><separator>8</separator>
                   <container name="a"><size>0.1 1</size></container>
                   <container name="b"><size>0.2 1</size></container>
                 </stackpanel>
               </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "detailed");
        let mut sp = extras[0].borrow_mut();
        let sp = sp
            .as_any_mut()
            .downcast_mut::<StackPanelComponent>()
            .unwrap();
        let pos = |sp: &StackPanelComponent| -> Vec<Vec3> {
            sp.children()
                .iter()
                .map(|c| c.borrow().get_position())
                .collect()
        };
        // children sized from the panel's client size (640x72)
        assert_eq!(
            pos(sp),
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(72.0, 0.0, 0.0)]
        );
        sp.reverse = true;
        sp.perform_layout();
        assert_eq!(
            pos(sp),
            vec![
                Vec3::new(576.0, 0.0, 0.0),
                Vec3::new(568.0 - 128.0, 0.0, 0.0)
            ]
        );
    }
}
