//! Port of `es-core/src/guis/GuiMsgBox.{h,cpp}`.
//!
//! A centered message with one to three buttons. Every button closes the
//! box (`delete this`, here [`window::remove_gui`]) and then calls its
//! callback; `B` presses the "accelerator" button (the only button, or the
//! first one labelled OK or NO).
//!
//! Batocera additions (P7), its behavior by default:
//!
//! * an icon left of the text (information, question, warning, error),
//!   chosen by the caller or from the text and the buttons
//!   ([`GuiMsgBoxIcon::Automatic`]); the text is then left-aligned and the
//!   box made wide enough for both. Not on small screens;
//! * `B` presses the last button when none is named OK or NO;
//! * the box takes the menu theme's frame, font and colors (ES's look for
//!   every RetroPie theme);
//! * a text too tall for the screen makes the box fill the screen.

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::backend::keycodes::{SDLK_ESCAPE, SDLK_RETURN, SDLK_SPACE};
use crate::core::components::button_component::{ButtonComponent, PressedFunc};
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_grid::grid_flags::{BORDER_TOP, UpdateType};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{
    MenuFrameShader, make_button_grid, make_vertical_button_grid,
};
use crate::core::components::menu_theme;
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
#[cfg(test)]
use crate::core::renderer::effects::MenuShaderLayer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING, Font, font_size_large};
use crate::core::resources::resource_manager;
use crate::core::theme_data;
use crate::core::utils::string_util;
use crate::core::window;

const HORIZONTAL_PADDING_PX: i32 = 20;

/// The buttons' grid: a row, or a column when the row does not fit on
/// screen (upstream 96f54613).
fn button_grid_of(
    buttons: &[Rc<RefCell<ButtonComponent>>],
    screen_width: f32,
) -> Rc<RefCell<ComponentGrid>> {
    let buttons_width: f32 = buttons.iter().map(|b| b.borrow().get_size().x).sum();
    if buttons_width > screen_width - 4.0 * horizontal_padding() {
        make_vertical_button_grid(buttons)
    } else {
        make_button_grid(buttons)
    }
}

/// `HORIZONTAL_PADDING_PX`: ES's 20 px; Batocera (a `batocera` menu
/// theme): 1 % of the screen width.
fn horizontal_padding() -> f32 {
    if menu_theme::menu_theme().themed {
        renderer::get_screen_width() as f32 * 0.01
    } else {
        HORIZONTAL_PADDING_PX as f32
    }
}

/// Batocera's `GuiMsgBoxIcon`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuiMsgBoxIcon {
    /// `ICON_AUTOMATIC`: a question when the text has a `?` or the first
    /// button is YES; with OK first, information when it is the only
    /// button, else a question; otherwise none.
    #[default]
    Automatic,
    Information,
    Question,
    Warning,
    Error,
}

impl GuiMsgBoxIcon {
    /// The icon file of a box (`""`: no icon).
    pub fn image_file(self, text: &str, name1: &str, name2: &str) -> &'static str {
        match self {
            Self::Information => ":/info.svg",
            Self::Question => ":/question.svg",
            Self::Warning => ":/warning.svg",
            Self::Error => ":/alert.svg",
            Self::Automatic => {
                // Batocera (T2): the button names are translated
                if text.contains('?') || is_button(name1, "YES") {
                    ":/question.svg"
                } else if is_button(name1, "OK") {
                    if name2.is_empty() {
                        ":/info.svg"
                    } else {
                        ":/question.svg"
                    }
                } else {
                    ""
                }
            }
        }
    }
}

/// Whether a button named `name` is ES's `english` button, in English or
/// in the UI language.
fn is_button(name: &str, english: &str) -> bool {
    name == english || name == string_util::to_upper(tr(english))
}

/// A button callback (`std::function<void()>`, `nullptr` is `None`).
pub type MsgBoxFunc = Rc<dyn Fn()>;

