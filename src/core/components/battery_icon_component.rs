//! The `batteryIcon` element of the `batocera` theme dialect (Batocera's
//! `BatteryIconComponent`): an image picked by the battery level
//! (`incharge`, `full`, `at75`, `at50`, `at25`, `empty`), hidden without a
//! battery or when the `ShowBattery` setting is empty.
//!
//! Not an ES file; re-implemented from Batocera's behavior. Batocera's
//! default icons (`:/battery/*.svg`) are not bundled: a theme provides the
//! paths. The level is read through [`system_status::battery`] (cached a
//! few seconds) when frames run.

use std::rc::Rc;

use super::image_component::ImageComponent;
use super::system_status::{self, BatteryInfo};
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2};
use crate::core::resources::resource_manager;
use crate::core::theme_data::{self, ThemeData, ThemeElement};

/// `BatteryIconComponent`.
#[derive(Default)]
pub struct BatteryIconComponent {
    image: ImageComponent,
    incharge: String,
    full: String,
    at75: String,
    at50: String,
    at25: String,
    empty: String,
    shown: Option<BatteryInfo>,
}

impl BatteryIconComponent {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn image(&self) -> &ImageComponent {
        &self.image
    }

    /// The icon for a battery state.
    pub fn icon_for(&self, info: BatteryInfo) -> &str {
        if info.is_charging && !self.incharge.is_empty() {
            &self.incharge
        } else if info.level > 75 && !self.full.is_empty() {
            &self.full
        } else if info.level > 50 && !self.at75.is_empty() {
            &self.at75
        } else if info.level > 25 && !self.at50.is_empty() {
            &self.at50
        } else if info.level > 5 && !self.at25.is_empty() {
            &self.at25
        } else {
            &self.empty
        }
    }

    fn show(&mut self, info: BatteryInfo) {
        if self.shown == Some(info) {
            return;
        }
        self.shown = Some(info);
        self.image.set_visible(info.has_battery);
        if info.has_battery {
            let path = self.icon_for(info).to_owned();
            self.image.set_image(&path, false);
        }
    }
}

impl GuiComponent for BatteryIconComponent {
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
        let shown = theme_data::environment()
            .setting("ShowBattery")
            .is_none_or(|s| !s.is_empty());
        let info = if shown {
            system_status::battery()
        } else {
            BatteryInfo::default()
        };
        self.show(info);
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
        let Some(elem) = theme.get_element(view, element, "batteryIcon") else {
            return;
        };
        let scale = self.base().parent_size_or_screen();
        self.apply_element(theme, elem, properties, scale);
        theme_ext::apply_shared(self, theme, elem, properties);
    }
}

impl Themed for BatteryIconComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.image.theme_ext()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        self.image.theme_ext_slot()
    }
    fn theme_type(&self) -> &'static str {
        "batteryIcon"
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
        let path = |name: &str| {
            (elem.has(name) && resource_manager::file_exists(elem.get_string(name)))
                .then(|| elem.get_string(name).to_owned())
        };
        for (field, name) in [
            (&mut self.incharge, "incharge"),
            (&mut self.full, "full"),
            (&mut self.at75, "at75"),
            (&mut self.at50, "at50"),
            (&mut self.at25, "at25"),
            (&mut self.empty, "empty"),
        ] {
            if let Some(p) = path(name) {
                *field = p;
            }
        }
        self.shown = None;
    }
}

fn make() -> ComponentRef {
    gui_component::make(BatteryIconComponent::new())
}

/// Registers `batteryIcon`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<BatteryIconComponent>("batteryIcon", make);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_by_level() {
        let mut b = BatteryIconComponent::new();
        b.full = "f".into();
        b.at50 = "50".into();
        b.empty = "e".into();
        let at = |level, is_charging| BatteryInfo {
            has_battery: true,
            level,
            is_charging,
        };
        assert_eq!(b.icon_for(at(90, false)), "f");
        // no at75 icon: falls to the next one that exists
        assert_eq!(b.icon_for(at(60, false)), "50");
        assert_eq!(b.icon_for(at(30, false)), "50");
        assert_eq!(b.icon_for(at(3, false)), "e");
        // no charging icon
        assert_eq!(b.icon_for(at(90, true)), "f");
    }
}
