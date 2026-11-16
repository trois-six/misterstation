//! NETWORK SETTINGS driven with a fake worker (the Wi-Fi worker, which
//! also gives the network status, replaced by queues) and the writers'
//! fake system calls on a fake MiSTer root.

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use super::*;
use crate::app::guis::gui_settings::test_util::{
    Env, KEY_A, KEY_B, KEY_DOWN, KEY_RIGHT, labels, top_is, with_top,
};
use crate::app::mister::system::net::{Interface, LinkKind};
use crate::app::mister::system::netconfig::tests::FakeOps;
use crate::app::mister::system::wpa::{NetworkEntry, Notice, Signal, Status};
use crate::core::components::i_list::IListComponent;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::test_support::pump_until;

// ---- fakes ----

/// The Wi-Fi worker: records commands, hands out queued states and
/// network statuses.
#[derive(Default)]
struct FakeWifi {
    sent: RefCell<Vec<WifiCommand>>,
    next: RefCell<Option<WifiState>>,
    net: RefCell<Option<NetStatus>>,
}

struct WifiHandle(Rc<FakeWifi>);

impl WifiLink for WifiHandle {
    fn send(&self, cmd: WifiCommand) {
        self.0.sent.borrow_mut().push(cmd);
    }
    fn take(&self) -> Option<WifiState> {
        self.0.next.borrow_mut().take()
    }
    fn take_net(&self) -> Option<NetStatus> {
        self.0.net.borrow_mut().take()
    }
}

impl FakeWifi {
    fn post(&self, state: WifiState) {
        *self.next.borrow_mut() = Some(state);
    }
    fn sent(&self) -> Vec<WifiCommand> {
        std::mem::take(&mut *self.sent.borrow_mut())
    }
}

fn fixture(name: &str) -> String {
    crate::test_support::fixture_string(&format!("mister-system/{name}"))
}

/// A MiSTer root with the release's network files, dhcpcd running as pid
/// 321.
fn fake_root(base: &Path) -> Roots {
    let r = Roots::under(base);
    for dir in ["/etc", "/var/run/dhcpcd"] {
        fs::create_dir_all(r.map(dir)).unwrap();
    }
    fs::create_dir_all(r.proc_dir.join("321")).unwrap();
    fs::create_dir_all(r.proc_dir.join("sys/kernel")).unwrap();
    fs::create_dir_all(r.media_fat.join("linux")).unwrap();
    fs::write(r.map("/etc/dhcpcd.conf"), fixture("dhcpcd.conf")).unwrap();
    fs::write(r.map("/etc/hostname"), fixture("hostname")).unwrap();
    fs::write(r.map("/etc/hosts"), fixture("hosts")).unwrap();
    fs::write(r.map("/var/run/dhcpcd/pid"), "321\n").unwrap();
    fs::write(r.proc_dir.join("321/comm"), "dhcpcd\n").unwrap();
    fs::write(r.proc_dir.join("sys/kernel/hostname"), "MiSTer\n").unwrap();
    r
}

/// The fakes of one test.
struct Fakes {
    wifi: Rc<FakeWifi>,
    ops: Arc<FakeOps>,
    roots: Roots,
    /// The screens of other menus opened from here.
    opened: Rc<RefCell<Vec<&'static str>>>,
    _dir: tempfile::TempDir,
}

impl Fakes {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            wifi: Rc::new(FakeWifi::default()),
            ops: Arc::new(FakeOps::new()),
            roots: fake_root(dir.path()),
            opened: Rc::default(),
            _dir: dir,
        }
    }

    fn backend(&self) -> Backend {
        let wifi = self.wifi.clone();
        let opened = self.opened.clone();
        let opened2 = self.opened.clone();
        Backend {
            roots: self.roots.clone(),
            ops: self.ops.clone(),
            start_wifi: Box::new(move |_, _, _| {
                Some(Box::new(WifiHandle(wifi.clone())) as Box<dyn WifiLink>)
            }),
            open_mac_address: Rc::new(move || opened.borrow_mut().push("mac address")),
            open_shares: Rc::new(move || opened2.borrow_mut().push("network shares")),
        }
    }
}

// ---- helpers ----

fn update() {
    crate::core::window::update(16);
}