/// `class GuiMsgBox`.
pub struct GuiMsgBox {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    msg: Rc<RefCell<TextComponent>>,
    /// Batocera's icon (`mImage`).
    image: Option<Rc<RefCell<ImageComponent>>>,
    buttons: Vec<Rc<RefCell<ButtonComponent>>>,
    button_grid: Rc<RefCell<ComponentGrid>>,
    accelerator_func: Option<PressedFunc>,
    /// Batocera: the menu theme's `menuShader` under the frame.
    menu_shader: MenuFrameShader,
}

impl GuiMsgBox {
    /// `GuiMsgBox(window, text)`: ES's defaults, a single "OK" button
    /// without callback.
    pub fn new(text: &str) -> Self {
        Self::new_ex(text, tr("OK"), None, "", None, "", None)
    }

    /// A YES / NO question: YES runs `on_yes`, NO (and B) only closes the
    /// box (`GuiMsgBox(window, text, "YES", func, "NO", nullptr)`).
    pub fn yes_no(text: &str, on_yes: impl Fn() + 'static) -> Self {
        Self::new_ex(
            text,
            tr("YES"),
            Some(Rc::new(on_yes)),
            tr("NO"),
            None,
            "",
            None,
        )
    }

    /// `GuiMsgBox(window, text, name1, func1, name2, func2, name3, func3)`:
    /// an empty `name2` / `name3` means no second / third button. The icon
    /// is chosen automatically (Batocera's default argument).
    pub fn new_ex(
        text: &str,
        name1: &str,
        func1: Option<MsgBoxFunc>,
        name2: &str,
        func2: Option<MsgBoxFunc>,
        name3: &str,
        func3: Option<MsgBoxFunc>,
    ) -> Self {
        Self::new_with_icon(
            text,
            name1,
            func1,
            name2,
            func2,
            name3,
            func3,
            GuiMsgBoxIcon::Automatic,
        )
    }

