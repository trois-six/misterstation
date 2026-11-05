//! What the MiSTer system screens share (not part of ES): menus that
//! rebuild their rows when a backend posts a new state, the bridge that
//! brings a worker's state to the UI thread, and small dialog helpers.
//!
//! # Live menus
//!
//! A [`LiveMenu`] is an ES-looking `GuiSettings` whose rows are built by a
//! [`Screen`]. After each input, update and return to the top of the
//! stack it asks the screen whether something changed
//! ([`Screen::poll`]); if so the rows are built again, keeping the cursor
//! on the row with the same key. Switches and option lists act when their
//! value changes (`watchers`), as Batocera's `setOnChangedCallback`, since
//! the backends apply them at once rather than when the menu closes.
//!
//! # Pumps
//!
//! A backend worker posts its state from its thread and calls a
//! [`Waker`]. The waker made by [`PumpKey::waker`] posts one function to
//! the UI thread (coalesced while it is pending), which calls the
//! session's [`Pumped::pump`]: the state is taken and its notices become
//! toasts even when another GUI (a message box, the keyboard) covers the
//! screen, whose rows follow when it is on top again. Nothing runs while
//! no screen is open: sessions exist only while their screen does.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::app::guis::gui_settings::{CustomEditor, GuiSettings};
use crate::app::mister::system::worker::Waker;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::make_arrow;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::resources::font::Alignment;
use crate::core::window;

// ---------------------------------------------------------------------------
// Pumps
// ---------------------------------------------------------------------------

/// A session whose backend posts states from another thread.
pub(crate) trait Pumped {
    /// Takes the backend's latest state (UI thread). Must not block.
    fn pump(&self);
}

thread_local! {
    /// The open sessions, by key.
    static PUMPS: RefCell<HashMap<u64, Weak<dyn Pumped>>> = RefCell::new(HashMap::new());
}

static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

/// A session's registration: its key, removed when dropped.
pub(crate) struct PumpKey(u64);

impl PumpKey {
    pub(crate) fn new() -> Self {
        Self(NEXT_KEY.fetch_add(1, Ordering::Relaxed))
    }

    /// The waker to give the backend: from the worker thread, it posts one
    /// call of the session's pump to the UI thread (none while one is
    /// pending).
    pub(crate) fn waker(&self) -> Waker {
        let key = self.0;
        let ui = window::ui_thread();
        let pending = Arc::new(AtomicBool::new(false));
        Arc::new(move || {
            if pending.swap(true, Ordering::AcqRel) {
                return;
            }
            let pending = Arc::clone(&pending);
            ui.post(move || {
                pending.store(false, Ordering::Release);
                run_pump(key);
            });
        })
    }

    /// Makes the posted calls reach `session`.
    pub(crate) fn register(&self, session: Weak<dyn Pumped>) {
        PUMPS.with(|p| p.borrow_mut().insert(self.0, session));
    }
}

impl Drop for PumpKey {
    fn drop(&mut self) {
        let _ = PUMPS.try_with(|p| p.borrow_mut().remove(&self.0));
    }
}

/// The function a waker posts.
fn run_pump(key: u64) {
    let session = PUMPS.with(|p| p.borrow().get(&key).and_then(Weak::upgrade));
    if let Some(session) = session {
        session.pump();
    }
}

// ---------------------------------------------------------------------------
// Live menus
// ---------------------------------------------------------------------------

/// What [`Screen::poll`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Poll {
    /// Nothing new.
    Same,
    /// Build the rows again.
    Rebuild,
    /// The screen has nothing left to show (its device is gone): close it.
    Close,
}

/// The rows of a [`LiveMenu`].
pub(crate) trait Screen: 'static {
    /// Takes what the backends posted since the last call.
    fn poll(&mut self) -> Poll;
    /// Adds the rows.
    fn build(&mut self, b: &mut Builder);
}

/// A switch or option list acting when its value changes.
enum Watcher {
    Switch(Rc<RefCell<SwitchComponent>>, bool, Rc<dyn Fn(bool)>),
    Options(
        Rc<RefCell<OptionListComponent<String>>>,
        String,
        Rc<dyn Fn(&str)>,
    ),
}

/// Adds rows to a [`LiveMenu`], each with a key that keeps the cursor on
/// it when the rows are built again.
pub(crate) struct Builder<'a> {
    settings: &'a mut GuiSettings,
    keys: Vec<(i32, String)>,
    watchers: Vec<Watcher>,
    dirty: Rc<Cell<bool>>,
}

