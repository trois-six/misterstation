//! SYSTEM SETTINGS > BLUETOOTH (not part of ES): Batocera's Bluetooth
//! entries of CONTROLLER & BLUETOOTH SETTINGS (`ThreadedBluetooth`,
//! `GuiBluetoothPair`, `GuiBluetoothDevices`, `GuiBluetoothDeviceOptions`)
//! re-implemented on BlueZ's D-Bus API (`app::mister::system::bluetooth`),
//! with ES's menu look.
//!
//! * BLUETOOTH: adapter power, automatic pairing of pads (as Main_MiSTer's
//!   `btpair`, with `bt_reset_before_pair`), a device search whose results
//!   appear as BlueZ reports them, the paired devices (connection, battery)
//!   and FORGET ALL DEVICES; RESET THE BLUETOOTH ADAPTER, or of the USB
//!   dongle when no adapter came up; in EXPERT, the pairing agent's IO
//!   capability (`MiSTerBluetoothAgent` in `es_settings.cfg`).
//!   A device being paired shows PAIRING...: A on its row cancels it.
//! * DEVICE OPTIONS: status, battery, trusted, connect / disconnect (or
//!   CANCEL PAIRING while it pairs), forget.
//! * Pairing agent: BlueZ's questions (confirm a passkey, accept a pairing
//!   or a service, type a PIN or passkey, show one to type on a keyboard)
//!   are message boxes or the on-screen keyboard, shown over whatever
//!   screen is open and closed when BlueZ cancels them.
//!
//! The worker starts when BLUETOOTH opens and stops when it closes (the
//! search stops, waiting agent questions are answered "canceled"). Results
//! (paired, connected, failures) are toasts.

use std::cell::{Cell, Ref, RefCell};
use std::rc::{Rc, Weak};

use super::live::{self, Builder, LiveMenu, Poll, PumpKey, Pumped, Screen};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::mister::system::Roots;
use crate::app::mister::system::bluetooth::{
    self, Action, AgentAnswer, AgentRequest, AgentRequestKind, Bluetooth, BtState, Capability,
    Command, Device, Notice, Operation, Options, Service,
};
use crate::app::mister::system::worker::Waker;
use crate::core::gui_component::{self, ComponentId, GuiComponent};
use crate::core::locale::{self, n_, tr};
use crate::core::settings;
use crate::core::window;

/// The `es_settings.cfg` key of the pairing agent's IO capability
/// (BlueZ's name; not saved at its default, `DisplayYesNo`).
pub const AGENT_SETTING: &str = "MiSTerBluetoothAgent";

/// The agent's IO capability the user chose.
pub fn agent_capability() -> Capability {
    let default = Capability::default().as_str();
    Capability::parse(&settings::get_string_or(AGENT_SETTING, default)).unwrap_or_default()
}

/// The choices of PAIRING AGENT, in [`Capability::ALL`]'s order.
const CAPABILITY_LABELS: [&str; 5] = [
    n_("DISPLAY AND YES/NO (DEFAULT)"),
    n_("NO INPUT, NO OUTPUT (JUST WORKS)"),
    n_("KEYBOARD AND DISPLAY"),
    n_("DISPLAY ONLY"),
    n_("KEYBOARD ONLY"),
];

// ---------------------------------------------------------------------------
// Backend
// ---------------------------------------------------------------------------

/// The Bluetooth worker as the menus use it ([`Bluetooth`]; a fake in
/// tests).
pub(crate) trait BtLink {
    fn send(&self, cmd: Command);
    fn take(&self) -> Option<BtState>;
}

impl BtLink for Bluetooth {
    fn send(&self, cmd: Command) {
        Bluetooth::send(self, cmd);
    }
    fn take(&self) -> Option<BtState> {
        Bluetooth::take(self)
    }
}

/// Starts the worker.
pub(crate) type StartBt = Box<dyn Fn(Waker) -> Option<Box<dyn BtLink>>>;

/// What the Bluetooth menus use.
pub(crate) struct Backend {
    /// Where `/sys` is (USB adapter reset).
    pub roots: Roots,
    pub start: StartBt,
}

/// `bt_reset_before_pair` of the INI Main reads ([`Options::reset_before_pair`]:
/// called on the Bluetooth worker, as it reads the SD card).
fn system_reset_before_pair() -> bool {
    super::controllers::main_ini(&Roots::system())
        .and_then(|c| c.uint("bt_reset_before_pair"))
        .is_some_and(|v| v != 0)
}

