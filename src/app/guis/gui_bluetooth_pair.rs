//! PAIR A BLUETOOTH DEVICE MANUALLY on a Batocera installation
//! (Batocera's `GuiBluetoothPair`, `es-app/src/guis/GuiBluetoothPair.cpp`),
//! re-implemented from its behavior; not part of RetroPie ES.
//!
//! While the screen is open, `batocera-bluetooth live_devices` lists the
//! devices the Bluetooth agent discovers, one line per device as it is
//! found (`<device id="<mac>" name="..." type="..." status="..." />`), read
//! on a thread of its own and brought to the UI thread: a row per device
//! (its name, its address under it, an icon for its type), removed when
//! the agent reports it gone. The busy animation (SCANNING BLUETOOTH)
//! shows until the first device. A on a device pairs it (`batocera-bluetooth
//! trust <mac>`, behind the busy popup) and closes the screen once paired;
//! CANCEL or B closes it.
//!
//! The discovery runs only while the screen is open: closing it (or
//! pairing) stops the listing at once ([`api_system::LiveDevices`]).
//!
//! Cost: nothing until opened; then one thread blocked on the script's
//! output (no polling), one row per device.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::app::api_system::{self, LiveDevices, extract_attribute, runner};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::system_help_style;
use crate::app::guis::gui_wifi::IntoLoading;
use crate::core::components::busy_component::BusyComponent;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{MenuComponent, menu_position};
use crate::core::components::menu_theme::{full_screen_menus, menu_theme};
use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentId, GuiComponent, GuiComponentBase,
};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::theme_data::menu as theme_menu;
use crate::core::utils::string_util;
use crate::core::window;

/// What the rows, the listing and the pairing share.
struct PairState {
    id: ComponentId,
    /// `mIsPairing`.
    is_pairing: Cell<bool>,
    menu: Weak<RefCell<MenuComponent>>,
    live: RefCell<Option<LiveDevices>>,
}

impl PairState {
    /// `delete this`: the listing stopped, the screen closed.
    fn close(&self) {
        if let Some(live) = self.live.borrow_mut().take() {
            live.stop();
        }
        window::remove_gui(self.id);
    }
}

thread_local! {
    /// `GuiBluetoothPair::Instance`: the open screen, for the listing's
    /// lines.
    static INSTANCE: RefCell<Weak<PairState>> = const { RefCell::new(Weak::new()) };
}

/// `class GuiBluetoothPair`.
pub struct GuiBluetoothPair {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
    /// `mBusyAnim`.
    busy_anim: BusyComponent,
    state: Rc<PairState>,
}

impl GuiBluetoothPair {
    /// `GuiBluetoothPair(window)`: the screen, then the listing.
    pub fn new() -> Self {
        let base = GuiComponentBase::new();
        let menu = gui_component::make(MenuComponent::new(tr("PAIR A BLUETOOTH DEVICE")));
        let state = Rc::new(PairState {
            id: base.id(),
            is_pairing: Cell::new(false),
            menu: Rc::downgrade(&menu),
            live: RefCell::new(None),
        });
        let mut gui = Self {
            base,
            menu,
            busy_anim: BusyComponent::new(),
            state,
        };
        gui.base.add_child(gui.menu.clone());
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        {
            let s = Rc::downgrade(&gui.state);
            let mut m = gui.menu.borrow_mut();
            m.add_button(tr("CANCEL"), "back", move || {
                if let Some(s) = s.upgrade() {
                    s.close();
                }
            });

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
                m.set_fixed_size(Some(Vec2::new(
                    size.x,
                    renderer::get_screen_height() as f32 * 0.60,
                )));
            }
        }

        gui.busy_anim.set_text(tr("SCANNING BLUETOOTH"));
        let size = gui.menu.borrow().get_size();
        gui.busy_anim.set_size_v(size);