/// The menu of the top `LiveMenu<S>`.
fn top_menu<S: Screen>() -> Rc<RefCell<MenuComponent>> {
    with_top(|m: &LiveMenu<S>| m.settings().menu().clone())
}

/// Moves the top menu's cursor to the row `label`.
fn select(menu: &Rc<RefCell<MenuComponent>>, label: &str) {
    let i = labels(menu)
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label}: {:?}", labels(menu)));
    let list = menu.borrow().list().clone();
    list.borrow_mut().set_cursor_to_row(i as i32, true);
}

/// The value of the row `label`: its value text, switch or option.
fn value(menu: &Rc<RefCell<MenuComponent>>, label: &str) -> String {
    use crate::core::components::option_list_component::OptionListComponent;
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

/// Answers text entries: `answers` maps a title prefix to the text.
fn answer_text(answers: &'static [(&'static str, &'static str)]) {
    live::set_test_editor(Some(Rc::new(move |title: &str, _value: &str| {
        answers
            .iter()
            .find(|(prefix, _)| title.starts_with(prefix))
            .map(|(_, text)| (*text).to_owned())
    })));
}

fn ethernet_up() -> NetStatus {
    NetStatus {
        hostname: Some("MiSTer".to_owned()),
        interfaces: vec![Interface {
            name: "eth0".to_owned(),
            index: 2,
            kind: LinkKind::Ethernet,
            mac: Some("02:03:04:05:06:07".to_owned()),
            operstate: Some("up".to_owned()),
            carrier: Some(true),
            speed_mbps: Some(1000),
            ipv4: vec![Ipv4Net {
                addr: "192.168.1.42".parse().unwrap(),
                prefix: 24,
            }],
        }],
        gateway: Some(("eth0".to_owned(), "192.168.1.1".parse().unwrap())),
        dns: Vec::new(),
    }
}

fn wifi_connected() -> WifiState {
    WifiState {
        interface: Some("wlan0".to_owned()),
        enabled: true,
        running: true,
        status: Some(Status {
            wpa_state: WpaState::Completed,
            ssid: Some(b"Home".to_vec()),
            id: Some(0),
            ip_address: Some("192.168.1.77".parse().unwrap()),
            ..Status::default()
        }),
        signal: Some(Signal {
            rssi: Some(-60),
            ..Signal::default()
        }),
        networks: vec![NetworkEntry {
            id: 0,
            ssid: b"Home".to_vec(),
            bssid: "any".to_owned(),
            current: true,
            disabled: false,
            temp_disabled: false,
        }],
        country: Some("FR".to_owned()),
        ..WifiState::default()
    }
}

fn scan(ssid: &str, signal: i32, flags: &str) -> ScanResult {
    ScanResult {
        bssid: "a0:b1:c2:d3:e4:f5".to_owned(),
        frequency: 2412,
        signal,
        flags: flags.to_owned(),
        ssid: ssid.as_bytes().to_vec(),
    }
}

// ---- NETWORK SETTINGS ----

#[test]
fn the_rows_follow_the_workers_and_keep_the_cursor() {
    let env = Env::new();
    let f = Fakes::new();
    open_with(f.backend());
    assert!(top_is::<LiveMenu<NetworkScreen>>());
    let menu = top_menu::<NetworkScreen>();
    // nothing posted yet
    assert_eq!(
        labels(&menu),
        [
            "IP ADDRESS",
            "NETWORK STATUS",
            "ETHERNET",
            "HOSTNAME",
            "MAC ADDRESS",
            "ETHERNET SETTINGS",
            "NETWORK SHARES",
            "WI-FI"
        ]
    );
    assert_eq!(value(&menu, "IP ADDRESS"), "NOT CONNECTED");
    assert_eq!(value(&menu, "WI-FI"), "PLEASE WAIT...");

    f.wifi.net.replace(Some(ethernet_up()));
    f.wifi.post(wifi_connected());
    update();
    assert_eq!(
        labels(&menu),
        [
            "IP ADDRESS",
            "NETWORK STATUS",
            "ETHERNET",
            "WI-FI",
            "HOSTNAME",
            "MAC ADDRESS",
            "ETHERNET SETTINGS",
            "NETWORK SHARES",
            "ENABLE WI-FI",
            "WI-FI NETWORKS",
            "WI-FI COUNTRY",
            "WI-FI IP SETTINGS"
        ]
    );
    assert_eq!(value(&menu, "IP ADDRESS"), "192.168.1.42");
    assert_eq!(value(&menu, "NETWORK STATUS"), "CONNECTED (ETHERNET)");
    assert_eq!(value(&menu, "ETHERNET"), "CONNECTED (1000 MB/S)");
    assert_eq!(value(&menu, "WI-FI"), "Home (80 %)");
    assert_eq!(value(&menu, "HOSTNAME"), "MiSTer");
    assert_eq!(value(&menu, "ENABLE WI-FI"), "ON");
    assert_eq!(value(&menu, "WI-FI COUNTRY"), "FRANCE");

    // a new state keeps the cursor on its row
    select(&menu, "WI-FI COUNTRY");
    let mut state = wifi_connected();
    state.status = None;
    f.wifi.post(state);
    update();
    assert_eq!(value(&menu, "WI-FI"), "NOT CONNECTED");
    assert_eq!(menu.borrow().get_cursor_index(), 10);

    // the country acts when changed (France, then French Guiana)
    env.press(KEY_RIGHT);
    assert_eq!(f.wifi.sent(), [WifiCommand::SetCountry("GF".to_owned())]);

    // Wi-Fi off
    select(&menu, "ENABLE WI-FI");
    env.press(KEY_A);
    assert_eq!(f.wifi.sent(), [WifiCommand::Disable]);
    f.wifi.post(WifiState {
        interface: Some("wlan0".to_owned()),
        ..WifiState::default()
    });
    update();
    assert_eq!(
        labels(&menu)[4..],
        [
            "HOSTNAME",
            "MAC ADDRESS",
            "ETHERNET SETTINGS",
            "NETWORK SHARES",
            "ENABLE WI-FI"
        ]
    );
    assert_eq!(value(&menu, "WI-FI"), "OFF");
    // and on again, with the country
    env.press(KEY_A);
    assert_eq!(f.wifi.sent(), [WifiCommand::Enable { country: None }]);

    // no adapter
    f.wifi.post(WifiState::default());
    update();
    assert_eq!(value(&menu, "WI-FI ADAPTER"), "NONE");
}

#[test]
fn mac_address_and_network_shares_are_linked() {
    let env = Env::new();
    let f = Fakes::new();
    open_with(f.backend());
    let menu = top_menu::<NetworkScreen>();
    select(&menu, "MAC ADDRESS");
    env.press(KEY_A);
    select(&menu, "NETWORK SHARES");
    env.press(KEY_A);
    assert_eq!(*f.opened.borrow(), ["mac address", "network shares"]);
}

#[test]
fn closing_the_menu_drops_the_worker() {
    let env = Env::new();
    let f = Fakes::new();
    open_with(f.backend());
    // the fake is held by the test and the open menu's link
    assert_eq!(Rc::strong_count(&f.wifi), 2);
    env.press(KEY_B);
    crate::core::window::flush_deferred();
    assert!(!top_is::<LiveMenu<NetworkScreen>>());
    assert_eq!(Rc::strong_count(&f.wifi), 1);
}

#[test]
fn the_hostname_is_written_in_the_background() {
    let env = Env::new();
    let f = Fakes::new();
    open_with(f.backend());
    f.wifi.net.replace(Some(ethernet_up()));
    update();
    let menu = top_menu::<NetworkScreen>();

    // invalid: a message, nothing written
    answer_text(&[("HOSTNAME", "1arcade")]);
    select(&menu, "HOSTNAME");
    env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_A);
    assert!(f.ops.calls().is_empty());

    answer_text(&[("HOSTNAME", "arcade")]);
    env.press(KEY_A);
    pump_until(|| top_is::<LiveMenu<NetworkScreen>>() && !live::test_toasts().is_empty());
    assert_eq!(live::take_test_toasts(), ["HOSTNAME SET TO arcade"]);
    assert_eq!(
        fs::read_to_string(f.roots.map("/etc/hostname")).unwrap(),
        "arcade\n"
    );
    assert_eq!(
        fs::read_to_string(f.roots.media_fat.join("linux/hostname")).unwrap(),
        "arcade\n"
    );
    let calls = f.ops.calls();
    assert!(
        calls.contains(&"sethostname arcade".to_owned()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&format!("kill 321 {}", libc::SIGHUP)),
        "{calls:?}"
    );
    assert_eq!(value(&menu, "HOSTNAME"), "arcade");
    live::set_test_editor(None);
}

