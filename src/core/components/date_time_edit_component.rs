//! Port of `es-core/src/components/DateTimeEditComponent.{h,cpp}`.
//!
//! Used to enter or display a specific point in time.
//!
//! `getParent()->onSizeChanged()` (after an automatic resize) goes through
//! [`component_list::notify_parent_size_changed`].

use std::rc::Rc;

use super::component_list;
use super::date_time_component::{DateTimeComponent, relative_string};
use crate::core::gui_component::{GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec2, Vec3, Vec4};
use crate::core::renderer;
use crate::core::resources::font::{
    DEFAULT_LINE_SPACING, FONT_PATH_LIGHT, Font, TextCache, font_size_medium, font_size_small,
};
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::utils::string_util;
use crate::core::utils::time_util::{self, DateTime};

/// `DateTimeEditComponent::DisplayMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    /// `DISP_DATE`
    Date,
    /// `DISP_DATE_TIME`
    DateTime,
    /// `DISP_RELATIVE_TO_NOW`
    RelativeToNow,
}

/// `dispString.substr(0, n)` (the display strings are ASCII).
fn substr(text: &str, n: usize) -> &str {
    let mut n = n.min(text.len());
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    &text[..n]
}

/// `class DateTimeEditComponent`.
pub struct DateTimeEditComponent {
    base: GuiComponentBase,

    time: DateTime,
    time_before_edit: DateTime,

    editing: bool,
    edit_index: i32,
    display_mode: DisplayMode,

    relative_update_accumulator: i32,

    text_cache: Option<TextCache>,
    /// The color last applied to `text_cache` (ES recolors it every frame).
    text_cache_color: u32,
    cursor_boxes: Vec<Vec4>,

    color: u32,
    font: Option<Rc<Font>>,
    uppercase: bool,

    auto_size: bool,
}

impl Default for DateTimeEditComponent {
    fn default() -> Self {
        Self::new(DisplayMode::Date)
    }
}

