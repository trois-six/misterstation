//! BLUETOOTH driven with a fake worker (commands recorded, states queued)
//! and a fake `/sys` for the USB adapter reset.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use super::*;
use crate::app::guis::gui_settings::test_util::{
    Env, KEY_A, KEY_B, KEY_LEFT, KEY_RIGHT, labels, top_is, with_top,
};
use crate::app::mister::system::bluetooth::Adapter;
use crate::core::components::i_list::IListComponent;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::test_support::pump_until;

// ---- fakes ----

#[derive(Default)]
struct FakeBt {
    sent: RefCell<Vec<Command>>,
    next: RefCell<Option<BtState>>,
}

struct BtHandle(Rc<FakeBt>);

impl BtLink for BtHandle {
    fn send(&self, cmd: Command) {
        self.0.sent.borrow_mut().push(cmd);
    }
    fn take(&self) -> Option<BtState> {
        self.0.next.borrow_mut().take()
    }
}

impl FakeBt {
    fn post(&self, state: BtState) {
        *self.next.borrow_mut() = Some(state);
    }
    fn sent(&self) -> Vec<Command> {
        std::mem::take(&mut *self.sent.borrow_mut())
    }
}

fn backend(bt: &Rc<FakeBt>, roots: Roots) -> Backend {
    let bt = bt.clone();
    Backend {
        roots,
        start: Box::new(move |_| Some(Box::new(BtHandle(bt.clone())) as Box<dyn BtLink>)),
    }
}

// ---- helpers ----

fn update() {
    window::update(16);
}

fn top_menu<S: Screen>() -> Rc<RefCell<MenuComponent>> {
    with_top(|m: &LiveMenu<S>| m.settings().menu().clone())
}

fn select(menu: &Rc<RefCell<MenuComponent>>, label: &str) {
    let i = labels(menu)
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label}: {:?}", labels(menu)));
    let list = menu.borrow().list().clone();
    list.borrow_mut().set_cursor_to_row(i as i32, true);
}

fn value(menu: &Rc<RefCell<MenuComponent>>, label: &str) -> String {
    let i = labels(menu)
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label}"));
    let m = menu.borrow();
    let list = m.list().borrow();
    for el in list.ilist().entries[i].data.elements.iter().skip(1) {
        let c = el.component.borrow();
        if let Some(t) = c.as_any().downcast_ref::<TextComponent>() {
            return t.text().to_owned();
        }
        if let Some(s) = c.as_any().downcast_ref::<SwitchComponent>() {
            return if s.get_state() { "ON" } else { "OFF" }.to_owned();
        }
        if let Some(o) = c.as_any().downcast_ref::<OptionListComponent<String>>() {
            return o.text().borrow().text().to_owned();
        }
    }
    String::new()
}

/// The text of the top message box.
fn box_text() -> String {
    with_top(|b: &GuiMsgBox| b.msg().borrow().text().to_owned())
}

const PAD: &str = "/org/bluez/hci0/dev_E4_17_D8_00_00_01";
const SENSE: &str = "/org/bluez/hci0/dev_A0_5A_5C_00_00_02";
const PHONE: &str = "/org/bluez/hci0/dev_10_20_30_00_00_03";
const NONAME: &str = "/org/bluez/hci0/dev_10_20_30_00_00_04";

fn device(path: &str, name: Option<&str>, icon: &str) -> Device {
    Device {
        path: path.to_owned(),
        adapter: "/org/bluez/hci0".to_owned(),
        address: address_of(path),
        name: name.map(str::to_owned),
        icon: Some(icon.to_owned()),
        ..Device::default()
    }
}

fn running(powered: bool) -> BtState {
    let mut pad = device(PAD, Some("8BitDo Pro 2"), "input-gaming");
    pad.paired = true;
    pad.trusted = true;
    pad.connected = true;
    pad.battery = Some(80);
    BtState {
        service: Service::Running,
        adapters: vec![Adapter {
            path: "/org/bluez/hci0".to_owned(),
            address: "00:1A:7D:DA:71:13".to_owned(),
            name: "MiSTer".to_owned(),
            alias: "MiSTer".to_owned(),
            powered,
            ..Adapter::default()
        }],
        devices: vec![pad],
        ..BtState::default()
    }
}

