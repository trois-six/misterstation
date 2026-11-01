//! Port of `es-core/src/guis/GuiMsgBox.{h,cpp}`.
//!
//! A centered message with one to three buttons. Every button closes the
//! box (`delete this`, here [`window::remove_gui`]) and then calls its
//! callback; `B` presses the "accelerator" button (the only button, or the
//! first one labelled OK or NO).

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::backend::keycodes::{SDLK_ESCAPE, SDLK_RETURN, SDLK_SPACE};
use crate::core::components::button_component::{ButtonComponent, PressedFunc};
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_grid::grid_flags::{BORDER_TOP, UpdateType};
use crate::core::components::menu_component::make_button_grid;
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::math::{Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, Font, font_size_large, font_size_medium,
};
use crate::core::utils::string_util;
use crate::core::window;

const HORIZONTAL_PADDING_PX: i32 = 20;

/// A button callback (`std::function<void()>`, `nullptr` is `None`).
pub type MsgBoxFunc = Rc<dyn Fn()>;

/// `class GuiMsgBox`.
pub struct GuiMsgBox {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    msg: Rc<RefCell<TextComponent>>,
    buttons: Vec<Rc<RefCell<ButtonComponent>>>,
    button_grid: Rc<RefCell<ComponentGrid>>,
    accelerator_func: Option<PressedFunc>,
}

impl GuiMsgBox {
    /// `GuiMsgBox(window, text)`: ES's defaults, a single "OK" button
    /// without callback.
    pub fn new(text: &str) -> Self {
        Self::new_ex(text, "OK", None, "", None, "", None)
    }

    /// `GuiMsgBox(window, text, name1, func1, name2, func2, name3, func3)`:
    /// an empty `name2` / `name3` means no second / third button.
    pub fn new_ex(
        text: &str,
        name1: &str,
        func1: Option<MsgBoxFunc>,
        name2: &str,
        func2: Option<MsgBoxFunc>,
        name3: &str,
        func3: Option<MsgBoxFunc>,
    ) -> Self {
        let base = GuiComponentBase::new();
        let id = base.id();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 2)));

        let mut width = renderer::get_screen_width() as f32 * 0.6; // max width
        let min_width = renderer::get_screen_width() as f32 * 0.3; // minimum width

        let msg = gui_component::make(TextComponent::with_text(
            text,
            Font::get(font_size_medium() as i32, Font::get_default_path()),
            0x777777FF,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(msg.clone(), Vec2i::new(0, 0), false, false);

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
                if string_util::to_upper(b.get_text()) == "OK"
                    || string_util::to_upper(b.get_text()) == "NO"
                {
                    accelerator_func = b.get_pressed_func();
                    break;
                }
            }
        }

        // put the buttons into a ComponentGrid
        let button_grid = make_button_grid(&buttons);
        grid.borrow_mut().set_entry_ex(
            button_grid.clone(),
            Vec2i::new(0, 1),
            true,
            false,
            Vec2i::new(1, 1),
            BORDER_TOP,
            UpdateType::Always,
        );

        // decide final width
        let msg_width = msg.borrow().get_size().x;
        let button_grid_size = button_grid.borrow().get_size();
        if msg_width < width && button_grid_size.x < width {
            // mMsg and buttons are narrower than width
            width = button_grid_size.x.max(msg_width);
            width = width.max(min_width);
        }

        // now that we know width, we can find height
        msg.borrow_mut().set_size(width, 0.0); // mMsg->getSize.y() now returns the proper length
        let msg_height = Font::get(font_size_large() as i32, Font::get_default_path())
            .get_height(DEFAULT_LINE_SPACING)
            .max(msg.borrow().get_size().y * 1.225);

        let mut gui = Self {
            base,
            background,
            grid,
            msg,
            buttons,
            button_grid,
            accelerator_func,
        };
        gui.set_size(
            width + (HORIZONTAL_PADDING_PX * 2) as f32,
            msg_height + button_grid_size.y,
        );

        // center for good measure
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );

        gui.base.add_child(gui.background.clone());
        gui.base.add_child(gui.grid.clone());
        gui
    }

    /// `mButtons`.
    pub fn buttons(&self) -> &[Rc<RefCell<ButtonComponent>>] {
        &self.buttons
    }

    /// `mMsg`.
    pub fn msg(&self) -> &Rc<RefCell<TextComponent>> {
        &self.msg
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

        if let Some(f) = self.accelerator_func.clone() {
            if config.is_mapped_to("b", input) && input.value != 0 {
                f();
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

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let button_grid_height = self.button_grid.borrow().get_size().y;
        let mut grid = self.grid.borrow_mut();
        grid.set_size_v(size);
        grid.set_row_height_perc(1, button_grid_height / size.y, true);

        // update messagebox size
        let row0 = grid.get_row_height(0);
        self.msg
            .borrow_mut()
            .set_size(size.x - (HORIZONTAL_PADDING_PX * 2) as f32, row0);
        grid.on_size_changed();
        drop(grid);

        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.grid.borrow_mut().get_help_prompts()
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

        // none: B does nothing, the box stays
        let id = push(GuiMsgBox::new_ex(
            "A",
            "YES",
            func(&log, "yes"),
            "LATER",
            func(&log, "later"),
            "",
            None,
        ));
        press(&cfg, SDLK_ESCAPE);
        assert!(log.borrow().is_empty());
        assert_eq!(window::peek_gui_id(), Some(id));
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
        let mut gui = GuiMsgBox::new_ex("SHORT", "YES", None, "NO", None, "MAYBE", None);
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
            [p("a", "YES"), p("up/down/left/right", "choose")]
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
        let two = GuiMsgBox::new_ex("SHORT", "YES", None, "NO", None, "", None);
        two.button_grid.borrow_mut().move_cursor(Vec2i::new(1, 0));
        let mut two = two;
        assert_eq!(
            two.get_help_prompts(),
            [p("a", "NO"), p("up/down/left/right", "choose")]
        );
        // a single button
        assert_eq!(
            GuiMsgBox::new("X").get_help_prompts(),
            [p("a", "OK"), p("up/down", "choose")]
        );

        // a long text is capped at 60% of the screen and wraps
        let long = "WORD ".repeat(100);
        let gui = GuiMsgBox::new(&long);
        assert_eq!(gui.get_size().x, 1280.0 * 0.6 + 40.0);
        let bg = gui.button_grid.borrow().get_size();
        assert!(gui.get_size().y - bg.y > large * 2.0);
    }
}