/// A value shown at the right of a row (the menu font and color, like the
/// values of ES's menus).
pub(crate) fn value_text(value: &str) -> Rc<RefCell<TextComponent>> {
    let theme = menu_theme();
    gui_component::make(TextComponent::with_text(
        value,
        theme.text_font(),
        theme.text_color,
        Alignment::Right,
    ))
}

impl Builder<'_> {
    /// The menu.
    pub(crate) fn settings(&mut self) -> &mut GuiSettings {
        self.settings
    }

    /// Set by a row's action to build the rows again right after it.
    pub(crate) fn dirty(&self) -> Rc<Cell<bool>> {
        self.dirty.clone()
    }

    /// Records the key of the row just added.
    fn mark(&mut self, key: &str) {
        let last = self.settings.menu().borrow().size() - 1;
        self.keys.push((last, key.to_owned()));
    }

    /// A group header (shown when the menu theme styles groups).
    pub(crate) fn group(&mut self, label: &str) {
        self.settings.add_group(label);
    }

    /// `label` (uppercased) and a value.
    pub(crate) fn info(&mut self, key: &str, label: &str, value: &str) {
        self.settings.add_with_label(label, value_text(value));
        self.mark(key);
    }

    /// An entry running `func` (`label` kept as is, as Batocera's
    /// `addEntry`), with a submenu arrow when `arrow`.
    pub(crate) fn entry(
        &mut self,
        key: &str,
        label: &str,
        arrow: bool,
        func: Option<Rc<dyn Fn()>>,
    ) {
        self.settings.add_entry(label, arrow, func, false, false);
        self.mark(key);
    }

    /// An entry whose label is a name (an SSID, a device: kept as is) with
    /// a value at the right; A runs `func`.
    pub(crate) fn named(&mut self, key: &str, name: &str, value: &str, func: Option<Rc<dyn Fn()>>) {
        let theme = menu_theme();
        let mut row = ComponentListRow::new();
        row.add_element(
            gui_component::make(TextComponent::with_text(
                name,
                theme.text_font(),
                theme.text_color,
                Alignment::start(),
            )),
            true,
            true,
        );
        if !value.is_empty() {
            row.add_element(value_text(value), false, true);
        }
        if let Some(func) = func {
            row.add_element(make_arrow(), false, true);
            row.make_accept_input_handler(move || func());
        }
        self.settings.add_row(&row);
        self.mark(key);
    }

    /// A switch; `on_change` runs when the user flips it.
    pub(crate) fn switch(
        &mut self,
        key: &str,
        label: &str,
        state: bool,
        on_change: impl Fn(bool) + 'static,
    ) -> Rc<RefCell<SwitchComponent>> {
        let comp = gui_component::make(SwitchComponent::new(state));
        self.settings.add_with_label(label, comp.clone());
        self.mark(key);
        self.watchers
            .push(Watcher::Switch(comp.clone(), state, Rc::new(on_change)));
        comp
    }

    /// An option list of `(name, value)`; `on_change` runs with the new
    /// value when the user picks another one. The first entry is selected
    /// when `selected` matches none.
    pub(crate) fn options(
        &mut self,
        key: &str,
        label: &str,
        values: &[(String, String)],
        selected: &str,
        on_change: impl Fn(&str) + 'static,
    ) -> Rc<RefCell<OptionListComponent<String>>> {
        let comp = OptionListComponent::<String>::new(label, false);
        let any = values.iter().any(|(_, v)| v == selected);
        {
            let mut c = comp.borrow_mut();
            for (i, (name, value)) in values.iter().enumerate() {
                c.add(name, value.clone(), value == selected || (!any && i == 0));
            }
        }
        let current = comp.borrow().get_selected();
        self.settings.add_with_label(label, comp.clone());
        self.mark(key);
        self.watchers
            .push(Watcher::Options(comp.clone(), current, Rc::new(on_change)));
        comp
    }

    /// A text row: A opens the text entry (the on-screen keyboard with
    /// Batocera's `UseOSK`) starting from `value`; `on_save` gets the new
    /// text.
    pub(crate) fn text(
        &mut self,
        key: &str,
        label: &str,
        value: &str,
        on_save: impl Fn(&str) + 'static,
    ) {
        let editor: CustomEditor = Rc::new(|title: &str, value: &str, ok: OkCallback| {
            edit_text(title, value, ok);
        });
        self.settings
            .add_input_text_row(label, value, false, Some(editor), Some(Rc::new(on_save)));
        self.mark(key);
    }
}

/// A `GuiSettings` whose rows a [`Screen`] builds, rebuilt when the screen
/// reports a change (see the module documentation).
pub(crate) struct LiveMenu<S: Screen> {
    settings: GuiSettings,
    screen: S,
    keys: Vec<(i32, String)>,
    watchers: Vec<Watcher>,
    dirty: Rc<Cell<bool>>,
}

