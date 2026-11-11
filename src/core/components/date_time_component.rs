//! Port of `es-core/src/components/DateTimeComponent.{h,cpp}`.
//!
//! Used to display date times.
//!
//! ES derives it from `TextComponent` and overrides the virtual
//! `onTextChanged` to set `mText` to the formatted date first. Here the
//! component wraps a [`TextComponent`] (reachable through `Deref`, like
//! the inherited members) and installs a
//! [`TextComponent::set_text_provider`] hook computing that string from
//! the shared date state. Every `TextComponent` override of a
//! `GuiComponent` virtual is forwarded to the inner component.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use super::text_component::{self, TextComponent};
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::locale::{self, tr};
#[cfg(test)]
use crate::core::math::Vec3;
use crate::core::math::{Transform, Vec2};
use crate::core::resources::font::{Alignment, Font};
use crate::core::theme_data::{ThemeData, ThemeElement, theme_flags};
use crate::core::utils::time_util::{self, DateTime, Duration};

/// The members `DateTimeComponent` adds to `TextComponent`, shared with the
/// text provider.
struct DateTimeState {
    time: DateTime,
    format: String,
    display_relative: bool,
}

impl DateTimeState {
    /// `getDisplayString`.
    fn get_display_string(&self) -> String {
        if self.time.get_time() == time_util::blank_date() {
            return String::new();
        }

        if self.display_relative {
            //relative time
            if self.time.get_time() == time_util::NOT_A_DATE_TIME {
                return tr("never").to_owned();
            }

            return relative_string(&self.time);
        }

        if self.time.get_time() == time_util::NOT_A_DATE_TIME {
            return tr("unknown").to_owned();
        }

        time_util::time_to_string(self.time.get_time(), &self.format)
    }
}

/// The "N days/hours/minutes/seconds ago" string of `getDisplayString`
/// (shared with `DateTimeEditComponent`).
pub(crate) fn relative_string(time: &DateTime) -> String {
    let now = DateTime::from_time(time_util::now());
    let dur = Duration::new(now.get_time() - time.get_time());

    // ES quirk: the plural is used above 1 ("0 second ago"); ES prints the
    // unsigned fields with "%d" (the messages are written out in each
    // call so that scripts/gen-locale.py finds them)
    let text = |template: &str, n: u32| locale::fmt(template, &[&(n as i32)]);
    let (days, hours) = (dur.get_days(), dur.get_hours());
    let (minutes, seconds) = (dur.get_minutes(), dur.get_seconds());
    if days > 0 {
        let t = locale::ngettext_above_one("{} day ago", "{} days ago", u64::from(days));
        text(t, days)
    } else if hours > 0 {
        let t = locale::ngettext_above_one("{} hour ago", "{} hours ago", u64::from(hours));
        text(t, hours)
    } else if minutes > 0 {
        let t = locale::ngettext_above_one("{} minute ago", "{} minutes ago", u64::from(minutes));
        text(t, minutes)
    } else {
        let t = locale::ngettext_above_one("{} second ago", "{} seconds ago", u64::from(seconds));
        text(t, seconds)
    }
}

/// `class DateTimeComponent : public TextComponent`.
pub struct DateTimeComponent {
    text: TextComponent,
    state: Rc<RefCell<DateTimeState>>,
}

impl Default for DateTimeComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl DateTimeComponent {
    /// `DateTimeComponent(window)`.
    pub fn new() -> Self {
        Self::from_text(TextComponent::new())
    }

    /// `DateTimeComponent(window, text, font, color, align, pos, size,
    /// bgcolor)`.
    #[cfg(test)]
    pub fn new_ex(
        text: &str,
        font: Rc<Font>,
        color: u32,
        align: Alignment,
        pos: Vec3,
        size: Vec2,
        bgcolor: u32,
    ) -> Self {
        Self::from_text(TextComponent::new_ex(
            text, font, color, align, pos, size, bgcolor,
        ))
    }

    /// `DateTimeComponent(window, text, font)` with ES's defaults (black,
    /// left aligned, at the origin, autosized, no background).
    #[cfg(test)]
    pub fn with_text(text: &str, font: Rc<Font>) -> Self {
        Self::new_ex(
            text,
            font,
            0x000000FF,
            Alignment::Left,
            Vec3::ZERO,
            Vec2::ZERO,
            0x00000000,
        )
    }

