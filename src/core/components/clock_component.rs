//! The `clock` element of the `batocera` theme dialect (Batocera's
//! `ClockComponent`, a text showing the time).
//!
//! Not an ES file; re-implemented from Batocera's behavior. Batocera
//! re-renders the text every second; here the text changes once a minute
//! and the main loop is woken at the next minute (a deadline, no thread or
//! timer), so a static screen with a clock stays idle in between.

use std::rc::Rc;

use super::text_component::{self, TextComponent};
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2};
use crate::core::power_saver;
use crate::core::theme_data::{self, ThemeData, ThemeElement};
use crate::core::utils::time_util;

/// The text a clock shows at `now` (seconds since the epoch, local time):
/// empty before 2001 (a board without a real-time clock and no network
/// has no meaningful time).
pub fn clock_text(now: time_util::TimeT, mode_12: bool) -> String {
    // 2001-01-01
    if now < 978_307_200 {
        return String::new();
    }
    time_util::time_to_string(now, if mode_12 { "%I:%M %p" } else { "%H:%M" })
}

/// `ClockComponent`.
pub struct ClockComponent {
    text: TextComponent,
    /// The minute shown (`now / 60`), to change the text once a minute.
    minute: i64,
}

impl Default for ClockComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockComponent {
    pub fn new() -> Self {
        Self {
            text: TextComponent::new(),
            minute: i64::MIN,
        }
    }

    pub fn text(&self) -> &TextComponent {
        &self.text
    }

    /// Updates the text when the minute changed; returns the milliseconds
    /// to the next minute.
    fn refresh(&mut self, now: time_util::TimeT, mode_12: bool) -> i32 {
        let minute = now.div_euclid(60);
        if minute != self.minute {
            self.minute = minute;
            let text = clock_text(now, mode_12);
            // keep a themed width, autosize otherwise
            let size = self.text.base().size();
            self.text.set_text(&text);
            if size.x != 0.0 && self.text.base().size().x != size.x {
                self.text.set_size_v(size);
            }
        }
        ((60 - now.rem_euclid(60)) * 1000) as i32
    }
}

impl GuiComponent for ClockComponent {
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
        let env = theme_data::environment();
        self.text.set_visible(env.draw_clock);
        if !env.draw_clock {
            return;
        }
        let next = self.refresh(time_util::now(), env.clock_mode_12);
        power_saver::wake_in(next);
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
        let Some(elem) = theme.get_element(view, element, "clock") else {
            return;
        };
        let scale = self.base().parent_size_or_screen();
        self.apply_element(theme, elem, properties, scale);
        theme_ext::apply_shared(self, theme, elem, properties);
    }
}

impl Themed for ClockComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.text.theme_ext()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        self.text.theme_ext_slot()
    }
    fn theme_type(&self) -> &'static str {
        "clock"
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
        self.minute = i64::MIN;
    }
}

fn make() -> ComponentRef {
    gui_component::make(ClockComponent::new())
}

/// Registers `clock`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<ClockComponent>("clock", make);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_changes_once_a_minute() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        assert_eq!(clock_text(1000, false), "");
        let mut c = ClockComponent::new();
        // 2021-06-01 is well after 2001
        let t = 1_622_505_600 + 30;
        assert_eq!(c.refresh(t, false), 30_000);
        let first = c.text.text().to_owned();
        assert_eq!(first.len(), 5, "{first}");
        assert_eq!(c.refresh(t + 10, false), 20_000);
        assert_eq!(c.text.text(), first);
        c.refresh(t + 30, false);
        assert_ne!(c.text.text(), first);
        let mut c12 = ClockComponent::new();
        c12.refresh(t, true);
        assert!(c12.text.text().ends_with('M'), "{}", c12.text.text());
    }
}
