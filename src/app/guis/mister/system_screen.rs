//! What the MiSTer system screens share: a settings menu built from a
//! state loaded in the background ([`Loaded`]), blocking calls run under
//! Batocera's busy popup ([`busy`]), message boxes, toasts, value rows,
//! list pickers and the text editor (the on-screen keyboard).
//!
//! Every system call of the backends blocks (process starts, `/proc`
//! scans, SD writes, root remounts): the screens never make one on the GUI
//! thread. A load or an action runs on the shared background worker of
//! `GuiLoading` (`run_in_background`: one thread, started on demand and
//! ended when idle), so an idle screen has no thread at all.
//!
//! The network, Bluetooth and controller screens, whose backends post
//! states from long-lived workers, use `live.rs` (`LiveMenu`); these
//! screens load once and act through one-shot background calls, and share
//! its message, toast, value and text entry helpers.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::guis::mister::live;
use crate::app::mister::system::worker::Waker;
use crate::core::gui_component::{self, ComponentRef, GuiComponent};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{n_, tr};
use crate::core::window;

/// A settings menu on the window stack.
pub type Gui = Rc<RefCell<GuiSettings>>;

/// The text the busy popup shows while a screen loads.
pub const LOADING: &str = n_("LOADING...");

/// Runs `func` on the background worker under the busy popup (Batocera's
/// `GuiLoading`); `then` gets its result on the GUI thread.
pub fn busy<T: Send + 'static>(
    title: &str,
    func: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(T) + 'static,
) {
    let loading = GuiLoading::new(title, move |_| func(), Some(Box::new(then)));
    window::push_gui(gui_component::make(loading));
}

/// A message box with an OK button (`live::message`).
pub fn message(text: &str) {
    live::message(text);
}

/// A message box with an OK button: `template` (`locale::fmt`) filled
/// with `detail`, mostly an error (`live::message_fmt`).
pub fn message_fmt(template: &str, detail: &dyn std::fmt::Display) {
    live::message_fmt(template, detail);
}

/// A question: `yes` runs `on_yes`, `no` (also B) closes the box.
pub fn confirm(text: &str, yes: &str, no: &str, on_yes: impl Fn() + 'static) {
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        text,
        yes,
        Some(Rc::new(on_yes)),
        no,
        None,
        "",
        None,
    )));
}

/// A toast (Batocera's notification), shown for the default duration
/// (`live::toast`).
pub fn toast(text: &str) {
    live::toast(text);
}

/// A value shown at the right of a row, in the menu's text font and color.
pub fn value_text(text: &str) -> ComponentRef {
    live::value_text(text)
}

/// A read-only row: `label`, with `description` under it when not empty,
/// and `value` at the right.
pub fn add_info(s: &mut GuiSettings, label: &str, description: &str, value: &str) {
    s.add_with_description(
        label,
        description,
        Some(value_text(value)),
        None,
        false,
        false,
    );
}

/// A row running `func` on A: `label`, `description` under it, `value` at
/// the right (none when empty).
pub fn add_action(
    s: &mut GuiSettings,
    label: &str,
    description: &str,
    value: &str,
    func: impl Fn() + 'static,
) {
    let comp = (!value.is_empty()).then(|| value_text(value));
    s.add_with_description(label, description, comp, Some(Rc::new(func)), false, false);
}

/// Opens the text editor (the on-screen keyboard when it is enabled)
/// starting from `initial`; `on_ok` gets the new text.
pub fn edit_text(title: &str, initial: &str, on_ok: impl Fn(&str) + 'static) {
    edit_text_password(title, initial, false, on_ok);
}

/// [`edit_text`], a password entry (dots) when `password` is true.
pub fn edit_text_password(
    title: &str,
    initial: &str,
    password: bool,
    on_ok: impl Fn(&str) + 'static,
) {
    #[cfg(test)]
    if let Some(text) = test_util::typed(title, initial) {
        on_ok(&text);
        return;
    }
    live::edit_text_password(title, initial, password, Rc::new(move |v: &str| on_ok(v)));
}

/// A list of choices (`(label, value)`), the cursor on `selected`; A
/// closes the list and gives the value to `on_pick`.
pub fn pick(
    title: &str,
    choices: Vec<(String, String)>,
    selected: &str,
    on_pick: impl Fn(String) + 'static,
) {
    let mut s = GuiSettings::new(title);
    let id = s.id();
    let on_pick = Rc::new(on_pick);
    for (label, value) in choices {
        let here = value == selected;
        let on_pick = on_pick.clone();
        s.add_entry(
            &label,
            false,
            Some(Rc::new(move || {
                gui_settings::delete_gui(id);
                on_pick(value.clone());
            })),
            false,
            here,
        );
    }
    window::push_gui(gui_component::make(s));
}