impl Backend {
    /// The live system. The agent asks the user (`auto_accept` off).
    pub(crate) fn system() -> Self {
        Self {
            roots: Roots::system(),
            start: Box::new(|waker| {
                let options = Options {
                    auto_accept: false,
                    capability: agent_capability(),
                    reset_before_pair: system_reset_before_pair,
                    ..Options::default()
                };
                match Bluetooth::start(options, Some(waker)) {
                    Ok(bt) => Some(Box::new(bt) as Box<dyn BtLink>),
                    Err(e) => {
                        log::error!("MiSTer: cannot start the Bluetooth worker: {e}");
                        None
                    }
                }
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

/// The worker of an open BLUETOOTH menu and its latest state.
pub(crate) struct BtSession {
    me: Weak<BtSession>,
    link: Option<Box<dyn BtLink>>,
    state: RefCell<BtState>,
    /// A first state arrived.
    received: Cell<bool>,
    generation: Cell<u64>,
    last_notice: Cell<u64>,
    /// The agent request shown, and its dialog.
    agent: Cell<Option<(u32, Option<ComponentId>)>>,
    key: PumpKey,
}

impl BtSession {
    fn start(backend: &Backend) -> Rc<Self> {
        let key = PumpKey::new();
        let link = (backend.start)(key.waker());
        let session = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            link,
            state: RefCell::new(BtState::default()),
            received: Cell::new(false),
            generation: Cell::new(0),
            last_notice: Cell::new(0),
            agent: Cell::new(None),
            key,
        });
        let weak: Weak<dyn Pumped> = Rc::downgrade(&session) as _;
        session.key.register(weak);
        session
    }

    /// Queues a command.
    pub(crate) fn send(&self, cmd: Command) {
        if let Some(link) = &self.link {
            link.send(cmd);
        }
    }

    /// The latest state.
    pub(crate) fn state(&self) -> Ref<'_, BtState> {
        self.state.borrow()
    }

    /// Takes a new state: notices become toasts, agent requests dialogs.
    fn take(&self) {
        let Some(state) = self.link.as_ref().and_then(|l| l.take()) else {
            return;
        };
        let old = self.state.replace(state);
        let state = self.state.borrow().clone();
        let last = self.last_notice.get();
        for n in state.notices.iter().filter(|n| n.id > last) {
            if let Some(text) = notice_text(n, &state, &old) {
                live::toast(&text);
            }
            self.last_notice.set(self.last_notice.get().max(n.id));
        }
        self.received.set(true);
        self.generation.set(self.generation.get() + 1);
        self.update_agent(&state);
    }

    /// Shows a new agent request; closes the dialog of one that is gone.
    fn update_agent(&self, state: &BtState) {
        let shown = self.agent.get();
        let current = state.agent.as_ref();
        if let (Some((id, _)), Some(req)) = (shown, current)
            && id == req.id
        {
            return;
        }
        if let Some((_, Some(gui))) = shown {
            live::close_gui(gui);
        }
        self.agent.set(None);
        if let Some(req) = current {
            let gui = self.prompt(req, state);
            self.agent.set(Some((req.id, gui)));
        }
    }

    /// The dialog of an agent request.
    fn prompt(&self, req: &AgentRequest, state: &BtState) -> Option<ComponentId> {
        let device = state
            .device(&req.device)
            .map_or_else(|| address_of(&req.device), |d| d.label().to_owned());
        let id = req.id;
        let answer = {
            let me = self.me.clone();
            move |answer: AgentAnswer| {
                if let Some(s) = me.upgrade() {
                    s.send(Command::Answer { id, answer });
                }
            }
        };
        let accept = {
            let answer = answer.clone();
            move || answer(AgentAnswer::Accept)
        };
        let reject = {
            let answer = answer.clone();
            move || answer(AgentAnswer::Reject)
        };
        match &req.kind {
            AgentRequestKind::Confirmation(passkey) => Some(live::ask(
                &locale::fmt(
                    tr("PAIR WITH '{}'?\nCHECK THAT IT SHOWS {}."),
                    &[&device, &format!("{passkey:06}")],
                ),
                tr("YES"),
                accept,
                tr("NO"),
                reject,
            )),
            AgentRequestKind::Authorization => Some(live::ask(
                &locale::fmt(tr("ACCEPT THE PAIRING OF '{}'?"), &[&device]),
                tr("YES"),
                accept,
                tr("NO"),
                reject,
            )),
            AgentRequestKind::AuthorizeService(uuid) => Some(live::ask(
                &locale::fmt(tr("ALLOW '{}' TO USE THE SERVICE {}?"), &[&device, uuid]),
                tr("YES"),
                accept,
                tr("NO"),
                reject,
            )),
            AgentRequestKind::PinCode => live::edit_text(
                &locale::fmt(tr("PIN CODE FOR {}"), &[&device]),
                bluetooth::DEFAULT_PIN,
                Rc::new(move |pin: &str| {
                    if (1..=16).contains(&pin.len()) && pin.bytes().all(|b| (32..127).contains(&b))
                    {
                        answer(AgentAnswer::PinCode(pin.to_owned()));
                    } else {
                        live::message(tr("INVALID PIN CODE: 1 TO 16 CHARACTERS"));
                        answer(AgentAnswer::Reject);
                    }
                }),
            ),
            AgentRequestKind::Passkey => live::edit_text(
                &locale::fmt(tr("PASSKEY FOR {}"), &[&device]),
                "",
                Rc::new(move |text: &str| match text.trim().parse::<u32>() {
                    Ok(passkey) if passkey <= 999_999 => answer(AgentAnswer::Passkey(passkey)),
                    _ => {
                        live::message(tr("INVALID PASSKEY: 6 DIGITS"));
                        answer(AgentAnswer::Reject);
                    }
                }),
            ),
            AgentRequestKind::DisplayPinCode(pin) => Some(live::message_id(&locale::fmt(
                tr("TYPE {} ON '{}', THEN PRESS ENTER."),
                &[pin, &device],
            ))),
            AgentRequestKind::DisplayPasskey { passkey, .. } => {
                Some(live::message_id(&locale::fmt(
                    tr("TYPE {} ON '{}', THEN PRESS ENTER."),
                    &[&format!("{passkey:06}"), &device],
                )))
            }
        }
    }
}

impl Pumped for BtSession {
    fn pump(&self) {
        self.take();
    }
}

impl Drop for BtSession {
    fn drop(&mut self) {
        // the worker answers waiting requests "canceled": close their dialog
        if let Some((_, Some(gui))) = self.agent.get() {
            live::close_gui(gui);
        }
    }
}

// ---------------------------------------------------------------------------
// Texts
// ---------------------------------------------------------------------------

/// `XX:XX:XX:XX:XX:XX` from a device path (`.../dev_XX_XX_XX_XX_XX_XX`).
fn address_of(path: &str) -> String {
    path.rsplit('/')
        .next()
        .and_then(|p| p.strip_prefix("dev_"))
        .map_or_else(|| path.to_owned(), |a| a.replace('_', ":"))
}

/// The name of a notice's device, from the new or the previous state.
fn device_name(path: Option<&str>, state: &BtState, old: &BtState) -> String {
    let Some(path) = path else {
        return String::new();
    };
    state
        .device(path)
        .or_else(|| old.device(path))
        .map_or_else(|| address_of(path), |d| d.label().to_owned())
}

/// The toast of a notice (`None`: nothing to say).
pub(crate) fn notice_text(n: &Notice, state: &BtState, old: &BtState) -> Option<String> {
    let dev = device_name(n.device.as_deref(), state, old);
    let dev: &dyn std::fmt::Display = &dev;
    Some(match (n.action, &n.error) {
        (Action::Pair, None) => locale::fmt(tr("PAIRED WITH {}"), &[dev]),
        (Action::Pair, Some(e)) if e.ends_with("Canceled") => {
            locale::fmt(tr("PAIRING WITH {} CANCELED"), &[dev])
        }
        (Action::Pair, Some(e)) => locale::fmt(tr("PAIRING WITH {} FAILED ({})"), &[dev, e]),
        (Action::Trust, None) => return None,
        (Action::Trust, Some(e)) => locale::fmt(tr("COULD NOT TRUST {} ({})"), &[dev, e]),
        (Action::Connect, None) => locale::fmt(tr("CONNECTED TO {}"), &[dev]),
        (Action::Connect, Some(e)) => locale::fmt(tr("CONNECTION TO {} FAILED ({})"), &[dev, e]),
        (Action::Disconnect, None) => locale::fmt(tr("{} DISCONNECTED"), &[dev]),
        (Action::Disconnect, Some(e)) => locale::fmt(tr("COULD NOT DISCONNECT {} ({})"), &[dev, e]),
        (Action::Remove, None) => locale::fmt(tr("{} FORGOTTEN"), &[dev]),
        (Action::Remove, Some(e)) => locale::fmt(tr("COULD NOT FORGET {} ({})"), &[dev, e]),
        (Action::Power, None) | (Action::Discovery, None) => return None,
        (Action::Power, Some(e)) => locale::fmt(tr("BLUETOOTH POWER FAILED ({})"), &[e]),
        (Action::Discovery, Some(e)) => locale::fmt(tr("BLUETOOTH SEARCH FAILED ({})"), &[e]),
        (Action::Reset, None) => tr("BLUETOOTH ADAPTER RESET").to_owned(),
        (Action::Reset, Some(e)) => locale::fmt(tr("BLUETOOTH ADAPTER RESET FAILED ({})"), &[e]),
    })
}

/// What is being done with a device.
fn operation_label(op: Operation) -> &'static str {
    match op {
        Operation::Pairing | Operation::Rediscovering => tr("PAIRING..."),
        Operation::Trusting => tr("TRUSTING..."),
        Operation::Connecting => tr("CONNECTING..."),
        Operation::Disconnecting => tr("DISCONNECTING..."),
        Operation::Removing => tr("FORGETTING..."),
    }
}

/// The kind of device, from its icon.
fn kind_label(d: &Device) -> &'static str {
    match d.icon.as_deref().unwrap_or("") {
        "input-gaming" => tr("GAMEPAD"),
        "input-keyboard" => tr("KEYBOARD"),
        "input-mouse" => tr("MOUSE"),
        "input-tablet" => tr("TABLET"),
        i if i.starts_with("audio") => tr("AUDIO"),
        "phone" => tr("PHONE"),
        "computer" => tr("COMPUTER"),
        _ => "",
    }
}

