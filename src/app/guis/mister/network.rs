//! SYSTEM SETTINGS > NETWORK SETTINGS (not part of ES): Batocera's
//! `openNetworkSettings`, `GuiWifi` and `openWifiNetworks` re-implemented on
//! MiSTer Linux's own daemons (wpa_supplicant's control socket, dhcpcd),
//! with ES's menu look.
//!
//! * NETWORK SETTINGS: the IP address, Ethernet and Wi-Fi status (live,
//!   from netlink and wpa_supplicant events), the hostname, MAC ADDRESS
//!   and NETWORK SHARES (the screens of DATE & TIME and STORAGE, linked
//!   here too), ETHERNET SETTINGS, ENABLE WI-FI, WI-FI NETWORKS, WI-FI
//!   COUNTRY and WI-FI IP SETTINGS.
//! * WI-FI NETWORKS: the connection, the saved networks (connect,
//!   disconnect, forget) and the networks in range, updated as scans
//!   report them; joining asks for the key with the on-screen keyboard;
//!   ADD A HIDDEN NETWORK; REFRESH scans again.
//! * ETHERNET / WI-FI IP SETTINGS: DHCP or a static address, gateway and
//!   name servers, applied with a "keep or revert" question.
//!
//! The Wi-Fi worker starts when NETWORK SETTINGS opens and stops when it
//! closes; the submenus share it. It also keeps the network status
//! (addresses, links) current from the rtnetlink socket it already sleeps
//! on, so the screen has one worker thread. The file writers (hostname,
//! `dhcpcd.conf`) run on the busy popup's background thread, while one is
//! running. Connection results (connected, wrong key, not in range...)
//! are toasts.

use std::cell::{Cell, Ref, RefCell};
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::sync::Arc;

use super::countries;
use super::live::{self, Builder, LiveMenu, Poll, PumpKey, Pumped, Screen};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::net::{Ipv4Net, LinkKind, MainNet, NetStatus};
use crate::app::mister::system::netconfig::{
    self, Applied, DhcpcdConf, IpApplied, IpSettings, RealSystem, SystemOps,
};
use crate::app::mister::system::worker::Waker;
use crate::app::mister::system::wpa::{
    self, NetworkKey, NewNetwork, NoticeKind, ScanResult, Security, WifiCommand, WifiMonitor,
    WifiState, WpaState,
};
use crate::core::gui_component::{self, GuiComponent};
use crate::core::locale::{self, tr};
use crate::core::window;

// ---------------------------------------------------------------------------
// Backends
// ---------------------------------------------------------------------------

/// The Wi-Fi worker as the menus use it ([`WifiMonitor`]; a fake in tests).
/// It also gives the screen's network status.
pub(crate) trait WifiLink {
    fn send(&self, cmd: WifiCommand);
    fn take(&self) -> Option<WifiState>;
    /// The latest network status since the last call.
    fn take_net(&self) -> Option<NetStatus>;
}

impl WifiLink for WifiMonitor {
    fn send(&self, cmd: WifiCommand) {
        WifiMonitor::send(self, cmd);
    }
    fn take(&self) -> Option<WifiState> {
        WifiMonitor::take(self)
    }
    fn take_net(&self) -> Option<NetStatus> {
        WifiMonitor::take_net(self)
    }
}

/// Starts the Wi-Fi worker.
pub(crate) type StartWifi =
    Box<dyn Fn(&Roots, Arc<dyn SystemOps>, Waker) -> Option<Box<dyn WifiLink>>>;

/// Opens a screen of another menu (MAC ADDRESS, NETWORK SHARES).
pub(crate) type OpenScreen = Rc<dyn Fn()>;

/// What the network menus use: the system's files and calls, and the
/// worker's constructor.
pub(crate) struct Backend {
    pub roots: Roots,
    pub ops: Arc<dyn SystemOps>,
    pub start_wifi: StartWifi,
    /// DATE & TIME's MAC ADDRESS screen.
    pub open_mac_address: OpenScreen,
    /// STORAGE's NETWORK SHARES screen.
    pub open_shares: OpenScreen,
}