    /// Batocera's `GuiMsgBox(window, text, name1, func1, name2, func2,
    /// name3, func3, icon)`.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_icon(
        text: &str,
        name1: &str,
        func1: Option<MsgBoxFunc>,
        name2: &str,
        func2: Option<MsgBoxFunc>,
        name3: &str,
        func3: Option<MsgBoxFunc>,
        icon: GuiMsgBoxIcon,
    ) -> Self {
        let base = GuiComponentBase::new();
        let id = base.id();
        let theme = menu_theme::menu_theme();
        let background = {
            let mut bg = NinePatchComponent::new(&theme.frame.path);
            theme.apply_frame(&mut bg);
            gui_component::make(bg)
        };

        let screen_width = renderer::get_screen_width() as f32;
        let mut width = screen_width * 0.6; // max width
        let min_width = screen_width * 0.3; // minimum width

        // Batocera: the icon
        let image_file = icon.image_file(text, name1, name2);
        let image = (!image_file.is_empty()
            && resource_manager::file_exists(image_file)
            && !theme_data::environment().small_screen)
            .then(|| {
                let letter = theme.text_font().get_letter_height() * 2.0;
                let mut image = ImageComponent::new();
                // a linear texture in Batocera (its rendering only)
                image.set_is_linear(true);
                image.set_image(image_file, false);
                image.set_color_shift(theme.text_color);
                image.set_origin(0.5, 0.5);
                image.set_max_size(letter, letter);
                gui_component::make(image)
            });

        // ES's single column without an icon; Batocera's two with one
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(
            if image.is_some() { 2 } else { 1 },
            2,
        )));
        if let Some(image) = &image {
            grid.borrow_mut()
                .set_entry(image.clone(), Vec2i::new(0, 0), false, false);
        }

        let msg = gui_component::make(TextComponent::with_text(
            text,
            theme.text_font(),
            theme.text_color,
            if image.is_some() {
                Alignment::start()
            } else {
                Alignment::Center
            },
        ));
        grid.borrow_mut().set_entry(
            msg.clone(),
            Vec2i::new(if image.is_some() { 1 } else { 0 }, 0),
            false,
            false,
        );

        // create the buttons
        let mut buttons = vec![gui_component::make(ButtonComponent::new(
            name1,
            name1,
            Some(delete_me_and_call(id, func1)),
        ))];
        if !name2.is_empty() {
            // ES bug fixed: ES passes name3 as the second button's help
            // text, so with three buttons its help prompt names the third
            // button's action (with two, the empty text fell back to the
            // button text, which shows the same as name2)
            buttons.push(gui_component::make(ButtonComponent::new(
                name2,
                name2,
                Some(delete_me_and_call(id, func2)),
            )));
        }
        if !name3.is_empty() {
            buttons.push(gui_component::make(ButtonComponent::new(
                name3,
                name3,
                Some(delete_me_and_call(id, func3)),
            )));
        }

        // set accelerator automatically (button to press when "b" is pressed)
        let mut accelerator_func = None;
        if buttons.len() == 1 {
            accelerator_func = buttons[0].borrow().get_pressed_func();
        } else {
            for b in &buttons {
                let b = b.borrow();
                let text = string_util::to_upper(b.get_text());
                if is_button(&text, "OK") || is_button(&text, "NO") {
                    accelerator_func = b.get_pressed_func();
                    break;
                }
            }
            // Batocera: else the last button
            if accelerator_func.is_none() {
                accelerator_func = buttons.last().and_then(|b| b.borrow().get_pressed_func());
            }
        }

        // put the buttons into a ComponentGrid
        let button_grid = button_grid_of(&buttons, screen_width);
        grid.borrow_mut().set_entry_ex(
            button_grid.clone(),
            Vec2i::new(0, 1),
            true,
            false,
            Vec2i::new(if image.is_some() { 2 } else { 1 }, 1),
            BORDER_TOP,
            UpdateType::Always,
        );

        // decide final width
        let pad = horizontal_padding();
        let image_width = image.as_ref().map(|i| i.borrow().get_size().x);
        let msg_width = msg.borrow().get_size().x;
        let button_grid_size = button_grid.borrow().get_size();
        // upstream 96f54613: never narrower than the buttons
        width = width.max(button_grid_size.x);
        if msg_width < width && button_grid_size.x < width {
            // mMsg and buttons are narrower than width
            match image_width {
                // Batocera: room for the icon and the text's padding
                Some(image_width) => {
                    width = button_grid_size.x.max(msg_width + 3.0 * pad);
                    width += image_width + 2.0 * pad;
                }
                None => width = button_grid_size.x.max(msg_width),
            }
            width = width.max(min_width);
        }

        // now that we know width, we can find height
        let text_width = match image_width {
            Some(image_width) => width - image_width - pad,
            None => width,
        };
        msg.borrow_mut().set_size(text_width, 0.0); // mMsg->getSize.y() now returns the proper length
        let msg_height = Font::get(font_size_large() as i32, Font::get_default_path())
            .get_height(DEFAULT_LINE_SPACING)
            .max(msg.borrow().get_size().y * 1.225);

        let mut gui = Self {
            base,
            background,
            grid,
            msg,
            image,
            buttons,
            button_grid,
            accelerator_func,
            menu_shader: MenuFrameShader::from_menu_theme(),
        };
        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        if msg_height + button_grid_size.y > sh {
            // Batocera: a text taller than the screen fills it
            gui.set_size(sw, sh);
        } else {
            gui.set_size(width + pad * 2.0, msg_height + button_grid_size.y);
        }

        // center for good measure
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );

        gui.base.add_child(gui.background.clone());
        gui.base.add_child(gui.grid.clone());

        // Batocera (T1): the text, then the focused button. Batocera also
        // says the text at the start of its constructor, which this one
        // interrupts.
        if crate::core::text_to_speech::is_enabled() {
            crate::core::text_to_speech::say(text, false);
            if let Some(b) = gui.buttons.iter().find(|b| b.borrow().has_focus()) {
                crate::core::text_to_speech::say(b.borrow().get_text(), true);
            }
        }
        gui
    }

    /// `mButtons`.
    #[cfg(test)]
    pub fn buttons(&self) -> &[Rc<RefCell<ButtonComponent>>] {
        &self.buttons
    }

    /// MiSTerStation: `B` presses the button `index` (a box whose cancel
    /// button is named neither OK nor NO, nor last).
    pub fn set_back_button(&mut self, index: usize) {
        if let Some(button) = self.buttons.get(index) {
            self.accelerator_func = button.borrow().get_pressed_func();
        }
    }

    /// Selects the button `index` (a question whose safe answer is not the
    /// first button).
    #[cfg(not(feature = "mister-system"))]
    pub fn select_button(&self, index: usize) {
        if let Some(button) = self.buttons.get(index) {
            let button: gui_component::ComponentRef = button.clone();
            self.button_grid.borrow_mut().set_cursor_to(&button);
        }
    }

    /// Changes the text (MiSTerStation: a countdown in the text), in the
    /// size the box was laid out for.
    pub fn set_message(&self, text: &str) {
        self.msg.borrow_mut().set_text(text);
    }

    /// `mMsg`.
    #[cfg(test)]
    pub fn msg(&self) -> &Rc<RefCell<TextComponent>> {
        &self.msg
    }

    /// `mImage`: the icon, if any.
    #[cfg(test)]
    pub fn image(&self) -> Option<&Rc<RefCell<ImageComponent>>> {
        self.image.as_ref()
    }
}