fn scanning() -> BtState {
    let mut state = running(true);
    state.scanning = true;
    let mut sense = device(SENSE, Some("DualSense Wireless Controller"), "input-gaming");
    sense.rssi = Some(-60);
    let mut phone = device(PHONE, Some("Phone"), "phone");
    phone.rssi = Some(-40);
    let mut noname = device(NONAME, None, "");
    noname.rssi = Some(-30);
    state.devices.extend([sense, phone, noname]);
    state
}

// ---- BLUETOOTH ----

#[test]
fn the_rows_follow_the_worker() {
    let env = Env::new();
    let bt = Rc::new(FakeBt::default());
    open_with(backend(&bt, Roots::system()));
    assert!(top_is::<LiveMenu<BluetoothScreen>>());
    let menu = top_menu::<BluetoothScreen>();
    assert_eq!(labels(&menu), ["STATUS"]);
    assert_eq!(value(&menu, "STATUS"), "PLEASE WAIT...");

    bt.post(BtState {
        service: Service::NotRunning,
        ..BtState::default()
    });
    update();
    assert_eq!(value(&menu, "STATUS"), "SERVICE NOT RUNNING");

    bt.post(running(false));
    update();
    assert_eq!(
        labels(&menu),
        [
            "ENABLE BLUETOOTH",
            "8BitDo Pro 2",
            "FORGET ALL DEVICES",
            "RESET THE BLUETOOTH ADAPTER",
            "PAIRING AGENT"
        ]
    );
    assert_eq!(value(&menu, "ENABLE BLUETOOTH"), "OFF");
    assert_eq!(value(&menu, "8BitDo Pro 2"), "CONNECTED  80 %");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::SetPowered(true)]);

    bt.post(running(true));
    update();
    assert_eq!(
        labels(&menu),
        [
            "ENABLE BLUETOOTH",
            "PAIR BLUETOOTH PADS AUTOMATICALLY",
            "SEARCH FOR DEVICES",
            "8BitDo Pro 2",
            "FORGET ALL DEVICES",
            "RESET THE BLUETOOTH ADAPTER",
            "PAIRING AGENT"
        ]
    );

    // the search: named devices in range appear, strongest first
    select(&menu, "SEARCH FOR DEVICES");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::StartDiscovery]);
    bt.post(scanning());
    update();
    assert_eq!(
        labels(&menu)[3..],
        [
            "8BitDo Pro 2",
            "Phone",
            "DualSense Wireless Controller",
            "FORGET ALL DEVICES",
            "RESET THE BLUETOOTH ADAPTER",
            "PAIRING AGENT"
        ]
    );
    assert_eq!(value(&menu, "Phone"), "PHONE");
    assert_eq!(value(&menu, "DualSense Wireless Controller"), "GAMEPAD");
    // the cursor stayed on its row
    assert_eq!(menu.borrow().get_cursor_index(), 2);

    // pairing one
    live::take_test_toasts();
    select(&menu, "DualSense Wireless Controller");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::Pair(SENSE.to_owned())]);
    let mut state = scanning();
    state.devices[1].busy = Some(Operation::Pairing);
    bt.post(state);
    update();
    assert_eq!(value(&menu, "DualSense Wireless Controller"), "PAIRING...");

    // its result is a toast, each notice once
    let mut state = scanning();
    state.devices[1].paired = true;
    state.notices = vec![
        Notice {
            id: 1,
            action: Action::Pair,
            device: Some(SENSE.to_owned()),
            error: None,
        },
        Notice {
            id: 2,
            action: Action::Trust,
            device: Some(SENSE.to_owned()),
            error: None,
        },
        Notice {
            id: 3,
            action: Action::Connect,
            device: Some(SENSE.to_owned()),
            error: Some("Page Timeout".to_owned()),
        },
    ];
    bt.post(state.clone());
    update();
    bt.post(state);
    update();
    assert_eq!(
        live::take_test_toasts(),
        [
            "PAIRING WITH DualSense Wireless Controller...",
            "PAIRED WITH DualSense Wireless Controller",
            "CONNECTION TO DualSense Wireless Controller FAILED (Page Timeout)"
        ]
    );

    // automatic pairing, after a controller reset when the INI asks it
    // (the worker reads it)
    select(&menu, "PAIR BLUETOOTH PADS AUTOMATICALLY");
    env.press(KEY_A);
    assert_eq!(
        bt.sent(),
        [
            Command::ResetBeforePair,
            Command::AutoPair {
                on: true,
                any_device: false
            }
        ]
    );

    // forget all
    select(&menu, "FORGET ALL DEVICES");
    env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::RemoveAll]);

    // REFRESH re-reads the batteries
    menu.borrow_mut().set_cursor_to_buttons();
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::Refresh]);
}

