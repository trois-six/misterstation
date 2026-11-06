//! Port of `es-core/src/components/SliderComponent.{h,cpp}`.
//!
//! Used to display/edit a value between some min and max values.
//!
//! Batocera: the menu theme's knob image (`Icons.knob`), text font and
//! color (`mColor`: the line, the value and the knob's tint, recolored on
//! the selected row by `setColor`). With a RetroPie theme: ES's knob,
//! untinted, and ES's grey.

use std::rc::Rc;

use super::image_component::ImageComponent;
use super::menu_theme::menu_theme;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::Transform;
use crate::core::renderer;
use crate::core::resources::font::{DEFAULT_LINE_SPACING, FONT_PATH_LIGHT, Font, TextCache};

const MOVE_REPEAT_DELAY: i32 = 500;
const MOVE_REPEAT_RATE: i32 = 40;

/// The slider's width, a share of the screen's: ES's 15 %; Batocera (a
/// `batocera` menu theme, or any theme on a Batocera installation) on a
/// small output (`isSmallScreen`), 25 %.
fn slider_width_share(themed: bool) -> f32 {
    if themed && crate::core::theme_data::environment().small_screen {
        0.25
    } else {
        0.15
    }
}

/// `class SliderComponent`.
pub struct SliderComponent {
    base: GuiComponentBase,

    min: f32,
    max: f32,
    value: f32,
    single_increment: f32,
    move_rate: f32,
    move_accumulator: i32,

    knob: ImageComponent,

    suffix: String,
    font: Option<Rc<Font>>,
    value_cache: Option<TextCache>,

    /// `mColor` (Batocera): the menu theme's text color (ES's
    /// `0x777777FF`).
    color: u32,
    /// The knob is tinted with `color` (a `batocera` menu theme).
    tint_knob: bool,
}

impl SliderComponent {
    /// `SliderComponent(window, min, max, increment, suffix)`: minimum value
    /// (far left of the slider), maximum value (far right of the slider),
    /// increment size (how much just pressing L/R moves by), unit to
    /// display (optional).
    pub fn new(min: f32, max: f32, increment: f32, suffix: &str) -> Self {
        debug_assert!((min - max) != 0.0);

        let mut c = Self {
            base: GuiComponentBase::new(),
            min,
            max,
            // some sane default value
            value: (max + min) / 2.0,
            single_increment: increment,
            move_rate: 0.0,
            move_accumulator: 0,
            knob: ImageComponent::new(),
            suffix: suffix.to_owned(),
            font: None,
            value_cache: None,
            color: 0x777777FF,
            tint_knob: false,
        };

        let theme = menu_theme();
        c.color = theme.text_color;
        c.tint_knob = theme.themed;

        c.knob.set_origin(0.5, 0.5);
        c.knob.set_image(&theme.icons.knob, false);
        if c.tint_knob {
            c.knob.set_color_shift(c.color);
        }

        c.set_size(
            renderer::get_screen_width() as f32
                * slider_width_share(theme.themed || crate::core::installation::is_batocera()),
            theme.text_font().get_letter_height(),
        );
        c
    }

    /// `setValue(float)`. Hides `GuiComponent::setValue(std::string)` like
    /// ES (the trait method keeps its default behavior).
    pub fn set_value(&mut self, value: f32) {
        self.value = value;
        if self.value < self.min {
            self.value = self.min;
        } else if self.value > self.max {
            self.value = self.max;
        }

        self.on_value_changed();
    }

    /// `getValue()`: the float value (hides `GuiComponent::getValue`).
    pub fn get_value(&self) -> f32 {
        self.value
    }

    /// `onValueChanged`.
    fn on_value_changed(&mut self) {
        let size = self.base.size();

        // update suffix textcache
        if let Some(font) = &self.font {
            let val = format!("{:.0}{}", self.value, self.suffix);
            let max = format!("{:.0}{}", self.max, self.suffix);

            let text_size = font.size_text(&max, DEFAULT_LINE_SPACING);
            let mut cache = font.build_text_cache_at(
                &val,
                size.x - text_size.x,
                (size.y - text_size.y) / 2.0,
                self.color,
            );
            cache.metrics.size.x = text_size.x; // fudge the width
            self.value_cache = Some(cache);
        }

        // update knob position/size
        self.knob.set_resize(0.0, size.y * 0.7);
        let knob_size = self.knob.get_size();
        let line_length = size.x
            - knob_size.x
            - self
                .value_cache
                .as_ref()
                .map_or(0.0, |c| c.metrics.size.x + 4.0);
        // ES bug fixed: ES places the knob at `(mValue + mMin) / mMax`, only
        // right for sliders starting at 0: with a minimum above 0 the knob is
        // never at the far left and goes past the end of the line at the
        // maximum (the constructor's "minimum value (far left of the
        // slider), maximum value (far right of the slider)").
        self.knob.set_position(
            ((self.value - self.min) / (self.max - self.min)) * line_length + knob_size.x / 2.0,
            size.y / 2.0,
            0.0,
        );
    }