impl Backend {
    /// The live system.
    pub(crate) fn system() -> Self {
        Self {
            roots: Roots::system(),
            ops: Arc::new(RealSystem),
            start_wifi: Box::new(|roots, ops, waker| {
                match WifiMonitor::start(roots.clone(), ops, Some(waker)) {
                    Ok(m) => Some(Box::new(m) as Box<dyn WifiLink>),
                    Err(e) => {
                        log::error!("MiSTer: cannot start the Wi-Fi worker: {e}");
                        None
                    }
                }
            }),
            open_mac_address: Rc::new(super::date_time::open_mac_address),
            open_shares: Rc::new(super::storage::open_shares),
        }
    }
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

/// The Wi-Fi worker of an open NETWORK SETTINGS, its latest state and the
/// latest network status it gave.
pub(crate) struct WifiSession {
    link: Box<dyn WifiLink>,
    state: RefCell<WifiState>,
    /// A first state arrived.
    received: Cell<bool>,
    /// Bumped by each new state.
    generation: Cell<u64>,
    /// The last notice shown.
    last_notice: Cell<u64>,
    /// The network status (`None` until the worker gave one).
    net: RefCell<Option<NetStatus>>,
    /// Bumped by each new network status.
    net_generation: Cell<u64>,
    key: PumpKey,
}

impl WifiSession {
    /// Queues a command for the worker.
    pub(crate) fn send(&self, cmd: WifiCommand) {
        self.link.send(cmd);
    }

    /// The latest state.
    pub(crate) fn state(&self) -> Ref<'_, WifiState> {
        self.state.borrow()
    }

    /// Takes a new network status, then a new state: its new notices
    /// become toasts.
    fn take(&self) {
        if let Some(status) = self.link.take_net() {
            *self.net.borrow_mut() = Some(status);
            self.net_generation.set(self.net_generation.get() + 1);
        }
        let Some(state) = self.link.take() else {
            return;
        };
        let last = self.last_notice.get();
        for n in state.notices_after(last) {
            live::toast(&notice_text(&n.kind));
            self.last_notice.set(self.last_notice.get().max(n.seq));
        }
        *self.state.borrow_mut() = state;
        self.received.set(true);
        self.generation.set(self.generation.get() + 1);
    }
}

impl Pumped for WifiSession {
    fn pump(&self) {
        self.take();
    }
}

/// What the network menus share while NETWORK SETTINGS is open.
pub(crate) struct Ctx {
    roots: Roots,
    ops: Arc<dyn SystemOps>,
    /// The worker (`None` when it could not start: no status either).
    wifi: Option<Rc<WifiSession>>,
    /// The hostname this menu applied (the status has the one read last).
    hostname: RefCell<Option<String>>,
    open_mac_address: OpenScreen,
    open_shares: OpenScreen,
}

impl Ctx {
    /// Starts the worker.
    fn start(backend: Backend) -> Rc<Self> {
        let wifi = {
            let key = PumpKey::new();
            (backend.start_wifi)(&backend.roots, backend.ops.clone(), key.waker()).map(|link| {
                let session = Rc::new(WifiSession {
                    link,
                    state: RefCell::new(WifiState::default()),
                    received: Cell::new(false),
                    generation: Cell::new(0),
                    last_notice: Cell::new(0),
                    net: RefCell::new(None),
                    net_generation: Cell::new(0),
                    key,
                });
                let weak: std::rc::Weak<dyn Pumped> = Rc::downgrade(&session) as _;
                session.key.register(weak);
                session
            })
        };
        Rc::new(Self {
            roots: backend.roots,
            ops: backend.ops,
            wifi,
            hostname: RefCell::new(None),
            open_mac_address: backend.open_mac_address,
            open_shares: backend.open_shares,
        })
    }

    /// Takes what the worker posted; the generations of the Wi-Fi state
    /// and of the network status.
    fn pump(&self) -> (u64, u64) {
        self.wifi.as_ref().map_or((0, 0), |w| {
            w.take();
            (w.generation.get(), w.net_generation.get())
        })
    }

    /// The latest network status, if the worker gave one.
    fn net_status(&self) -> Option<NetStatus> {
        self.wifi.as_ref().and_then(|w| w.net.borrow().clone())
    }

    /// Queues a Wi-Fi command.
    fn send(&self, cmd: WifiCommand) {
        if let Some(w) = &self.wifi {
            w.send(cmd);
        }
    }
}

// ---------------------------------------------------------------------------
// Texts
// ---------------------------------------------------------------------------

