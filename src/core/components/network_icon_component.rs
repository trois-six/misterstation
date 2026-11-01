//! The `networkIcon` element of the `batocera` theme dialect (Batocera's
//! `NetworkIconComponent`): an image shown while the device is connected
//! (and `ShowNetworkIndicator` is on).
//!
//! Not an ES file; re-implemented from Batocera's behavior. The state comes
//! from [`system_status::network_connected`] (a default route, cached a
//! few seconds) when frames run. There is no plane mode on MiSTerStation's
//! targets: `planemodeIcon` is read but never shown.

use std::rc::Rc;

use super::image_component::ImageComponent;
use super::system_status;
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2};
use crate::core::resources::resource_manager;
use crate::core::theme_data::{self, ThemeData, ThemeElement};

/// `NetworkIconComponent`.
pub struct NetworkIconComponent {
    image: ImageComponent,
    network_icon: String,
    planemode_icon: String,
    shown: Option<bool>,
}

impl Default for NetworkIconComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkIconComponent {
    pub fn new() -> Self {
        let mut image = ImageComponent::new();
        image.set_visible(false);
        Self {
            image,
            network_icon: String::new(),
            planemode_icon: String::new(),
            shown: None,
        }
    }

    fn show(&mut self, connected: bool) {
        if self.shown == Some(connected) {
            return;
        }
        self.shown = Some(connected);
        self.image.set_visible(connected);
        if connected {
            let path = self.network_icon.clone();
            self.image.set_image(&path, false);
        }
    }
}

impl GuiComponent for NetworkIconComponent {
    fn base(&self) -> &GuiComponentBase {
        self.image.base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.image.base_mut()
    }
    fn get_size(&self) -> Vec2 {
        self.image.get_size()
    }
    fn on_size_changed(&mut self) {
        self.image.on_size_changed();
    }
    fn set_opacity(&mut self, opacity: u8) {
        self.image.set_opacity(opacity);
    }

    fn update(&mut self, delta_time: i32) {
        self.image.update(delta_time);
        let indicator = theme_data::environment()
            .setting("ShowNetworkIndicator")
            .is_none_or(|s| crate::core::theme_data::expr::to_boolean(&s));
        self.show(indicator && system_status::network_connected());
    }

    fn render(&mut self, parent_trans: &Transform) {
        self.image.render(parent_trans);
    }

    fn on_show(&mut self) {
        self.image.on_show();
    }

    fn on_hide(&mut self) {
        self.image.on_hide();
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);
        let Some(elem) = theme.get_element(view, element, "networkIcon") else {
            return;
        };
        let scale = self.base().parent_size_or_screen();
        self.apply_element(theme, elem, properties, scale);
        theme_ext::apply_shared(self, theme, elem, properties);
        // visible only while connected
        self.shown = None;
        self.image.set_visible(false);
    }
}

impl Themed for NetworkIconComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.image.theme_ext()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        self.image.theme_ext_slot()
    }
    fn theme_type(&self) -> &'static str {
        "networkIcon"
    }
    fn get_property(&self, name: &str) -> Option<PropValue> {
        Themed::get_property(&self.image, name)
    }
    fn set_property(&mut self, name: &str, value: &PropValue) {
        Themed::set_property(&mut self.image, name, value);
    }
    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        self.image
            .apply_theme_element(theme, elem, properties, scale);
        let exists =
            |name: &str| elem.has(name) && resource_manager::file_exists(elem.get_string(name));
        if exists("networkIcon") {
            self.network_icon = elem.get_string("networkIcon").to_owned();
        } else if exists("path") {
            self.network_icon = elem.get_string("path").to_owned();
        }
        if exists("planemodeIcon") {
            self.planemode_icon = elem.get_string("planemodeIcon").to_owned();
        }
    }
}

fn make() -> ComponentRef {
    gui_component::make(NetworkIconComponent::new())
}

/// Registers `networkIcon`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<NetworkIconComponent>("networkIcon", make);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_only_while_connected() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let mut n = NetworkIconComponent::new();
        assert!(!n.image.is_visible());
        n.show(true);
        assert!(n.image.is_visible());
        n.show(false);
        assert!(!n.image.is_visible());
    }
}
