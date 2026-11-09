//! BLUETOOTH DEVICE LIST on a Batocera installation (Batocera's
//! `GuiBluetoothDevices`, `es-app/src/guis/GuiBluetoothDevices.cpp`),
//! re-implemented from its behavior; not part of RetroPie ES.
//!
//! The paired devices (`batocera-bluetooth list`: `<device id="<mac>"
//! name="..." type="..." connected="yes|no" />`), each with its address,
//! an icon for its type and "(Connected)": A opens its DEVICE OPTIONS
//! (connect or disconnect, forget), the list reloaded after. REMOVE ALL
//! forgets every device (`batocera-config forgetBT`). A line of an older
//! script (`<mac> <name>`) removes that device after a question.
//!
//! Cost: nothing until opened; one `batocera-bluetooth list` when it opens
//! and after each change; the changes run behind the busy popup.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::app::api_system::{self, extract_attribute, runner};
use crate::app::guis::gui_bluetooth_device_options::GuiBluetoothDeviceOptions;
use crate::app::guis::gui_bluetooth_pair::description_row;
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::system_help_style;
use crate::app::guis::gui_wifi::IntoLoading;
use crate::core::components::menu_component::{MenuComponent, menu_position};
use crate::core::components::menu_theme::full_screen_menus;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::renderer;
use crate::core::window;

/// What the rows and buttons share.
struct State {
    id: ComponentId,
    /// `mWaitingLoad`.
    waiting_load: Cell<bool>,
    menu: Weak<RefCell<MenuComponent>>,
}

/// `class GuiBluetoothDevices`.
pub struct GuiBluetoothDevices {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
    state: Rc<State>,
}

impl GuiBluetoothDevices {
    /// `GuiBluetoothDevices(window)`.
    pub fn new() -> Self {
        let base = GuiComponentBase::new();
        let menu = gui_component::make(MenuComponent::new(tr("BLUETOOTH DEVICE LIST")));
        let state = Rc::new(State {
            id: base.id(),
            waiting_load: Cell::new(false),
            menu: Rc::downgrade(&menu),
        });
        let mut gui = Self { base, menu, state };
        gui.base.add_child(gui.menu.clone());
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        if load(&gui.state) {
            let s = Rc::downgrade(&gui.state);
            gui.menu
                .borrow_mut()
                .add_button(tr("REMOVE ALL"), "manual input", move || {
                    if let Some(s) = s.upgrade() {
                        on_remove_all(&s);
                    }
                });
        }

        let id = gui.state.id;
        gui.menu
            .borrow_mut()
            .add_button(tr("BACK"), "back", move || window::remove_gui(id));

        let mut m = gui.menu.borrow_mut();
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
        drop(m);
        gui
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

impl Default for GuiBluetoothDevices {
    fn default() -> Self {
        Self::new()
    }
}

/// `load()`: the rows of the paired devices; whether the script listed
/// anything.
fn load(state: &Rc<State>) -> bool {
    let Some(menu) = state.menu.upgrade() else {
        return false;
    };
    let ssids = api_system::get_paired_bluetooth_device_list();

    let mut m = menu.borrow_mut();
    m.clear();

    if ssids.is_empty() {
        m.add_entry(
            tr("NO BLUETOOTH DEVICES FOUND"),
            false,
            None,
            false,
            false,
            "",
            true,
        );
    } else {
        for ssid in &ssids {
            if ssid.is_empty() {
                continue;
            }

            let weak = Rc::downgrade(state);
            if ssid.starts_with("<device ") {
                let id = extract_attribute(ssid, "id");
                let name = extract_attribute(ssid, "name");
                let type_ = extract_attribute(ssid, "type");
                let connected = extract_attribute(ssid, "connected") == "yes";

                let icon = if type_.is_empty() { "unknown" } else { &type_ };
                let status = if connected { tr(" (Connected)") } else { "" };

                let (dev_id, dev_name) = (id.clone(), name.clone());
                let row = description_row(
                    &format!("{name}{status}"),
                    &id,
                    icon,
                    Some(Rc::new(move || {
                        let weak = weak.clone();
                        let on_complete: Rc<dyn Fn()> = Rc::new(move || {
                            if let Some(s) = weak.upgrade() {
                                load(&s);
                            }
                        });
                        window::push_gui(gui_component::make(GuiBluetoothDeviceOptions::new(
                            &dev_id,
                            &dev_name,
                            connected,
                            Some(on_complete),
                        )));
                    })),
                );
                m.add_row_ex(&row, false, true, &id);
            } else {
                let line = ssid.clone();
                m.add_entry(
                    ssid,
                    false,
                    Some(Rc::new(move || {
                        if let Some(s) = weak.upgrade() {
                            on_remove_device(&s, &line, "");
                        }
                    })),
                    false,
                    false,
                    "",
                    true,
                );
            }
        }
    }

    m.update_size();

    if full_screen_menus() {
        let pos = menu_position(m.get_size());
        m.set_position(pos.x, pos.y, 0.0);
    }

    !ssids.is_empty()
}

/// `onRemoveAll`: every device forgotten behind the busy popup, then a
/// message and the screen closed.
fn on_remove_all(state: &Rc<State>) {
    if state.waiting_load.get() {
        return;
    }
    state.waiting_load.set(true);
    let weak = Rc::downgrade(state);
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        runner::carry(api_system::forget_bluetooth_controllers).into_loading(),
        Some(Box::new(move |_ret: bool| {
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                tr("BLUETOOTH DEVICES HAVE BEEN DELETED."),
                tr("OK"),
                None,
                "",
                None,
                "",
                None,
            )));
            if let Some(s) = weak.upgrade() {
                s.waiting_load.set(false);
                window::remove_gui(s.id);
            }
        })),
    )));
}

/// `onRemoveDevice(id, name)`: `id` may be `<mac> <name>` (an older
/// script's line); removed after a question, the list reloaded.
fn on_remove_device(state: &Rc<State>, id: &str, name: &str) {
    if state.waiting_load.get() {
        return;
    }

    let (mac_address, mut device_name) = match id.split_once(' ') {
        Some((mac, rest)) => (mac.to_owned(), rest.to_owned()),
        None => (id.to_owned(), name.to_owned()),
    };
    if device_name.is_empty() {
        device_name.clone_from(&mac_address);
    }

    let weak = Rc::downgrade(state);
    let yes: Rc<dyn Fn()> = Rc::new(move || {
        let Some(s) = weak.upgrade() else {
            return;
        };
        s.waiting_load.set(true);
        let mac = mac_address.clone();
        let weak = Rc::downgrade(&s);
        window::push_gui(gui_component::make(GuiLoading::new(
            tr("PLEASE WAIT"),
            runner::carry(move || api_system::remove_bluetooth_device(&mac)).into_loading(),
            Some(Box::new(move |_ret: bool| {
                if let Some(s) = weak.upgrade() {
                    s.waiting_load.set(false);
                    load(&s);
                }
            })),
        )));
    });
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        &locale::fmt(
            tr("ARE YOU SURE YOU WANT TO REMOVE '{}' ?"),
            &[&device_name],
        ),
        tr("YES"),
        Some(yes),
        tr("NO"),
        None,
        "",
        None,
    )));
}

impl GuiComponent for GuiBluetoothDevices {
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
        prompts.push((input_config::button_ok().to_owned(), "remove".to_owned()));
        prompts
    }
}

#[cfg(test)]
mod tests;