/// The status of a device: what is being done, else connection and
/// battery.
pub(crate) fn device_status(d: &Device) -> String {
    if let Some(op) = d.busy {
        return operation_label(op).to_owned();
    }
    match (d.connected, d.battery) {
        (true, Some(b)) => locale::fmt(tr("CONNECTED  {} %"), &[&b]),
        (true, None) => tr("CONNECTED").to_owned(),
        (false, _) if d.paired => tr("NOT CONNECTED").to_owned(),
        (false, _) => kind_label(d).to_owned(),
    }
}

/// Whether `d` is being paired (a pairing CANCEL PAIRING can stop).
fn is_pairing(d: &Device) -> bool {
    matches!(d.busy, Some(Operation::Pairing | Operation::Rediscovering))
}

/// Pushes a GUI.
fn push(gui: impl GuiComponent) {
    window::push_gui(gui_component::make(gui));
}

// ---------------------------------------------------------------------------
// BLUETOOTH
// ---------------------------------------------------------------------------

/// The SYSTEM SETTINGS entry: opens BLUETOOTH on the live system.
pub fn open() {
    open_with(Backend::system());
}

/// Opens BLUETOOTH on `backend`.
pub(crate) fn open_with(backend: Backend) {
    let session = BtSession::start(&backend);
    let s = session.clone();
    push(LiveMenu::with_button(
        tr("BLUETOOTH"),
        BluetoothScreen {
            session,
            backend: Rc::new(backend),
            seen: u64::MAX,
        },
        tr("REFRESH"),
        Rc::new(move || s.send(Command::Refresh)),
    ));
}

