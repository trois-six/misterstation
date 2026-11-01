//! The `batteryText` element of the `batocera` theme dialect (Batocera's
//! `BatteryTextComponent`): the battery level as `57%`, hidden without a
//! battery or when the `ShowBattery` setting is not `text`.
//!
//! Not an ES file; re-implemented from Batocera's behavior. The level is
//! read through [`system_status::battery`] (cached a few seconds) when
//! frames run; nothing runs on an idle screen.

use std::rc::Rc;

use super::system_status::{self, BatteryInfo};
use super::text_component::{self, TextComponent};
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2};
use crate::core::theme_data::{self, ThemeData, ThemeElement};

/// `BatteryTextComponent`.
pub struct BatteryTextComponent {
    text: TextComponent,
    shown: Option<BatteryInfo>,
}

impl Default for BatteryTextComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl BatteryTextComponent {
    pub fn new() -> Self {
        Self {
            text: TextComponent::new(),
            shown: None,
        }
    }

    pub fn text(&self) -> &TextComponent {
        &self.text
    }

    /// Shows `info` (`update` once the state changed).
    fn show(&mut self, info: BatteryInfo) {
        if self.shown == Some(info) {
            return;
        }
        self.shown = Some(info);
        self.text.set_visible(info.has_battery && info.level >= 0);
        let size = self.text.base().size();
        self.text.set_text(&format!("{}%", info.level));
        if size.x != 0.0 && self.text.base().size().x != size.x {
            self.text.set_size_v(size);
        }
    }
}

impl GuiComponent for BatteryTextComponent {
    fn base(&self) -> &GuiComponentBase {
        self.text.base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.text.base_mut()
    }

    fn on_size_changed(&mut self) {
        self.text.on_size_changed();
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.text.set_opacity(opacity);
    }

    fn get_opacity(&self) -> u8 {
        self.text.get_opacity()
    }

    fn update(&mut self, delta_time: i32) {
        self.text.update(delta_time);
        let shown = theme_data::environment()
            .setting("ShowBattery")
            .is_none_or(|s| s == "text");
        let info = if shown {
            system_status::battery()
        } else {
            BatteryInfo::default()
        };
        self.show(info);
    }

    fn render(&mut self, parent_trans: &Transform) {
        self.text.render(parent_trans);
    }

    fn on_show(&mut self) {
        self.text.on_show();
    }

    fn on_hide(&mut self) {
        self.text.on_hide();
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);
        let Some(elem) = theme.get_element(view, element, "batteryText") else {
            return;
        };
        let scale = self.base().parent_size_or_screen();
        self.apply_element(theme, elem, properties, scale);
        theme_ext::apply_shared(self, theme, elem, properties);
    }
}

impl Themed for BatteryTextComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.text.theme_ext()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        self.text.theme_ext_slot()
    }
    fn theme_type(&self) -> &'static str {
        "batteryText"
    }
    fn get_property(&self, name: &str) -> Option<PropValue> {
        text_component::text_get_property(&self.text, name)
    }
    fn set_property(&mut self, name: &str, value: &PropValue) {
        if !text_component::text_set_property(&mut self.text, name, value) {
            theme_ext::set_shared_property(self, name, value);
        }
    }
    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        _: Vec2,
    ) {
        self.text.apply_text_element(theme, elem, properties);
        self.shown = None;
    }
}

fn make() -> ComponentRef {
    gui_component::make(BatteryTextComponent::new())
}

/// Registers `batteryText`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<BatteryTextComponent>("batteryText", make);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_text_and_visibility() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let mut b = BatteryTextComponent::new();
        b.show(BatteryInfo::default());
        assert!(!b.text.is_visible());
        b.show(BatteryInfo {
            has_battery: true,
            level: 42,
            is_charging: false,
        });
        assert!(b.text.is_visible());
        assert_eq!(b.text.text(), "42%");
    }
}