impl DateTimeEditComponent {
    /// `DateTimeEditComponent(window, dispMode = DISP_DATE)`.
    pub fn new(disp_mode: DisplayMode) -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            time: DateTime::new(),
            time_before_edit: DateTime::new(),
            editing: false,
            edit_index: 0,
            display_mode: disp_mode,
            relative_update_accumulator: 0,
            text_cache: None,
            text_cache_color: 0,
            cursor_boxes: Vec::new(),
            color: 0x777777FF,
            font: Some(Font::get(font_size_small() as i32, FONT_PATH_LIGHT)),
            uppercase: false,
            auto_size: true,
        };
        c.update_text_cache();
        c
    }

    /// `setDisplayMode`: set how the point in time will be displayed:
    ///  * `Date` - only display the date.
    ///  * `DateTime` - display both the date and the time on that date.
    ///  * `RelativeToNow` - intelligently display the point in time
    ///    relative to right now (e.g. "5 secs ago", "3 minutes ago", "1 day
    ///    ago". Automatically updates as time marches on.
    ///
    /// The initial value is `Date`.
    pub fn set_display_mode(&mut self, mode: DisplayMode) {
        self.display_mode = mode;
        self.update_text_cache();
    }

    /// `getCurrentDisplayMode`.
    fn get_current_display_mode(&self) -> DisplayMode {
        /*if(mEditing)
        {
            if(mDisplayMode == DISP_RELATIVE_TO_NOW)
            {
                //TODO: if time component == 00:00:00, return DISP_DATE, else return DISP_DATE_TIME
                return DISP_DATE;
            }
        }*/

        self.display_mode
    }

    /// `getDisplayString`.
    fn get_display_string(&self, mode: DisplayMode) -> String {
        let fmt = match mode {
            DisplayMode::Date => {
                // ES bug fixed: `Date` didn't check `NOT_A_DATE_TIME` and
                // showed the local date of time 0 (01/01/1970) for an unset
                // date; it shows nothing.
                if self.time.get_time() == time_util::NOT_A_DATE_TIME {
                    return String::new();
                }
                DateTimeComponent::get_dateformat()
            }
            DisplayMode::DateTime => {
                if self.time.get_time() == time_util::NOT_A_DATE_TIME {
                    return "unknown".to_owned();
                }
                DateTimeComponent::get_dateformat() + " %H:%M:%S"
            }
            DisplayMode::RelativeToNow => {
                //relative time
                if self.time.get_time() == time_util::NOT_A_DATE_TIME {
                    return "never".to_owned();
                }

                return relative_string(&self.time);
            }
        };

        time_util::time_to_string(self.time.get_time(), &fmt)
    }

    /// `getFont`.
    fn get_font(&self) -> Rc<Font> {
        if let Some(font) = &self.font {
            return font.clone();
        }

        Font::get(font_size_medium() as i32, Font::get_default_path())
    }

    /// `updateTextCache`.
    fn update_text_cache(&mut self) {
        let mode = self.get_current_display_mode();
        let disp_string = if self.uppercase {
            string_util::to_upper(&self.get_display_string(mode))
        } else {
            self.get_display_string(mode)
        };
        let font = self.get_font();
        let cache = font.build_text_cache_at(&disp_string, 0.0, 0.0, self.color);
        let mut cache_size = cache.metrics.size;
        self.text_cache = Some(cache);
        self.text_cache_color = self.color;

        if self.auto_size {
            // ES bug fixed (see `get_display_string`): an unset date shows
            // nothing but the component keeps the size ES gives it, the one
            // of time 0's date, so the layout around it doesn't change.
            if disp_string.is_empty() && mode == DisplayMode::Date {
                let placeholder =
                    time_util::time_to_string(0, &DateTimeComponent::get_dateformat());
                let placeholder = if self.uppercase {
                    string_util::to_upper(&placeholder)
                } else {
                    placeholder
                };
                cache_size = font.size_text(&placeholder, DEFAULT_LINE_SPACING);
            }
            self.base.set_size_raw(cache_size);

            self.auto_size = false;
            component_list::notify_parent_size_changed(self.id());
        }

        //set up cursor positions
        self.cursor_boxes.clear();

        if disp_string.is_empty() || mode == DisplayMode::RelativeToNow {
            return;
        }

        let size_text = |n: usize| font.size_text(substr(&disp_string, n), DEFAULT_LINE_SPACING);

        //month
        let mut start = Vec2::new(0.0, 0.0);
        let mut end = size_text(2);
        let mut diff = end - start;
        self.cursor_boxes
            .push(Vec4::new(start.x, start.y, diff.x, diff.y));

        //day
        start.x = size_text(3).x;
        end = size_text(5);
        diff = end - start;
        self.cursor_boxes
            .push(Vec4::new(start.x, start.y, diff.x, diff.y));

        //year
        start.x = size_text(6).x;
        end = size_text(10);
        diff = end - start;
        self.cursor_boxes
            .push(Vec4::new(start.x, start.y, diff.x, diff.y));

        //if mode == DISP_DATE_TIME do times too but I don't wanna do the logic for editing times because no one will ever use it so screw it
    }

    /// `setColor`: text color.
    pub fn set_color(&mut self, color: u32) {
        self.color = color;
        if let Some(cache) = &mut self.text_cache {
            cache.set_color(color);
            self.text_cache_color = color;
        }
    }

    /// `setFont`: font to display with. Default is
    /// `Font::get(FONT_SIZE_MEDIUM)`.
    pub fn set_font(&mut self, font: Option<Rc<Font>>) {
        self.font = font;
        self.update_text_cache();
    }

    /// `setUppercase`: force text to be uppercase when in
    /// `RelativeToNow` mode.
    pub fn set_uppercase(&mut self, uppercase: bool) {
        self.uppercase = uppercase;
        self.update_text_cache();
    }

    /// `mEditing`.
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// `mEditIndex`.
    pub fn edit_index(&self) -> i32 {
        self.edit_index
    }

    /// `mCursorBoxes`: x, y, width, height of month, day and year.
    pub fn cursor_boxes(&self) -> &[Vec4] {
        &self.cursor_boxes
    }

    /// The text cache built by the last `updateTextCache`.
    pub fn text_cache(&self) -> Option<&TextCache> {
        self.text_cache.as_ref()
    }
}