impl<S: Screen> LiveMenu<S> {
    /// A menu with BACK.
    pub(crate) fn new(title: &str, screen: S) -> Self {
        Self::with_settings(GuiSettings::new(title), screen)
    }

    /// A menu with a `button` before BACK running `func`.
    pub(crate) fn with_button(title: &str, screen: S, button: &str, func: Rc<dyn Fn()>) -> Self {
        Self::with_settings(
            GuiSettings::new_with_button(title, button, Some(func)),
            screen,
        )
    }

    fn with_settings(settings: GuiSettings, screen: S) -> Self {
        let mut menu = Self {
            settings,
            screen,
            keys: Vec::new(),
            watchers: Vec::new(),
            dirty: Rc::new(Cell::new(false)),
        };
        menu.screen.poll();
        menu.rebuild();
        menu
    }

    /// The screen.
    #[cfg(test)]
    pub(crate) fn screen(&self) -> &S {
        &self.screen
    }

    /// The menu.
    #[cfg(test)]
    pub(crate) fn settings(&self) -> &GuiSettings {
        &self.settings
    }

    /// Builds the rows again, keeping the cursor on the same key (or row).
    fn rebuild(&mut self) {
        self.dirty.set(false);
        let menu = self.settings.menu().clone();
        let (cursor, on_buttons) = {
            let m = menu.borrow();
            (m.get_cursor_index(), m.is_cursor_to_buttons())
        };
        let old_key = self
            .keys
            .iter()
            .find(|(i, _)| *i == cursor)
            .map(|(_, k)| k.clone());

        self.settings.clear();
        let mut b = Builder {
            settings: &mut self.settings,
            keys: Vec::new(),
            watchers: Vec::new(),
            dirty: self.dirty.clone(),
        };
        self.screen.build(&mut b);
        let (keys, watchers) = (b.keys, b.watchers);
        self.keys = keys;
        self.watchers = watchers;
        self.settings.update_size();

        let size = menu.borrow().size();
        if size > 0 {
            let target = old_key
                .and_then(|k| self.keys.iter().find(|(_, kk)| *kk == k).map(|(i, _)| *i))
                .unwrap_or_else(|| cursor.clamp(0, size - 1));
            let list = menu.borrow().list().clone();
            list.borrow_mut().set_cursor_to_row(target, true);
        }
        if on_buttons {
            menu.borrow_mut().set_cursor_to_buttons();
        }
        window::request_help_prompts_update();
    }

    /// Runs the actions of the switches and lists the user changed.
    fn check_watchers(&mut self) {
        let mut actions: Vec<Box<dyn FnOnce()>> = Vec::new();
        for w in &mut self.watchers {
            match w {
                Watcher::Switch(comp, last, action) => {
                    let state = comp.borrow().get_state();
                    if state != *last {
                        *last = state;
                        let action = action.clone();
                        actions.push(Box::new(move || action(state)));
                    }
                }
                Watcher::Options(comp, last, action) => {
                    let value = comp.borrow().get_selected();
                    if value != *last {
                        last.clone_from(&value);
                        let action = action.clone();
                        actions.push(Box::new(move || action(&value)));
                    }
                }
            }
        }
        for action in actions {
            action();
        }
    }

    /// Polls the screen; rebuilds or closes as it says.
    fn refresh(&mut self) {
        match self.screen.poll() {
            Poll::Close => {
                self.settings.close();
                return;
            }
            Poll::Rebuild => self.dirty.set(true),
            Poll::Same => {}
        }
        if self.dirty.get() {
            self.rebuild();
        }
    }
}

impl<S: Screen> GuiComponent for LiveMenu<S> {
    fn base(&self) -> &GuiComponentBase {
        GuiComponent::base(&self.settings)
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        GuiComponent::base_mut(&mut self.settings)
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let consumed = self.settings.input(config, input);
        self.check_watchers();
        self.refresh();
        consumed
    }

    fn update(&mut self, delta_time: i32) {
        self.settings.update(delta_time);
        self.refresh();
    }

    fn top_window(&mut self, is_top: bool) {
        self.settings.top_window(is_top);
        if is_top {
            self.refresh();
        }
    }

    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.settings.get_help_prompts()
    }
}

// ---------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------

/// Tests: answers a text entry (`title`, `value`); `None`: cancelled.
#[cfg(test)]
pub(crate) type TestEditor = Rc<dyn Fn(&str, &str) -> Option<String>>;