/// Whether the GUI `id` on the window stack is a settings menu titled
/// `title` (shown uppercased, as menu titles are).
pub fn is_titled(id: crate::core::gui_component::ComponentId, title: &str) -> bool {
    let Some(top) = window::peek_gui() else {
        return false;
    };
    let Ok(b) = top.try_borrow() else {
        return false;
    };
    b.id() == id
        && b.as_any().downcast_ref::<GuiSettings>().is_some_and(|s| {
            s.menu().borrow().title().borrow().text()
                == crate::core::utils::string_util::to_upper(title)
        })
}

/// A waker for the system workers: posts `f` (a plain function, which
/// finds its state in a thread-local) to the GUI thread, waking the main
/// loop when it sleeps.
pub fn post_waker(f: fn()) -> Waker {
    let ui = window::ui_thread();
    Arc::new(move || ui.post(f))
}

/// What builds a [`Loaded`] menu's rows from its state.
pub type BuildFn<St> = Rc<dyn Fn(&mut GuiSettings, St, &Loaded<St>)>;

/// A settings menu built from a state `St` that is loaded in the
/// background: [`open`](Self::open) shows the busy popup while `load` runs,
/// then pushes the menu built by `build`. [`refresh`](Self::refresh) and
/// [`act`](Self::act) load again and rebuild the rows in place (the cursor
/// stays on the same row); nothing happens once the menu is closed.
pub struct Loaded<St: 'static> {
    title: Rc<str>,
    gui: Rc<RefCell<Weak<RefCell<GuiSettings>>>>,
    opened: Rc<Cell<bool>>,
    load: Arc<dyn Fn() -> St + Send + Sync>,
    build: BuildFn<St>,
}

impl<St> Clone for Loaded<St> {
    fn clone(&self) -> Self {
        Self {
            title: self.title.clone(),
            gui: self.gui.clone(),
            opened: self.opened.clone(),
            load: self.load.clone(),
            build: self.build.clone(),
        }
    }
}

impl<St: Send + 'static> Loaded<St> {
    /// Loads the state in the background, then opens the menu.
    pub fn open(
        title: &str,
        load: impl Fn() -> St + Send + Sync + 'static,
        build: impl Fn(&mut GuiSettings, St, &Loaded<St>) + 'static,
    ) -> Self {
        let screen = Self {
            title: title.into(),
            gui: Rc::new(RefCell::new(Weak::new())),
            opened: Rc::new(Cell::new(false)),
            load: Arc::new(load),
            build: Rc::new(build),
        };
        screen.refresh();
        screen
    }

    /// Opens the menu with a state already at hand (no background load).
    pub fn open_with(
        title: &str,
        state: St,
        load: impl Fn() -> St + Send + Sync + 'static,
        build: impl Fn(&mut GuiSettings, St, &Loaded<St>) + 'static,
    ) -> Self {
        let screen = Self {
            title: title.into(),
            gui: Rc::new(RefCell::new(Weak::new())),
            opened: Rc::new(Cell::new(false)),
            load: Arc::new(load),
            build: Rc::new(build),
        };
        screen.show(state);
        screen
    }

    /// Loads the state again and rebuilds the menu.
    pub fn refresh(&self) {
        let me = self.clone();
        let load = self.load.clone();
        busy(tr(LOADING), move || load(), move |st| me.show(st));
    }

    /// Runs `action` in the background under the busy popup `title`, loads
    /// the state again in the same background call, gives the action's
    /// result to `done` (on the GUI thread), then rebuilds the menu.
    pub fn act<R: Send + 'static>(
        &self,
        title: &str,
        action: impl FnOnce() -> R + Send + 'static,
        done: impl FnOnce(R) + 'static,
    ) {
        let me = self.clone();
        let load = self.load.clone();
        busy(
            title,
            move || {
                let r = action();
                (r, load())
            },
            move |(r, st)| {
                done(r);
                me.show(st);
            },
        );
    }

    /// Shows `state`: builds and pushes the menu the first time, rebuilds
    /// its rows afterwards, does nothing once it was closed.
    pub fn show(&self, state: St) {
        if let Some(gui) = self.gui() {
            self.rebuild(&gui, state);
            return;
        }
        if self.opened.get() {
            return;
        }
        self.opened.set(true);
        let mut s = GuiSettings::new(&self.title);
        (self.build)(&mut s, state, self);
        let gui = gui_component::make(s);
        *self.gui.borrow_mut() = Rc::downgrade(&gui);
        window::push_gui(gui);
    }

    fn rebuild(&self, gui: &Gui, state: St) {
        let Ok(mut g) = gui.try_borrow_mut() else {
            // the menu handles the current event: rebuild right after it
            let me = self.clone();
            let gui = gui.clone();
            window::defer(move || me.rebuild(&gui, state));
            return;
        };
        let cursor = g.menu().borrow().get_cursor_index();
        g.clear();
        g.clear_save_funcs();
        (self.build)(&mut g, state, self);
        g.update_size();
        let rows = g.menu().borrow().size();
        if rows > 0 {
            let list = g.menu().borrow().list().clone();
            list.borrow_mut()
                .set_cursor_to_row(cursor.clamp(0, rows - 1), true);
        }
    }

    /// The menu, while it is open.
    pub fn gui(&self) -> Option<Gui> {
        self.gui.borrow().upgrade()
    }

    /// Whether the menu is open (or still loading for the first time).
    pub fn is_open(&self) -> bool {
        self.gui().is_some() || !self.opened.get()
    }
}