// ---- WI-FI NETWORKS ----

#[test]
fn wifi_networks_scan_join_and_forget() {
    let env = Env::new();
    let f = Fakes::new();
    open_with(f.backend());
    f.wifi.post(wifi_connected());
    update();
    let menu = top_menu::<NetworkScreen>();
    select(&menu, "WI-FI NETWORKS");
    env.press(KEY_A);
    assert!(top_is::<LiveMenu<WifiScreen>>());
    assert_eq!(f.wifi.sent(), [WifiCommand::Scan]);
    let menu = top_menu::<WifiScreen>();
    assert_eq!(
        labels(&menu),
        [
            "STATUS",
            "NETWORK",
            "SIGNAL",
            "IP ADDRESS",
            "Home",
            "NO WI-FI NETWORKS FOUND",
            "ADD A HIDDEN NETWORK"
        ]
    );
    assert_eq!(value(&menu, "SIGNAL"), "80 % (-60 DBM)");

    // the scan results arrive
    let mut state = wifi_connected();
    state.scan = vec![
        scan("Home", -40, "[WPA2-PSK-CCMP][ESS]"),
        scan("Office", -70, "[WPA2-PSK-CCMP][ESS]"),
        scan("Cafe", -50, "[ESS]"),
        scan("Corp", -80, "[WPA2-EAP-CCMP][ESS]"),
        scan("Office", -60, "[WPA2-PSK+SAE-CCMP][ESS]"),
    ];
    f.wifi.post(state);
    update();
    assert_eq!(
        labels(&menu)[4..],
        [
            "Home",
            "Home",
            "Cafe",
            "Office",
            "Corp",
            "ADD A HIDDEN NETWORK"
        ]
    );
    assert_eq!(value(&menu, "Cafe"), "OPEN  100 %");
    assert_eq!(value(&menu, "Office"), "WPA2/WPA3  80 %");

    // a saved network in range: connect to it
    let list = menu.borrow().list().clone();
    list.borrow_mut().set_cursor_to_row(5, true);
    env.press(KEY_A);
    assert_eq!(f.wifi.sent(), [WifiCommand::Connect(0)]);

    // an open network
    select(&menu, "Cafe");
    env.press(KEY_A);
    assert_eq!(
        f.wifi.sent(),
        [WifiCommand::Add(NewNetwork {
            ssid: b"Cafe".to_vec(),
            key: NetworkKey::Open,
            hidden: false,
            sae: false,
        })]
    );

    // a key too short, then a good one
    select(&menu, "Office");
    answer_text(&[("WI-FI KEY FOR Office", "short")]);
    env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_A);
    assert!(f.wifi.sent().is_empty());
    answer_text(&[("WI-FI KEY FOR Office", "correct horse")]);
    env.press(KEY_A);
    assert_eq!(
        f.wifi.sent(),
        [WifiCommand::Add(NewNetwork {
            ssid: b"Office".to_vec(),
            key: NetworkKey::Passphrase("correct horse".to_owned()),
            hidden: false,
            sae: true,
        })]
    );

    // enterprise networks are not supported
    select(&menu, "Corp");
    env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_A);
    assert!(f.wifi.sent().is_empty());

    // the worker's notices are toasts, each once
    live::take_test_toasts();
    let mut state = wifi_connected();
    state.notices = vec![
        Notice {
            seq: 1,
            kind: NoticeKind::WrongKey {
                ssid: b"Office".to_vec(),
            },
        },
        Notice {
            seq: 2,
            kind: NoticeKind::Connected {
                ssid: b"Home".to_vec(),
            },
        },
    ];
    f.wifi.post(state.clone());
    update();
    f.wifi.post(state);
    update();
    assert_eq!(
        live::take_test_toasts(),
        ["WRONG KEY FOR Office", "CONNECTED TO Home"]
    );

    // REFRESH scans again
    menu.borrow_mut().set_cursor_to_buttons();
    env.press(KEY_A);
    assert_eq!(f.wifi.sent(), [WifiCommand::Scan]);
    menu.borrow_mut().set_cursor_to_list();

    // a hidden network
    answer_text(&[("NETWORK NAME", "Secret"), ("WI-FI KEY (EMPTY", "")]);
    select(&menu, "ADD A HIDDEN NETWORK");
    env.press(KEY_A);
    assert_eq!(
        f.wifi.sent(),
        [WifiCommand::Add(NewNetwork {
            ssid: b"Secret".to_vec(),
            key: NetworkKey::Open,
            hidden: true,
            sae: false,
        })]
    );

    // the saved network's menu: forget it
    let list = menu.borrow().list().clone();
    list.borrow_mut().set_cursor_to_row(4, true);
    env.press(KEY_A);
    assert!(top_is::<GuiSettings>());
    with_top(|s: &GuiSettings| {
        assert_eq!(labels(s.menu()), ["DISCONNECT", "FORGET THIS NETWORK"]);
    });
    env.press(KEY_DOWN);
    env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_A);
    crate::core::window::flush_deferred();
    assert_eq!(f.wifi.sent(), [WifiCommand::Forget(0)]);
    assert!(top_is::<LiveMenu<WifiScreen>>());
    live::set_test_editor(None);
}

