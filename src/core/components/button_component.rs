//! Port of `es-core/src/components/ButtonComponent.{h,cpp}`.

use std::rc::Rc;

use super::menu_theme::{apply_color_opacity, menu_theme};
use super::nine_patch_component::NinePatchComponent;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    DEFAULT_LINE_SPACING, FONT_PATH_REGULAR, Font, TextCache, font_size_medium,
};
use crate::core::utils::string_util;

/// `std::function<void()>` of a button: shared, because ES copies it
/// (`getPressedFunc`, e.g. `GuiMsgBox`'s accelerator).
pub type PressedFunc = Rc<dyn Fn()>;

/// `class ButtonComponent`.
pub struct ButtonComponent {
    base: GuiComponentBase,

    font: Rc<Font>,
    pressed_func: Option<PressedFunc>,

    focused: bool,
    enabled: bool,
    text_color_focused: u32,
    text_color_unfocused: u32,

    text: String,
    help_text: String,
    text_cache: Option<TextCache>,
    /// The color last applied to `text_cache` (ES recolors it every frame).
    text_cache_color: u32,
    r#box: NinePatchComponent,

    /// Batocera's look with a `batocera` menu theme (`None`: ES's).
    themed: Option<Box<ButtonTheme>>,
}

/// Batocera's button look: the menu theme's images, corner size and
/// colors.
struct ButtonTheme {
    /// `Button.path`.
    path: String,
    /// `Button.filledPath`.
    filled_path: String,
    /// `mColor`: the box of an unfocused button (`Text.color`).
    color: u32,
    /// `mColorFocused`: the box of the focused one (`Text.selectorColor`).
    color_focused: u32,
}

impl ButtonComponent {
    /// `ButtonComponent(window, text, helpText, func)`.
    ///
    /// Batocera: with a `batocera` menu theme, the theme's text font, the
    /// text in `Text.color` (`Text.selectedColor` when focused), the box
    /// images and corner size of `Button`, tinted with the text color
    /// (the selector color when focused). ES's sizes and paddings are
    /// kept.
    pub fn new(text: &str, help_text: &str, func: Option<PressedFunc>) -> Self {
        let theme = menu_theme();
        let themed = theme.themed.then(|| {
            Box::new(ButtonTheme {
                path: theme.button.path.clone(),
                filled_path: theme.button.filled_path.clone(),
                color: theme.text_color,
                color_focused: theme.text_selector_color,
            })
        });
        let mut c = Self {
            base: GuiComponentBase::new(),
            font: if themed.is_some() {
                theme.text_font()
            } else {
                Font::get(font_size_medium() as i32, FONT_PATH_REGULAR)
            },
            pressed_func: None,
            focused: false,
            enabled: true,
            text_color_focused: if themed.is_some() {
                theme.text_selected_color
            } else {
                0xFFFFFFFF
            },
            text_color_unfocused: if themed.is_some() {
                theme.text_color
            } else {
                0x777777FF
            },
            text: String::new(),
            help_text: String::new(),
            text_cache: None,
            text_cache_color: 0,
            r#box: NinePatchComponent::new(
                themed.as_ref().map_or(":/button.png", |t| t.path.as_str()),
            ),
            themed,
        };
        if c.themed.is_some() {
            c.r#box.set_corner_size_v(theme.button.corner_size);
        }
        c.set_pressed_func(func);
        c.set_text(text, help_text);
        c.update_image();
        c
    }

    /// `setPressedFunc`.
    pub fn set_pressed_func(&mut self, f: Option<PressedFunc>) {
        self.pressed_func = f;
    }

    /// `setText`.
    pub fn set_text(&mut self, text: &str, help_text: &str) {
        self.text = string_util::to_upper(text);
        self.help_text = help_text.to_owned();

        let color = self.get_cur_text_color();
        let cache = self.font.build_text_cache_at(&self.text, 0.0, 0.0, color);
        let cache_size = cache.metrics.size;
        self.text_cache = Some(cache);
        self.text_cache_color = color;

        // TEXT_PADDING: ES's 12 px; Batocera (a `batocera` menu theme):
        // `max(12, 1.4 % of the screen width)`
        let padding = if self.themed.is_some() {
            (renderer::get_screen_width() as f32 * 0.014).max(12.0)
        } else {
            12.0
        };
        let min_width = self.font.size_text("DELETE", DEFAULT_LINE_SPACING).x + padding;
        let width = cache_size.x + padding;
        self.set_size(
            if width > min_width { width } else { min_width },
            cache_size.y,
        );

        self.update_help_prompts();
    }

    /// `hasFocus` (Batocera).
    pub fn has_focus(&self) -> bool {
        self.focused
    }

    /// `getText`.
    pub fn get_text(&self) -> &str {
        &self.text
    }

    /// `getPressedFunc`.
    pub fn get_pressed_func(&self) -> Option<PressedFunc> {
        self.pressed_func.clone()
    }

    /// `setEnabled`.
    #[cfg(test)]
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.update_image();
    }

    /// `updateImage`.
    fn update_image(&mut self) {
        if !self.enabled || self.pressed_func.is_none() {
            self.r#box.set_image_path(":/button_filled.png");
            self.r#box.set_center_color(0x770000FF);
            self.r#box.set_edge_color(0x770000FF);
            return;
        }

        if let Some(t) = &self.themed {
            // Batocera
            let color = if self.focused {
                t.color_focused
            } else {
                t.color
            };
            let path = if self.focused {
                &t.filled_path
            } else {
                &t.path
            };
            // Batocera's `getCurBackColor`: faded with the button
            let color = apply_color_opacity(color, self.base.opacity);
            self.r#box.set_center_color(color);
            self.r#box.set_edge_color(color);
            self.r#box.set_image_path(path);
            return;
        }

        self.r#box.set_center_color(0xFFFFFFFF);
        self.r#box.set_edge_color(0xFFFFFFFF);
        self.r#box.set_image_path(if self.focused {
            ":/button_filled.png"
        } else {
            ":/button.png"
        });
    }

    /// `getCurTextColor`; Batocera (a `batocera` menu theme): faded with
    /// the button (ES's buttons ignore their opacity).
    fn get_cur_text_color(&self) -> u32 {
        let color = if !self.focused {
            self.text_color_unfocused
        } else {
            self.text_color_focused
        };
        if self.themed.is_some() {
            apply_color_opacity(color, self.base.opacity)
        } else {
            color
        }
    }

    /// `mBox`.
    #[cfg(test)]
    pub fn nine_patch(&self) -> &NinePatchComponent {
        &self.r#box
    }
}