/// Test helpers of the system screens.
#[cfg(test)]
pub(crate) mod test_util {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::app::guis::gui_settings::GuiSettings;
    use crate::app::guis::gui_settings::test_util::{Env, KEY_A, KEY_B};
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::menu_component::MenuComponent;
    use crate::core::gui_component::ComponentRef;
    use crate::core::guis::gui_msg_box::GuiMsgBox;
    use crate::core::window;

    /// The texts the next editors return, and the editors opened.
    type Typed = (std::collections::VecDeque<String>, Vec<(String, String)>);

    thread_local! {
        /// The texts the next editors return, and the editors opened
        /// (title, initial value).
        static TYPED: RefCell<Typed> =
            const { RefCell::new((std::collections::VecDeque::new(), Vec::new())) };
    }

    /// Makes the next text editor return `text` at once.
    pub fn type_next(text: &str) {
        type_each(&[text]);
    }

    /// Makes the next text editors return `texts` at once, in order.
    pub fn type_each(texts: &[&str]) {
        TYPED.with(|t| t.borrow_mut().0 = texts.iter().map(|s| (*s).to_owned()).collect());
    }

    /// The editors opened so far: (title, initial value).
    pub fn editors() -> Vec<(String, String)> {
        TYPED.with(|t| t.borrow().1.clone())
    }

    /// The text prepared by [`type_next`], if any (the editor is recorded).
    pub(super) fn typed(title: &str, initial: &str) -> Option<String> {
        TYPED.with(|t| {
            let mut t = t.borrow_mut();
            t.1.push((title.to_owned(), initial.to_owned()));
            t.0.pop_front()
        })
    }

    pub use crate::test_support::pump_until;

    /// The menu of a settings GUI.
    fn menu_of(gui: &ComponentRef) -> Rc<RefCell<MenuComponent>> {
        let b = gui.borrow();
        b.as_any()
            .downcast_ref::<GuiSettings>()
            .expect("a settings menu")
            .menu()
            .clone()
    }

    /// The title of the top GUI when it is a settings menu.
    pub fn top_menu_title() -> Option<String> {
        let top = window::peek_gui()?;
        if !top.borrow().as_any().is::<GuiSettings>() {
            return None;
        }
        let menu = menu_of(&top);
        let title = menu.borrow().title().borrow().text().to_owned();
        Some(title)
    }

    /// Waits until the top GUI is a settings menu titled `title`.
    pub fn wait_for_menu(title: &str) -> ComponentRef {
        pump_until(|| top_menu_title().as_deref() == Some(title));
        window::peek_gui().unwrap()
    }

    /// Every text of each row (label, description, values), in order.
    pub fn row_texts(gui: &ComponentRef) -> Vec<Vec<String>> {
        let menu = menu_of(gui);
        let menu = menu.borrow();
        let list = menu.list().borrow();
        (0..list.size() as usize)
            .map(|i| {
                let mut out = Vec::new();
                for e in &list.ilist().entries[i].data.elements {
                    collect_texts(&e.component, &mut out);
                }
                out
            })
            .collect()
    }

