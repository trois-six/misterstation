//! Rendering and lifecycle half of `Window.cpp` (init/deinit, render, help
//! prompts, loading screen, screensaver, sleep). TODO: port fully; the
//! dispatch below is the minimal ES behavior needed to run.

use super::{gui_stack, peek_gui};
use crate::core::gui_component::ComponentRef;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::Transform;

pub(super) fn input(
    _config: &InputConfig,
    _input: Input,
    dispatch: impl FnOnce(&ComponentRef) -> bool,
) {
    if let Some(top) = peek_gui() {
        dispatch(&top);
    }
}

pub(super) fn update(delta_time: i32, dispatch: impl FnOnce(&ComponentRef, i32)) {
    if let Some(top) = peek_gui() {
        dispatch(&top, delta_time);
    }
}

pub(super) fn render() {
    let stack = gui_stack();
    let transform = Transform::IDENTITY;
    if let (Some(bottom), Some(top)) = (stack.first(), stack.last()) {
        bottom.borrow_mut().render(&transform);
        if !std::rc::Rc::ptr_eq(bottom, top) {
            top.borrow_mut().render(&transform);
        }
    }
}

pub(super) fn set_help_prompts(_prompts: &[HelpPrompt], _style: &HelpStyle) {}

pub fn init() -> bool {
    todo!("port Window::init")
}

pub fn deinit() {
    todo!("port Window::deinit")
}

pub fn render_help_prompts_early() {
    todo!("port Window::renderHelpPromptsEarly")
}

pub fn render_loading_screen(_text: &str, _percent: f32, _opacity: u8) {
    todo!("port Window::renderLoadingScreen")
}

pub fn render_screen_saver() {
    todo!("port Window::renderScreenSaver")
}

pub fn start_screen_saver(_system: Option<crate::app::system_data::SystemDataRef>) {
    todo!("port Window::startScreenSaver")
}

pub fn cancel_screen_saver() -> bool {
    todo!("port Window::cancelScreenSaver")
}