/// BLUETOOTH.
pub(crate) struct BluetoothScreen {
    session: Rc<BtSession>,
    backend: Rc<Backend>,
    seen: u64,
}

impl BluetoothScreen {
    #[cfg(test)]
    pub(crate) fn session(&self) -> &Rc<BtSession> {
        &self.session
    }
}

impl Screen for BluetoothScreen {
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

        if self.session.link.is_none() {
            b.info("status", tr("STATUS"), tr("UNAVAILABLE"));
            return;
        }
        match &state.service {
            _ if !session.received.get() => {
                b.info("status", tr("STATUS"), tr("PLEASE WAIT..."));
                return;
            }
            Service::Connecting => {
                b.info("status", tr("STATUS"), tr("PLEASE WAIT..."));
                return;
            }
            Service::NotRunning => {
                b.info("status", tr("STATUS"), tr("SERVICE NOT RUNNING"));
                return;
            }
            Service::Failed(e) => {
                log::warn!("MiSTer: Bluetooth unavailable: {e}");
                b.info("status", tr("STATUS"), tr("UNAVAILABLE"));
                return;
            }
            Service::Running => {}
        }

        let Some(adapter) = state.adapter().cloned() else {
            b.info("adapter", tr("BLUETOOTH ADAPTER"), tr("NONE"));
            let roots = self.backend.roots.clone();
            b.entry(
                "usb-reset",
                tr("RESET THE USB BLUETOOTH ADAPTER"),
                false,
                Some(Rc::new(move || reset_usb_adapter(&roots))),
            );
            return;
        };