/// `deleteMeAndCall`, bound to a button: `delete this` (the box leaves the
/// window stack, it is dropped once the current event has been handled),
/// then the callback.
fn delete_me_and_call(id: ComponentId, func: Option<MsgBoxFunc>) -> PressedFunc {
    Rc::new(move || {
        let func_copy = func.clone();
        window::remove_gui(id);

        if let Some(func_copy) = func_copy {
            func_copy();
        }
    })
}

impl GuiComponent for GuiMsgBox {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // special case for when GuiMsgBox comes up to report errors before anything has been configured
        if config.get_device_id() == DEVICE_KEYBOARD
            && !config.is_configured()
            && input.value != 0
            && (input.id == SDLK_RETURN || input.id == SDLK_ESCAPE || input.id == SDLK_SPACE)
        {
            // ES calls mAcceleratorFunc unchecked (std::bad_function_call
            // when no button is OK / NO); here a missing one does nothing.
            if let Some(f) = self.accelerator_func.clone() {
                f();
            }
            return true;
        }

        if let Some(f) = self.accelerator_func.clone()
            && config.is_mapped_to(crate::core::input_config::button_back(), input)
            && input.value != 0
        {
            f();
            return true;
        }

        // GuiComponent::input
        self.base.input_children(config, input)
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let button_grid_height = self.button_grid.borrow().get_size().y;
        let mut grid = self.grid.borrow_mut();
        grid.set_size_v(size);
        let pad = horizontal_padding();
        // Batocera: the icon's column
        let image_column = self.image.as_ref().map(|image| {
            let width = image.borrow().get_size().x + 2.0 * pad;
            grid.set_col_width_perc(0, width / size.x, true);
            width
        });
        grid.set_row_height_perc(1, button_grid_height / size.y, true);

        // update messagebox size
        let row0 = grid.get_row_height(0);
        let text_width = match image_column {
            // the text column, less a margin on the right
            Some(column) => size.x - column - pad,
            None => size.x - pad * 2.0,
        };
        self.msg.borrow_mut().set_size(text_width, row0);
        grid.on_size_changed();
        drop(grid);

        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.grid.borrow_mut().get_help_prompts()
    }

    /// `GuiComponent::render`, with Batocera's `menuShader` under the frame
    /// (nothing more without one).
    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        if self.menu_shader.is_active() {
            self.menu_shader
                .render(&mut self.background.borrow_mut(), &trans);
        }
        self.base.render_children(&trans);
    }
}