#[test]
fn automatic_pairing_resets_the_controller_when_the_ini_asks() {
    let env = Env::new();
    let bt = Rc::new(FakeBt::default());
    open_with(backend(&bt, Roots::system()));
    bt.post(running(true));
    update();
    let menu = top_menu::<BluetoothScreen>();
    select(&menu, "PAIR BLUETOOTH PADS AUTOMATICALLY");
    env.press(KEY_A);
    // the INI is read on the worker, which resets when it asks
    assert_eq!(
        bt.sent(),
        [
            Command::ResetBeforePair,
            Command::AutoPair {
                on: true,
                any_device: false
            }
        ]
    );
    assert_eq!(live::take_test_toasts(), ["PUT YOUR PAD IN PAIRING MODE"]);
}

#[test]
fn agent_questions_are_dialogs() {
    let env = Env::new();
    let bt = Rc::new(FakeBt::default());
    open_with(backend(&bt, Roots::system()));
    let ask = |id, kind| {
        let mut state = scanning();
        state.agent = Some(AgentRequest {
            id,
            device: SENSE.to_owned(),
            kind,
        });
        state
    };

    // a passkey to confirm: YES accepts
    bt.post(ask(1, AgentRequestKind::Confirmation(4321)));
    update();
    assert!(top_is::<GuiMsgBox>());
    assert_eq!(
        box_text(),
        "PAIR WITH 'DualSense Wireless Controller'?\nCHECK THAT IT SHOWS 004321."
    );
    env.press(KEY_A);
    assert_eq!(
        bt.sent(),
        [Command::Answer {
            id: 1,
            answer: AgentAnswer::Accept
        }]
    );
    // the same request posted again is not asked again
    bt.post(ask(1, AgentRequestKind::Confirmation(4321)));
    update();
    assert!(top_is::<LiveMenu<BluetoothScreen>>());

    // NO rejects
    bt.post(ask(2, AgentRequestKind::Authorization));
    update();
    assert_eq!(
        box_text(),
        "ACCEPT THE PAIRING OF 'DualSense Wireless Controller'?"
    );
    env.press(KEY_RIGHT);
    env.press(KEY_A);
    assert_eq!(
        bt.sent(),
        [Command::Answer {
            id: 2,
            answer: AgentAnswer::Reject
        }]
    );

    // a request BlueZ cancels closes its dialog, even under another menu
    bt.post(ask(
        3,
        AgentRequestKind::DisplayPasskey {
            passkey: 12,
            entered: 0,
        },
    ));
    update();
    assert_eq!(
        box_text(),
        "TYPE 000012 ON 'DualSense Wireless Controller', THEN PRESS ENTER."
    );
    bt.post(scanning());
    // the covered menu does not update...
    update();
    assert!(top_is::<GuiMsgBox>());
    // ...the function its waker posts takes the state
    session_below().pump();
    window::flush_deferred();
    assert!(top_is::<LiveMenu<BluetoothScreen>>());

    // a PIN typed with the text entry
    live::set_test_editor(Some(Rc::new(|title: &str, value: &str| {
        assert_eq!(title, "PIN CODE FOR DualSense Wireless Controller");
        assert_eq!(value, "0000");
        Some("1234".to_owned())
    })));
    bt.post(ask(4, AgentRequestKind::PinCode));
    update();
    assert_eq!(
        bt.sent(),
        [Command::Answer {
            id: 4,
            answer: AgentAnswer::PinCode("1234".to_owned())
        }]
    );
    // an invalid passkey is refused
    live::set_test_editor(Some(Rc::new(|_: &str, _: &str| Some("abc".to_owned()))));
    bt.post(ask(5, AgentRequestKind::Passkey));
    update();
    assert_eq!(
        bt.sent(),
        [Command::Answer {
            id: 5,
            answer: AgentAnswer::Reject
        }]
    );
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_A);
    live::set_test_editor(None);

    // a dialog still open when the menu closes is closed with it
    bt.post(ask(6, AgentRequestKind::Authorization));
    update();
    assert!(top_is::<GuiMsgBox>());
    let stack = window::gui_stack();
    let menu_id = stack[stack.len() - 2].borrow().id();
    drop(stack);
    window::remove_gui(menu_id);
    window::flush_deferred();
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 1);
}

