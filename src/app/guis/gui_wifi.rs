//! The Wi-Fi network picker of a Batocera installation (Batocera's
//! `GuiWifi`, `es-app/src/guis/GuiWifi.cpp`), re-implemented from its
//! behavior; not part of RetroPie ES.
//!
//! WIFI SSID in NETWORK SETTINGS opens it in place of the text popup:
//! the networks of the last scan (`batocera-wifi list`), each picked with
//! A; REFRESH scans (`batocera-wifi scanlist`, behind the busy popup, off
//! the UI thread); INPUT MANUALLY opens the text popup; BACK closes. With
//! no network known when it opens, it scans at once.
//!
//! With a `batocera-wifi` that knows the connected network
//! ([`api_system::wifi_saves_networks`]), it is marked in the list, and
//! picking it says ALREADY CONNECTED (Batocera asks on the UI thread at
//! each of these moments; here it is asked in the background once the list
//! shows).
//!
//! Cost: nothing until opened; one `batocera-wifi list` when it opens, a
//! scan only when asked (or when the list is empty).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::app::api_system::{self, runner};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::system_help_style;
use crate::core::components::menu_component::{MenuComponent, menu_position};
use crate::core::components::menu_theme::full_screen_menus;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::{GuiTextEditPopup, OkCallback};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::renderer;
use crate::core::window;

/// Who waits for the connected network, by question.
type Waiting = Vec<(u32, Box<dyn FnOnce(&str)>)>;

thread_local! {
    static WAITING: RefCell<Waiting> = const { RefCell::new(Vec::new()) };
    static LAST_QUESTION: Cell<u32> = const { Cell::new(0) };
}

/// `getConnectedWifiSsid()` on a thread of its own; `answer` gets it on
/// the UI thread (empty: none).
pub(crate) fn ask_connected_ssid(answer: impl FnOnce(&str) + 'static) {
    let question = LAST_QUESTION.get().wrapping_add(1);
    LAST_QUESTION.set(question);
    WAITING.with_borrow_mut(|w| w.push((question, Box::new(answer))));
    let ui = window::ui_thread();
    let job = runner::carry(move || {
        let ssid = api_system::get_connected_wifi_ssid();
        ui.post(move || connected_ssid_known(question, &ssid));
    });
    if let Err(e) = runner::spawn("wifi-connected", job) {
        log::error!("Could not ask for the connected Wi-Fi network: {e}");
        connected_ssid_known(question, "");
    }
}

fn connected_ssid_known(question: u32, ssid: &str) {
    let answer = WAITING.with_borrow_mut(|w| {
        let at = w.iter().position(|(q, _)| *q == question)?;
        Some(w.swap_remove(at).1)
    });
    if let Some(answer) = answer {
        answer(ssid);
    }
}

/// The row of network `ssid`, the `connected` one marked.
pub(crate) fn network_label(ssid: &str, connected: &str) -> String {
    if !connected.is_empty() && ssid == connected {
        format!("{ssid} ({})", tr("CONNECTED"))
    } else {
        ssid.to_owned()
    }
}

/// What the rows and buttons share.
struct State {
    id: ComponentId,
    title: String,
    initial_data: String,
    save_function: OkCallback,
    /// `mWaitingLoad`: a scan is running.
    waiting_load: Cell<bool>,
    /// Whether the script knows the connected network.
    knows_connected: bool,
    /// The connected network, once known.
    connected: RefCell<String>,
    menu: Weak<RefCell<MenuComponent>>,
}

/// `class GuiWifi`.
pub struct GuiWifi {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
    state: Rc<State>,
}

