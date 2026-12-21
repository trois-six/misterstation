//! Port of `es-core/src/components/SwitchComponent.{h,cpp}`.
//!
//! A very simple "on/off" switch.
//! Should hopefully be switched to use images instead of text in the future.

use super::image_component::ImageComponent;
use super::menu_theme::menu_theme;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::Transform;
use crate::core::resources::font::{FONT_PATH_REGULAR, Font, font_size_medium};

/// `class SwitchComponent`.
pub struct SwitchComponent {
    base: GuiComponentBase,
    image: ImageComponent,
    state: bool,
    /// Batocera's `mOnChangedCallback`.
    on_changed: Option<std::rc::Rc<dyn Fn()>>,
}

impl SwitchComponent {
    /// `SwitchComponent(window, state)`.
    ///
    /// ES quirk: the image starts as `:/off.svg` whatever `state` is; it
    /// follows the state from the first change.
    pub fn new(state: bool) -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            image: ImageComponent::new(),
            state,
            on_changed: None,
        };
        let theme = menu_theme();
        if theme.themed {
            // Batocera: the menu theme's images, tinted with its text
            // color, 1.1 text lines high
            c.image.set_image(&theme.icons.off, false);
            c.image.set_color_shift(theme.text_color);
            c.image.set_resize(0.0, theme.text_font().get_height(1.1));
        } else {
            c.image.set_image(":/off.svg", false);
            c.image.set_resize(
                0.0,
                Font::get(font_size_medium() as i32, FONT_PATH_REGULAR).get_letter_height(),
            );
        }
        let size = c.image.get_size();
        c.base.set_size_raw(size);
        c
    }

    /// `getState`.
    pub fn get_state(&self) -> bool {
        self.state
    }

    /// `setState`.
    pub fn set_state(&mut self, state: bool) {
        self.state = state;
        self.on_state_changed();
    }

    /// `onStateChanged`.
    fn on_state_changed(&mut self) {
        // Batocera: the menu theme's images (ES's by default)
        let theme = menu_theme();
        let icons = &theme.icons;
        self.image
            .set_image(if self.state { &icons.on } else { &icons.off }, false);

        if let Some(callback) = self.on_changed.clone() {
            callback();
        }
    }

    /// `setOnChangedCallback` (Batocera): `callback` runs after each state
    /// change (input or [`set_state`](Self::set_state)), while the switch
    /// is borrowed: it must not use the switch itself.
    pub fn set_on_changed_callback(&mut self, callback: Option<std::rc::Rc<dyn Fn()>>) {
        self.on_changed = callback;
    }

    /// `mImage`.
    #[cfg(test)]
    pub fn image(&self) -> &ImageComponent {
        &self.image
    }
}

impl Default for SwitchComponent {
    fn default() -> Self {
        Self::new(false)
    }
}

impl GuiComponent for SwitchComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.image.set_size_v(size);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(crate::core::input_config::button_ok(), input) && input.value != 0 {
            self.state = !self.state;
            self.on_state_changed();
            crate::core::text_to_speech::say_value(|| self.speech_text());
            return true;
        }

        false
    }

    /// Batocera's `setColor`: the image's tint.
    fn set_menu_color(&mut self, color: u32) {
        if self.image.get_color_shift() != color {
            self.image.set_color_shift(color);
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        self.image.render(&trans);

        self.base.render_children(&trans);
    }

    fn get_value(&self) -> String {
        if self.state { "true" } else { "false" }.to_owned()
    }

    fn speech_text(&self) -> Option<String> {
        let state = if self.state { "ENABLED" } else { "DISABLED" };
        Some(crate::core::locale::tr(state).to_owned())
    }

    fn set_value(&mut self, statestring: &str) {
        self.state = statestring == "true";
        self.on_state_changed();
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            crate::core::input_config::button_ok().to_owned(),
            "change".to_owned(),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{SDLK_a, SDLK_b};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    use crate::core::math::Vec2;

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    #[test]
    fn the_screen_reader_says_the_new_state() {
        use crate::core::text_to_speech::test_support as tts;
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        cfg.map_input("a", key(SDLK_a, 1));
        let mut s = SwitchComponent::new(false);
        // upstream 8b294705
        tts::start(None);
        assert!(s.input(&cfg, key(SDLK_a, 1)));
        assert_eq!(tts::take_texts(), ["ENABLED"]);
        assert!(s.input(&cfg, key(SDLK_a, 1)));
        assert_eq!(tts::take_texts(), ["DISABLED"]);
        tts::finish();
        assert!(s.input(&cfg, key(SDLK_a, 1)));
        assert!(tts::take_texts().is_empty());
    }

    #[test]
    fn toggles_on_a_and_reports_value() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        cfg.map_input("a", key(SDLK_a, 1));

        let mut s = SwitchComponent::new(true);
        // the image is sized from the medium font letter height
        let h = Font::get(font_size_medium() as i32, FONT_PATH_REGULAR).get_letter_height();
        assert_eq!(s.get_size().y, h);
        assert_eq!(s.get_size(), s.image().get_size());
        assert_eq!(s.get_value(), "true");

        assert!(!s.input(&cfg, key(SDLK_b, 1)));
        assert!(!s.input(&cfg, key(SDLK_a, 0)));
        assert!(s.input(&cfg, key(SDLK_a, 1)));
        assert!(!s.get_state());
        assert_eq!(s.get_value(), "false");
        s.set_value("true");
        assert!(s.get_state());
        s.set_value("yes");
        assert!(!s.get_state());
        assert_eq!(s.get_help_prompts(), vec![("a".into(), "change".into())]);

        s.set_size(40.0, 20.0);
        assert_eq!(s.image().get_size(), Vec2::new(40.0, 20.0));

        // a Batocera installation confirms with "b" (south), and says so
        crate::core::installation::set_batocera_for_test(true);
        let state = s.get_state();
        assert!(!s.input(&cfg, key(SDLK_a, 1)));
        cfg.map_input("b", key(SDLK_b, 1));
        assert!(s.input(&cfg, key(SDLK_b, 1)));
        assert_ne!(s.get_state(), state);
        assert_eq!(s.get_help_prompts(), vec![("b".into(), "change".into())]);
    }
}