        b.group(tr("SETTINGS"));
        let s = session.clone();
        b.switch(
            "power",
            tr("ENABLE BLUETOOTH"),
            adapter.powered,
            move |on| {
                s.send(Command::SetPowered(on));
            },
        );
        if adapter.powered {
            let s = session.clone();
            b.switch(
                "auto-pair",
                tr("PAIR BLUETOOTH PADS AUTOMATICALLY"),
                state.auto_pair,
                move |on| {
                    if on {
                        // the worker reads the INI (wave 6, I: not on the
                        // GUI thread)
                        s.send(Command::ResetBeforePair);
                        live::toast(tr("PUT YOUR PAD IN PAIRING MODE"));
                    }
                    s.send(Command::AutoPair {
                        on,
                        any_device: false,
                    });
                },
            );
            let s = session.clone();
            b.switch(
                "scan",
                tr("SEARCH FOR DEVICES"),
                state.scanning,
                move |on| {
                    s.send(if on {
                        Command::StartDiscovery
                    } else {
                        Command::StopDiscovery
                    });
                },
            );
        }

        b.group(tr("PAIRED DEVICES"));
        let mut paired: Vec<&Device> = state.paired().collect();
        paired.sort_by_key(|d| d.label().to_lowercase());
        if paired.is_empty() {
            b.entry("no-paired", tr("NO PAIRED DEVICES"), false, None);
        }
        for d in &paired {
            let (s, path) = (session.clone(), d.path.clone());
            b.named(
                &d.path,
                d.label(),
                &device_status(d),
                Some(Rc::new(move || open_device(&s, &path))),
            );
        }

        if adapter.powered && state.scanning {
            b.group(tr("DEVICES IN RANGE"));
            let mut found: Vec<&Device> = state
                .devices
                .iter()
                .filter(|d| !d.paired && (d.name.is_some() || d.alias.is_some()))
                .collect();
            found.sort_by_key(|d| std::cmp::Reverse(d.rssi.unwrap_or(i16::MIN)));
            if found.is_empty() {
                b.entry("searching", tr("SEARCHING..."), false, None);
            }
            for d in found {
                let (s, path, name) = (session.clone(), d.path.clone(), d.label().to_owned());
                let pairing = is_pairing(d);
                b.named(
                    &d.path,
                    d.label(),
                    &device_status(d),
                    Some(Rc::new(move || {
                        if pairing {
                            s.send(Command::CancelPairing(path.clone()));
                        } else {
                            s.send(Command::Pair(path.clone()));
                            live::toast(&locale::fmt(tr("PAIRING WITH {}..."), &[&name]));
                        }
                    })),
                );
            }
        }

        b.group(tr("TOOLS"));
        if state.devices.iter().any(|d| d.paired || d.trusted) {
            let s = session.clone();
            b.entry(
                "forget-all",
                tr("FORGET ALL DEVICES"),
                false,
                Some(Rc::new(move || {
                    let s = s.clone();
                    live::confirm(tr("FORGET EVERY PAIRED BLUETOOTH DEVICE?"), move || {
                        s.send(Command::RemoveAll);
                    });
                })),
            );
        }
        let s = session.clone();
        b.entry(
            "reset",
            tr("RESET THE BLUETOOTH ADAPTER"),
            false,
            Some(Rc::new(move || s.send(Command::ResetController))),
        );