/// The session of the BLUETOOTH menu under the top GUI.
fn session_below() -> Rc<BtSession> {
    let stack = window::gui_stack();
    let menu = stack[stack.len() - 2].clone();
    let menu = menu.borrow();
    menu.as_any()
        .downcast_ref::<LiveMenu<BluetoothScreen>>()
        .unwrap()
        .screen()
        .session()
        .clone()
}

#[test]
fn device_options() {
    let env = Env::new();
    let bt = Rc::new(FakeBt::default());
    open_with(backend(&bt, Roots::system()));
    bt.post(running(true));
    update();
    select(&top_menu::<BluetoothScreen>(), "8BitDo Pro 2");
    env.press(KEY_A);
    assert!(top_is::<LiveMenu<DeviceScreen>>());
    let menu = top_menu::<DeviceScreen>();
    assert_eq!(menu.borrow().subtitle().as_deref(), Some("8BitDo Pro 2"));
    assert_eq!(
        labels(&menu),
        [
            "ADDRESS",
            "STATUS",
            "BATTERY",
            "TRUSTED",
            "DISCONNECT",
            "FORGET THIS DEVICE"
        ]
    );
    assert_eq!(value(&menu, "ADDRESS"), "E4:17:D8:00:00:01");
    assert_eq!(value(&menu, "BATTERY"), "80 %");

    select(&menu, "TRUSTED");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::SetTrusted(PAD.to_owned(), false)]);
    select(&menu, "DISCONNECT");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::Disconnect(PAD.to_owned())]);

    // disconnected: CONNECT
    let mut state = running(true);
    state.devices[0].connected = false;
    bt.post(state);
    update();
    assert_eq!(value(&menu, "STATUS"), "NOT CONNECTED");
    select(&menu, "CONNECT");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::Connect(PAD.to_owned())]);

    // forget: once gone, the menu closes
    select(&menu, "FORGET THIS DEVICE");
    env.press(KEY_A);
    assert_eq!(box_text(), "FORGET '8BitDo Pro 2'?");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::Remove(PAD.to_owned())]);
    let mut state = running(true);
    state.devices.clear();
    bt.post(state);
    update();
    window::flush_deferred();
    assert!(top_is::<LiveMenu<BluetoothScreen>>());
    assert_eq!(
        labels(&top_menu::<BluetoothScreen>())[3..],
        [
            "NO PAIRED DEVICES",
            "RESET THE BLUETOOTH ADAPTER",
            "PAIRING AGENT"
        ]
    );
    // closing BLUETOOTH stops the worker (the test still holds the
    // device menu's rows)
    drop(menu);
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(Rc::strong_count(&bt), 1);
}

#[test]
fn a_missing_adapter_offers_the_usb_reset() {
    let env = Env::new();
    let dir = tempfile::tempdir().unwrap();
    let roots = Roots::under(dir.path());
    let dongle = roots.sys.join("bus/usb/devices/1-1");
    fs::create_dir_all(dongle.join("1-1:1.0/bluetooth/hci0")).unwrap();
    fs::write(dongle.join("authorized"), "1").unwrap();
    let bt = Rc::new(FakeBt::default());
    open_with(backend(&bt, roots));
    bt.post(BtState {
        service: Service::Running,
        ..BtState::default()
    });
    update();
    let menu = top_menu::<BluetoothScreen>();
    assert_eq!(
        labels(&menu),
        ["BLUETOOTH ADAPTER", "RESET THE USB BLUETOOTH ADAPTER"]
    );
    select(&menu, "RESET THE USB BLUETOOTH ADAPTER");
    env.press(KEY_A);
    pump_until(|| !live::test_toasts().is_empty());
    assert_eq!(live::take_test_toasts(), ["USB BLUETOOTH ADAPTER RESET"]);
    assert_eq!(fs::read_to_string(dongle.join("authorized")).unwrap(), "1");
}

#[test]
fn a_failed_start_shows_unavailable() {
    let _env = Env::new();
    open_with(Backend {
        roots: Roots::system(),
        start: Box::new(|_| None),
    });
    let menu = top_menu::<BluetoothScreen>();
    assert_eq!(value(&menu, "STATUS"), "UNAVAILABLE");
}

