//! Port of `es-core/src/Window.{h,cpp}`.
//!
//! ES has exactly one `Window`, reached through the `mWindow` pointer every
//! component stores. Here it is a thread-local singleton reached through the
//! free functions of this module (`window::push_gui(...)`), which keeps call
//! sites line-for-line with ES (`mWindow->pushGui(...)`).
//!
//! Re-entrancy rules: the window state is only borrowed for the duration of
//! a bookkeeping operation. Dispatch functions (`input`, `update`, `render`)
//! clone the target GUI's `Rc` and release the borrow before calling into it,
//! so a GUI may push/remove GUIs (including itself, ES's `delete this`)
//! while handling an event. The removed GUI is dropped once its handler
//! returns.

use std::cell::RefCell;
use std::rc::Rc;

use super::components::help_component::HelpComponent;
use super::components::image_component::ImageComponent;
use super::gui_component::{ComponentId, ComponentRef};
use super::help_prompt::HelpPrompt;
use super::help_style::HelpStyle;
use super::input_config::{Input, InputConfig};
use super::math::Transform;
use super::resources::font::{Font, TextCache};
use crate::app::file_data::FileDataRef;
use crate::app::system_data::SystemDataRef;

/// `Window::ScreenSaver`.
pub trait ScreenSaver {
    fn start_screen_saver(&mut self, system: Option<SystemDataRef>);
    fn stop_screen_saver(&mut self, to_resume: bool);
    fn render_screen_saver(&mut self);
    fn allow_sleep(&mut self) -> bool;
    fn update(&mut self, delta_time: i32);
    fn is_screen_saver_active(&mut self) -> bool;
    fn get_current_game(&mut self) -> Option<FileDataRef>;
    fn select_game(&mut self, launch: bool);
    fn input_during_screensaver(&mut self, config: &InputConfig, input: Input) -> bool;
}

/// `Window::InfoPopup`.
pub trait InfoPopup {
    fn render(&mut self, parent_trans: &Transform);
    fn stop(&mut self);
}

/// The members of ES's `Window`, used by both halves (`window_impl` holds
/// the rendering and lifecycle code).
pub(crate) struct WindowState {
    pub(crate) help: Option<Rc<RefCell<HelpComponent>>>,
    pub(crate) background_overlay: Option<Rc<RefCell<ImageComponent>>>,
    pub(crate) screen_saver: Option<Rc<RefCell<dyn ScreenSaver>>>,
    pub(crate) info_popup: Option<Rc<RefCell<dyn InfoPopup>>>,
    pub(crate) render_screen_saver: bool,
    /// Each GUI with the id it had when pushed, so it can be found while
    /// it is borrowed (a GUI removing itself).
    pub(crate) gui_stack: Vec<(ComponentId, ComponentRef)>,
    pub(crate) default_fonts: Vec<Rc<Font>>,
    pub(crate) frame_time_elapsed: i32,
    pub(crate) frame_count_elapsed: i32,
    pub(crate) average_delta_time: i32,
    pub(crate) frame_data_text: Option<TextCache>,
    pub(crate) normalize_next_update: bool,
    pub(crate) allow_sleep: bool,
    pub(crate) sleeping: bool,
    pub(crate) time_since_last_input: u32,
    pub(crate) rendered_help_prompts: bool,
    /// Work queued while a GUI was being dispatched (see [`defer`]).
    deferred: Vec<Box<dyn FnOnce()>>,
    /// Set by `updateHelpPrompts()`; served after dispatch.
    help_prompts_dirty: bool,
}

thread_local! {
    static WINDOW: RefCell<WindowState> = RefCell::new(WindowState {
        help: None,
        background_overlay: None,
        screen_saver: None,
        info_popup: None,
        render_screen_saver: false,
        gui_stack: Vec::new(),
        default_fonts: Vec::new(),
        frame_time_elapsed: 0,
        frame_count_elapsed: 0,
        average_delta_time: 10,
        frame_data_text: None,
        normalize_next_update: false,
        allow_sleep: true,
        sleeping: false,
        time_since_last_input: 0,
        rendered_help_prompts: false,
        deferred: Vec::new(),
        help_prompts_dirty: false,
    });
}

pub(crate) fn with<R>(f: impl FnOnce(&mut WindowState) -> R) -> R {
    WINDOW.with(|w| f(&mut w.borrow_mut()))
}

/// Runs `f` once the event currently being dispatched has been fully
/// handled. Used where ES calls into an object that is, in Rust, already
/// borrowed further up the stack (typically `ViewController::get()->...`
/// from inside a gamelist view).
pub fn defer(f: impl FnOnce() + 'static) {
    with(|w| w.deferred.push(Box::new(f)));
}

/// Runs deferred work and pending help-prompt refreshes. Called after every
/// dispatch; safe to call at any time no GUI is borrowed.
pub fn flush_deferred() {
    loop {
        let work = with(|w| std::mem::take(&mut w.deferred));
        if work.is_empty() {
            break;
        }
        for f in work {
            f();
        }
    }
    if with(|w| std::mem::take(&mut w.help_prompts_dirty)) {
        refresh_help_prompts();
    }
}

/// See [`GuiComponent::update_help_prompts`].
pub fn request_help_prompts_update() {
    with(|w| w.help_prompts_dirty = true);
}

fn refresh_help_prompts() {
    if let Some(top) = peek_gui() {
        // The top GUI may still be borrowed if this runs re-entrantly; it
        // will be refreshed on the next flush in that case.
        let Ok(mut top) = top.try_borrow_mut() else {
            request_help_prompts_update();
            return;
        };
        let prompts = top.get_help_prompts();
        let style = top.get_help_style();
        drop(top);
        set_help_prompts(&prompts, &style);
    }
}