        b.group(tr("EXPERT"));
        let values: Vec<(String, String)> = Capability::ALL
            .iter()
            .zip(CAPABILITY_LABELS)
            .map(|(c, label)| (tr(label).to_owned(), c.as_str().to_owned()))
            .collect();
        let s = session.clone();
        b.options(
            "agent",
            tr("PAIRING AGENT"),
            &values,
            agent_capability().as_str(),
            move |name| {
                let Some(capability) = Capability::parse(name) else {
                    return;
                };
                let default = Capability::default().as_str();
                settings::set_string_unless_default(AGENT_SETTING, name, default);
                settings::save_file();
                s.send(Command::SetCapability(capability));
            },
        );
    }
}

/// Re-authorizes the USB dongle in the background (MiSTer's `hcireset`).
fn reset_usb_adapter(roots: &Roots) {
    let roots = roots.clone();
    push(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| bluetooth::reset_usb_adapter(&roots, "hci0").map_err(|e| e.to_string()),
        Some(Box::new(|result: Result<usize, String>| match result {
            Ok(0) => live::message(tr("NO USB BLUETOOTH ADAPTER FOUND")),
            Ok(_) => live::toast(tr("USB BLUETOOTH ADAPTER RESET")),
            Err(e) => live::message_fmt(tr("THE ADAPTER COULD NOT BE RESET:\n{}"), &e),
        })),
    ));
}

// ---------------------------------------------------------------------------
// DEVICE OPTIONS
// ---------------------------------------------------------------------------

/// Opens DEVICE OPTIONS for the device at `path`.
fn open_device(session: &Rc<BtSession>, path: &str) {
    push(LiveMenu::new(
        tr("DEVICE OPTIONS"),
        DeviceScreen {
            session: session.clone(),
            path: path.to_owned(),
            seen: u64::MAX,
        },
    ));
}

/// DEVICE OPTIONS.
pub(crate) struct DeviceScreen {
    session: Rc<BtSession>,
    path: String,
    seen: u64,
}

impl Screen for DeviceScreen {
    fn poll(&mut self) -> Poll {
        self.session.take();
        if self.session.state().device(&self.path).is_none() {
            return Poll::Close;
        }
        let now = self.session.generation.get();
        if now == self.seen {
            return Poll::Same;
        }
        self.seen = now;
        Poll::Rebuild
    }

    fn build(&mut self, b: &mut Builder) {
        let Some(d) = self.session.state().device(&self.path).cloned() else {
            return;
        };
        b.settings().set_subtitle(d.label());
        b.info("address", tr("ADDRESS"), &d.address);
        b.info("status", tr("STATUS"), &device_status(&d));
        if let Some(battery) = d.battery {
            b.info("battery", tr("BATTERY"), &format!("{battery} %"));
        }
        let (s, path) = (self.session.clone(), d.path.clone());
        if d.paired {
            b.switch("trusted", tr("TRUSTED"), d.trusted, move |on| {
                s.send(Command::SetTrusted(path.clone(), on));
            });
        }
        let (s, path) = (self.session.clone(), d.path.clone());
        if is_pairing(&d) {
            b.entry(
                "connection",
                tr("CANCEL PAIRING"),
                false,
                Some(Rc::new(move || {
                    s.send(Command::CancelPairing(path.clone()));
                })),
            );
        } else if d.connected {
            b.entry(
                "connection",
                tr("DISCONNECT"),
                false,
                Some(Rc::new(move || s.send(Command::Disconnect(path.clone())))),
            );
        } else {
            let paired = d.paired;
            b.entry(
                "connection",
                tr("CONNECT"),
                false,
                Some(Rc::new(move || {
                    s.send(if paired {
                        Command::Connect(path.clone())
                    } else {
                        Command::Pair(path.clone())
                    });
                })),
            );
        }
        if d.paired {
            let (s, path, name) = (self.session.clone(), d.path.clone(), d.label().to_owned());
            b.entry(
                "forget",
                tr("FORGET THIS DEVICE"),
                false,
                Some(Rc::new(move || {
                    let (s, path) = (s.clone(), path.clone());
                    live::confirm(&locale::fmt(tr("FORGET '{}'?"), &[&name]), move || {
                        s.send(Command::Remove(path.clone()));
                    });
                })),
            );
        }
    }
}

#[cfg(test)]
mod tests;