/// The toast of a Wi-Fi notice.
pub(crate) fn notice_text(kind: &NoticeKind) -> String {
    let name = |ssid: &[u8]| String::from_utf8_lossy(ssid).into_owned();
    match kind {
        NoticeKind::Connected { ssid } => locale::fmt(tr("CONNECTED TO {}"), &[&name(ssid)]),
        NoticeKind::WrongKey { ssid } => locale::fmt(tr("WRONG KEY FOR {}"), &[&name(ssid)]),
        NoticeKind::NotFound { ssid } => locale::fmt(tr("{} IS NOT IN RANGE"), &[&name(ssid)]),
        NoticeKind::AssocRejected => tr("THE ACCESS POINT REFUSED THE CONNECTION").to_owned(),
        NoticeKind::ScanFailed => tr("WI-FI SCAN FAILED").to_owned(),
        NoticeKind::NoInterface => tr("NO WI-FI ADAPTER FOUND").to_owned(),
        NoticeKind::Failed { action, error } => {
            // one message per command of the Wi-Fi worker
            let template = match *action {
                "add" => tr("WI-FI: ADD FAILED ({})"),
                "connect" => tr("WI-FI: CONNECT FAILED ({})"),
                "country" => tr("WI-FI: COUNTRY FAILED ({})"),
                "disable" => tr("WI-FI: DISABLE FAILED ({})"),
                "disconnect" => tr("WI-FI: DISCONNECT FAILED ({})"),
                "enable" => tr("WI-FI: ENABLE FAILED ({})"),
                "forget" => tr("WI-FI: FORGET FAILED ({})"),
                "reconnect" => tr("WI-FI: RECONNECT FAILED ({})"),
                "save" => tr("WI-FI: SAVE FAILED ({})"),
                "scan" => tr("WI-FI: SCAN FAILED ({})"),
                _ => {
                    return format!(
                        "WI-FI: {} FAILED ({error})",
                        crate::core::utils::string_util::to_upper(action)
                    );
                }
            };
            locale::fmt(template, &[error])
        }
    }
}

/// How a scanned network is protected.
pub(crate) fn security_label(security: Security) -> &'static str {
    match security {
        Security::Open => tr("OPEN"),
        Security::Wep => "WEP",
        Security::Psk { sae: false } => "WPA2",
        Security::Psk { sae: true } => "WPA2/WPA3",
        Security::Sae => "WPA3",
        Security::Enterprise => tr("ENTERPRISE"),
        Security::Owe => "OWE",
    }
}

/// The connection state of `STATUS`.
fn connection_label(state: &WifiState) -> &'static str {
    match state.status.as_ref().map(|s| &s.wpa_state) {
        Some(WpaState::Completed) => tr("CONNECTED"),
        Some(s) if s.is_connecting() => tr("CONNECTING..."),
        Some(WpaState::Scanning) => tr("SCANNING..."),
        Some(WpaState::InterfaceDisabled) => tr("ADAPTER DISABLED"),
        _ if !state.running => tr("OFF"),
        _ => tr("NOT CONNECTED"),
    }
}

/// The signal of the connection: `80 % (-60 DBM)`.
fn signal_label(state: &WifiState) -> Option<String> {
    let rssi = state.signal.and_then(|s| s.rssi)?;
    Some(format!("{} % ({rssi} DBM)", wpa::signal_quality(rssi)))
}

/// The SSID of the connection.
fn connected_ssid(state: &WifiState) -> Option<String> {
    let status = state.status.as_ref().filter(|s| s.is_connected())?;
    status
        .ssid
        .as_deref()
        .map(|s| String::from_utf8_lossy(s).into_owned())
}

/// What an apply did besides the change, for a message box.
fn applied_notes(applied: &Applied) -> String {
    let mut notes = String::new();
    if applied.root_left_writable {
        notes.push('\n');
        notes.push_str(tr(
            "THE SYSTEM PARTITION STAYS WRITABLE UNTIL THE NEXT RESTART.",
        ));
    }
    if applied.changed && !applied.persisted_for_updates {
        notes.push('\n');
        notes.push_str(tr(
            "THE CHANGE COULD NOT BE SAVED ON THE SD CARD: A LINUX UPDATE WILL UNDO IT.",
        ));
    }
    notes
}

/// A toast, or a message box when there are notes.
fn report(text: &str, applied: &Applied) {
    let notes = applied_notes(applied);
    if notes.is_empty() {
        live::toast(text);
    } else {
        live::message(&format!("{text}{notes}"));
    }
}

/// Pushes a GUI.
fn push(gui: impl GuiComponent) {
    window::push_gui(gui_component::make(gui));
}

// ---------------------------------------------------------------------------
// NETWORK SETTINGS
// ---------------------------------------------------------------------------

/// The SYSTEM SETTINGS entry: opens NETWORK SETTINGS on the live system.
pub fn open() {
    open_with(Backend::system());
}