    /// The constructor bodies: `mDisplayRelative(false)`,
    /// `setFormat(getDateformat())`.
    fn from_text(mut text: TextComponent) -> Self {
        let state = Rc::new(RefCell::new(DateTimeState {
            time: DateTime::new(),
            format: String::new(),
            display_relative: false,
        }));
        let s = state.clone();
        text.set_text_provider(Some(Box::new(move || s.borrow().get_display_string())));
        let mut c = Self { text, state };
        // Batocera (T2): the language's date format (ES's in English)
        c.set_format(locale::date_format());
        c
    }

    /// `setFormat`.
    pub fn set_format(&mut self, format: &str) {
        self.state.borrow_mut().format = format.to_owned();
        self.on_text_changed();
    }

    /// `setDisplayRelative`.
    pub fn set_display_relative(&mut self, display_relative: bool) {
        self.state.borrow_mut().display_relative = display_relative;
        self.on_text_changed();
    }

    /// `getDateformat`.
    pub fn get_dateformat() -> String {
        "%m/%d/%Y".to_owned()
    }

    /// `getDateformatTip`.
    pub fn get_dateformat_tip() -> String {
        "MM/DD/YYYY".to_owned()
    }

    /// `onTextChanged`: `mText = getDisplayString()` (the provider), then
    /// `TextComponent::onTextChanged`.
    fn on_text_changed(&mut self) {
        self.text.on_text_changed();
    }
}

impl Deref for DateTimeComponent {
    type Target = TextComponent;
    fn deref(&self) -> &TextComponent {
        &self.text
    }
}

impl DerefMut for DateTimeComponent {
    fn deref_mut(&mut self) -> &mut TextComponent {
        &mut self.text
    }
}

impl GuiComponent for DateTimeComponent {
    fn base(&self) -> &GuiComponentBase {
        self.text.base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.text.base_mut()
    }

    // TextComponent's overrides ------------------------------------------

    fn on_size_changed(&mut self) {
        self.text.on_size_changed();
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.text.set_opacity(opacity);
    }

    fn get_opacity(&self) -> u8 {
        self.text.get_opacity()
    }

    // DateTimeComponent's overrides --------------------------------------

    fn render(&mut self, parent_trans: &Transform) {
        self.text.render(parent_trans);
    }

    fn update(&mut self, delta_time: i32) {
        self.text.update(delta_time);
    }

    fn on_show(&mut self) {
        self.text.on_show();
    }

    fn on_hide(&mut self) {
        self.text.on_hide();
    }

    fn set_value(&mut self, val: &str) {
        self.state.borrow_mut().time = DateTime::from_iso_string(val);
        self.on_text_changed();
    }

    fn get_value(&self) -> String {
        self.state.borrow().time.get_iso_string().to_owned()
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);

        use theme_flags::*;

        let Some(elem) = theme.get_element(view, element, "datetime") else {
            return;
        };

        if elem.has("displayRelative") {
            self.set_display_relative(elem.get_bool("displayRelative"));
        }

        if elem.has("format") {
            self.set_format(elem.get_string("format"));
        }

        if properties & COLOR != 0 && elem.has("color") {
            self.text.set_color(elem.get_uint("color"));
        }

        self.text.set_render_background(false);
        if properties & COLOR != 0 && elem.has("backgroundColor") {
            self.text
                .set_background_color(elem.get_uint("backgroundColor"));
            self.text.set_render_background(true);
        }

        if properties & ALIGNMENT != 0 && elem.has("alignment") {
            let str = elem.get_string("alignment");
            match str {
                "left" => self.text.set_horizontal_alignment(Alignment::Left),
                "center" => self.text.set_horizontal_alignment(Alignment::Center),
                "right" => self.text.set_horizontal_alignment(Alignment::Right),
                _ => log::error!("Unknown text alignment string: {str}"),
            }
        }

        if properties & FORCE_UPPERCASE != 0 && elem.has("forceUppercase") {
            self.text.set_uppercase(elem.get_bool("forceUppercase"));
        }

        if properties & LINE_SPACING != 0 && elem.has("lineSpacing") {
            self.text.set_line_spacing(elem.get_float("lineSpacing"));
        }

        let font = Font::get_from_theme(elem, properties, self.text.get_font().as_ref());
        self.text.set_font(font);

        if theme.is_batocera() {
            theme_ext::apply_shared(self, theme, elem, properties);
        }
    }
}