    fn collect_texts(c: &ComponentRef, out: &mut Vec<String>) {
        use crate::core::components::component_list::GroupHeaderComponent;
        use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
        use crate::core::components::text_component::TextComponent;
        let b = c.borrow();
        if let Some(t) = b.as_any().downcast_ref::<TextComponent>() {
            out.push(t.text().to_owned());
        } else if let Some(m) = b.as_any().downcast_ref::<MultiLineMenuEntry>() {
            out.push(m.get_text().to_owned());
            out.push(m.get_description().to_owned());
        } else if let Some(g) = b.as_any().downcast_ref::<GroupHeaderComponent>() {
            out.push(g.text().to_owned());
        } else if let Some(l) = b
            .as_any()
            .downcast_ref::<crate::core::components::option_list_component::OptionListComponent<
            String,
        >>() {
            out.push(l.text().borrow().text().to_owned());
        } else {
            let value = b.get_value();
            if !value.is_empty() {
                out.push(value);
            }
        }
    }

    /// The labels of the rows of `gui`.
    pub fn labels(gui: &ComponentRef) -> Vec<String> {
        row_texts(gui)
            .into_iter()
            .map(|t| t.into_iter().next().unwrap_or_default())
            .collect()
    }

    /// The label of the row the cursor of `gui` is on.
    pub fn cursor_label(gui: &ComponentRef) -> String {
        let index = menu_of(gui).borrow().get_cursor_index();
        usize::try_from(index)
            .ok()
            .and_then(|i| labels(gui).into_iter().nth(i))
            .unwrap_or_default()
    }

    /// Every text of the row labelled `label`.
    pub fn row(gui: &ComponentRef, label: &str) -> Vec<String> {
        row_texts(gui)
            .into_iter()
            .find(|t| t.first().is_some_and(|l| l == label))
            .unwrap_or_else(|| panic!("no row {label} in {:?}", labels(gui)))
    }

    /// The value (last text) of the row labelled `label`.
    pub fn value(gui: &ComponentRef, label: &str) -> String {
        row(gui, label).pop().unwrap_or_default()
    }

    /// The last element of the row labelled `label`.
    pub fn row_component(gui: &ComponentRef, label: &str) -> ComponentRef {
        let index = index_of(gui, label);
        let menu = menu_of(gui);
        let menu = menu.borrow();
        let list = menu.list().borrow();
        list.ilist().entries[index]
            .data
            .elements
            .last()
            .unwrap()
            .component
            .clone()
    }

    fn index_of(gui: &ComponentRef, label: &str) -> usize {
        labels(gui)
            .iter()
            .position(|l| l == label)
            .unwrap_or_else(|| panic!("no row {label} in {:?}", labels(gui)))
    }

    /// Moves the cursor of `gui` to the row labelled `label`.
    pub fn focus(gui: &ComponentRef, label: &str) {
        let index = index_of(gui, label);
        let list = menu_of(gui).borrow().list().clone();
        list.borrow_mut().set_cursor_to_row(index as i32, true);
    }

    /// Moves the cursor of `gui` to the row labelled `label` and presses A.
    pub fn select(env: &Env, gui: &ComponentRef, label: &str) {
        focus(gui, label);
        env.press(KEY_A);
        window::flush_deferred();
    }

    /// The text of the top message box, if the top GUI is one.
    pub fn top_message() -> Option<String> {
        let top = window::peek_gui()?;
        let b = top.borrow();
        let m = b.as_any().downcast_ref::<GuiMsgBox>()?;
        let text = m.msg().borrow().text().to_owned();
        Some(text)
    }

    /// Presses the button labelled `label` of the top message box.
    pub fn press_button(label: &str) {
        let top = window::peek_gui().expect("a GUI");
        let func = {
            let b = top.borrow();
            let m = b
                .as_any()
                .downcast_ref::<GuiMsgBox>()
                .expect("a message box");
            m.buttons()
                .iter()
                .find(|btn| btn.borrow().get_text() == label)
                .unwrap_or_else(|| panic!("no button {label}"))
                .borrow()
                .get_pressed_func()
                .expect("a callback")
        };
        func();
        window::flush_deferred();
    }

    /// Closes the top GUI with B.
    pub fn back(env: &Env) {
        env.press(KEY_B);
        window::flush_deferred();
    }
}