/// Opens NETWORK SETTINGS on `backend`.
pub(crate) fn open_with(backend: Backend) {
    let ctx = Ctx::start(backend);
    push(LiveMenu::new(
        tr("NETWORK SETTINGS"),
        NetworkScreen { ctx, seen: (0, 0) },
    ));
}

/// NETWORK SETTINGS.
pub(crate) struct NetworkScreen {
    ctx: Rc<Ctx>,
    seen: (u64, u64),
}

impl Screen for NetworkScreen {
    fn poll(&mut self) -> Poll {
        let now = self.ctx.pump();
        if now == self.seen {
            return Poll::Same;
        }
        self.seen = now;
        Poll::Rebuild
    }

    fn build(&mut self, b: &mut Builder) {
        let ctx = self.ctx.clone();
        let status = ctx.net_status().unwrap_or_default();
        let wifi = ctx
            .wifi
            .as_ref()
            .map(|w| (w.state().clone(), w.received.get()));

        b.group(tr("INFORMATION"));
        let ip = match status.main_ip() {
            Some((_, ip)) => ip.to_string(),
            None if ctx.wifi.is_none() => tr("UNKNOWN").to_owned(),
            None => tr("NOT CONNECTED").to_owned(),
        };
        b.info("ip", tr("IP ADDRESS"), &ip);
        let connected = match status.main_ip() {
            Some((MainNet::Ethernet, _)) => tr("CONNECTED (ETHERNET)"),
            Some((MainNet::Wireless, _)) => tr("CONNECTED (WI-FI)"),
            None => tr("NOT CONNECTED"),
        };
        b.info("status", tr("NETWORK STATUS"), connected);
        let ethernet = status
            .interfaces
            .iter()
            .find(|i| i.kind == LinkKind::Ethernet);
        let ethernet_text = match ethernet {
            None => tr("NO ADAPTER").to_owned(),
            Some(i) if i.is_connected() => match i.speed_mbps {
                Some(speed) => locale::fmt(tr("CONNECTED ({} MB/S)"), &[&speed]),
                None => tr("CONNECTED").to_owned(),
            },
            Some(_) => tr("NOT CONNECTED").to_owned(),
        };
        b.info("ethernet", tr("ETHERNET"), &ethernet_text);
        if let Some((state, true)) = &wifi {
            let text = match connected_ssid(state) {
                Some(ssid) => match state.signal.and_then(|s| s.rssi) {
                    Some(rssi) => format!("{ssid} ({} %)", wpa::signal_quality(rssi)),
                    None => ssid,
                },
                None if state.interface.is_none() => tr("NO ADAPTER").to_owned(),
                None => connection_label(state).to_owned(),
            };
            b.info("wifi-status", tr("WI-FI"), &text);
        }

        b.group(tr("SETTINGS"));
        let hostname = ctx
            .hostname
            .borrow()
            .clone()
            .or_else(|| status.hostname.clone())
            .unwrap_or_default();
        let dirty = b.dirty();
        let c = ctx.clone();
        b.text("hostname", tr("HOSTNAME"), &hostname, move |name| {
            apply_hostname(&c, name, dirty.clone());
        });
        let open_mac_address = ctx.open_mac_address.clone();
        b.entry(
            "mac-address",
            tr("MAC ADDRESS"),
            true,
            Some(Rc::new(move || open_mac_address())),
        );
        let ethernet_iface = ethernet.map_or_else(|| "eth0".to_owned(), |i| i.name.clone());
        let c = ctx.clone();
        b.entry(
            "ethernet-settings",
            tr("ETHERNET SETTINGS"),
            true,
            Some(Rc::new(move || {
                open_ip_settings(&c, &ethernet_iface, tr("ETHERNET SETTINGS"));
            })),
        );
        let open_shares = ctx.open_shares.clone();
        b.entry(
            "network-shares",
            tr("NETWORK SHARES"),
            true,
            Some(Rc::new(move || open_shares())),
        );

        b.group(tr("WI-FI"));
        match &wifi {
            None => b.info("wifi", tr("WI-FI"), tr("UNAVAILABLE")),
            Some((_, false)) => b.info("wifi", tr("WI-FI"), tr("PLEASE WAIT...")),
            Some((state, true)) if state.interface.is_none() => {
                b.info("wifi", tr("WI-FI ADAPTER"), tr("NONE"));
            }
            Some((state, true)) => {
                let c = ctx.clone();
                let country = state.country.clone();
                b.switch(
                    "wifi-enable",
                    tr("ENABLE WI-FI"),
                    state.enabled,
                    move |on| {
                        c.send(if on {
                            WifiCommand::Enable {
                                country: country.clone(),
                            }
                        } else {
                            WifiCommand::Disable
                        });
                    },
                );
                if state.running {
                    let c = ctx.clone();
                    b.entry(
                        "wifi-networks",
                        tr("WI-FI NETWORKS"),
                        true,
                        Some(Rc::new(move || open_wifi_networks(&c))),
                    );
                    let mut values = vec![(tr("N/A").to_owned(), String::new())];
                    values.extend(countries::choices());
                    let c = ctx.clone();
                    b.options(
                        "wifi-country",
                        tr("WI-FI COUNTRY"),
                        &values,
                        state.country.as_deref().unwrap_or(""),
                        move |code| {
                            if !code.is_empty() {
                                c.send(WifiCommand::SetCountry(code.to_owned()));
                            }
                        },
                    );
                    if let Some(iface) = state.interface.clone() {
                        let c = ctx.clone();
                        b.entry(
                            "wifi-ip-settings",
                            tr("WI-FI IP SETTINGS"),
                            true,
                            Some(Rc::new(move || {
                                open_ip_settings(&c, &iface, tr("WI-FI IP SETTINGS"));
                            })),
                        );
                    }
                }
            }
        }
    }
}