impl GuiMsgBox {
    /// The `menuShader` layer drawn under the frame (`None` without one).
    #[cfg(test)]
    pub fn menu_shader(&self) -> Option<&MenuShaderLayer> {
        self.menu_shader.layer()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::core::backend::keycodes::{SDLK_RIGHT, SDLK_a};
    use crate::core::components::test_util;
    use crate::core::input_config::InputType;
    use crate::core::resources::font::font_size_medium;

    type Log = Rc<RefCell<Vec<String>>>;

    fn keyboard() -> InputConfig {
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
        cfg.map_input("a", key(SDLK_RETURN));
        cfg.map_input("b", key(SDLK_ESCAPE));
        cfg.map_input("right", key(SDLK_RIGHT));
        cfg
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false)
    }

    fn press(cfg: &InputConfig, id: i32) {
        window::input(cfg, key(id, 1));
        window::input(cfg, key(id, 0));
    }

    /// A callback logging `name` and the window stack size when it runs.
    fn func(log: &Log, name: &'static str) -> Option<MsgBoxFunc> {
        let log = log.clone();
        Some(Rc::new(move || {
            log.borrow_mut()
                .push(format!("{name} stack={}", window::get_gui_stack_size()));
        }))
    }

    fn push(gui: GuiMsgBox) -> ComponentId {
        let id = gui.id();
        window::push_gui(gui_component::make(gui));
        window::flush_deferred();
        id
    }

    fn clear_stack() {
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
    }

    fn take(log: &Log) -> Vec<String> {
        std::mem::take(&mut *log.borrow_mut())
    }

    #[test]
    fn screen_reader_says_the_text_then_the_focused_button() {
        use crate::core::text_to_speech::test_support as tts;
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let cfg = keyboard();
        tts::start(None);
        push(GuiMsgBox::new_ex(
            "REALLY?", "YES", None, "NO", None, "", None,
        ));
        // the button focused while the box is built is interrupted by the
        // text, then said again after it
        let spoken = tts::take_spoken();
        let tail = &spoken[spoken.len() - 2..];
        assert_eq!(
            tail,
            [("REALLY?".to_owned(), false), ("YES".to_owned(), true)]
        );
        // moving to another button: appended
        press(&cfg, SDLK_RIGHT);
        assert_eq!(tts::take_spoken(), [("NO".to_owned(), true)]);
        clear_stack();
        tts::finish();
        // off: nothing
        push(GuiMsgBox::new("TEXT"));
        assert!(tts::take_spoken().is_empty());
        clear_stack();
    }

    #[test]
    fn buttons_that_do_not_fit_are_stacked() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        // upstream 96f54613
        let short = GuiMsgBox::new_ex("REALLY?", "YES", None, "NO", None, "", None);
        assert_eq!(short.button_grid.borrow().grid_size(), Vec2i::new(2, 2));

