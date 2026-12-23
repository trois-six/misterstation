//! WI-FI NETWORKS of a Batocera installation (Batocera's
//! `openWifiNetworks`, `openWifiNetwork` and `useWifiNetwork`, with its
//! later fix c690c327: the list is made again once a new network answered,
//! so that it shows it connected).
//!
//! The networks are in `batocera.conf`: `wifi.ssid` / `wifi.key`, then
//! `wifi2.*`, `wifi3.*`... `batocera-wifi configure` hands them to the
//! network manager, `batocera-wifi connect <ssid>` joins one. Shown only
//! where the installed `batocera-wifi` has these commands
//! ([`api_system::wifi_saves_networks`]); 43.1 has one network.
//!
//! The commands run off the UI thread (Batocera asks for the connected
//! network on it): the list shows at once and is marked once
//! `batocera-wifi connected` answers. The keys are never logged.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::super::super::gui_settings::GuiSettings;
use super::network::picker;
use crate::app::api_system::{self, runner};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_wifi::{ask_connected_ssid, network_label};
use crate::core::components::menu_component::MenuComponent;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::tr;
use crate::core::{system_conf, window};

fn ssid_of(slot: &str) -> String {
    system_conf::get(&format!("{slot}.ssid"))
}

fn key_of(slot: &str) -> String {
    system_conf::get(&format!("{slot}.key"))
}

fn set_network(slot: &str, ssid: &str, key: &str) {
    system_conf::set(&format!("{slot}.ssid"), ssid);
    system_conf::set(&format!("{slot}.key"), key);
}

/// The name of network `number` (from 1).
fn slot_name(number: usize) -> String {
    if number == 1 {
        "wifi".to_owned()
    } else {
        format!("wifi{number}")
    }
}

/// `getOtherWifiSlots()`: `wifi2`, `wifi3`... having an SSID, in numeric
/// order.
fn other_slots() -> Vec<String> {
    let mut slots: Vec<String> = system_conf::keys_starting_with("wifi")
        .iter()
        .filter_map(|key| key.strip_suffix(".ssid"))
        .filter(|slot| {
            let number = &slot[4..];
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
        })
        .filter(|slot| !ssid_of(slot).is_empty())
        .map(str::to_owned)
        .collect();
    slots.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    slots.dedup();
    slots
}

/// `getOtherWifiNetworksState()`: the other networks, to compare.
pub(super) fn other_networks() -> Vec<(String, String, String)> {
    other_slots()
        .into_iter()
        .map(|slot| (ssid_of(&slot), key_of(&slot), slot))
        .collect()
}

/// `getWifiSlots()`: the primary network first.
fn slots() -> Vec<String> {
    let mut slots = other_slots();
    if !ssid_of("wifi").is_empty() {
        slots.insert(0, slot_name(1));
    }
    slots
}

/// `getFreeWifiSlot()`.
fn free_slot() -> String {
    // (one more than those in use is enough)
    (1..=slots().len() + 1)
        .map(slot_name)
        .find(|slot| ssid_of(slot).is_empty())
        .unwrap_or_default()
}

/// `compactWifiSlots()`: renumbers to `wifi`, `wifi2`... once a network is
/// dropped.
fn compact_slots() {
    let networks: Vec<_> = slots()
        .into_iter()
        .map(|slot| {
            let network = (ssid_of(&slot), key_of(&slot));
            set_network(&slot, "", "");
            network
        })
        .collect();
    for (i, (ssid, key)) in networks.iter().enumerate() {
        set_network(&slot_name(i + 1), ssid, key);
    }
}

/// What `batocera-wifi connect` came to.
#[derive(Clone, Copy)]
pub(super) enum Answer {
    AlreadyConnected,
    Connected,
    Failed,
}

/// `useWifiNetwork(ssid, onComplete)`: saves `batocera.conf`, which the
/// script reads, and connects behind the busy popup. `on_complete` runs
/// before the result is said.
fn use_network(ssid: &str, on_complete: impl FnOnce() + 'static) {
    system_conf::save();

    let wanted = ssid.to_owned();
    let job = runner::carry(move || {
        if !wanted.is_empty() && api_system::get_connected_wifi_ssid() == wanted {
            Answer::AlreadyConnected
        } else if api_system::connect_wifi(&wanted) {
            Answer::Connected
        } else {
            Answer::Failed
        }
    });
    let ssid = ssid.to_owned();
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| job(),
        Some(Box::new(move |answer: Answer| {
            on_complete();
            let text = match answer {
                Answer::AlreadyConnected => tr("ALREADY CONNECTED").to_owned(),
                Answer::Connected => tr("CONNECTED").to_owned(),
                Answer::Failed => tr("UNABLE TO CONNECT TO '{}'").replacen("{}", &ssid, 1),
            };
            window::push_gui(gui_component::make(GuiMsgBox::new(&text)));
        })),
    )));
}