#[test]
fn texts() {
    assert_eq!(address_of(PAD), "E4:17:D8:00:00:01");
    let old = scanning();
    let gone = BtState::default();
    let n = Notice {
        id: 1,
        action: Action::Remove,
        device: Some(SENSE.to_owned()),
        error: None,
    };
    // a removed device keeps its name
    assert_eq!(
        notice_text(&n, &gone, &old).as_deref(),
        Some("DualSense Wireless Controller FORGOTTEN")
    );
    let n = Notice {
        device: Some("/org/bluez/hci0/dev_01_02_03_04_05_06".to_owned()),
        ..n
    };
    assert_eq!(
        notice_text(&n, &gone, &gone).as_deref(),
        Some("01:02:03:04:05:06 FORGOTTEN")
    );
    let mut d = device(PAD, None, "input-keyboard");
    assert_eq!(device_status(&d), "KEYBOARD");
    d.paired = true;
    assert_eq!(device_status(&d), "NOT CONNECTED");
    d.busy = Some(Operation::Removing);
    assert_eq!(device_status(&d), "FORGETTING...");
}

#[test]
fn a_pairing_is_canceled_from_its_row_or_its_options() {
    let env = Env::new();
    let bt = Rc::new(FakeBt::default());
    open_with(backend(&bt, Roots::system()));
    let mut state = scanning();
    state.devices[1].busy = Some(Operation::Pairing);
    bt.post(state);
    update();
    let menu = top_menu::<BluetoothScreen>();
    assert_eq!(value(&menu, "DualSense Wireless Controller"), "PAIRING...");
    // A on the pairing device cancels, no new pairing
    live::take_test_toasts();
    select(&menu, "DualSense Wireless Controller");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::CancelPairing(SENSE.to_owned())]);
    assert!(live::take_test_toasts().is_empty());

    // a paired pad paired again (removed, waiting to be seen): DEVICE
    // OPTIONS offers CANCEL PAIRING instead of CONNECT
    let mut state = scanning();
    state.devices[0].busy = Some(Operation::Rediscovering);
    bt.post(state);
    update();
    select(&menu, "8BitDo Pro 2");
    env.press(KEY_A);
    let options = top_menu::<DeviceScreen>();
    assert!(labels(&options).contains(&"CANCEL PAIRING".to_owned()));
    assert!(!labels(&options).contains(&"DISCONNECT".to_owned()));
    select(&options, "CANCEL PAIRING");
    env.press(KEY_A);
    assert_eq!(bt.sent(), [Command::CancelPairing(PAD.to_owned())]);

    // the worker's notice: canceled, not failed
    let n = Notice {
        id: 1,
        action: Action::Pair,
        device: Some(PAD.to_owned()),
        error: Some("org.bluez.Error.Canceled".to_owned()),
    };
    let s = scanning();
    assert_eq!(
        notice_text(&n, &s, &s).as_deref(),
        Some("PAIRING WITH 8BitDo Pro 2 CANCELED")
    );
}

#[test]
fn the_pairing_agent_capability_is_an_expert_setting() {
    let env = Env::new();
    assert_eq!(agent_capability(), Capability::DisplayYesNo);
    let bt = Rc::new(FakeBt::default());
    open_with(backend(&bt, Roots::system()));
    bt.post(running(true));
    update();
    let menu = top_menu::<BluetoothScreen>();
    assert_eq!(
        value(&menu, "PAIRING AGENT"),
        "DISPLAY AND YES/NO (DEFAULT)"
    );
    select(&menu, "PAIRING AGENT");
    env.press(KEY_RIGHT);
    assert_eq!(
        bt.sent(),
        [Command::SetCapability(Capability::NoInputNoOutput)]
    );
    assert_eq!(
        settings::get_string_or(AGENT_SETTING, ""),
        "NoInputNoOutput"
    );
    assert_eq!(agent_capability(), Capability::NoInputNoOutput);
    // back to the default: the key is removed (not saved)
    env.press(KEY_LEFT);
    assert_eq!(
        bt.sent(),
        [Command::SetCapability(Capability::DisplayYesNo)]
    );
    assert_eq!(settings::get_string_or(AGENT_SETTING, "unset"), "unset");
}