#[test]
fn the_key_is_typed_with_the_text_entry() {
    let env = Env::new();
    let f = Fakes::new();
    open_with(f.backend());
    let mut state = wifi_connected();
    state.scan = vec![scan("Office", -60, "[WPA2-PSK-CCMP][ESS]")];
    f.wifi.post(state);
    update();
    select(&top_menu::<NetworkScreen>(), "WI-FI NETWORKS");
    env.press(KEY_A);
    let menu = top_menu::<WifiScreen>();
    select(&menu, "Office");
    env.press(KEY_A);
    assert!(top_is::<
        crate::core::guis::gui_text_edit_popup::GuiTextEditPopup,
    >());
    // a password entry: the key shows as dots
    with_top(
        |p: &crate::core::guis::gui_text_edit_popup::GuiTextEditPopup| {
            assert!(p.text().borrow().is_password());
        },
    );
}

// ---- IP SETTINGS ----

#[test]
fn static_ip_settings_are_applied_then_reverted() {
    let env = Env::new();
    let f = Fakes::new();
    let original = fixture("dhcpcd.conf");
    open_with(f.backend());
    f.wifi.net.replace(Some(ethernet_up()));
    update();
    select(&top_menu::<NetworkScreen>(), "ETHERNET SETTINGS");
    env.press(KEY_A);
    pump_until(top_is::<LiveMenu<IpScreen>>);
    let menu = top_menu::<IpScreen>();
    assert_eq!(labels(&menu), ["IP CONFIGURATION", "DNS SERVERS", "APPLY"]);

    // manual: the address rows appear
    env.press(KEY_RIGHT);
    assert_eq!(
        labels(&menu),
        [
            "IP CONFIGURATION",
            "IP ADDRESS",
            "GATEWAY",
            "DNS SERVERS",
            "APPLY"
        ]
    );
    answer_text(&[
        ("IP ADDRESS", "192.168.1.50/24"),
        ("GATEWAY", "192.168.1.1"),
        ("DNS SERVERS", "1.1.1.1, 9.9.9.9"),
    ]);
    for row in ["IP ADDRESS", "GATEWAY", "DNS SERVERS"] {
        select(&menu, row);
        env.press(KEY_A);
    }
    assert_eq!(value(&menu, "IP ADDRESS"), "192.168.1.50/24");
    assert_eq!(
        with_top(|m: &LiveMenu<IpScreen>| m.screen().draft()),
        Draft {
            manual: true,
            address: "192.168.1.50/24".to_owned(),
            gateway: "192.168.1.1".to_owned(),
            dns: "1.1.1.1, 9.9.9.9".to_owned(),
        }
    );

    select(&menu, "APPLY");
    env.press(KEY_A);
    pump_until(top_is::<GuiMsgBox>);
    let conf = fs::read_to_string(f.roots.map("/etc/dhcpcd.conf")).unwrap();
    assert!(conf.contains("static ip_address=192.168.1.50/24"), "{conf}");
    assert!(conf.contains("static domain_name_servers=1.1.1.1 9.9.9.9"));
    assert_eq!(
        fs::read_to_string(f.roots.media_fat.join("linux/dhcpcd.conf")).unwrap(),
        conf
    );
    // REVERT
    env.press(KEY_RIGHT);
    env.press(KEY_A);
    pump_until(|| !live::test_toasts().is_empty());
    assert_eq!(
        live::take_test_toasts(),
        ["PREVIOUS NETWORK SETTINGS RESTORED"]
    );
    assert_eq!(
        fs::read_to_string(f.roots.map("/etc/dhcpcd.conf")).unwrap(),
        original
    );
    update();
    assert_eq!(labels(&menu), ["IP CONFIGURATION", "DNS SERVERS", "APPLY"]);

    // the same settings again: nothing written
    select(&menu, "APPLY");
    env.press(KEY_A);
    pump_until(|| !live::test_toasts().is_empty());
    assert_eq!(live::take_test_toasts(), ["NETWORK SETTINGS UNCHANGED"]);
    live::set_test_editor(None);
}

