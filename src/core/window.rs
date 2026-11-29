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
//!
//! # Additions (Batocera)
//!
//! * Other threads reach the window through a [`UiThread`] handle taken on
//!   the UI thread ([`ui_thread`]): `postToUiThread` ([`UiThread::post`]),
//!   toasts (`displayNotificationMessage`,
//!   [`UiThread::display_notification_message`]) and progress cards
//!   (`createAsyncNotificationComponent`,
//!   [`UiThread::create_async_notification`]). Posting wakes the main
//!   loop through `power_saver::push_refresh_event`; the UI thread takes
//!   the work in `update`. While nothing was posted, `update` reads one
//!   atomic flag (no lock); nothing exists before the first [`ui_thread`].
//! * Toasts stack at the top center, progress cards at the top right
//!   (`window_impl`); they hold the power saver only while they animate.
//! * The themable splash screen (`Splash`, `src/core/splash.rs`) behind
//!   [`render_loading_screen`], plus the per-game launch splash
//!   ([`set_custom_splash_screen`]).
//! * The menu background of Batocera themes: while a menu is open over
//!   the bottom GUI and the menu theme has a `fadeShader`, the frozen
//!   screen processed once (`renderer::effects::MenuBackgroundShader`) is
//!   drawn instead of the bottom GUI; it is dropped when the stack is back
//!   to one GUI, the menu theme changes, or on [`deinit`]. RetroPie
//!   themes have none: ES's rendering.
//! * The `screen` view's extras of a Batocera theme
//!   ([`on_theme_changed`]), updated with the top GUI and drawn above
//!   everything but the screensaver.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::components::async_notification_component::{
    AsyncNotificationComponent, AsyncNotificationHandle, AsyncNotificationShared,
};
use super::components::help_component::HelpComponent;
use super::components::image_component::ImageComponent;
use super::frame_elision;
use super::gui_component::{ComponentId, ComponentRef};
use super::help_prompt::HelpPrompt;
use super::help_style::HelpStyle;
use super::input_config::{Input, InputConfig};
use super::power_saver;
use super::renderer::effects::MenuBackgroundShader;
use super::resources::font::{Font, TextCache};
use super::splash::Splash;
use super::theme_data::menu::MenuTheme;
use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_info_popup::GuiInfoPopup;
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
    /// Not in ES: whether [`render_screen_saver`](Self::render_screen_saver)
    /// now covers the whole screen with opaque pixels, so that nothing
    /// drawn before it can show (see `window_impl::render`).
    fn hides_screen(&mut self) -> bool {
        false
    }
}

/// The members of ES's `Window`, used by both halves (`window_impl` holds
/// the rendering and lifecycle code).
pub(crate) struct WindowState {
    pub(crate) help: Option<Rc<RefCell<HelpComponent>>>,
    pub(crate) background_overlay: Option<Rc<RefCell<ImageComponent>>>,
    pub(crate) screen_saver: Option<Rc<RefCell<dyn ScreenSaver>>>,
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
    /// `mNotificationMessages`: toasts waiting for their popup (one is
    /// created per update, as in Batocera).
    pub(crate) notification_messages: VecDeque<(String, i32)>,
    /// `mNotificationPopups`, top first.
    pub(crate) notification_popups: Vec<Rc<RefCell<GuiInfoPopup>>>,
    /// `mAsyncNotificationComponent`, top first.
    pub(crate) async_notifications: Vec<Rc<RefCell<AsyncNotificationComponent>>>,
    /// The power saver is held for an animating toast or card.
    pub(crate) notification_hold: bool,
    /// `mSplash`.
    pub(crate) splash: Option<SplashState>,
    /// `mMenuBackgroundShaderTextureCache`: the processed frozen screen
    /// drawn instead of the bottom GUI while a menu is open (`fadeShader`
    /// of a Batocera theme's `menu` view).
    pub(crate) menu_background: MenuBackgroundShader,
    /// The menu theme `menu_background` was computed for (kept so a theme
    /// change is noticed; `None` while it is inactive).
    pub(crate) menu_background_theme: Option<Rc<MenuTheme>>,
    /// `mScreenExtras`: the `screen` view's extras of a Batocera theme,
    /// drawn above the GUIs; empty otherwise.
    pub(crate) screen_extras: Vec<ComponentRef>,
}

/// Not in ES (performance): what ES's loading screen keeps for the
/// loading sequence. ES makes the logo (read, parsed and rasterized from
/// `:/splash.svg`) and draws the screen at each call, every 10 ms while
/// the systems load, although it changes once per system.
#[derive(Default)]
pub(crate) struct EsLoadingScreen {
    /// The logo, laid out for the screen size (width, height) it was made
    /// for.
    pub(crate) logo: Option<(ImageComponent, i32, i32)>,
    /// What was drawn last (text, percent's bits, opacity, screen size):
    /// the same screen is not drawn again.
    pub(crate) drawn: Option<(String, u32, u8, i32, i32)>,
}