impl GuiWifi {
    /// `GuiWifi(window, title, data, onsave)`: `onsave` gets the network
    /// picked or typed.
    pub fn new(title: &str, data: &str, onsave: OkCallback) -> Self {
        let base = GuiComponentBase::new();
        let menu = gui_component::make(MenuComponent::new(title));
        let state = Rc::new(State {
            id: base.id(),
            title: title.to_owned(),
            initial_data: data.to_owned(),
            save_function: onsave,
            waiting_load: Cell::new(false),
            knows_connected: api_system::wifi_saves_networks(),
            connected: RefCell::default(),
            menu: Rc::downgrade(&menu),
        });
        let mut gui = Self { base, menu, state };
        gui.base.add_child(gui.menu.clone());

        let ssids = api_system::get_wifi_networks(false);
        if ssids.is_empty() {
            let state = Rc::downgrade(&gui.state);
            window::defer(move || {
                if let Some(state) = state.upgrade() {
                    on_refresh(&state);
                }
            });
        } else {
            load(&gui.state, &gui.menu, ssids);
        }

        {
            let mut m = gui.menu.borrow_mut();
            let s = Rc::downgrade(&gui.state);
            m.add_button(tr("REFRESH"), "refresh", move || {
                if let Some(s) = s.upgrade() {
                    window::defer(move || on_refresh(&s));
                }
            });
            let s = Rc::downgrade(&gui.state);
            m.add_button(tr("INPUT MANUALLY"), "manual input", move || {
                if let Some(s) = s.upgrade() {
                    on_manual_input(&s);
                }
            });
            let id = gui.state.id;
            m.add_button(tr("BACK"), "back", move || window::remove_gui(id));
        }
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        center(&gui.menu);
        gui
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

/// The menu centered when menus are full screen, else at 15 % of the
/// screen height (Batocera's constructor).
fn center(menu: &Rc<RefCell<MenuComponent>>) {
    let mut m = menu.borrow_mut();
    let size = m.get_size();
    if full_screen_menus() {
        let pos = menu_position(size);
        m.set_position(pos.x, pos.y, 0.0);
    } else {
        m.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            renderer::get_screen_height() as f32 * 0.15,
            0.0,
        );
    }
}

/// `load(ssids)`: the list, then the connected network marked once it is
/// known.
fn load(state: &Rc<State>, menu: &Rc<RefCell<MenuComponent>>, ssids: Vec<String>) {
    fill(state, menu, &ssids);
    state.waiting_load.set(false);
    if !state.knows_connected || ssids.is_empty() {
        return;
    }
    let state = Rc::downgrade(state);
    ask_connected_ssid(move |connected| {
        if let Some(state) = state.upgrade()
            && !state.waiting_load.get()
            && *state.connected.borrow() != connected
            && let Some(menu) = state.menu.upgrade()
        {
            connected.clone_into(&mut state.connected.borrow_mut());
            fill(&state, &menu, &ssids);
        }
    });
}

/// One entry per network, or NO WI-FI NETWORKS FOUND (which scans again);
/// the cursor stays.
fn fill(state: &Rc<State>, menu: &Rc<RefCell<MenuComponent>>, ssids: &[String]) {
    {
        let mut m = menu.borrow_mut();
        let on_buttons = m.is_cursor_to_buttons();
        let cursor = m.get_cursor_index();
        m.clear();

        if ssids.is_empty() {
            let s = Rc::downgrade(state);
            m.add_entry(
                tr("NO WI-FI NETWORKS FOUND"),
                false,
                Some(Rc::new(move || {
                    if let Some(s) = s.upgrade() {
                        window::defer(move || on_refresh(&s));
                    }
                })),
                false,
                false,
                "",
                false,
            );
        } else {
            for (i, ssid) in ssids.iter().enumerate() {
                let s = Rc::downgrade(state);
                let ssid = ssid.clone();
                m.add_entry(
                    &network_label(&ssid, &state.connected.borrow()),
                    false,
                    Some(Rc::new(move || {
                        if let Some(s) = s.upgrade() {
                            on_save(&s, &ssid);
                        }
                    })),
                    state.knows_connected && usize::try_from(cursor) == Ok(i),
                    false,
                    "",
                    false,
                );
            }
        }

        m.update_size();
        if state.knows_connected && on_buttons {
            m.set_cursor_to_buttons();
        }
    }

    if full_screen_menus() {
        center(menu);
    }
}

/// `onManualInput`: the text popup (the on-screen keyboard with
/// `UseOSK`).
fn on_manual_input(state: &Rc<State>) {
    let s = Rc::downgrade(state);
    let ok: OkCallback = Rc::new(move |value: &str| {
        if let Some(s) = s.upgrade() {
            on_save(&s, value);
        }
    });
    window::push_gui(gui_component::make(GuiTextEditPopup::new(
        &state.title,
        &state.initial_data,
        ok,
        false,
    )));
}

/// `onSave(value)`: hands `value` over and closes (not while scanning).
fn on_save(state: &Rc<State>, value: &str) {
    if state.waiting_load.get() {
        return;
    }
    if !value.is_empty() && *state.connected.borrow() == value {
        window::push_gui(gui_component::make(GuiMsgBox::new(tr("ALREADY CONNECTED"))));
        return;
    }
    (state.save_function)(value);
    window::remove_gui(state.id);
}

/// `onRefresh`: scans behind the busy popup, then lists what was found.
fn on_refresh(state: &Rc<State>) {
    state.waiting_load.set(true);
    let s = Rc::downgrade(state);
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("SEARCHING WI-FI NETWORKS"),
        runner::carry(|| api_system::get_wifi_networks(true)).into_loading(),
        Some(Box::new(move |ssids: Vec<String>| {
            if let Some(s) = s.upgrade() {
                s.waiting_load.set(false);
                if let Some(menu) = s.menu.upgrade() {
                    load(&s, &menu, ssids);
                }
            }
        })),
    )));
}

/// A plain background call as a `GuiLoading` call (which gets the popup's
/// handler).
pub(crate) trait IntoLoading<T> {
    fn into_loading(
        self,
    ) -> impl FnOnce(&dyn crate::app::guis::gui_loading::GuiLoadingHandler) -> T + Send + 'static;
}

impl<T, F: FnOnce() -> T + Send + 'static> IntoLoading<T> for F {
    fn into_loading(
        self,
    ) -> impl FnOnce(&dyn crate::app::guis::gui_loading::GuiLoadingHandler) -> T + Send + 'static
    {
        move |_| self()
    }
}

impl GuiComponent for GuiWifi {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        if self.base.input_children(config, input) {
            return true;
        }

        if input.value != 0 && config.is_mapped_to(input_config::button_back(), input) {
            if !self.state.waiting_load.get() {
                window::remove_gui(self.id());
            }
            return true;
        }

        false
    }

    fn get_help_style(&mut self) -> HelpStyle {
        system_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push((input_config::button_back().to_owned(), "back".to_owned()));
        prompts
    }
}

#[cfg(test)]
pub(crate) mod tests;