#[test]
fn drafts_check_their_values() {
    let mut d = Draft {
        manual: true,
        address: "10.0.0.5".to_owned(),
        ..Draft::default()
    };
    let s = d.settings().unwrap();
    assert_eq!(
        s.address,
        Some(Ipv4Net {
            addr: "10.0.0.5".parse().unwrap(),
            prefix: 24
        })
    );
    d.address = "10.0.0.5/33".to_owned();
    assert_eq!(d.settings().unwrap_err(), "INVALID IP ADDRESS");
    d.address = "10.0.0.5/8".to_owned();
    d.gateway = "192.168.1.1".to_owned();
    assert!(d.settings().unwrap_err().starts_with("INVALID SETTINGS: "));
    d.gateway = "10.0.0.1".to_owned();
    d.dns = "1.1.1.1 x".to_owned();
    assert_eq!(d.settings().unwrap_err(), "INVALID DNS SERVER");
    // DHCP ignores the address rows but keeps the name servers
    let dhcp = Draft {
        manual: false,
        address: "junk".to_owned(),
        dns: "9.9.9.9".to_owned(),
        ..Draft::default()
    };
    let s = dhcp.settings().unwrap();
    assert_eq!(s.address, None);
    assert_eq!(s.dns, ["9.9.9.9".parse::<Ipv4Addr>().unwrap()]);
    // round trip
    assert_eq!(Draft::from_settings(&s).dns, "9.9.9.9");
}