/// HOSTNAME's new value: checked, then written in the background.
fn apply_hostname(ctx: &Rc<Ctx>, name: &str, dirty: Rc<Cell<bool>>) {
    let name = name.trim().to_owned();
    if netconfig::validate_hostname(&name).is_err() {
        live::message(tr(
            "INVALID HOSTNAME: 1 TO 63 LETTERS, DIGITS AND HYPHENS, STARTING WITH A LETTER",
        ));
        dirty.set(true);
        return;
    }
    let (roots, ops) = (ctx.roots.clone(), ctx.ops.clone());
    let c = ctx.clone();
    let shown = name.clone();
    push(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| netconfig::apply_hostname(&roots, &*ops, &name).map_err(|e| e.to_string()),
        Some(Box::new(move |result: Result<Applied, String>| {
            match result {
                Ok(applied) => {
                    *c.hostname.borrow_mut() = Some(shown.clone());
                    report(&locale::fmt(tr("HOSTNAME SET TO {}"), &[&shown]), &applied);
                }
                Err(e) => {
                    live::message_fmt(tr("THE HOSTNAME COULD NOT BE CHANGED:\n{}"), &e);
                }
            }
            dirty.set(true);
        })),
    ));
}

// ---------------------------------------------------------------------------
// WI-FI NETWORKS
// ---------------------------------------------------------------------------

/// Opens WI-FI NETWORKS and starts a scan.
fn open_wifi_networks(ctx: &Rc<Ctx>) {
    let Some(session) = ctx.wifi.clone() else {
        return;
    };
    session.send(WifiCommand::Scan);
    let s = session.clone();
    push(LiveMenu::with_button(
        tr("WI-FI NETWORKS"),
        WifiScreen {
            session,
            seen: u64::MAX,
        },
        tr("REFRESH"),
        Rc::new(move || s.send(WifiCommand::Scan)),
    ));
}

/// WI-FI NETWORKS.
pub(crate) struct WifiScreen {
    session: Rc<WifiSession>,
    seen: u64,
}

impl Screen for WifiScreen {
    fn poll(&mut self) -> Poll {
        self.session.take();
        let now = self.session.generation.get();
        if now == self.seen {
            return Poll::Same;
        }
        self.seen = now;
        Poll::Rebuild
    }

