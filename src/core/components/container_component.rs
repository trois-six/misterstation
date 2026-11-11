//! The `container` element of the `batocera` theme dialect: a plain
//! `GuiComponent` whose themed children are laid out in its client
//! rectangle (Batocera creates a bare `GuiComponent` for it). Also the
//! root of item templates.
//!
//! Not an ES file; re-implemented from Batocera's behavior. Exists only
//! for `batocera` themes that use it.

use std::rc::Rc;

use super::theme_ext::{self, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::theme_data::{ThemeData, ThemeElement};

/// `container`.
#[derive(Default)]
pub struct ContainerComponent {
    base: GuiComponentBase,
    ext: Option<Box<ThemeExt>>,
}

impl ContainerComponent {
    pub fn new() -> Self {
        Self::default()
    }

    /// The themed children.
    #[cfg(test)]
    pub fn children(&self) -> &[ComponentRef] {
        self.themed_children()
    }

    fn themed_children(&self) -> &[ComponentRef] {
        self.ext.as_ref().map_or(&[], |e| &e.children)
    }
}

impl GuiComponent for ContainerComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        theme_ext::update_storyboard(self, delta_time);
        if let Some(ext) = &self.ext {
            theme_ext::update_children(ext, delta_time);
        }
    }

    /// `GuiComponent::render` (Batocera): children in the client rectangle,
    /// clipped to the component with `clipChildren`, or to `clipRect`.
    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let size = self.base.size();
        let pre = self.ext.as_ref().map_or(*parent_trans, |e| {
            e.pre_transform(parent_trans, size, self.base.scale)
        });
        let trans = pre * self.get_transform();
        let Some(ext) = &self.ext else {
            self.base.render_children(&trans);
            return;
        };
        let clipped = !ext.clip_children && ext.begin_clip();
        self.base.render_children(&trans);
        theme_ext::render_children(ext, &trans, size);
        if clipped {
            renderer::pop_clip_rect();
        }
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.base.set_children_opacity(opacity);
        if let Some(ext) = &self.ext {
            for c in &ext.children {
                c.borrow_mut().set_opacity(opacity);
            }
        }
    }

    fn on_show(&mut self) {
        self.base.show_children();
        theme_ext::on_show(self);
    }

    fn on_hide(&mut self) {
        self.base.hide_children();
        theme_ext::on_hide(self);
    }

    // The themed children are Batocera's children: they learn about the
    // top window and the screensaver too (an item template's video stops
    // under a menu)
    fn top_window(&mut self, is_top: bool) {
        for c in self.base.children.iter().chain(self.themed_children()) {
            c.borrow_mut().top_window(is_top);
        }
    }

    fn on_screen_saver_activate(&mut self) {
        for c in self.base.children.iter().chain(self.themed_children()) {
            c.borrow_mut().on_screen_saver_activate();
        }
    }

    fn on_screen_saver_deactivate(&mut self) {
        for c in self.base.children.iter().chain(self.themed_children()) {
            c.borrow_mut().on_screen_saver_deactivate();
        }
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);
        let Some(elem) = theme.get_element(view, element, "") else {
            return;
        };
        if theme.is_batocera() {
            theme_ext::apply_shared(self, theme, elem, properties);
        }
    }
}

impl Themed for ContainerComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }
    fn theme_type(&self) -> &'static str {
        "container"
    }
    fn apply_element(&mut self, _: &Rc<ThemeData>, _: &ThemeElement, _: u32, _: Vec2) {}
}

fn make() -> ComponentRef {
    gui_component::make(ContainerComponent::new())
}

/// Registers `container`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<ContainerComponent>("container", make);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::components::text_component::TextComponent;
    use crate::core::math::Vec3;

    fn batocera_theme(body: &str) -> Rc<ThemeData> {
        test_util::theme_batocera(body)
    }

    #[test]
    fn children_are_laid_out_in_the_client_rect() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let rec = Recorder::install(1280, 720);
        let theme = batocera_theme(
            r#"<view name="detailed">
                 <container name="box">
                   <pos>0.5 0.5</pos><size>0.25 0.5</size><padding>10 20 10 20</padding>
                   <text name="label"><pos>0 0</pos><size>1 0.5</size><text>Hi</text></text>
                 </container>
               </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "detailed");
        assert_eq!(extras.len(), 1);
        {
            let c = extras[0].borrow();
            let box_ = c.as_any().downcast_ref::<ContainerComponent>().unwrap();
            assert_eq!(box_.get_position(), Vec3::new(640.0, 360.0, 0.0));
            assert_eq!(box_.children().len(), 1);
            let label = box_.children()[0].borrow();
            let label = label.as_any().downcast_ref::<TextComponent>().unwrap();
            // client rect: (10, 20) - (310, 340)
            assert_eq!(label.get_position(), Vec3::new(10.0, 20.0, 0.0));
            assert_eq!(label.get_size(), Vec2::new(300.0, 160.0));
            assert_eq!(label.text(), "Hi");
        }
        extras[0].borrow_mut().render(&Transform::IDENTITY);
        assert!(!rec.frame().is_empty());
    }
}