#[cfg(test)]
thread_local! {
    /// Tests: answers text entries instead of the popup.
    static TEST_EDITOR: RefCell<Option<TestEditor>> =
        const { RefCell::new(None) };
}

/// Tests: `editor(title, value)` answers the next text entries (`None`:
/// cancelled); `None` restores the popup.
#[cfg(test)]
pub(crate) fn set_test_editor(editor: Option<TestEditor>) {
    TEST_EDITOR.with(|e| *e.borrow_mut() = editor);
}

/// Opens the text entry (`GuiTextEditPopup`: Batocera's on-screen keyboard
/// while `UseOSK` is on) with `title` and `value`; `ok` gets the text.
/// Returns the popup's id.
pub(crate) fn edit_text(title: &str, value: &str, ok: OkCallback) -> Option<ComponentId> {
    edit_text_password(title, value, false, ok)
}

/// [`edit_text`], a password entry (dots) when `password` is true.
pub(crate) fn edit_text_password(
    title: &str,
    value: &str,
    password: bool,
    ok: OkCallback,
) -> Option<ComponentId> {
    #[cfg(test)]
    {
        let editor = TEST_EDITOR.with(|e| e.borrow().clone());
        if let Some(editor) = editor {
            if let Some(text) = editor(title, value) {
                ok(&text);
            }
            return None;
        }
    }
    let popup =
        gui_component::make(GuiTextEditPopup::new(title, value, ok, false).with_password(password));
    let id = popup.borrow().id();
    window::push_gui(popup);
    Some(id)
}

/// A message box with OK.
pub(crate) fn message(text: &str) {
    message_id(text);
}

/// A message box with OK; its id.
pub(crate) fn message_id(text: &str) -> ComponentId {
    push_box(GuiMsgBox::new(text))
}

/// A YES / NO box; YES runs `yes`.
pub(crate) fn confirm(text: &str, yes: impl Fn() + 'static) -> ComponentId {
    push_box(GuiMsgBox::new_ex(
        text,
        tr("YES"),
        Some(Rc::new(yes)),
        tr("NO"),
        None,
        "",
        None,
    ))
}

/// A box with two answers.
pub(crate) fn ask(
    text: &str,
    first: &str,
    on_first: impl Fn() + 'static,
    second: &str,
    on_second: impl Fn() + 'static,
) -> ComponentId {
    push_box(GuiMsgBox::new_ex(
        text,
        first,
        Some(Rc::new(on_first)),
        second,
        Some(Rc::new(on_second)),
        "",
        None,
    ))
}

fn push_box(msg: GuiMsgBox) -> ComponentId {
    let gui = gui_component::make(msg);
    let id = gui.borrow().id();
    let gui: ComponentRef = gui;
    window::push_gui(gui);
    id
}

#[cfg(test)]
thread_local! {
    /// Tests: the toasts shown.
    static TEST_TOASTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Tests: the toasts shown since the last call.
#[cfg(test)]
pub(crate) fn take_test_toasts() -> Vec<String> {
    TEST_TOASTS.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

/// Tests: the toasts shown since the last [`take_test_toasts`].
#[cfg(test)]
pub(crate) fn test_toasts() -> Vec<String> {
    TEST_TOASTS.with(|t| t.borrow().clone())
}

/// A toast (Batocera's notification), for the default duration.
pub(crate) fn toast(text: &str) {
    #[cfg(test)]
    TEST_TOASTS.with(|t| t.borrow_mut().push(text.to_owned()));
    window::display_notification_message(text, -1);
}

/// Closes the GUI `id` if it is still open (a dialog the backend made
/// obsolete).
pub(crate) fn close_gui(id: ComponentId) {
    window::remove_gui(id);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counter(Cell<u32>);

    impl Pumped for Counter {
        fn pump(&self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn a_waker_posts_one_pump_to_the_ui_thread() {
        let _lock = crate::core::test_lock::lock();
        let session = Rc::new(Counter(Cell::new(0)));
        let key = PumpKey::new();
        let weak: Weak<dyn Pumped> = Rc::downgrade(&session) as _;
        key.register(weak);
        let waker = key.waker();
        // a burst from the worker: one call while it is pending
        std::thread::spawn(move || {
            waker();
            waker();
        })
        .join()
        .unwrap();
        window::update(16);
        assert_eq!(session.0.get(), 1);
        window::update(16);
        assert_eq!(session.0.get(), 1);

        // after the session is gone, nothing runs
        let waker = key.waker();
        drop(key);
        waker();
        window::update(16);
        assert_eq!(session.0.get(), 1);
    }
}