impl GuiComponent for ButtonComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        // Batocera: the padding follows the corner size (ES's 16 px
        // corners: ES's -32)
        let padding = if self.themed.is_some() {
            self.r#box.get_corner_size() * -2.0
        } else {
            Vec2::new(-32.0, -32.0)
        };
        self.r#box.fit_to(size, Vec3::ZERO, padding);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(crate::core::input_config::button_ok(), input) && input.value != 0 {
            if self.enabled
                && let Some(f) = self.pressed_func.clone()
            {
                f();
            }
            return true;
        }

        // GuiComponent::input
        self.base.input_children(config, input)
    }

    /// Batocera's `onMouseClick` (I8): pressed and released over it, the
    /// button is pushed.
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        if button != 1 {
            return Some(false);
        }
        if pressed {
            self.base.mouse_pressed = true;
            crate::core::mouse::set_mouse_capture(self.id());
        } else if self.base.mouse_pressed {
            crate::core::mouse::release_mouse_capture();
            self.base.mouse_pressed = false;
            if self.base.mouse_over
                && self.enabled
                && let Some(f) = self.pressed_func.clone()
            {
                f();
            }
        }
        Some(true)
    }

    fn render(&mut self, parent_trans: &Transform) {
        let mut trans = *parent_trans * self.get_transform();

        self.r#box.render(&trans);

        let size = self.base.size();
        // Batocera (I8): the button under the mouse is lighter, darker
        // while pressed
        if self.base.mouse_over {
            let color = if self.base.mouse_pressed {
                0x0000_0010
            } else {
                0xFFFF_FF10
            };
            renderer::set_matrix(&trans);
            renderer::draw_rect(0.0, 0.0, size.x, size.y, color, color);
        }
        let color = self.get_cur_text_color();
        if let Some(cache) = &mut self.text_cache {
            let center_offset = Vec3::new(
                (size.x - cache.metrics.size.x) / 2.0,
                (size.y - cache.metrics.size.y) / 2.0,
                0.0,
            );
            trans.translate(center_offset);

            renderer::set_matrix(&trans);
            // ES sets the color every frame; only the changes matter.
            if self.text_cache_color != color {
                cache.set_color(color);
                self.text_cache_color = color;
            }
            self.font.render_text_cache(Some(cache));
            trans.translate(-center_offset);
        }

        self.base.render_children(&trans);
    }

    /// `GuiComponent::setOpacity`; Batocera (a `batocera` menu theme): the
    /// box fades too (`onOpacityChanged`). ES's buttons ignore it.
    fn set_opacity(&mut self, opacity: u8) {
        if self.base.opacity == opacity {
            return;
        }
        self.base.opacity = opacity;
        self.base.set_children_opacity(opacity);
        if self.themed.is_some() {
            self.update_image();
        }
    }

    fn on_focus_gained(&mut self) {
        // Batocera (T1): a button getting the focus is said, appended
        if !self.focused && crate::core::text_to_speech::is_enabled() {
            crate::core::text_to_speech::say(&self.text, true);
        }
        self.focused = true;
        self.update_image();
    }

    fn on_focus_lost(&mut self) {
        self.focused = false;
        self.update_image();
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            crate::core::input_config::button_ok().to_owned(),
            if self.help_text.is_empty() {
                self.text.clone()
            } else {
                self.help_text.clone()
            },
        )]
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::core::backend::keycodes::{SDLK_a, SDLK_b};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        c.map_input(
            "a",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_a, 1, true),
        );
        c
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    #[test]
    fn size_text_and_help() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let b = ButtonComponent::new("ok", "", None);
        assert_eq!(b.get_text(), "OK");
        let font = Font::get(font_size_medium() as i32, FONT_PATH_REGULAR);
        let min = font.size_text("DELETE", 1.5).x + 12.0;
        let ok = font.size_text("OK", 1.5);
        assert_eq!(b.get_size(), Vec2::new(min.max(ok.x + 12.0), ok.y));
        let mut b = b;
        assert_eq!(b.get_help_prompts(), vec![("a".into(), "OK".into())]);
        b.set_text("save", "save changes");
        assert_eq!(
            b.get_help_prompts(),
            vec![("a".into(), "save changes".into())]
        );
        // the box is fitted around the button with a -32 padding
        assert_eq!(
            b.nine_patch().get_size(),
            b.get_size() + Vec2::new(-32.0, -32.0) + Vec2::new(32.0, 32.0)
        );
    }

    #[test]
    fn batocera_theme_styles_the_button() {
        use crate::core::components::menu_theme::{MenuTheme, set_menu_theme};
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();

        // ES's look by default
        set_menu_theme(None);
        let mut b = ButtonComponent::new("ok", "", Some(Rc::new(|| {})));
        assert_eq!(b.nine_patch().get_image_path(), ":/button.png");
        assert_eq!(b.nine_patch().get_center_color(), 0xFFFFFFFF);
        b.on_focus_gained();
        assert_eq!(b.nine_patch().get_image_path(), ":/button_filled.png");
        assert_eq!(b.nine_patch().get_center_color(), 0xFFFFFFFF);
        assert_eq!(b.get_cur_text_color(), 0xFFFFFFFF);

        let mut theme = MenuTheme {
            themed: true,
            text_color: 0x969696FF,
            text_selected_color: 0xFAFAFAFF,
            text_selector_color: 0x2B5DAAFF,
            ..MenuTheme::default()
        };
        theme.button.corner_size = Vec2::new(8.0, 8.0);
        set_menu_theme(Some(theme));
        let mut b = ButtonComponent::new("ok", "", Some(Rc::new(|| {})));
        // unfocused: the box and the text in the text color
        assert_eq!(b.nine_patch().get_image_path(), ":/button.png");
        assert_eq!(b.nine_patch().get_center_color(), 0x969696FF);
        assert_eq!(b.get_cur_text_color(), 0x969696FF);
        // focused: the filled box in the selector color, the selected color
        b.on_focus_gained();
        assert_eq!(b.nine_patch().get_image_path(), ":/button_filled.png");
        assert_eq!(b.nine_patch().get_center_color(), 0x2B5DAAFF);
        assert_eq!(b.get_cur_text_color(), 0xFAFAFAFF);
        // the box is fitted with the corner size's padding
        assert_eq!(b.nine_patch().get_corner_size(), Vec2::new(8.0, 8.0));
        assert_eq!(b.nine_patch().get_size(), b.get_size());

        // fading with an opening menu: the box and the text
        b.set_opacity(0x80);
        assert_eq!(b.nine_patch().get_center_color(), 0x2B5DAA80);
        assert_eq!(b.get_cur_text_color(), 0xFAFAFA80);
        b.set_opacity(255);
        assert_eq!(b.nine_patch().get_center_color(), 0x2B5DAAFF);

        // ES's buttons ignore their opacity
        set_menu_theme(None);
        let mut b = ButtonComponent::new("ok", "", Some(Rc::new(|| {})));
        b.set_opacity(0x80);
        assert_eq!(b.nine_patch().get_center_color(), 0xFFFFFFFF);
        assert_eq!(b.get_cur_text_color(), 0x777777FF);
    }

    #[test]
    fn a_presses_when_enabled() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        let mut b = ButtonComponent::new("go", "", Some(Rc::new(move || c.set(c.get() + 1))));
        let cfg = keyboard();
        assert!(b.input(&cfg, key(SDLK_a, 1)));
        assert_eq!(count.get(), 1);
        // release: not consumed
        assert!(!b.input(&cfg, key(SDLK_a, 0)));
        assert!(!b.input(&cfg, key(SDLK_b, 1)));
        b.set_enabled(false);
        // consumed but not pressed
        assert!(b.input(&cfg, key(SDLK_a, 1)));
        assert_eq!(count.get(), 1);
        assert!(b.get_pressed_func().is_some());
    }
}