impl GuiComponent for DateTimeEditComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `setColor` (only when it changes).
    fn set_menu_color(&mut self, color: u32) {
        if self.color != color {
            self.set_color(color);
        }
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value == 0 {
            return false;
        }

        if config.is_mapped_to(crate::core::input_config::button_ok(), input) {
            if self.display_mode != DisplayMode::RelativeToNow {
                //don't allow editing for relative times
                self.editing = !self.editing;
            }

            if self.editing {
                //started editing
                self.time_before_edit = self.time.clone();

                //initialize to now if unset
                if self.time.get_time() == time_util::NOT_A_DATE_TIME {
                    self.time = DateTime::from_time(time_util::now());
                    self.update_text_cache();
                }
            }

            return true;
        }

        if self.editing {
            if config.is_mapped_to(crate::core::input_config::button_back(), input) {
                self.editing = false;
                self.time = self.time_before_edit.clone();
                self.update_text_cache();
                return true;
            }

            let mut inc_dir = 0;
            if config.is_mapped_like("up", input) || config.is_mapped_like("leftshoulder", input) {
                inc_dir = 1;
            } else if config.is_mapped_like("down", input)
                || config.is_mapped_like("rightshoulder", input)
            {
                inc_dir = -1;
            }

            if inc_dir != 0 {
                let mut new_tm = *self.time.get_time_struct();

                if self.edit_index == 0 {
                    new_tm.tm_mon += inc_dir;

                    if new_tm.tm_mon > 11 {
                        new_tm.tm_mon = 0;
                    } else if new_tm.tm_mon < 0 {
                        new_tm.tm_mon = 11;
                    }
                } else if self.edit_index == 1 {
                    let days_in_month =
                        time_util::days_in_month(new_tm.tm_year + 1900, new_tm.tm_mon + 1);
                    new_tm.tm_mday += inc_dir;

                    if new_tm.tm_mday > days_in_month {
                        new_tm.tm_mday = 1;
                    } else if new_tm.tm_mday < 1 {
                        new_tm.tm_mday = days_in_month;
                    }
                } else if self.edit_index == 2 {
                    new_tm.tm_year += inc_dir;

                    if new_tm.tm_year < 0 {
                        new_tm.tm_year = 0;
                    }
                }

                //validate day
                let days_in_month =
                    time_util::days_in_month(new_tm.tm_year + 1900, new_tm.tm_mon + 1);
                if new_tm.tm_mday > days_in_month {
                    new_tm.tm_mday = days_in_month;
                }

                self.time = DateTime::from_tm(&new_tm);

                self.update_text_cache();
                return true;
            }

            if config.is_mapped_like("right", input) {
                self.edit_index += 1;
                if self.edit_index >= self.cursor_boxes.len() as i32 {
                    self.edit_index -= 1;
                }
                return true;
            }

            if config.is_mapped_like("left", input) {
                self.edit_index -= 1;
                if self.edit_index < 0 {
                    self.edit_index += 1;
                }
                return true;
            }
        }

        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        if self.display_mode == DisplayMode::RelativeToNow {
            self.relative_update_accumulator += delta_time;
            if self.relative_update_accumulator > 1000 {
                self.relative_update_accumulator = 0;
                self.update_text_cache();
            }
        }

        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }

    /// ES quirk: ignores `isVisible()` and the children.
    fn render(&mut self, parent_trans: &Transform) {
        let mut trans = *parent_trans * self.get_transform();

        let size = self.base.size();
        let color = (self.color & 0xFFFFFF00) | u32::from(self.get_opacity());
        if let Some(cache) = &mut self.text_cache {
            // vertically center
            let off = Vec3::new(0.0, (size.y - cache.metrics.size.y) / 2.0, 0.0);
            trans.translate(off);

            renderer::set_matrix(&trans);

            let font = match &self.font {
                Some(f) => f.clone(),
                None => Font::get(font_size_medium() as i32, Font::get_default_path()),
            };

            // ES recolors the cache every frame; only the changes matter.
            if self.text_cache_color != color {
                cache.set_color(color);
                self.text_cache_color = color;
            }
            font.render_text_cache(Some(cache));

            if self.editing
                && self.edit_index >= 0
                && (self.edit_index as usize) < self.cursor_boxes.len()
            {
                let b = self.cursor_boxes[self.edit_index as usize];
                renderer::draw_rect(b.x, b.y, b.z, b.w, 0x00000022, 0x00000022);
            }
        }
    }

    fn on_size_changed(&mut self) {
        self.auto_size = false;
        self.update_text_cache();
    }

    fn set_value(&mut self, val: &str) {
        self.time = DateTime::from_iso_string(val);
        self.update_text_cache();
    }

    fn get_value(&self) -> String {
        self.time.get_iso_string().to_owned()
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        let Some(elem) = theme.get_element(view, element, "datetime") else {
            return;
        };

        // We set mAutoSize BEFORE calling GuiComponent::applyTheme because it calls
        // setSize(), which will call updateTextCache(), which will reset mSize if
        // mAutoSize == true, ignoring the theme's value.
        if properties & theme_flags::SIZE != 0 {
            self.auto_size = !elem.has("size");
        }

        apply_theme_base(self, theme, view, element, properties);

        use theme_flags::*;

        if properties & COLOR != 0 && elem.has("color") {
            self.set_color(elem.get_uint("color"));
        }

        if properties & FORCE_UPPERCASE != 0 && elem.has("forceUppercase") {
            self.set_uppercase(elem.get_bool("forceUppercase"));
        }

        let font = Font::get_from_theme(elem, properties, self.font.as_ref());
        self.set_font(font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{
        SDLK_DOWN, SDLK_LEFT, SDLK_PAGEUP, SDLK_RIGHT, SDLK_UP, SDLK_a, SDLK_b,
    };
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [
            ("a", SDLK_a),
            ("b", SDLK_b),
            ("up", SDLK_UP),
            ("down", SDLK_DOWN),
            ("left", SDLK_LEFT),
            ("right", SDLK_RIGHT),
            ("leftshoulder", SDLK_PAGEUP),
        ] {
            c.map_input(
                name,
                Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
            );
        }
        c
    }

    fn key(id: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true)
    }

    fn date(d: &DateTimeEditComponent) -> String {
        time_util::time_to_string(d.time.get_time(), "%Y-%m-%d")
    }

    #[test]
    fn display_modes_and_autosize() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut d = DateTimeEditComponent::new(DisplayMode::Date);
        // ES bug fixed: an unset date shows nothing (ES: time 0's local
        // date), and the component keeps ES's size, the one of that date
        assert_eq!(d.get_display_string(DisplayMode::Date), "");
        assert_eq!(d.text_cache().unwrap().metrics.size.x, 0.0);
        assert!(d.cursor_boxes().is_empty());
        assert_eq!(
            d.get_size(),
            d.get_font()
                .size_text(&time_util::time_to_string(0, "%m/%d/%Y"), 1.5)
        );
        // a date read back as unset (any time zone) shows nothing either
        d.set_value("not-a-date-time");
        assert_eq!(d.get_display_string(DisplayMode::Date), "");
        d.set_value("");
        assert_eq!(d.get_display_string(DisplayMode::Date), "");
        assert_eq!(d.get_display_string(DisplayMode::DateTime), "unknown");
        assert_eq!(d.get_display_string(DisplayMode::RelativeToNow), "never");

        // the first cache sizes the component (above), later ones don't
        let first = d.get_size();
        d.set_value("20200229T101112");
        assert_eq!(d.get_value(), "20200229T101112");
        assert_eq!(d.get_size(), first);
        d.set_display_mode(DisplayMode::DateTime);
        assert_eq!(
            d.get_display_string(DisplayMode::DateTime),
            "02/29/2020 10:11:12"
        );

        // cursor boxes: MM, DD, YYYY
        d.set_display_mode(DisplayMode::Date);
        let font = d.get_font();
        let w = |s: &str| font.size_text(s, 1.5).x;
        let b = d.cursor_boxes();
        assert_eq!(b.len(), 3);
        assert_eq!(
            b[0],
            Vec4::new(0.0, 0.0, w("02"), font.size_text("02", 1.5).y)
        );
        assert_eq!(b[1].x, w("02/"));
        assert_eq!(b[1].z, w("02/29") - w("02/"));
        assert_eq!(b[2].x, w("02/29/"));
        assert_eq!(b[2].z, w("02/29/2020") - w("02/29/"));

        d.set_display_mode(DisplayMode::RelativeToNow);
        assert!(d.cursor_boxes().is_empty());
        d.set_uppercase(true);
        let mut d2 = DateTimeEditComponent::new(DisplayMode::RelativeToNow);
        d2.set_uppercase(true);
        assert_eq!(d2.get_display_string(DisplayMode::RelativeToNow), "never");
    }

    #[test]
    fn editing_increments_wrap_and_cancel() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let mut d = DateTimeEditComponent::new(DisplayMode::Date);
        d.set_value("20200131T000000");
        assert!(d.input(&cfg, key(SDLK_a)));
        assert!(d.is_editing());

        // month: up from January -> February, the day is clamped to 29
        assert!(d.input(&cfg, key(SDLK_UP)));
        assert_eq!(date(&d), "2020-02-29");
        // down twice: February -> January -> December (same year)
        d.input(&cfg, key(SDLK_DOWN));
        d.input(&cfg, key(SDLK_DOWN));
        assert_eq!(date(&d), "2020-12-29");
        // leftshoulder increments too
        d.input(&cfg, key(SDLK_PAGEUP));
        assert_eq!(date(&d), "2020-01-29");

        // day: wraps within the month
        assert!(d.input(&cfg, key(SDLK_RIGHT)));
        assert_eq!(d.edit_index(), 1);
        d.input(&cfg, key(SDLK_UP));
        d.input(&cfg, key(SDLK_UP));
        d.input(&cfg, key(SDLK_UP));
        assert_eq!(date(&d), "2020-01-01");
        d.input(&cfg, key(SDLK_DOWN));
        assert_eq!(date(&d), "2020-01-31");

        // year; the index stops at the last box
        d.input(&cfg, key(SDLK_RIGHT));
        d.input(&cfg, key(SDLK_RIGHT));
        assert_eq!(d.edit_index(), 2);
        d.input(&cfg, key(SDLK_DOWN));
        assert_eq!(date(&d), "2019-01-31");
        d.input(&cfg, key(SDLK_LEFT));
        d.input(&cfg, key(SDLK_LEFT));
        d.input(&cfg, key(SDLK_LEFT));
        assert_eq!(d.edit_index(), 0);

        // b restores the value from before editing
        assert!(d.input(&cfg, key(SDLK_b)));
        assert!(!d.is_editing());
        assert_eq!(date(&d), "2020-01-31");

        // a toggles; editing an unset date starts from now
        let mut u = DateTimeEditComponent::new(DisplayMode::Date);
        u.input(&cfg, key(SDLK_a));
        assert!(u.time.get_time() > 0);
        u.input(&cfg, key(SDLK_a));
        assert!(!u.is_editing());
        // releases and unmapped keys when not editing: not consumed
        assert!(!u.input(
            &cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_UP, 0, true)
        ));
        assert!(!u.input(&cfg, key(SDLK_UP)));

        // relative times can't be edited
        let mut r = DateTimeEditComponent::new(DisplayMode::RelativeToNow);
        assert!(r.input(&cfg, key(SDLK_a)));
        assert!(!r.is_editing());
    }

    #[test]
    fn relative_mode_refreshes_every_second() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut d = DateTimeEditComponent::new(DisplayMode::RelativeToNow);
        d.set_value(&time_util::time_to_string(
            time_util::now() - 3 * 60 - 1,
            "%Y%m%dT%H%M%S",
        ));
        assert_eq!(
            d.get_display_string(DisplayMode::RelativeToNow),
            "3 minutes ago"
        );
        d.update(1000);
        assert_eq!(d.relative_update_accumulator, 1000);
        d.update(1);
        assert_eq!(d.relative_update_accumulator, 0);
    }

    #[test]
    fn render_centers_text_and_draws_the_edit_box() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let cfg = keyboard();
        let mut d = DateTimeEditComponent::new(DisplayMode::Date);
        d.set_value("20200131T000000");
        let h = d.text_cache().unwrap().metrics.size.y;
        d.set_size(200.0, h + 20.0);
        d.set_opacity(0x80);
        d.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert!(cmds.iter().all(|c| c.verts[0].col == 0x77777780));
        let top = cmds
            .iter()
            .flat_map(|c| c.verts.iter())
            .map(|v| v.pos.y)
            .fold(f32::MAX, f32::min);
        assert!(top >= 10.0);

        d.input(&cfg, key(SDLK_a));
        d.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let edit_box = cmds.last().unwrap();
        assert_eq!(edit_box.verts[0].col, 0x00000022);
        assert_eq!(edit_box.verts[0].pos, Vec2::new(0.0, 10.0));
    }
}