        let long = "A BUTTON WITH A VERY LONG LABEL THAT TAKES MUCH ROOM";
        let gui = GuiMsgBox::new_ex("REALLY?", long, None, long, None, long, None);
        assert_eq!(gui.button_grid.borrow().grid_size(), Vec2i::new(1, 3));
        let grid_width = gui.button_grid.borrow().get_size().x;
        let widths: Vec<f32> = gui
            .buttons
            .iter()
            .map(|b| b.borrow().get_size().x)
            .collect();
        assert!(
            widths.iter().all(|w| (w - widths[0]).abs() < 0.01),
            "{widths:?}"
        );
        assert!(grid_width > widths[0]);
        assert!(gui.get_size().x >= grid_width);
    }

    #[test]
    fn button_closes_the_box_then_calls_its_callback() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = keyboard();

        let id = push(GuiMsgBox::new_ex(
            "REALLY?",
            "YES",
            func(&log, "yes"),
            "NO",
            func(&log, "no"),
            "MAYBE",
            func(&log, "maybe"),
        ));
        assert_eq!(window::peek_gui_id(), Some(id));

        // move to the third button and press it: `delete this` comes
        // first, the callback sees an empty stack
        press(&cfg, SDLK_RIGHT);
        press(&cfg, SDLK_RIGHT);
        assert!(log.borrow().is_empty());
        press(&cfg, SDLK_RETURN);
        assert_eq!(take(&log), ["maybe stack=0"]);
        assert_eq!(window::get_gui_stack_size(), 0);

        // no callback: the button only closes the box
        push(GuiMsgBox::new("TEXT"));
        press(&cfg, SDLK_RETURN);
        assert_eq!(window::get_gui_stack_size(), 0);
    }

    #[test]
    fn yes_no_runs_its_function_on_yes_only() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = keyboard();
        let yes = func(&log, "yes").unwrap();

        let id = push(GuiMsgBox::yes_no("REALLY?", {
            let yes = yes.clone();
            move || yes()
        }));
        assert_eq!(window::peek_gui_id(), Some(id));
        let top = window::peek_gui().unwrap();
        let names: Vec<String> = top
            .borrow()
            .as_any()
            .downcast_ref::<GuiMsgBox>()
            .unwrap()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        drop(top);
        assert_eq!(names, ["YES", "NO"]);
        press(&cfg, SDLK_RETURN);
        assert_eq!(take(&log), ["yes stack=0"]);

        // NO (B, the accelerator) only closes the box
        push(GuiMsgBox::yes_no("REALLY?", move || yes()));
        press(&cfg, SDLK_ESCAPE);
        assert!(take(&log).is_empty());
        assert_eq!(window::get_gui_stack_size(), 0);
    }

    #[test]
    fn b_presses_the_accelerator() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = keyboard();

        // a single button is the accelerator, whatever its name
        push(GuiMsgBox::new_ex(
            "A",
            "CLOSE",
            func(&log, "close"),
            "",
            None,
            "",
            None,
        ));
        press(&cfg, SDLK_ESCAPE);
        assert_eq!(take(&log), ["close stack=0"]);

        // with several buttons, the first one named OK or NO (any case)
        push(GuiMsgBox::new_ex(
            "A",
            "YES",
            func(&log, "yes"),
            "no",
            func(&log, "no"),
            "ok",
            func(&log, "ok"),
        ));
        press(&cfg, SDLK_ESCAPE);
        assert_eq!(take(&log), ["no stack=0"]);

        // none: Batocera presses the last button (ES: nothing)
        push(GuiMsgBox::new_ex(
            "A",
            "YES",
            func(&log, "yes"),
            "LATER",
            func(&log, "later"),
            "",
            None,
        ));
        press(&cfg, SDLK_ESCAPE);
        assert_eq!(take(&log), ["later stack=0"]);
        clear_stack();
    }

    #[test]
    fn unconfigured_keyboard_accepts_return_escape_space() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        clear_stack();
        let log = Log::default();
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for k in [SDLK_RETURN, SDLK_ESCAPE, SDLK_SPACE] {
            push(GuiMsgBox::new_ex(
                "ERROR",
                "OK",
                func(&log, "ok"),
                "",
                None,
                "",
                None,
            ));
            // releases are ignored
            window::input(&cfg, key(k, 0));
            assert_eq!(window::get_gui_stack_size(), 1);
            window::input(&cfg, key(k, 1));
            assert_eq!(window::get_gui_stack_size(), 0);
        }
        assert_eq!(take(&log), ["ok stack=0", "ok stack=0", "ok stack=0"]);

        // other keys go to the grid (nothing happens)
        push(GuiMsgBox::new("ERROR"));
        window::input(&cfg, key(SDLK_a, 1));
        assert_eq!(window::get_gui_stack_size(), 1);
        clear_stack();
    }

    #[test]
    fn sizes_and_help_prompts() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        // no icon (no question, no YES / OK button): ES's layout
        let mut gui = GuiMsgBox::new_ex("SHORT", "GO", None, "NO", None, "MAYBE", None);
        assert!(gui.image().is_none());
        let medium = Font::get(font_size_medium() as i32, Font::get_default_path());
        let large = Font::get(font_size_large() as i32, Font::get_default_path())
            .get_height(DEFAULT_LINE_SPACING);

        // narrow content: the widest of the text, the buttons and 30% of
        // the screen, plus the padding
        let bg = gui.button_grid.borrow().get_size();
        let text_w = medium.size_text("SHORT", DEFAULT_LINE_SPACING).x;
        let width = bg.x.max(text_w).max(1280.0 * 0.3);
        let size = gui.get_size();
        assert_eq!(size.x, width + 40.0);
        // one line of medium text is shorter than a large line
        assert!((size.y - (large + bg.y)).abs() < 1e-3);
        // centered
        assert_eq!(
            gui.get_position(),
            Vec3::new((1280.0 - size.x) / 2.0, (720.0 - size.y) / 2.0, 0.0)
        );
        // the message spans the width minus the padding
        assert_eq!(gui.msg().borrow().get_size().x, size.x - 40.0);
        assert!((gui.grid.borrow().get_row_height(1) - bg.y).abs() < 1e-3);

        assert_eq!(gui.buttons().len(), 3);
        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            gui.get_help_prompts(),
            [p("a", "GO"), p("up/down/left/right", "choose")]
        );
        // ES bug fixed: the second button's help text is its own name (ES:
        // the third one, "MAYBE")
        gui.button_grid.borrow_mut().move_cursor(Vec2i::new(1, 0));
        assert_eq!(
            gui.get_help_prompts(),
            [p("a", "NO"), p("up/down/left/right", "choose")]
        );
        gui.button_grid.borrow_mut().move_cursor(Vec2i::new(1, 0));
        assert_eq!(
            gui.get_help_prompts(),
            [p("a", "MAYBE"), p("up/down/left/right", "choose")]
        );
        // with two buttons, the same as ES's fallback to the button text
        let two = GuiMsgBox::new_ex("SHORT", "GO", None, "NO", None, "", None);
        two.button_grid.borrow_mut().move_cursor(Vec2i::new(1, 0));
        let mut two = two;
        assert_eq!(
            two.get_help_prompts(),
            [p("a", "NO"), p("up/down/left/right", "choose")]
        );
        // a single button (with its icon, Batocera's two-column grid also
        // offers left/right)
        assert_eq!(
            GuiMsgBox::new("X").get_help_prompts(),
            [
                p("a", "OK"),
                p("up/down", "choose"),
                p("left/right", "choose")
            ]
        );

        // a long text is capped at 60% of the screen and wraps
        // (with or without an icon)
        let long = "WORD ".repeat(40);
        let gui = GuiMsgBox::new(&long);
        assert!(gui.image().is_some());
        assert_eq!(gui.get_size().x, 1280.0 * 0.6 + 40.0);
        let gui = GuiMsgBox::new_ex(&long, "GO", None, "", None, "", None);
        assert_eq!(gui.get_size().x, 1280.0 * 0.6 + 40.0);

        let bg = gui.button_grid.borrow().get_size();
        assert!(gui.get_size().y - bg.y > large * 2.0);
    }

    #[test]
    fn icons_are_chosen_from_the_text_and_the_buttons() {
        use GuiMsgBoxIcon::*;
        let _lock = crate::core::test_lock::lock();
        assert_eq!(Automatic.image_file("REALLY?", "GO", ""), ":/question.svg");
        assert_eq!(Automatic.image_file("A", "YES", "NO"), ":/question.svg");
        assert_eq!(Automatic.image_file("A", "OK", ""), ":/info.svg");
        assert_eq!(Automatic.image_file("A", "OK", "CANCEL"), ":/question.svg");
        assert_eq!(Automatic.image_file("A", "GO", "NO"), "");
        assert_eq!(Information.image_file("A?", "YES", ""), ":/info.svg");
        assert_eq!(Question.image_file("A", "GO", ""), ":/question.svg");
        assert_eq!(Warning.image_file("A", "GO", ""), ":/warning.svg");
        assert_eq!(Error.image_file("A", "GO", ""), ":/alert.svg");
        for icon in [Information, Question, Warning, Error] {
            let file = icon.image_file("", "", "");
            assert!(resource_manager::file_exists(file), "{file} is bundled");
        }
    }

    #[test]
    fn an_icon_sits_left_of_the_left_aligned_text() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let gui = GuiMsgBox::new("SAVED.");
        let image = gui.image().expect("information icon").clone();
        let msg = gui.msg().clone();
        let image_box = image.borrow().get_size();
        assert!(image_box.x > 0.0 && image_box.x == image_box.y);
        // the box is wider than ES's by the icon's column
        let size = gui.get_size();
        let medium = Font::get(font_size_medium() as i32, Font::get_default_path());
        let text_w = medium.size_text("SAVED.", DEFAULT_LINE_SPACING).x;
        assert!(size.x >= text_w + image_box.x + 40.0, "{size:?}");
        // the text starts right of the icon
        let image_right = image.borrow().get_position().x + image_box.x / 2.0;
        assert!(msg.borrow().get_position().x >= image_right);
        assert!(msg.borrow().get_position().x + msg.borrow().get_size().x <= size.x);

        // a text taller than the screen fills it
        let tall = "LINE\n".repeat(80);
        let gui = GuiMsgBox::new(&tall);
        assert_eq!(gui.get_size(), Vec2::new(1280.0, 720.0));
    }

    /// A `batocera` menu theme: the themed frame and text, and the
    /// `menuShader` under the box's translucent frame, computed at its
    /// first draw only. ES's box has none.
    #[test]
    fn batocera_menu_theme_blurs_under_the_box() {
        use crate::core::guis::gui_text_edit_popup::EsTextEditPopup;
        let _lock = crate::core::test_lock::lock();
        let rec = test_util::Recorder::install(1280, 720);
        test_util::screen();
        theme_data::menu::set_default_theme(None);
        menu_theme::set_menu_theme(None);
        assert!(GuiMsgBox::new("SAVED.").menu_shader().is_none());

        let theme = test_util::theme_batocera(
            r#"<view name="menu">
                 <menuBackground name="menubg"><color>242424D0</color>
                   <menuShader><path>:/shaders/blur.glsl</path><blur>4</blur></menuShader>
                 </menuBackground>
                 <menuText name="menutext"><color>969696</color></menuText>
               </view>"#,
        );
        theme_data::menu::set_default_theme(Some(theme));
        let mut gui = GuiMsgBox::new("SAVED.");
        assert_eq!(gui.msg().borrow().get_color(), 0x969696FF);
        assert_eq!(gui.background.borrow().get_center_color(), 0x242424D0);
        let draw = |gui: &mut dyn GuiComponent| {
            renderer::draw_rect(0.0, 0.0, 1280.0, 720.0, 0x336699FF, 0x336699FF);
            gui.render(&Transform::IDENTITY);
            rec.frame()
        };
        let first = draw(&mut gui);
        let layer = first[1].texture.clone().expect("the blurred area");
        let again = draw(&mut gui);
        assert!(Rc::ptr_eq(&layer, again[1].texture.as_ref().unwrap()));
        assert!(gui.menu_shader().unwrap().mem_usage() > 0);

        // ES's text-edit popup, themed the same way
        let mut popup = EsTextEditPopup::new("name", "", Rc::new(|_: &str| {}), false);
        draw(&mut popup);
        assert!(popup.menu_shader().unwrap().mem_usage() > 0);
        theme_data::menu::set_default_theme(None);
    }

    /// The text's padding: ES's 20 px; 1 % of the screen width with a
    /// `batocera` menu theme (Batocera's `HORIZONTAL_PADDING_PX`).
    #[test]
    fn horizontal_padding_follows_the_screen_with_a_batocera_theme() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        test_util::use_blur_menu_theme(false);
        assert_eq!(horizontal_padding(), 20.0);
        let es = GuiMsgBox::new("SAVED.").get_size().x;
        test_util::use_blur_menu_theme(true);
        assert!((horizontal_padding() - 12.8).abs() < 1e-4);
        assert!(GuiMsgBox::new("SAVED.").get_size().x != es);
        test_util::use_blur_menu_theme(false);
    }
}