    /// `mKnob`.
    pub fn knob(&self) -> &ImageComponent {
        &self.knob
    }

    /// `mValueCache`.
    pub fn value_cache(&self) -> Option<&TextCache> {
        self.value_cache.as_ref()
    }
}

impl GuiComponent for SliderComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_like("left", input) {
            if input.value != 0 {
                self.set_value(self.value - self.single_increment);
            }

            self.move_rate = if input.value != 0 {
                -self.single_increment
            } else {
                0.0
            };
            self.move_accumulator = -MOVE_REPEAT_DELAY;
            // ES bug fixed: ES returns true for releases too. A hat release
            // "is" every direction of the hat (`isMappedTo`), so a d-pad hat
            // release on a slider row never reached `ComponentList`, which
            // kept scrolling to the end of the menu.
            return input.value != 0;
        }
        if config.is_mapped_like("right", input) {
            if input.value != 0 {
                self.set_value(self.value + self.single_increment);
            }

            self.move_rate = if input.value != 0 {
                self.single_increment
            } else {
                0.0
            };
            self.move_accumulator = -MOVE_REPEAT_DELAY;
            // ES bug fixed: ES returns true for releases too. A hat release
            // "is" every direction of the hat (`isMappedTo`), so a d-pad hat
            // release on a slider row never reached `ComponentList`, which
            // kept scrolling to the end of the menu.
            return input.value != 0;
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
        if self.move_rate != 0.0 {
            self.move_accumulator += delta_time;
            while self.move_accumulator >= MOVE_REPEAT_RATE {
                self.set_value(self.value + self.move_rate);
                self.move_accumulator -= MOVE_REPEAT_RATE;
            }
        }

        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);

        // render suffix
        if let (Some(cache), Some(font)) = (&self.value_cache, &self.font) {
            font.render_text_cache(Some(cache));
        }

        let size = self.base.size();
        let knob_size = self.knob.get_size();
        let width = size.x
            - knob_size.x
            - self
                .value_cache
                .as_ref()
                .map_or(0.0, |c| c.metrics.size.x + 4.0);

        //render line
        let line_width = 2.0;
        renderer::draw_rect(
            knob_size.x / 2.0,
            size.y / 2.0 - line_width / 2.0,
            width,
            line_width,
            self.color,
            self.color,
        );

        //render knob
        self.knob.render(&trans);

        self.base.render_children(&trans);
    }

    fn on_size_changed(&mut self) {
        if !self.suffix.is_empty() {
            self.font = Some(Font::get(self.base.size().y as i32, FONT_PATH_LIGHT));
        }

        self.on_value_changed();
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![("left/right".to_owned(), "change".to_owned())]
    }

    /// Batocera's `setColor`: the line, the value and the knob (rebuilt
    /// only when the color changes; Batocera rebuilds the value on every
    /// call, every frame).
    fn set_menu_color(&mut self, color: u32) {
        if self.color == color {
            return;
        }
        self.color = color;
        self.knob.set_color_shift(color);
        if let Some(cache) = &mut self.value_cache {
            cache.set_color(color);
        }
    }

    fn speech_text(&self) -> Option<String> {
        Some(format!(
            "{:.0}{}",
            self.value,
            crate::core::locale::tr(&self.suffix)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{SDLK_LEFT, SDLK_RIGHT};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        c.map_input("left", key(SDLK_LEFT, 1));
        c.map_input("right", key(SDLK_RIGHT, 1));
        c
    }

    #[test]
    fn steps_clamps_and_repeats() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let cfg = keyboard();
        let mut s = SliderComponent::new(0.0, 100.0, 5.0, "%");
        assert_eq!(s.get_value(), 50.0);
        assert!(s.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(s.get_value(), 55.0);
        // 500ms delay, then one step every 40ms
        s.update(499);
        assert_eq!(s.get_value(), 55.0);
        s.update(1 + 40);
        assert_eq!(s.get_value(), 60.0);
        s.update(1000);
        assert_eq!(s.get_value(), 100.0);
        // ES bug fixed: the release stops the repeat but is not consumed
        assert!(!s.input(&cfg, key(SDLK_RIGHT, 0)));
        s.update(1000);
        assert_eq!(s.get_value(), 100.0);
        assert!(s.input(&cfg, key(SDLK_LEFT, 1)));
        assert_eq!(s.get_value(), 95.0);
        s.set_value(-3.0);
        assert_eq!(s.get_value(), 0.0);
        // the trait getValue is untouched (hidden, not overridden)
        assert_eq!(GuiComponent::get_value(&s), "");
        assert_eq!(
            s.get_help_prompts(),
            vec![("left/right".into(), "change".into())]
        );
    }

    #[test]
    fn hat_release_on_a_slider_row_stops_the_menu_scrolling() {
        use crate::core::components::component_list::{ComponentList, ComponentListRow};
        use crate::core::components::i_list::IListComponent;
        use crate::core::gui_component::{self, BasicComponent};

        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let hat = |value| Input::new(0, InputType::Hat, 0, value, true);
        let cfg = InputConfig::new(0, "Pad", "guid");
        for (name, value) in [("up", 1), ("right", 2), ("down", 4), ("left", 8)] {
            cfg.map_input(name, hat(value));
        }

        let list = ComponentList::new();
        list.borrow_mut().set_size(200.0, 100.0);
        for i in 0..4 {
            let mut row = ComponentListRow::new();
            let element: gui_component::ComponentRef = if i == 1 {
                gui_component::make(SliderComponent::new(0.0, 100.0, 1.0, "%"))
            } else {
                gui_component::make(BasicComponent::default())
            };
            element.borrow_mut().set_size(30.0, 20.0);
            row.add_element(element, false, true);
            list.borrow_mut().add_row(&row, false);
        }

        let mut l = list.borrow_mut();
        // hat down: the list scrolls onto the slider row
        assert!(l.input(&cfg, hat(4)));
        assert_eq!(l.get_cursor_id(), 1);
        assert_eq!(l.get_scrolling_velocity(), 1);
        // hat release on the slider row: the slider lets it through (a hat
        // release is also "left" / "right") and the list stops (not
        // consumed: the cursor doesn't move)
        assert!(!l.input(&cfg, hat(0)));
        assert_eq!(l.get_scrolling_velocity(), 0);
        l.update(2000);
        assert_eq!(l.get_cursor_id(), 1);
    }

    #[test]
    fn batocera_slider_is_wider_on_small_screens() {
        use crate::core::components::menu_theme::{MenuTheme, set_menu_theme};
        use crate::core::theme_data::environment::{self as env, ThemeEnvironment};
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let small = || {
            env::set_environment(ThemeEnvironment {
                small_screen: true,
                ..ThemeEnvironment::default()
            })
        };
        let width = || SliderComponent::new(0.0, 100.0, 1.0, "").get_size().x;

        // ES: 15 % of the screen, whatever the output
        set_menu_theme(None);
        small();
        assert_eq!(width(), 1280.0 * 0.15);

        set_menu_theme(Some(MenuTheme {
            themed: true,
            ..MenuTheme::default()
        }));
        assert_eq!(width(), 1280.0 * 0.25);
        env::set_environment(ThemeEnvironment::default());
        assert_eq!(width(), 1280.0 * 0.15);
        set_menu_theme(None);
    }

    #[test]
    fn knob_and_suffix_layout() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let mut s = SliderComponent::new(0.0, 100.0, 1.0, "%");
        s.set_size(200.0, 20.0);
        s.set_value(50.0);
        let font = Font::get(20, FONT_PATH_LIGHT);
        let max_size = font.size_text("100%", 1.5);
        let cache = s.value_cache().unwrap();
        assert_eq!(cache.metrics.size.x, max_size.x);
        assert_eq!(s.knob().get_size().y, 14.0);
        let knob = s.knob().get_size();
        let line = 200.0 - knob.x - (max_size.x + 4.0);
        let pos = s.knob().get_position();
        assert_eq!(pos.x, 0.5 * line + knob.x / 2.0);
        assert_eq!(pos.y, 10.0);

        // ES bug fixed: the minimum is at the far left and the maximum at
        // the far right (ES: `(value + min) / max`, so 1.0 and 1.5 here)
        let mut q = SliderComponent::new(10.0, 20.0, 1.0, "");
        q.set_size(100.0, 20.0);
        q.set_value(10.0);
        assert!(q.value_cache().is_none());
        let knob = q.knob().get_size();
        let line = 100.0 - knob.x;
        assert_eq!(q.knob().get_position().x, knob.x / 2.0);
        q.set_value(15.0);
        assert_eq!(q.knob().get_position().x, 0.5 * line + knob.x / 2.0);
        q.set_value(20.0);
        assert_eq!(q.knob().get_position().x, line + knob.x / 2.0);
    }
}