#[test]
fn texts() {
    assert_eq!(security_label(Security::Psk { sae: true }), "WPA2/WPA3");
    assert_eq!(
        notice_text(&NoticeKind::Failed {
            action: "save",
            error: "busy".to_owned()
        }),
        "WI-FI: SAVE FAILED (busy)"
    );
    assert_eq!(
        notice_text(&NoticeKind::NotFound {
            ssid: b"Home".to_vec()
        }),
        "Home IS NOT IN RANGE"
    );
    // one message per command: the English of the former "WI-FI: {} FAILED"
    for action in [
        "add",
        "connect",
        "country",
        "disable",
        "disconnect",
        "enable",
        "forget",
        "reconnect",
        "save",
        "scan",
        "other",
    ] {
        assert_eq!(
            notice_text(&NoticeKind::Failed {
                action,
                error: "busy".to_owned()
            }),
            format!("WI-FI: {} FAILED (busy)", action.to_uppercase())
        );
    }
}

/// With a catalog, the templates are translated and filled.
#[test]
fn texts_follow_the_catalog() {
    use crate::core::locale::{self, Catalog};

    let po = "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\n\
              msgid \"WI-FI: SCAN FAILED ({})\"\nmsgstr \"WI-FI : ÉCHEC DE LA RECHERCHE ({})\"\n\n\
              msgid \"{} IS NOT IN RANGE\"\nmsgstr \"{} EST HORS DE PORTÉE\"\n";
    locale::set_catalog(Some(Box::leak(Box::new(Catalog::parse("fr", po)))));
    assert_eq!(
        notice_text(&NoticeKind::Failed {
            action: "scan",
            error: "busy".to_owned()
        }),
        "WI-FI : ÉCHEC DE LA RECHERCHE (busy)"
    );
    assert_eq!(
        notice_text(&NoticeKind::NotFound {
            ssid: b"Home".to_vec()
        }),
        "Home EST HORS DE PORTÉE"
    );
    locale::set_catalog(None);
}