    fn build(&mut self, b: &mut Builder) {
        let state = self.session.state().clone();
        let session = &self.session;

        b.group(tr("CONNECTION"));
        b.info("status", tr("STATUS"), connection_label(&state));
        if let Some(ssid) = connected_ssid(&state) {
            b.info("ssid", tr("NETWORK"), &ssid);
            if let Some(signal) = signal_label(&state) {
                b.info("signal", tr("SIGNAL"), &signal);
            }
            if let Some(ip) = state.status.as_ref().and_then(|s| s.ip_address) {
                b.info("ip", tr("IP ADDRESS"), &ip.to_string());
            }
        }

        if !state.networks.is_empty() {
            b.group(tr("SAVED NETWORKS"));
        }
        for n in &state.networks {
            let value = if n.current {
                tr("CONNECTED")
            } else if n.disabled {
                tr("DISABLED")
            } else {
                ""
            };
            let (s, id, ssid, current) = (session.clone(), n.id, n.ssid_text(), n.current);
            b.named(
                &format!("saved:{}", n.id),
                &n.ssid_text(),
                value,
                Some(Rc::new(move || open_saved_network(&s, id, &ssid, current))),
            );
        }

        b.group(tr("AVAILABLE NETWORKS"));
        let visible = wpa::strongest_per_ssid(&state.scan);
        if visible.is_empty() {
            if state.scanning {
                b.entry("none", tr("SEARCHING WI-FI NETWORKS..."), false, None);
            } else {
                let s = session.clone();
                b.entry(
                    "none",
                    tr("NO WI-FI NETWORKS FOUND"),
                    false,
                    Some(Rc::new(move || s.send(WifiCommand::Scan))),
                );
            }
        }
        for r in visible {
            let value = format!("{}  {} %", security_label(r.security()), r.quality());
            let ssid = r.ssid_text();
            let s = session.clone();
            b.named(
                &format!("scan:{ssid}"),
                &ssid,
                &value,
                Some(Rc::new(move || join_network(&s, &r))),
            );
        }

        let s = session.clone();
        b.entry(
            "hidden",
            tr("ADD A HIDDEN NETWORK"),
            true,
            Some(Rc::new(move || add_hidden_network(&s))),
        );
    }
}

/// A saved network's actions: CONNECT or DISCONNECT, FORGET.
fn open_saved_network(session: &Rc<WifiSession>, id: u32, ssid: &str, current: bool) {
    let mut s = GuiSettings::new(ssid);
    let gui = GuiComponent::id(&s);
    let w = session.clone();
    if current {
        s.add_entry(
            tr("DISCONNECT"),
            false,
            Some(Rc::new(move || {
                w.send(WifiCommand::Disconnect);
                window::remove_gui(gui);
            })),
            false,
            false,
        );
    } else {
        let name = ssid.to_owned();
        s.add_entry(
            tr("CONNECT"),
            false,
            Some(Rc::new(move || {
                w.send(WifiCommand::Connect(id));
                live::toast(&locale::fmt(tr("CONNECTING TO {}..."), &[&name]));
                window::remove_gui(gui);
            })),
            false,
            false,
        );
    }
    let w = session.clone();
    let name = ssid.to_owned();
    s.add_entry(
        tr("FORGET THIS NETWORK"),
        false,
        Some(Rc::new(move || {
            let w = w.clone();
            let question = locale::fmt(tr("FORGET THE WI-FI NETWORK '{}'?"), &[&name]);
            live::confirm(&question, move || {
                w.send(WifiCommand::Forget(id));
                window::remove_gui(gui);
            });
        })),
        false,
        false,
    );
    push(s);
}

/// A network in range selected: a saved one is connected, a new one asks
/// for its key (when it has one) and is added.
fn join_network(session: &Rc<WifiSession>, result: &ScanResult) {
    let ssid = result.ssid_text();
    let saved = session
        .state()
        .networks
        .iter()
        .find(|n| n.ssid == result.ssid)
        .map(|n| n.id);
    if let Some(id) = saved {
        session.send(WifiCommand::Connect(id));
        live::toast(&locale::fmt(tr("CONNECTING TO {}..."), &[&ssid]));
        return;
    }
    let security = result.security();
    if !security.is_supported() {
        live::message(&locale::fmt(
            tr("'{}' USES {} SECURITY, WHICH IS NOT SUPPORTED."),
            &[&ssid, &security_label(security)],
        ));
        return;
    }
    if !security.needs_key() {
        session.send(WifiCommand::Add(NewNetwork::for_scan_result(
            result,
            NetworkKey::Open,
        )));
        live::toast(&locale::fmt(tr("CONNECTING TO {}..."), &[&ssid]));
        return;
    }
    let s = session.clone();
    let result = result.clone();
    live::edit_text_password(
        &locale::fmt(tr("WI-FI KEY FOR {}"), &[&ssid]),
        "",
        true,
        Rc::new(move |key: &str| match NetworkKey::parse(key) {
            Ok(key) => {
                s.send(WifiCommand::Add(NewNetwork::for_scan_result(&result, key)));
                live::toast(&locale::fmt(
                    tr("CONNECTING TO {}..."),
                    &[&result.ssid_text()],
                ));
            }
            Err(_) => {
                live::message(tr(
                    "INVALID KEY: 8 TO 63 CHARACTERS, OR 64 HEXADECIMAL DIGITS",
                ));
            }
        }),
    );
}

