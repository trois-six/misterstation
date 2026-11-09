//! DEVICE OPTIONS of a paired Bluetooth device on a Batocera installation
//! (Batocera's `GuiBluetoothDeviceOptions`,
//! `es-app/src/guis/GuiBluetoothDeviceOptions.cpp`), re-implemented from
//! its behavior; not part of RetroPie ES.
//!
//! The device's name as subtitle and three buttons: CONNECT (or
//! DISCONNECT when connected), FORGET, BACK. Each action asks first, runs
//! `batocera-bluetooth connect|disconnect|remove <mac>` behind the busy
//! popup, then reloads the device list and closes.
//!
//! Cost: nothing until opened; one script per action.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::app::api_system::{self, runner};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::system_help_style;
use crate::app::guis::gui_wifi::IntoLoading;
use crate::core::components::menu_component::{MenuComponent, menu_position};
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::renderer;
use crate::core::window;

/// What the buttons share.
struct State {
    id: ComponentId,
    mac: String,
    name: String,
    /// `mWaitingLoad`.
    waiting_load: Cell<bool>,
    on_complete: Option<Rc<dyn Fn()>>,
}

/// `class GuiBluetoothDeviceOptions`.
pub struct GuiBluetoothDeviceOptions {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
    state: Rc<State>,
}

/// The device actions.
#[derive(Clone, Copy)]
enum Action {
    Connect,
    Disconnect,
    Forget,
}

impl GuiBluetoothDeviceOptions {
    /// `GuiBluetoothDeviceOptions(window, id, name, isConnected,
    /// onComplete)`.
    pub fn new(
        id: &str,
        name: &str,
        is_connected: bool,
        on_complete: Option<Rc<dyn Fn()>>,
    ) -> Self {
        let base = GuiComponentBase::new();
        let menu = gui_component::make(MenuComponent::new(tr("DEVICE OPTIONS")));
        let state = Rc::new(State {
            id: base.id(),
            mac: id.to_owned(),
            name: name.to_owned(),
            waiting_load: Cell::new(false),
            on_complete,
        });
        let mut gui = Self { base, menu, state };
        gui.base.add_child(gui.menu.clone());
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        {
            let mut m = gui.menu.borrow_mut();
            m.set_subtitle(name);

            let button = |m: &mut MenuComponent, label: &str, help: &str, action: Action| {
                let s = Rc::downgrade(&gui.state);
                m.add_button(label, help, move || {
                    if let Some(s) = s.upgrade() {
                        on_action(&s, action);
                    }
                });
            };
            if is_connected {
                button(&mut m, tr("DISCONNECT"), "disconnect", Action::Disconnect);
            } else {
                button(&mut m, tr("CONNECT"), "connect", Action::Connect);
            }
            button(&mut m, tr("FORGET"), "forget", Action::Forget);
            let id = gui.state.id;
            m.add_button(tr("BACK"), "back", move || window::remove_gui(id));

            let pos = menu_position(m.get_size());
            m.set_position(pos.x, pos.y, 0.0);
        }
        gui
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

/// `onConnectDevice` / `onDisconnectDevice` / `onForgetDevice`: the
/// question, then the script behind the busy popup, the list reloaded and
/// the screen closed.
fn on_action(state: &Rc<State>, action: Action) {
    if state.waiting_load.get() {
        return;
    }

    let question = match action {
        Action::Forget => tr("ARE YOU SURE YOU WANT TO FORGET '{}' ?"),
        Action::Connect => tr("ARE YOU SURE YOU WANT TO CONNECT TO '{}' ?"),
        Action::Disconnect => tr("ARE YOU SURE YOU WANT TO DISCONNECT '{}' ?"),
    };
    let weak: Weak<State> = Rc::downgrade(state);
    let yes: Rc<dyn Fn()> = Rc::new(move || {
        let Some(s) = weak.upgrade() else {
            return;
        };
        s.waiting_load.set(true);
        let mac = s.mac.clone();
        let weak = Rc::downgrade(&s);
        window::push_gui(gui_component::make(GuiLoading::new(
            tr("PLEASE WAIT"),
            runner::carry(move || match action {
                Action::Forget => api_system::remove_bluetooth_device(&mac),
                Action::Connect => api_system::connect_bluetooth_device(&mac),
                Action::Disconnect => api_system::disconnect_bluetooth_device(&mac),
            })
            .into_loading(),
            Some(Box::new(move |_ret: bool| {
                if let Some(s) = weak.upgrade() {
                    s.waiting_load.set(false);
                    if let Some(on_complete) = &s.on_complete {
                        on_complete();
                    }
                    window::remove_gui(s.id);
                }
            })),
        )));
    });
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        &locale::fmt(question, &[&state.name]),
        tr("YES"),
        Some(yes),
        tr("NO"),
        None,
        "",
        None,
    )));
}

impl GuiComponent for GuiBluetoothDeviceOptions {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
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