impl Themed for DateTimeComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.text.theme_ext()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        self.text.theme_ext_slot()
    }
    fn theme_type(&self) -> &'static str {
        "datetime"
    }
    fn get_property(&self, name: &str) -> Option<PropValue> {
        match name {
            "value" => Some(PropValue::Str(self.get_value())),
            _ => text_component::text_get_property(&self.text, name),
        }
    }
    fn set_property(&mut self, name: &str, value: &PropValue) {
        match (name, value) {
            ("value", PropValue::Str(s)) => self.set_value(s),
            _ => {
                if !text_component::text_set_property(&mut self.text, name, value) {
                    theme_ext::set_shared_property(self, name, value);
                }
            }
        }
    }
    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        _: Vec2,
    ) {
        if elem.has("displayRelative") {
            self.set_display_relative(elem.get_bool("displayRelative"));
        }
        if elem.has("format") {
            self.set_format(elem.get_string("format"));
        }
        self.text.apply_text_element(theme, elem, properties);
    }
}

fn make_extra() -> ComponentRef {
    gui_component::make(DateTimeComponent::new())
}

/// Registers `datetime` (Batocera creates date extras).
pub fn register_theme_extra() {
    theme_ext::register_kind::<DateTimeComponent>("datetime", make_extra);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::resources::font::FONT_PATH_REGULAR;

    #[test]
    fn displays_formatted_unknown_blank_and_relative_times() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut d = DateTimeComponent::new();
        // time 0: NOT_A_DATE_TIME
        assert_eq!(d.text(), "unknown");
        assert_eq!(d.get_value(), "00000000T000000");

        d.set_value("20190812T153000");
        assert_eq!(d.text(), "08/12/2019");
        assert_eq!(d.get_value(), "20190812T153000");
        d.set_format("%Y-%m-%d %H:%M");
        assert_eq!(d.text(), "2019-08-12 15:30");
        // the cache follows the text
        let font = d.get_font().unwrap();
        assert_eq!(
            d.text_cache().unwrap().metrics.size,
            font.size_text("2019-08-12 15:30", 1.5)
        );

        // BLANK_DATE (1970-01-02 local): empty
        let blank = time_util::time_to_string(time_util::blank_date(), "%Y%m%dT%H%M%S");
        d.set_value(&blank);
        assert_eq!(d.text(), "");
        assert!(d.text_cache().is_none());

        d.set_display_relative(true);
        d.set_value("19700101T000000");
        assert_eq!(d.text(), "never");
        let two_days_ago =
            time_util::time_to_string(time_util::now() - 2 * 86400 - 5, "%Y%m%dT%H%M%S");
        d.set_value(&two_days_ago);
        assert_eq!(d.text(), "2 days ago");
        let hour_ago = time_util::time_to_string(time_util::now() - 3600 - 5, "%Y%m%dT%H%M%S");
        d.set_value(&hour_ago);
        assert_eq!(d.text(), "1 hour ago");

        // setText is overridden by the date on the next text change
        d.set_text("hello");
        assert_eq!(d.text(), "1 hour ago");
    }

    #[test]
    fn constructor_with_text_and_theme() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let font = Font::get(20, FONT_PATH_REGULAR);
        let mut d = DateTimeComponent::with_text("ignored", font);
        assert_eq!(d.text(), "unknown");

        let theme = test_util::theme(
            r#"<view name="detailed">
                <datetime name="md_releasedate">
                    <format>%Y</format>
                    <color>FF0000FF</color>
                    <forceUppercase>true</forceUppercase>
                    <pos>0.5 0.5</pos>
                </datetime>
                <datetime name="md_lastplayed">
                    <displayRelative>true</displayRelative>
                </datetime>
            </view>"#,
        );
        d.apply_theme(&theme, "detailed", "md_releasedate", theme_flags::ALL);
        d.set_value("20190812T153000");
        assert_eq!(d.text(), "2019");
        assert_eq!(d.get_opacity(), 0xFF);
        assert_eq!(d.get_position(), Vec3::new(640.0, 360.0, 0.0));
        assert_eq!(
            d.text_cache().unwrap().vertex_lists().next().unwrap()[0].col,
            0xFF0000FF
        );

        let mut r = DateTimeComponent::new();
        r.apply_theme(&theme, "detailed", "md_lastplayed", theme_flags::ALL);
        assert_eq!(r.text(), "never");
    }
}