/// The list of networks shown.
struct List {
    menu: Weak<RefCell<MenuComponent>>,
    /// The connected network, once known.
    connected: RefCell<String>,
    /// The last question asked: only its answer counts.
    asked: Cell<u32>,
}

/// `openWifiNetworks()`.
pub(super) fn open_wifi_networks() {
    let s = GuiSettings::new(tr("WI-FI NETWORKS"));
    let list = Rc::new(List {
        menu: Rc::downgrade(s.menu()),
        connected: RefCell::default(),
        asked: Cell::new(0),
    });
    fill(&list);
    window::push_gui(gui_component::make(s));
    ask(&list);
}

/// Asks which network is connected, then marks it.
fn ask(list: &Rc<List>) {
    let asked = list.asked.get() + 1;
    list.asked.set(asked);
    let list = Rc::downgrade(list);
    ask_connected_ssid(move |ssid| {
        if let Some(list) = list.upgrade()
            && list.asked.get() == asked
            && *list.connected.borrow() != ssid
        {
            ssid.clone_into(&mut list.connected.borrow_mut());
            fill(&list);
        }
    });
}

/// The rows (made again in place where Batocera opens the menu again), the
/// cursor kept.
fn fill(list: &Rc<List>) {
    let Some(menu) = list.menu.upgrade() else {
        return;
    };
    let slots = slots();
    let mut menu = menu.borrow_mut();
    let on_buttons = menu.is_cursor_to_buttons();
    let cursor = usize::try_from(menu.get_cursor_index())
        .unwrap_or(0)
        .min(slots.len());
    menu.clear();
    let mut add = |label: &str, slot: Option<String>, at: usize| {
        let list = list.clone();
        let open = move || {
            let slot = slot.clone().unwrap_or_else(free_slot);
            let list = list.clone();
            open_wifi_network(
                &slot,
                Rc::new(move || {
                    fill(&list);
                    ask(&list);
                }),
            );
        };
        menu.add_entry(
            label,
            true,
            Some(Rc::new(open)),
            at == cursor,
            false,
            "",
            false,
        );
    };
    let count = slots.len();
    for (i, slot) in slots.into_iter().enumerate() {
        let label = network_label(&ssid_of(&slot), &list.connected.borrow());
        add(&label, Some(slot), i);
    }
    add(tr("ADD A WI-FI NETWORK"), None, count);
    menu.update_size();
    if on_buttons {
        menu.set_cursor_to_buttons();
    }
}

/// `openWifiNetwork(slot, onClose)`: one network, its name and key, USE
/// and FORGET.
fn open_wifi_network(slot: &str, on_close: Rc<dyn Fn()>) {
    let ssid = ssid_of(slot);
    let is_new = ssid.is_empty();
    let title = if is_new {
        tr("ADD A WI-FI NETWORK")
    } else {
        &ssid
    };
    let mut s = GuiSettings::new_with_button(title, "-----", None);

    s.add_input_text_config_row(
        tr("WIFI SSID"),
        &format!("{slot}.ssid"),
        false,
        false,
        Some(picker()),
    );
    s.add_input_text_config_row(tr("WIFI KEY"), &format!("{slot}.key"), true, false, None);

    if !is_new {
        let used = slot.to_owned();
        s.menu().borrow_mut().add_button(tr("USE"), "use", move || {
            use_network(&ssid_of(&used), || {})
        });

        let forgotten = slot.to_owned();
        let close = s.close_handle();
        s.menu()
            .borrow_mut()
            .add_button(tr("FORGET"), "forget", move || {
                let (slot, close) = (forgotten.clone(), close.clone());
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    &tr("ARE YOU SURE YOU WANT TO FORGET '{}' ?").replacen("{}", &ssid, 1),
                    tr("YES"),
                    Some(Rc::new(move || {
                        set_network(&slot, "", "");
                        close();
                    })),
                    tr("NO"),
                    None,
                    "",
                    None,
                )));
            });
    }
    s.add_back_button();

    // a network without an SSID is dropped
    let saved = slot.to_owned();
    s.add_save_func(move || {
        if ssid_of(&saved).is_empty() {
            set_network(&saved, "", "");
            compact_slots();
        }
    });

    // a new network is tried straight away, like the primary one
    let slot = slot.to_owned();
    s.on_finalize(move || {
        let new_ssid = ssid_of(&slot);
        if is_new && !new_ssid.is_empty() {
            let on_close = on_close.clone();
            use_network(&new_ssid, move || on_close());
        } else {
            on_close();
        }
    });

    window::push_gui(gui_component::make(s));
}