/// ADD A HIDDEN NETWORK: its name, then its key (none for an open one).
fn add_hidden_network(session: &Rc<WifiSession>) {
    let s = session.clone();
    live::edit_text(
        tr("NETWORK NAME (SSID)"),
        "",
        Rc::new(move |ssid: &str| {
            if ssid.is_empty() || ssid.len() > wpa::SSID_MAX {
                live::message(tr("INVALID NETWORK NAME: 1 TO 32 CHARACTERS"));
                return;
            }
            let s = s.clone();
            let ssid = ssid.to_owned();
            live::edit_text_password(
                tr("WI-FI KEY (EMPTY FOR AN OPEN NETWORK)"),
                "",
                true,
                Rc::new(move |key: &str| {
                    let key = if key.is_empty() {
                        NetworkKey::Open
                    } else {
                        match NetworkKey::parse(key) {
                            Ok(k) => k,
                            Err(_) => {
                                live::message(tr(
                                    "INVALID KEY: 8 TO 63 CHARACTERS, OR 64 HEXADECIMAL DIGITS",
                                ));
                                return;
                            }
                        }
                    };
                    s.send(WifiCommand::Add(NewNetwork {
                        ssid: ssid.as_bytes().to_vec(),
                        key,
                        hidden: true,
                        sae: false,
                    }));
                    live::toast(&locale::fmt(tr("CONNECTING TO {}..."), &[&ssid]));
                }),
            );
        }),
    );
}

// ---------------------------------------------------------------------------
// IP SETTINGS
// ---------------------------------------------------------------------------

/// The values being edited in an IP SETTINGS menu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Draft {
    pub manual: bool,
    pub address: String,
    pub gateway: String,
    pub dns: String,
}