/// `Window::pushGui`.
pub fn push_gui(gui: ComponentRef) {
    if let Some(top) = peek_gui() {
        call_top_window(top, false);
    }
    let id = gui.borrow().id();
    with(|w| w.gui_stack.push((id, gui.clone())));
    gui.borrow_mut().update_help_prompts();
}

/// `gui->topWindow(is_top)`. The GUI may be the one handling the current
/// event (it pushes a GUI or removes itself from its own input handler); it
/// is then mutably borrowed, and the call runs right after the event.
fn call_top_window(gui: ComponentRef, is_top: bool) {
    if let Ok(mut g) = gui.try_borrow_mut() {
        g.top_window(is_top);
        return;
    }
    defer(move || gui.borrow_mut().top_window(is_top));
}

/// `Window::removeGui`. Also what `delete this` becomes for a GUI: the GUI
/// leaves the stack now and is dropped once the current dispatch returns.
pub fn remove_gui(id: ComponentId) {
    let removed = with(|w| {
        let i = w.gui_stack.iter().position(|(gid, _)| *gid == id)?;
        let was_top = i == w.gui_stack.len() - 1;
        let (_, gui) = w.gui_stack.remove(i);
        Some((gui, was_top && !w.gui_stack.is_empty()))
    });
    if let Some((gui, new_top)) = removed {
        if new_top {
            if let Some(top) = peek_gui() {
                request_help_prompts_update();
                call_top_window(top, true);
            }
        }
        defer(move || drop(gui));
    }
}

/// `Window::peekGui`.
pub fn peek_gui() -> Option<ComponentRef> {
    with(|w| w.gui_stack.last().map(|(_, g)| g.clone()))
}

/// Id of the top GUI (`peekGui() == this` comparisons).
pub fn peek_gui_id() -> Option<ComponentId> {
    with(|w| w.gui_stack.last().map(|(id, _)| *id))
}

/// `Window::getGuiStackSize`.
pub fn get_gui_stack_size() -> usize {
    with(|w| w.gui_stack.len())
}

/// The whole stack, bottom first.
pub fn gui_stack() -> Vec<ComponentRef> {
    with(|w| w.gui_stack.iter().map(|(_, g)| g.clone()).collect())
}

/// `Window::textInput`.
pub fn text_input(text: &str) {
    if let Some(top) = peek_gui() {
        top.borrow_mut().text_input(text);
    }
    flush_deferred();
}

/// `Window::input`: screensaver controls, wake-up, screensaver cancel and
/// the `Debug` keyboard toggles, then the top GUI.
pub fn input(config: &InputConfig, input: Input) {
    window_impl::input(config, input);
    flush_deferred();
}

/// `Window::update`.
pub fn update(delta_time: i32) {
    window_impl::update(delta_time);
    flush_deferred();
}

/// `Window::render`.
pub fn render() {
    window_impl::render();
    flush_deferred();
}

/// `Window::setHelpPrompts`.
pub fn set_help_prompts(prompts: &[HelpPrompt], style: &HelpStyle) {
    window_impl::set_help_prompts(prompts, style);
}

pub fn normalize_next_update() {
    with(|w| w.normalize_next_update = true);
}

pub fn is_sleeping() -> bool {
    with(|w| w.sleeping)
}

pub fn get_allow_sleep() -> bool {
    with(|w| w.allow_sleep)
}

pub fn set_allow_sleep(sleep: bool) {
    with(|w| w.allow_sleep = sleep);
}

pub fn set_screen_saver(screen_saver: Rc<RefCell<dyn ScreenSaver>>) {
    with(|w| w.screen_saver = Some(screen_saver));
}

pub fn set_info_popup(info_popup: Option<Rc<RefCell<dyn InfoPopup>>>) {
    with(|w| w.info_popup = info_popup);
}

pub fn stop_info_popup() {
    if let Some(p) = with(|w| w.info_popup.clone()) {
        p.borrow_mut().stop();
    }
}

/// The parts of `Window.cpp` that need components, fonts and settings
/// (init, render, loading screen, help prompts, screensaver, sleep).
pub use window_impl::{
    cancel_screen_saver, deinit, init, render_help_prompts_early, render_loading_screen,
    render_screen_saver, start_screen_saver,
};

#[path = "window_impl.rs"]
mod window_impl;

#[cfg(test)]
mod push_from_handler_tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::core::gui_component::{GuiComponent, GuiComponentBase, make};
    use crate::core::input_config::InputConfig;

    /// Pushes a child GUI from its own input handler, like
    /// `OptionListComponent::open` or the app menus do.
    struct Opener {
        base: GuiComponentBase,
        top: Rc<Cell<Option<bool>>>,
    }

    impl GuiComponent for Opener {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
        fn input(&mut self, _config: &InputConfig, _input: Input) -> bool {
            push_gui(make(crate::core::gui_component::BasicComponent::default()));
            true
        }
        fn top_window(&mut self, is_top: bool) {
            self.top.set(Some(is_top));
        }
    }

    #[test]
    fn pushing_from_the_top_gui_handler_defers_its_top_window_call() {
        let _lock = crate::core::test_lock::lock();
        let top = Rc::new(Cell::new(None));
        let opener = make(Opener {
            base: GuiComponentBase::new(),
            top: top.clone(),
        });
        push_gui(opener.clone());
        let config = InputConfig::new(
            crate::core::input_config::DEVICE_KEYBOARD,
            "Keyboard",
            "Keyboard",
        );
        input(&config, Input::default());
        assert_eq!(top.get(), Some(false));
        assert_eq!(get_gui_stack_size(), 2);
        for gui in gui_stack() {
            remove_gui(gui.borrow().id());
        }
        flush_deferred();
    }
}