        INSTANCE.with(|i| *i.borrow_mut() = Rc::downgrade(&gui.state));
        let live = load_devices_async(gui.state.id);
        *gui.state.live.borrow_mut() = Some(live);
        gui
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

impl Default for GuiBluetoothPair {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GuiBluetoothPair {
    /// `~GuiBluetoothPair`: no instance, the listing stopped.
    fn drop(&mut self) {
        INSTANCE.with(|i| {
            let mut i = i.borrow_mut();
            if i.upgrade().is_some_and(|s| Rc::ptr_eq(&s, &self.state)) {
                *i = Weak::new();
            }
        });
        if let Some(live) = self.state.live.borrow_mut().take() {
            live.stop();
        }
    }
}

/// `loadDevicesAsync`: the listing, its device lines handed to the UI
/// thread.
fn load_devices_async(id: ComponentId) -> LiveDevices {
    let ui = window::ui_thread();
    api_system::start_bluetooth_live_devices(move |device_info: &str| {
        if !device_info.starts_with("<device ") {
            return;
        }
        let id_ = extract_attribute(device_info, "id");
        let name = extract_attribute(device_info, "name");
        let status = extract_attribute(device_info, "status");
        let type_ = extract_attribute(device_info, "type");
        ui.post_for(id, move || on_device(&id_, &name, &status, &type_));
    })
}

/// A device line on the UI thread: its row added, or removed.
fn on_device(id: &str, name: &str, status: &str, type_: &str) {
    let Some(state) = INSTANCE.with(|i| i.borrow().upgrade()) else {
        return;
    };
    if state.is_pairing.get() {
        return;
    }
    let Some(menu) = state.menu.upgrade() else {
        return;
    };

    let mut m = menu.borrow_mut();
    // Batocera bug fixed: a device listed again (its name learned later)
    // got a second row; its row is replaced
    m.remove_entry(id, false);
    if status == "removed" {
        m.update_size();
        return;
    }

    let icon = if type_.is_empty() { "unknown" } else { type_ };
    let weak = Rc::downgrade(&state);
    let mac = id.to_owned();
    let row = description_row(
        name,
        id,
        icon,
        Some(Rc::new(move || {
            if let Some(s) = weak.upgrade() {
                on_pair_device(&s, &mac);
            }
        })),
    );
    m.add_row_ex(&row, false, true, id);
}

/// `onPairDevice(macAddress)`: pairs behind the busy popup; closes once
/// paired.
fn on_pair_device(state: &Rc<PairState>, mac_address: &str) {
    state.is_pairing.set(true);
    let mac = mac_address.to_owned();
    let weak = Rc::downgrade(state);
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        runner::carry(move || api_system::pair_bluetooth_device(&mac)).into_loading(),
        Some(Box::new(move |ret: bool| {
            if let Some(s) = weak.upgrade() {
                s.is_pairing.set(false);
                if ret {
                    s.close();
                }
            }
        })),
    )));
}

/// `MenuComponent::addWithDescription(label, description, nullptr, func,
/// iconName, ...)`: the icon, the uppercase label with `description`
/// under it.
pub(crate) fn description_row(
    label: &str,
    description: &str,
    icon_name: &str,
    func: Option<Rc<dyn Fn()>>,
) -> ComponentListRow {
    let theme = menu_theme();
    let mut row = ComponentListRow::new();
    add_menu_icon(&mut row, icon_name);
    if description.is_empty() {
        row.add_element(
            gui_component::make(TextComponent::with_text(
                &string_util::to_upper(label),
                theme.text_font(),
                theme.text_color,
                Alignment::start(),
            )),
            true,
            true,
        );
    } else {
        row.add_element(
            gui_component::make(MultiLineMenuEntry::new(
                &string_util::to_upper(label),
                description,
                false,
            )),
            true,
            true,
        );
        row.focus_all_elements = true;
    }
    if let Some(func) = func {
        row.make_accept_input_handler(move || func());
    }
    row
}

/// `MenuComponent::addMenuIcon(window, row, iconName)`: the menu theme's
/// icon for `icon_name` (tinted, 1.25 letter heights, then a 10 px
/// spacer), else FontAwesome's glyph for the known device types (`audio`,
/// `keyboard`, `joystick`, `mouse`, `unknown`), else nothing.
pub(crate) fn add_menu_icon(row: &mut ComponentListRow, icon_name: &str) {
    if icon_name.is_empty() {
        return;
    }
    let theme = menu_theme();
    let font = theme.text_font();
    let color = theme.text_color;

    let menu = theme_menu::get_menu_theme();
    let icon_path = menu.get_menu_icon(icon_name);
    if !icon_path.is_empty() {
        // icon
        let icon = gui_component::make(ImageComponent::new_ex(true, true));
        {
            let mut i = icon.borrow_mut();
            i.set_image(icon_path, false);
            i.set_color_shift(color);
            i.set_resize(0.0, font.get_letter_height() * 1.25);
        }
        row.add_element(icon, false, true);

        // spacer between icon and text
        let spacer = gui_component::make(BasicComponent::default());
        spacer.borrow_mut().set_size(10.0, 0.0);
        row.add_element(spacer, false, true);
        return;
    }

    let label = match icon_name {
        "audio" => "\u{f028}",
        "keyboard" => "\u{f11c}",
        "joystick" => "\u{f11b}",
        "mouse" => "\u{f124}",
        "unknown" => "\u{f1de}",
        _ => return,
    };
    let text = gui_component::make(TextComponent::with_text(
        label,
        font,
        color,
        Alignment::Center,
    ));
    row.add_element(text, false, true);

    // spacer between icon and text
    let spacer = gui_component::make(BasicComponent::default());
    spacer.borrow_mut().set_size(10.0, 0.0);
    row.add_element(spacer, false, true);
}

impl GuiComponent for GuiBluetoothPair {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.base.render_children(&trans);

        if self.menu.borrow().size() == 0 && !self.state.is_pairing.get() {
            let menu_trans = trans * self.menu.borrow_mut().get_transform();
            renderer::set_matrix(&menu_trans);
            self.busy_anim.render(&menu_trans);
        }
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.menu.borrow().size() == 0 {
            self.busy_anim.update(delta_time);
        }
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // MenuComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }

        if input.value != 0 && config.is_mapped_to(input_config::button_back(), input) {
            self.state.close();
            return true;
        }

        false
    }

    fn get_help_style(&mut self) -> HelpStyle {
        system_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push((input_config::button_back().to_owned(), "cancel".to_owned()));
        prompts.push((input_config::button_ok().to_owned(), "pair".to_owned()));
        prompts
    }
}

#[cfg(test)]
pub(crate) mod tests;