impl Draft {
    pub(crate) fn from_settings(s: &IpSettings) -> Self {
        Self {
            manual: s.address.is_some(),
            address: s
                .address
                .map(|n| format!("{}/{}", n.addr, n.prefix))
                .unwrap_or_default(),
            gateway: s.gateway.map(|g| g.to_string()).unwrap_or_default(),
            dns: s
                .dns
                .iter()
                .map(Ipv4Addr::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    /// The settings to write, or the message of the first invalid value.
    pub(crate) fn settings(&self) -> Result<IpSettings, String> {
        let mut s = IpSettings::default();
        if self.manual {
            s.address = Some(parse_net(&self.address).ok_or(tr("INVALID IP ADDRESS"))?);
            let gw = self.gateway.trim();
            if !gw.is_empty() {
                s.gateway = Some(gw.parse().map_err(|_| tr("INVALID GATEWAY"))?);
            }
        }
        for d in self.dns.split([' ', ',', ';']).filter(|d| !d.is_empty()) {
            s.dns.push(d.parse().map_err(|_| tr("INVALID DNS SERVER"))?);
        }
        s.validate().map_err(|e| {
            locale::fmt(
                tr("INVALID SETTINGS: {}"),
                &[&crate::core::utils::string_util::to_upper(&e.to_string())],
            )
        })?;
        Ok(s)
    }
}

/// `a.b.c.d/len`, or `a.b.c.d` (a /24).
fn parse_net(text: &str) -> Option<Ipv4Net> {
    let text = text.trim();
    let (addr, prefix) = match text.split_once('/') {
        Some((a, p)) => (a, p.parse().ok().filter(|&p: &u8| p <= 32)?),
        None => (text, 24),
    };
    Some(Ipv4Net {
        addr: addr.parse().ok()?,
        prefix,
    })
}

/// Reads `iface`'s settings in the background, then opens its menu.
fn open_ip_settings(ctx: &Rc<Ctx>, iface: &str, title: &str) {
    let roots = ctx.roots.clone();
    let name = iface.to_owned();
    let (c, iface, title) = (ctx.clone(), iface.to_owned(), title.to_owned());
    push(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| netconfig::read_ip_settings(&roots, &name),
        Some(Box::new(move |settings: IpSettings| {
            push(LiveMenu::new(
                &title,
                IpScreen {
                    ctx: c,
                    iface,
                    draft: Rc::new(RefCell::new(Draft::from_settings(&settings))),
                },
            ));
        })),
    ));
}

/// ETHERNET SETTINGS / WI-FI IP SETTINGS.
pub(crate) struct IpScreen {
    ctx: Rc<Ctx>,
    iface: String,
    draft: Rc<RefCell<Draft>>,
}

impl IpScreen {
    #[cfg(test)]
    pub(crate) fn draft(&self) -> Draft {
        self.draft.borrow().clone()
    }
}

impl Screen for IpScreen {
    fn poll(&mut self) -> Poll {
        Poll::Same
    }

    fn build(&mut self, b: &mut Builder) {
        let draft = self.draft.borrow().clone();
        let values = [
            (tr("AUTOMATIC (DHCP)").to_owned(), "dhcp".to_owned()),
            (tr("MANUAL").to_owned(), "static".to_owned()),
        ];
        let (d, dirty) = (self.draft.clone(), b.dirty());
        b.options(
            "mode",
            tr("IP CONFIGURATION"),
            &values,
            if draft.manual { "static" } else { "dhcp" },
            move |v| {
                d.borrow_mut().manual = v == "static";
                dirty.set(true);
            },
        );
        if draft.manual {
            let d = self.draft.clone();
            b.text("address", tr("IP ADDRESS"), &draft.address, move |v| {
                v.trim().clone_into(&mut d.borrow_mut().address);
            });
            let d = self.draft.clone();
            b.text("gateway", tr("GATEWAY"), &draft.gateway, move |v| {
                v.trim().clone_into(&mut d.borrow_mut().gateway);
            });
        }
        let d = self.draft.clone();
        b.text("dns", tr("DNS SERVERS"), &draft.dns, move |v| {
            v.trim().clone_into(&mut d.borrow_mut().dns);
        });
        let (c, iface, d, dirty) = (
            self.ctx.clone(),
            self.iface.clone(),
            self.draft.clone(),
            b.dirty(),
        );
        b.entry(
            "apply",
            tr("APPLY"),
            false,
            Some(Rc::new(move || {
                apply_ip(&c, &iface, &d, dirty.clone());
            })),
        );
    }
}

/// APPLY: writes the settings in the background, then asks whether to
/// keep them.
fn apply_ip(ctx: &Rc<Ctx>, iface: &str, draft: &Rc<RefCell<Draft>>, dirty: Rc<Cell<bool>>) {
    let settings = match draft.borrow().settings() {
        Ok(s) => s,
        Err(e) => {
            live::message(&e);
            return;
        }
    };
    let (roots, ops, name) = (ctx.roots.clone(), ctx.ops.clone(), iface.to_owned());
    let (c, iface, draft) = (ctx.clone(), iface.to_owned(), draft.clone());
    push(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| {
            netconfig::apply_ip_settings(&roots, &*ops, &name, &settings).map_err(|e| e.to_string())
        },
        Some(Box::new(
            move |result: Result<IpApplied, String>| match result {
                Err(e) => {
                    live::message_fmt(tr("THE NETWORK SETTINGS COULD NOT BE APPLIED:\n{}"), &e);
                }
                Ok(r) if !r.applied.changed => live::toast(tr("NETWORK SETTINGS UNCHANGED")),
                Ok(r) => {
                    let notes = applied_notes(&r.applied);
                    let previous = r.previous;
                    live::ask(
                        &format!(
                            "{}{notes}",
                            tr("THE NEW NETWORK SETTINGS ARE APPLIED. KEEP THEM?")
                        ),
                        tr("KEEP"),
                        || {},
                        tr("REVERT"),
                        move || revert_ip(&c, &iface, &previous, &draft, dirty.clone()),
                    );
                }
            },
        )),
    ));
}

/// REVERT: puts the previous `dhcpcd.conf` back.
fn revert_ip(
    ctx: &Rc<Ctx>,
    iface: &str,
    previous: &str,
    draft: &Rc<RefCell<Draft>>,
    dirty: Rc<Cell<bool>>,
) {
    let (roots, ops, text) = (ctx.roots.clone(), ctx.ops.clone(), previous.to_owned());
    let old = DhcpcdConf::parse(previous).ip_settings(iface);
    let draft = draft.clone();
    push(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| netconfig::restore_dhcpcd_conf(&roots, &*ops, &text).map_err(|e| e.to_string()),
        Some(Box::new(move |result: Result<Applied, String>| {
            match result {
                Ok(applied) => {
                    *draft.borrow_mut() = Draft::from_settings(&old);
                    report(tr("PREVIOUS NETWORK SETTINGS RESTORED"), &applied);
                }
                Err(e) => live::message_fmt(
                    tr("THE PREVIOUS NETWORK SETTINGS COULD NOT BE RESTORED:\n{}"),
                    &e,
                ),
            }
            dirty.set(true);
        })),
    ));
}

#[cfg(test)]
pub(crate) mod tests;