/// What `mSplash` shows.
pub(crate) enum SplashState {
    /// The loading screen is ES's own (RetroPie theme set, no alternate
    /// picture): decided once per loading sequence.
    Es(Box<EsLoadingScreen>),
    /// Batocera's splash; `loading` for the loading screen (closed by the
    /// next frame of the main loop), not for the launch splash.
    Splash { splash: Box<Splash>, loading: bool },
}

thread_local! {
    static WINDOW: RefCell<WindowState> = RefCell::new(WindowState {
        help: None,
        background_overlay: None,
        screen_saver: None,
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
        notification_messages: VecDeque::new(),
        notification_popups: Vec::new(),
        async_notifications: Vec::new(),
        notification_hold: false,
        splash: None,
        menu_background: MenuBackgroundShader::default(),
        menu_background_theme: None,
        screen_extras: Vec::new(),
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
        frame_elision::request();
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
    frame_elision::request();
    if let Some(top) = peek_gui() {
        // Batocera (I8): `hitTest(-1, -1)`, the pointer leaves the old top
        super::mouse::clear_hover_of(&top);
        call_top_window(top, false);
    }
    let id = gui.borrow().id();
    with(|w| w.gui_stack.push((id, gui.clone())));
    gui.borrow_mut().update_help_prompts();
    // Batocera (T1): `pushGui` calls `onShow`, where the menus are said
    if crate::core::text_to_speech::is_enabled() {
        crate::core::components::menu_component::say_shown_menus(&gui);
    }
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

thread_local! {
    /// The close hook of each live GUI whose ES destructor does work (see
    /// [`set_close_hook`]).
    static CLOSE_HOOKS: RefCell<HashMap<ComponentId, Rc<dyn Fn()>>> =
        RefCell::new(HashMap::new());
}

/// Registers what ES's destructor of the GUI `id` does. ES runs it at
/// `delete`, while the singletons it reaches (`ViewController::get()`,
/// the systems) still exist; [`remove_gui`] runs it right away for the
/// same reason, and only the memory release waits for the end of the
/// current event. The hook must not borrow the GUI itself (the GUI may be
/// handling the event that removes it): it captures the shared state it
/// needs. A GUI dropped without [`remove_gui`] (never pushed) runs it from
/// its `Drop` through [`run_close_hook`]; it runs at most once.
pub fn set_close_hook(id: ComponentId, hook: Rc<dyn Fn()>) {
    CLOSE_HOOKS.with(|h| h.borrow_mut().insert(id, hook));
}

/// Runs the close hook registered for `id`, if it has not run yet.
pub fn run_close_hook(id: ComponentId) {
    let hook = CLOSE_HOOKS
        .try_with(|h| h.borrow_mut().remove(&id))
        .ok()
        .flatten();
    if let Some(hook) = hook {
        hook();
    }
}

/// `Window::removeGui`. Also what `delete this` becomes for a GUI: its
/// close hook ([`set_close_hook`], ES's destructor body) runs now, then
/// the GUI leaves the stack (`~GuiComponent` calls `removeGui`) and is
/// dropped once the current dispatch returns.
pub fn remove_gui(id: ComponentId) {
    run_close_hook(id);
    frame_elision::request();
    let removed = with(|w| {
        let i = w.gui_stack.iter().position(|(gid, _)| *gid == id)?;
        let was_top = i == w.gui_stack.len() - 1;
        let (_, gui) = w.gui_stack.remove(i);
        Some((gui, was_top && !w.gui_stack.is_empty()))
    });
    if let Some((gui, new_top)) = removed {
        // Batocera (I8): a removed GUI loses the mouse capture
        super::mouse::on_gui_removed(id);
        if new_top && let Some(top) = peek_gui() {
            request_help_prompts_update();
            call_top_window(top, true);
        }
        defer(move || drop(gui));
    }
}

/// `mHelp`, once created (Batocera's mouse tests it after the top GUI).
pub fn help_component() -> Option<Rc<RefCell<HelpComponent>>> {
    with(|w| w.help.clone())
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
    frame_elision::request();
    if let Some(top) = peek_gui() {
        top.borrow_mut().text_input(text);
    }
    flush_deferred();
}

/// `Window::input`: screensaver controls, wake-up, screensaver cancel and
/// the `Debug` keyboard toggles, then the top GUI.
pub fn input(config: &InputConfig, input: Input) {
    frame_elision::request();
    window_impl::input(config, input);
    flush_deferred();
}

/// `Window::update`.
pub fn update(delta_time: i32) {
    // Batocera (I8): the coalesced pointer motion, the pointer hidden 5 s
    // after its last move
    super::mouse::update(delta_time);
    window_impl::update(delta_time);

    flush_deferred();
}

/// Whether the next [`render`] has work of its own beyond drawing: the
/// screensaver to start or the window to put to sleep (see
/// `frame_elision`: such a frame is not skipped).
pub fn render_due() -> bool {
    window_impl::render_due()
}

/// `Window::render`.
pub fn render() {
    window_impl::render();
    flush_deferred();
}

/// `Window::setHelpPrompts`.
pub fn set_help_prompts(prompts: &[HelpPrompt], style: &HelpStyle) {
    frame_elision::request();
    window_impl::set_help_prompts(prompts, style);
}

pub fn normalize_next_update() {
    with(|w| w.normalize_next_update = true);
}

pub fn is_sleeping() -> bool {
    with(|w| w.sleeping)
}

/// A pointer event that is no input (the wheel) while the screensaver or
/// the sleeping screen hides the GUIs: it wakes the screen or ends the
/// screensaver, as any input, and goes no further (review W2-10: the
/// wheel scrolled the hidden list). False when nothing hid the GUIs.
pub fn wake_from_pointer() -> bool {
    let woke = window_impl::wake_from_pointer();
    if woke {
        flush_deferred();
    }
    woke
}

/// Whether the screensaver covers the screen (`mRenderScreenSaver`).
pub fn is_screen_saver_shown() -> bool {
    with(|w| w.render_screen_saver)
}

#[cfg(test)]
pub fn set_allow_sleep(sleep: bool) {
    with(|w| w.allow_sleep = sleep);
}

pub fn set_screen_saver(screen_saver: Rc<RefCell<dyn ScreenSaver>>) {
    with(|w| w.screen_saver = Some(screen_saver));
}

// Cross-thread access (Batocera) ---------------------------------------------

/// `PostedFunction`.
struct PostedFunction {
    func: Box<dyn FnOnce() + Send>,
    /// `container`: the component the work belongs to, see
    /// [`unregister_posted_functions`].
    container: Option<ComponentId>,
}

/// What other threads queued for the UI thread.
#[derive(Default)]
pub(crate) struct Posted {
    functions: Vec<PostedFunction>,
    pub(crate) messages: Vec<(String, i32)>,
    pub(crate) cards: Vec<(Arc<AsyncNotificationShared>, bool)>,
}

/// The queue behind a [`UiThread`] (Batocera's `mNotificationMessagesLock`
/// and the lists it guards).
struct UiQueue {
    /// Something was queued, or a progress card changed, since the UI
    /// thread last looked: the only thing `update` reads when idle.
    pending: AtomicBool,
    posted: Mutex<Posted>,
}

/// A handle on the UI thread's window for other threads: what Batocera's
/// worker threads reach through their `Window*`. Take it on the UI thread
/// with [`ui_thread`] and move clones into the threads.
#[derive(Clone)]
pub struct UiThread(Arc<UiQueue>);

impl UiThread {
    fn queue(&self, f: impl FnOnce(&mut Posted)) {
        f(&mut self.0.posted.lock().unwrap_or_else(PoisonError::into_inner));
        self.wake();
    }

    /// Makes the UI thread look at its queue and progress cards on its next
    /// update, ending the main loop's wait for events if needed.
    pub(crate) fn wake(&self) {
        self.0.pending.store(true, Ordering::Release);
        power_saver::push_refresh_event();
    }

    /// `postToUiThread(func)`: runs `func` on the UI thread at its next
    /// update.
    pub fn post(&self, func: impl FnOnce() + Send + 'static) {
        self.queue(|p| {
            p.functions.push(PostedFunction {
                func: Box::new(func),
                container: None,
            });
        });
    }

    /// Like [`UiThread::post`], without ending the main loop's wait for
    /// events: `func` runs at the next frame, whenever something wakes the
    /// loop (an input, an animation, a [`power_saver::wake_in`] deadline).
    /// For work polling something on the UI thread, which must not keep
    /// the loop busy.
    pub fn post_quiet(&self, func: impl FnOnce() + Send + 'static) {
        self.0
            .posted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .functions
            .push(PostedFunction {
                func: Box::new(func),
                container: None,
            });
        self.0.pending.store(true, Ordering::Release);
    }

    /// `postToUiThread(func, data)`: like [`UiThread::post`], dropped by
    /// [`unregister_posted_functions`]`(container)` if not run yet.
    pub fn post_for(&self, container: ComponentId, func: impl FnOnce() + Send + 'static) {
        self.queue(|p| {
            p.functions.push(PostedFunction {
                func: Box::new(func),
                container: Some(container),
            });
        });
    }

    /// `displayNotificationMessage(message, duration = -1)`: shows a toast
    /// for `duration` milliseconds; 0 or less means the
    /// `audio.display_titles_time` setting (seconds), 10 s when it is not
    /// within 3 to 120.
    pub fn display_notification_message(&self, message: &str, duration: i32) {
        let duration = if duration <= 0 {
            let seconds = super::settings::get_int("audio.display_titles_time");
            if seconds <= 2 || seconds > 120 {
                DEFAULT_NOTIFICATION_DURATION
            } else {
                seconds * 1000
            }
        } else {
            duration
        };
        let message = message.to_owned();
        self.queue(|p| p.messages.push((message, duration)));
    }

    /// `createAsyncNotificationComponent(actionLine = true)`: a progress
    /// card shown at the top right until its handle is closed (or every
    /// clone of it dropped). Updating the handle redraws the card once.
    pub fn create_async_notification(&self, action_line: bool) -> AsyncNotificationHandle {
        let shared = Arc::new(AsyncNotificationShared::default());
        let handle = AsyncNotificationHandle::new(shared.clone(), self.clone());
        self.queue(|p| p.cards.push((shared, action_line)));
        handle
    }
}

/// The toast duration for a duration of 0 or less.
pub const DEFAULT_NOTIFICATION_DURATION: i32 = 10 * 1000;

thread_local! {
    /// This (UI) thread's queue, created by the first [`ui_thread`].
    static UI_QUEUE: OnceCell<UiThread> = const { OnceCell::new() };
}

/// The [`UiThread`] handle of this (UI) thread. The first call creates the
/// queue and the power saver's wake descriptor.
pub fn ui_thread() -> UiThread {
    UI_QUEUE.with(|q| {
        q.get_or_init(|| {
            power_saver::enable_refresh_events();
            UiThread(Arc::new(UiQueue {
                pending: AtomicBool::new(false),
                posted: Mutex::new(Posted::default()),
            }))
        })
        .clone()
    })
}

/// What other threads queued since the last call, or `None` (one atomic
/// load, no lock) when nothing was.
pub(crate) fn take_posted() -> Option<Posted> {
    UI_QUEUE.with(|q| {
        let q = q.get()?;
        if !q.0.pending.load(Ordering::Acquire) || !q.0.pending.swap(false, Ordering::AcqRel) {
            return None;
        }
        power_saver::take_refresh_event();
        Some(std::mem::take(
            &mut *q.0.posted.lock().unwrap_or_else(PoisonError::into_inner),
        ))
    })
}

/// `processPostedFunctions`: runs the posted functions, in order.
pub(crate) fn process_posted_functions(posted: &mut Posted) {
    for f in std::mem::take(&mut posted.functions) {
        (f.func)();
    }
}

/// `unregisterPostedFunctions(data)`: drops the functions posted for
/// `container` that did not run yet.
pub fn unregister_posted_functions(container: ComponentId) {
    UI_QUEUE.with(|q| {
        if let Some(q) = q.get() {
            q.0.posted
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .functions
                .retain(|f| f.container != Some(container));
        }
    });
}

/// `displayNotificationMessage` on the UI thread.
pub fn display_notification_message(message: &str, duration: i32) {
    ui_thread().display_notification_message(message, duration);
}

/// `createAsyncNotificationComponent` on the UI thread.
pub fn create_async_notification_component(action_line: bool) -> AsyncNotificationHandle {
    ui_thread().create_async_notification(action_line)
}

/// The settings change needing a reboot (Batocera's `reboot` /
/// `exitreboot` menu variables, `GuiMenu` `onFinalize`): with
/// `--exit-on-reboot-required` (`ExitOnRebootRequired`) an `exitreboot`
/// change quits instead; otherwise the "REBOOT REQUIRED" toast is shown.
pub fn reboot_required(exit_reboot: bool) {
    if exit_reboot && super::settings::get_bool("ExitOnRebootRequired") {
        super::platform::quit_es(super::platform::QuitMode::Quit);
        return;
    }
    display_notification_message(REBOOT_REQUIRED_MESSAGE, -1);
}

/// The toast of [`reboot_required`] (U+F011 is the power icon of the
/// icon font).
pub const REBOOT_REQUIRED_MESSAGE: &str =
    "\u{F011}  REBOOT REQUIRED TO APPLY THE NEW CONFIGURATION";

#[cfg(test)]
pub use window_impl::take_test_toasts;
/// The parts of `Window.cpp` that need components, fonts and settings
/// (init, render, loading screen, help prompts, screensaver, sleep).
pub use window_impl::{
    cancel_screen_saver, cancel_screen_saver_after_suspend, close_splash_screen, deinit, init,
    on_theme_changed, render_help_prompts_early, render_loading_screen, render_screen_saver,
    render_splash_screen, set_custom_splash_screen, start_screen_saver, stop_notification_popups,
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
