//! Bluetooth on MiSTer Linux through BlueZ (not part of ES): what the
//! "CONTROLLER & BLUETOOTH SETTINGS" menus call (study
//! `docs/research/mister-system.md`, "Bluetooth").
//!
//! MiSTer runs bluetoothd 5.61 (`-n -E -C`, `Name = MiSTer`,
//! `JustWorksRepairing = always`, `AutoEnable = true`) with its pairings in
//! `/media/fat/linux/bluetooth`, an ext4 image mounted on
//! `/var/lib/bluetooth`. Main_MiSTer pairs with `btpair`/`btctl`, a Python
//! D-Bus client; this module does the same natively over [`dbus`]:
//!
//! * [`Bluetooth::start`]: what a Bluetooth menu opens when it is pushed. A
//!   [`Worker`] connects to the system bus, subscribes to BlueZ's signals
//!   (`InterfacesAdded`, `InterfacesRemoved`, `PropertiesChanged`, and the
//!   bus's `NameOwnerChanged` for `org.bluez`), registers the pairing agent
//!   ([`AGENT_PATH`], [`Capability`]), loads `GetManagedObjects`, then
//!   sleeps in `poll(2)` and posts a new [`BtState`] after each change.
//! * [`Bluetooth::send`]: the menu's [`Command`]s (power, discovery,
//!   automatic pairing as `btctl pair` does it, pair/trust/connect,
//!   disconnect, forget one or all, answers to the agent). They never
//!   block the GUI: the worker sends the calls and handles the replies as
//!   they come, with a deadline per call ([`PAIR_TIMEOUT`] for `Pair`).
//! * Dropping the [`Bluetooth`] (menu popped) stops the discovery it
//!   started, unregisters the agent and closes the socket (bluetoothd also
//!   cleans up after a client that disconnects).
//!
//! Batteries: `org.bluez.Battery1.Percentage` when BlueZ exposes it (BLE
//! battery service), else the kernel's HID power supply
//! (`/sys/class/power_supply/*<address>*/capacity`,
//! `CONFIG_HID_BATTERY_STRENGTH` and the Sony, PlayStation, Nintendo
//! drivers), read when a state is posted.
//!
//! Also here: [`reset_controller`] (Main's `bt_reset_before_pair`,
//! `hciconfig hci0 reset`) and [`reset_usb_adapter`] (the `hcireset` of
//! MiSTer's `bluetoothd` wrapper, for a stuck dongle).
//!
//! Cost: nothing until a Bluetooth menu starts it. While open: one thread
//! (64 KiB stack), one Unix socket, one `eventfd` for commands, the device
//! model (at most [`MAX_DEVICES`] devices, a few hundred bytes each), no
//! timer except the deadline of a call in flight. Discovery uses the radio;
//! the CPU only handles signals, and RSSI-only updates are not posted.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::Roots;
use super::dbus::{self, Connection, Message, MessageType, Value};
use super::worker::{Ready, Source, Waker, Worker, WorkerContext};
use crate::core::sys::EventFd;

/// BlueZ's bus name and interfaces.
pub const BLUEZ: &str = "org.bluez";
pub const ADAPTER: &str = "org.bluez.Adapter1";
pub const DEVICE: &str = "org.bluez.Device1";
pub const BATTERY: &str = "org.bluez.Battery1";
pub const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
pub const AGENT: &str = "org.bluez.Agent1";
/// BlueZ's root object (`AgentManager1`).
const BLUEZ_ROOT: &str = "/org/bluez";
/// Our agent object (`btctl` uses `/test/agent`).
pub const AGENT_PATH: &str = "/misterstation/agent";

/// `Pair()` timeout (`btctl`: `timeout=60000`, then `CancelPairing`).
pub const PAIR_TIMEOUT: Duration = Duration::from_secs(60);
/// Timeout of the other calls (libdbus's default, as `btctl`).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(25);
/// The PIN `btctl`'s agent answers to legacy devices.
pub const DEFAULT_PIN: &str = "0000";
/// Most devices kept; newly discovered unpaired devices past it are
/// ignored (a crowded place during discovery).
pub const MAX_DEVICES: usize = 256;
/// Notices kept in [`BtState::notices`].
pub const MAX_NOTICES: usize = 16;

/// The signals the client subscribes to, all from BlueZ's owner except
/// the bus's own `NameOwnerChanged` (bluetoothd restarting, e.g. Main's
/// `bluetoothd renew`).
const MATCH_RULES: [&str; 4] = [
    "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.ObjectManager',member='InterfacesAdded'",
    "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.ObjectManager',member='InterfacesRemoved'",
    "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path_namespace='/org/bluez'",
    "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.bluez'",
];

/// BlueZ error names.
const ERROR_REJECTED: &str = "org.bluez.Error.Rejected";
const ERROR_CANCELED: &str = "org.bluez.Error.Canceled";
const ERROR_IN_PROGRESS: &str = "org.bluez.Error.InProgress";
const ERROR_ALREADY_EXISTS: &str = "org.bluez.Error.AlreadyExists";
const ERROR_ALREADY_CONNECTED: &str = "org.bluez.Error.AlreadyConnected";

const AGENT_INTROSPECTION: &str = concat!(
    "<!DOCTYPE node PUBLIC \"-//freedesktop//DTD D-BUS Object Introspection 1.0//EN\" ",
    "\"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd\">\n",
    "<node><interface name=\"org.bluez.Agent1\">",
    "<method name=\"Release\"/>",
    "<method name=\"RequestPinCode\"><arg type=\"o\" direction=\"in\"/><arg type=\"s\" direction=\"out\"/></method>",
    "<method name=\"DisplayPinCode\"><arg type=\"o\" direction=\"in\"/><arg type=\"s\" direction=\"in\"/></method>",
    "<method name=\"RequestPasskey\"><arg type=\"o\" direction=\"in\"/><arg type=\"u\" direction=\"out\"/></method>",
    "<method name=\"DisplayPasskey\"><arg type=\"o\" direction=\"in\"/><arg type=\"u\" direction=\"in\"/><arg type=\"q\" direction=\"in\"/></method>",
    "<method name=\"RequestConfirmation\"><arg type=\"o\" direction=\"in\"/><arg type=\"u\" direction=\"in\"/></method>",
    "<method name=\"RequestAuthorization\"><arg type=\"o\" direction=\"in\"/></method>",
    "<method name=\"AuthorizeService\"><arg type=\"o\" direction=\"in\"/><arg type=\"s\" direction=\"in\"/></method>",
    "<method name=\"Cancel\"/>",
    "</interface><interface name=\"org.freedesktop.DBus.Introspectable\">",
    "<method name=\"Introspect\"><arg type=\"s\" direction=\"out\"/></method></interface></node>\n",
);

// ---------------------------------------------------------------------------
// Public model

/// The agent's IO capability (`RegisterAgent`'s second argument).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Capability {
    /// The default: the screen shows passkeys and the pad answers yes/no.
    /// Controllers pair with Just Works; passkey keyboards get a passkey
    /// to type (`DisplayPasskey`); legacy devices get [`Options::pin_code`].
    #[default]
    DisplayYesNo,
    /// Just Works only (Batocera's agent): devices that require MITM
    /// protection (some keyboards) fail to pair.
    NoInputNoOutput,
    /// `btctl` on a terminal.
    KeyboardDisplay,
    /// `btctl` from Main's menu (no terminal).
    DisplayOnly,
    KeyboardOnly,
}

impl Capability {
    /// Every capability, the default first.
    pub const ALL: [Capability; 5] = [
        Capability::DisplayYesNo,
        Capability::NoInputNoOutput,
        Capability::KeyboardDisplay,
        Capability::DisplayOnly,
        Capability::KeyboardOnly,
    ];

    /// The capability named `name` (BlueZ's name), if any.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == name)
    }

    /// BlueZ's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Capability::DisplayYesNo => "DisplayYesNo",
            Capability::NoInputNoOutput => "NoInputNoOutput",
            Capability::KeyboardDisplay => "KeyboardDisplay",
            Capability::DisplayOnly => "DisplayOnly",
            Capability::KeyboardOnly => "KeyboardOnly",
        }
    }
}

/// What [`Bluetooth::start`] uses.
#[derive(Debug, Clone)]
pub struct Options {
    /// D-Bus address (`unix:path=...`); `None`: the system bus.
    pub address: Option<String>,
    /// Where `/sys` is (HID batteries).
    pub roots: Roots,
    pub capability: Capability,
    /// Answer the agent's requests without asking, as `btctl` does: accept
    /// every confirmation and authorization, PIN [`pin_code`](Self::pin_code),
    /// passkey 0. When `false`, requests wait in [`BtState::agent`] for a
    /// [`Command::Answer`].
    pub auto_accept: bool,
    pub pin_code: String,
    /// Whether [`Command::ResetBeforePair`] resets the controller: Main's
    /// `bt_reset_before_pair` (reads `MiSTer.ini`; called on the worker,
    /// never on the GUI thread). Never by default.
    pub reset_before_pair: fn() -> bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            address: None,
            roots: Roots::system(),
            capability: Capability::default(),
            auto_accept: true,
            pin_code: DEFAULT_PIN.to_owned(),
            reset_before_pair: || false,
        }
    }
}

/// A Bluetooth adapter (`org.bluez.Adapter1`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Adapter {
    /// `/org/bluez/hci0`.
    pub path: String,
    pub address: String,
    pub name: String,
    pub alias: String,
    pub powered: bool,
    pub discoverable: bool,
    pub pairable: bool,
    /// Whether any client is discovering.
    pub discovering: bool,
}

impl Adapter {
    /// The HCI index (`hci0` → 0).
    pub fn index(&self) -> Option<u16> {
        self.path
            .rsplit('/')
            .next()?
            .strip_prefix("hci")?
            .parse()
            .ok()
    }
}

/// What the worker is doing with a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Pairing,
    Trusting,
    Connecting,
    Disconnecting,
    Removing,
    /// Removed before pairing again (`btctl`), waiting to see it again.
    Rediscovering,
}

/// A Bluetooth device (`org.bluez.Device1`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    /// `/org/bluez/hci0/dev_XX_XX_XX_XX_XX_XX`.
    pub path: String,
    /// Its adapter's path.
    pub adapter: String,
    /// `XX:XX:XX:XX:XX:XX`.
    pub address: String,
    /// `public` or `random`.
    pub address_type: String,
    pub name: Option<String>,
    pub alias: Option<String>,
    /// freedesktop icon name: `input-gaming`, `input-keyboard`, `phone`...
    pub icon: Option<String>,
    pub class: Option<u32>,
    pub appearance: Option<u16>,
    pub paired: bool,
    pub trusted: bool,
    pub blocked: bool,
    pub connected: bool,
    pub legacy_pairing: bool,
    /// Signal strength of the last inquiry result (discovery only).
    pub rssi: Option<i16>,
    /// Battery level in percent (BlueZ or the kernel's HID power supply).
    pub battery: Option<u8>,
    /// What is being done with it.
    pub busy: Option<Operation>,
}

impl Device {
    /// An input device, as `btctl` tells them: the icon starts with
    /// `input-` (gaming, keyboard, mouse, tablet).
    pub fn is_input(&self) -> bool {
        self.icon
            .as_deref()
            .is_some_and(|i| i.to_ascii_lowercase().starts_with("input-"))
    }

    /// The name to show: alias, name, else the address.
    pub fn label(&self) -> &str {
        self.alias
            .as_deref()
            .or(self.name.as_deref())
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.address)
    }
}

/// The BlueZ service as seen by the client.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Service {
    /// Connecting to the bus, loading the objects.
    #[default]
    Connecting,
    Running,
    /// `org.bluez` has no owner (bluetoothd not running or restarting).
    NotRunning,
    /// The bus could not be reached or closed the connection; the worker
    /// has stopped.
    Failed(String),
}

/// An agent request shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentRequestKind {
    /// Answer with [`AgentAnswer::PinCode`] (legacy pairing).
    PinCode,
    /// Answer with [`AgentAnswer::Passkey`].
    Passkey,
    /// Confirm the passkey shown on both sides.
    Confirmation(u32),
    /// Accept an incoming pairing (Just Works).
    Authorization,
    /// Accept a connection to a service (UUID).
    AuthorizeService(String),
    /// Show: type this PIN on the device, then Enter.
    DisplayPinCode(String),
    /// Show: type this passkey on the device (`entered` keys typed so far).
    DisplayPasskey { passkey: u32, entered: u16 },
}

impl AgentRequestKind {
    /// Whether the request waits for a [`Command::Answer`].
    pub fn needs_answer(&self) -> bool {
        !matches!(
            self,
            AgentRequestKind::DisplayPinCode(_) | AgentRequestKind::DisplayPasskey { .. }
        )
    }
}

/// A request of BlueZ to the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRequest {
    /// For [`Command::Answer`].
    pub id: u32,
    /// The device's path.
    pub device: String,
    pub kind: AgentRequestKind,
}

/// An answer to an [`AgentRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentAnswer {
    Accept,
    Reject,
    PinCode(String),
    Passkey(u32),
}

/// What a [`Notice`] reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Power,
    Discovery,
    Pair,
    Trust,
    Connect,
    Disconnect,
    Remove,
    Reset,
}

/// The result of an operation, for a toast or a message box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Increasing: the GUI shows the notices newer than the last it saw.
    pub id: u64,
    pub action: Action,
    /// The device's path.
    pub device: Option<String>,
    /// `None`: success.
    pub error: Option<String>,
}

/// What a Bluetooth menu shows. Posted after each change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BtState {
    pub service: Service,
    pub adapters: Vec<Adapter>,
    /// Every device BlueZ knows: paired ones and those discovered (in path
    /// order; the menus sort).
    pub devices: Vec<Device>,
    /// Discovery requested by this menu (scan or automatic pairing).
    pub scanning: bool,
    /// Automatic pairing on.
    pub auto_pair: bool,
    /// The agent request to show (one waiting for an answer first).
    pub agent: Option<AgentRequest>,
    /// The last [`MAX_NOTICES`] notices.
    pub notices: Vec<Notice>,
}

impl BtState {
    /// The adapter used (the first, `hci0`; `btctl` takes the first too).
    pub fn adapter(&self) -> Option<&Adapter> {
        self.adapters.first()
    }

    pub fn device(&self, path: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.path == path)
    }

    /// The paired devices.
    pub fn paired(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| d.paired)
    }
}

/// A request of a Bluetooth menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Adapter power.
    SetPowered(bool),
    /// Discovery on/off (device-found events come as new devices).
    StartDiscovery,
    StopDiscovery,
    /// `btctl pair`: discover, and pair, trust and connect each input
    /// device seen in pairing mode (any device with `any_device`).
    AutoPair {
        on: bool,
        any_device: bool,
    },
    /// Pair, trust, connect (a paired device is removed and paired again,
    /// as `btctl` does: a pad in pairing mode has dropped its old key).
    Pair(String),
    CancelPairing(String),
    Connect(String),
    Disconnect(String),
    SetTrusted(String, bool),
    /// Forget a device.
    Remove(String),
    /// Forget every paired or trusted device (Main's `renew` deletes the
    /// pairing image and restarts bluetoothd instead).
    RemoveAll,
    /// Answer an [`AgentRequest`].
    Answer {
        id: u32,
        answer: AgentAnswer,
    },
    /// `hciconfig hciN reset` (MiSTer.ini `bt_reset_before_pair`).
    ResetController,
    /// [`ResetController`](Self::ResetController) when
    /// [`Options::reset_before_pair`] says so (what Main does before
    /// pairing); the INI is read here, on the worker.
    ResetBeforePair,
    /// Post the state again (re-reads the HID batteries).
    Refresh,
    /// Registers the agent again with another IO capability (the
    /// requests it was asking are canceled).
    SetCapability(Capability),
}

// ---------------------------------------------------------------------------
// The menu side

/// The command queue and the `eventfd` that wakes the worker.
struct Commands {
    queue: Mutex<VecDeque<Command>>,
    fd: EventFd,
}

impl Commands {
    fn new() -> io::Result<Self> {
        Ok(Self {
            queue: Mutex::new(VecDeque::new()),
            fd: EventFd::new()?,
        })
    }

    fn push(&self, cmd: Command) {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(cmd);
        self.fd.signal();
    }

    fn take(&self) -> VecDeque<Command> {
        let _ = self.fd.take();
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl AsFd for Commands {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// An open Bluetooth menu's link to BlueZ. See the module documentation.
pub struct Bluetooth {
    // dropped first: stops and joins the worker
    worker: Worker<BtState>,
    commands: Arc<Commands>,
}

impl Bluetooth {
    /// Starts the worker; it posts a first state when connected, then one
    /// after each change. `waker` is called after each post.
    pub fn start(options: Options, waker: Option<Waker>) -> io::Result<Self> {
        let commands = Arc::new(Commands::new()?);
        let cmds = Arc::clone(&commands);
        let worker = Worker::spawn("bluetooth", waker, move |ctx| run(ctx, options, &cmds))?;
        Ok(Self { worker, commands })
    }

    /// Queues a command (never blocks).
    pub fn send(&self, cmd: Command) {
        self.commands.push(cmd);
    }

    /// The latest state posted since the last call.
    pub fn take(&self) -> Option<BtState> {
        self.worker.take()
    }

    /// Whether the worker has stopped ([`Service::Failed`]).
    #[cfg(test)]
    pub fn is_finished(&self) -> bool {
        self.worker.is_finished()
    }
}

/// The worker's body.
fn run(ctx: &WorkerContext<BtState>, options: Options, commands: &Commands) {
    let failed = |e: String| BtState {
        service: Service::Failed(e),
        ..BtState::default()
    };
    let conn = match &options.address {
        Some(a) => Connection::open(a),
        None => Connection::system(),
    };
    let mut conn = match conn {
        Ok(c) => c,
        Err(e) => {
            log::error!("Bluetooth: cannot reach the system bus: {e}");
            ctx.post(failed(e.to_string()));
            return;
        }
    };
    let mut client = Client::new(options);
    client.start();
    let mut msgs = Vec::new();
    loop {
        if let Err(e) = client.flush(Instant::now(), &mut |m| conn.send(m)) {
            log::error!("Bluetooth: D-Bus write failed: {e}");
            ctx.post(failed(e.to_string()));
            return;
        }
        if client.dirty {
            client.dirty = false;
            ctx.post(client.snapshot());
        }
        if !conn.has_queued() {
            let timeout = client.next_deadline().map_or(-1, |d| {
                d.saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, i32::MAX as u128) as i32
            });
            let sources = [
                Source::readable(conn.as_fd()),
                Source::readable(commands.as_fd()),
            ];
            match ctx.wait_timeout(&sources, timeout) {
                Ok(Ready::Stop) => {
                    client.shutdown();
                    let _ = client.flush(Instant::now(), &mut |m| conn.send(m));
                    return;
                }
                Ok(_) => {}
                Err(e) => {
                    log::error!("Bluetooth: poll failed: {e}");
                    ctx.post(failed(e.to_string()));
                    return;
                }
            }
        }
        let read = conn.read(&mut msgs);
        for m in msgs.drain(..) {
            client.handle_message(m);
        }
        if let Err(e) = read {
            log::error!("Bluetooth: {e}");
            ctx.post(failed(e.to_string()));
            return;
        }
        for cmd in commands.take() {
            client.handle_command(cmd);
        }
        client.expire(Instant::now());
    }
}

// ---------------------------------------------------------------------------
// The state machine (no I/O: messages in, messages out)

/// A call in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Op {
    /// `AddMatch`, `SetDiscoveryFilter`, `CancelPairing`...: errors logged.
    Log(&'static str),
    NameOwner,
    RegisterAgent,
    ManagedObjects,
    Power,
    StartDiscovery,
    StopDiscovery,
    Pair(String),
    Trust {
        path: String,
        job: bool,
    },
    Connect {
        path: String,
        job: bool,
    },
    Disconnect(String),
    Remove {
        path: String,
        job: bool,
    },
}

struct Pending {
    serial: u32,
    deadline: Instant,
    op: Op,
}

/// The pairing in progress (one at a time, as `btctl`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct PairJob {
    path: String,
    address: String,
    stage: Operation,
}

/// An agent call waiting for the user.
struct AgentCall {
    id: u32,
    call: Message,
    request: AgentRequest,
}

struct Client {
    opts: Options,
    /// BlueZ's unique name; signals and agent calls from anyone else are
    /// ignored.
    owner: Option<String>,
    service: Service,
    adapters: BTreeMap<String, Adapter>,
    devices: BTreeMap<String, Device>,
    outbox: Vec<(Message, Option<(Op, Duration)>)>,
    pending: Vec<Pending>,
    agent_registered: bool,
    /// The capability of the `RegisterAgent` call awaiting its reply.
    agent_in_flight: Option<Capability>,
    /// [`Command::StartDiscovery`] asked.
    scan: bool,
    /// Automatic pairing: `any_device`, devices already considered.
    auto: Option<(bool, BTreeSet<String>)>,
    pair: Option<PairJob>,
    discovery_started: bool,
    discovery_op: bool,
    discovery_failed: bool,
    agent_calls: Vec<AgentCall>,
    agent_display: Option<AgentRequest>,
    next_agent_id: u32,
    notices: VecDeque<Notice>,
    next_notice: u64,
    dirty: bool,
}

impl Client {
    fn new(opts: Options) -> Self {
        Self {
            opts,
            owner: None,
            service: Service::Connecting,
            adapters: BTreeMap::new(),
            devices: BTreeMap::new(),
            outbox: Vec::new(),
            pending: Vec::new(),
            agent_registered: false,
            agent_in_flight: None,
            scan: false,
            auto: None,
            pair: None,
            discovery_started: false,
            discovery_op: false,
            discovery_failed: false,
            agent_calls: Vec::new(),
            agent_display: None,
            next_agent_id: 1,
            notices: VecDeque::new(),
            next_notice: 1,
            dirty: true,
        }
    }

    /// Subscribes, then asks who owns `org.bluez`.
    fn start(&mut self) {
        for rule in MATCH_RULES {
            self.queue(Message::add_match(rule), Op::Log("AddMatch"), CALL_TIMEOUT);
        }
        let m = Message::method_call(
            dbus::BUS_NAME,
            dbus::BUS_PATH,
            dbus::BUS_INTERFACE,
            "GetNameOwner",
        )
        .with_body(vec![Value::str(BLUEZ)]);
        self.queue(m, Op::NameOwner, CALL_TIMEOUT);
    }

    /// The menu is closing: stop what we started (no replies awaited).
    fn shutdown(&mut self) {
        for c in std::mem::take(&mut self.agent_calls) {
            self.outbox
                .push((Message::error(&c.call, ERROR_CANCELED, "Canceled"), None));
        }
        if self.owner.is_none() {
            return;
        }
        if let Some(job) = &self.pair
            && job.stage == Operation::Pairing
        {
            let m = bluez_call(&job.path, DEVICE, "CancelPairing", vec![]).no_reply();
            self.outbox.push((m, None));
        }
        if self.discovery_started
            && let Some(a) = self.default_adapter()
        {
            let m = bluez_call(&a, ADAPTER, "StopDiscovery", vec![]).no_reply();
            self.outbox.push((m, None));
        }
        if self.agent_registered {
            let m = bluez_call(
                BLUEZ_ROOT,
                AGENT_MANAGER,
                "UnregisterAgent",
                vec![Value::path(AGENT_PATH)],
            )
            .no_reply();
            self.outbox.push((m, None));
        }
    }

    fn queue(&mut self, msg: Message, op: Op, timeout: Duration) {
        self.outbox.push((msg, Some((op, timeout))));
    }

    /// Sends the outbox; calls get a deadline.
    fn flush(
        &mut self,
        now: Instant,
        send: &mut dyn FnMut(&Message) -> dbus::Result<u32>,
    ) -> dbus::Result<()> {
        for (msg, op) in std::mem::take(&mut self.outbox) {
            let serial = send(&msg)?;
            if let Some((op, timeout)) = op {
                self.pending.push(Pending {
                    serial,
                    deadline: now + timeout,
                    op,
                });
            }
        }
        Ok(())
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.pending.iter().map(|p| p.deadline).min()
    }

    /// Calls past their deadline fail with [`dbus::Error::Timeout`].
    fn expire(&mut self, now: Instant) {
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].deadline <= now {
                let p = self.pending.swap_remove(i);
                self.on_result(p.op, Err(dbus::Error::Timeout));
            } else {
                i += 1;
            }
        }
    }

    fn notice(&mut self, action: Action, device: Option<&str>, error: Option<String>) {
        if let Some(e) = &error {
            log::warn!("Bluetooth: {action:?} {} failed: {e}", device.unwrap_or(""));
        }
        if self.notices.len() == MAX_NOTICES {
            self.notices.pop_front();
        }
        self.notices.push_back(Notice {
            id: self.next_notice,
            action,
            device: device.map(str::to_owned),
            error,
        });
        self.next_notice += 1;
        self.dirty = true;
    }

    fn default_adapter(&self) -> Option<String> {
        self.adapters.keys().next().cloned()
    }

    fn set_busy(&mut self, path: &str, op: Option<Operation>) {
        if let Some(d) = self.devices.get_mut(path)
            && d.busy != op
        {
            d.busy = op;
            self.dirty = true;
        }
    }

    // -- incoming ---------------------------------------------------------

    fn handle_message(&mut self, m: Message) {
        match m.kind {
            MessageType::MethodReturn | MessageType::Error => {
                let Some(pos) = self
                    .pending
                    .iter()
                    .position(|p| Some(p.serial) == m.reply_serial)
                else {
                    return;
                };
                let p = self.pending.swap_remove(pos);
                match m.to_error() {
                    Some(e) => self.on_result(p.op, Err(e)),
                    None => self.on_result(p.op, Ok(&m)),
                }
            }
            MessageType::Signal => self.on_signal(&m),
            MessageType::MethodCall => self.on_call(m),
        }
    }

    fn on_signal(&mut self, m: &Message) {
        if m.is(dbus::BUS_INTERFACE, "NameOwnerChanged") {
            if m.sender.as_deref() != Some(dbus::BUS_NAME)
                || m.arg(0).and_then(Value::as_str) != Some(BLUEZ)
            {
                return;
            }
            let new = m.arg(2).and_then(Value::as_str).unwrap_or("");
            self.bluez_vanished();
            if !new.is_empty() {
                self.owner = Some(new.to_owned());
                self.bluez_appeared();
            }
            return;
        }
        if self.owner.is_none() || m.sender != self.owner {
            return;
        }
        let path = m.path.as_deref().unwrap_or("");
        if m.is(dbus::OBJECT_MANAGER, "InterfacesAdded") {
            if let (Some(obj), Some(ifaces)) = (m.arg(0).and_then(Value::as_str), m.arg(1)) {
                self.interfaces_added(obj, ifaces, true);
            }
        } else if m.is(dbus::OBJECT_MANAGER, "InterfacesRemoved") {
            if let (Some(obj), Some(list)) = (m.arg(0).and_then(Value::as_str), m.arg(1)) {
                self.interfaces_removed(obj, list);
            }
        } else if m.is(dbus::PROPERTIES, "PropertiesChanged") {
            let (Some(iface), Some(changed)) = (m.arg(0).and_then(Value::as_str), m.arg(1)) else {
                return;
            };
            let invalidated = m.arg(2);
            self.properties_changed(path, iface, changed, invalidated);
        }
    }

    /// bluetoothd is there: register the agent, load the objects.
    fn bluez_appeared(&mut self) {
        self.service = Service::Connecting;
        self.discovery_failed = false;
        self.dirty = true;
        self.register_agent();
        let m = bluez_call("/", dbus::OBJECT_MANAGER, "GetManagedObjects", vec![]);
        self.queue(m, Op::ManagedObjects, CALL_TIMEOUT);
    }

    /// Registers the agent with [`Options::capability`], unregistering it
    /// first when it is registered (BlueZ takes one agent per sender:
    /// `AlreadyExists` otherwise).
    fn register_agent(&mut self) {
        if self.agent_registered {
            self.agent_registered = false;
            let m = bluez_call(
                BLUEZ_ROOT,
                AGENT_MANAGER,
                "UnregisterAgent",
                vec![Value::path(AGENT_PATH)],
            );
            self.queue(m, Op::Log("UnregisterAgent"), CALL_TIMEOUT);
        }
        let capability = self.opts.capability;
        let m = bluez_call(
            BLUEZ_ROOT,
            AGENT_MANAGER,
            "RegisterAgent",
            vec![Value::path(AGENT_PATH), Value::str(capability.as_str())],
        );
        self.queue(m, Op::RegisterAgent, CALL_TIMEOUT);
        self.agent_in_flight = Some(capability);
    }

    /// [`Command::SetCapability`]: BlueZ keeps an agent's capability from
    /// its registration, so the agent is unregistered and registered
    /// again (in that order on the bus). While a registration awaits its
    /// reply, nothing is sent: the reply registers again with the latest
    /// capability (two quick changes would otherwise send a second
    /// `RegisterAgent` before the first one is known to have succeeded,
    /// which BlueZ refuses). Without bluetoothd, the next registration
    /// uses it.
    fn set_capability(&mut self, capability: Capability) {
        if capability == self.opts.capability {
            return;
        }
        log::info!("Bluetooth: agent capability {}", capability.as_str());
        self.opts.capability = capability;
        if self.owner.is_none() {
            return;
        }
        for c in std::mem::take(&mut self.agent_calls) {
            self.outbox
                .push((Message::error(&c.call, ERROR_CANCELED, "Canceled"), None));
        }
        self.agent_display = None;
        if self.agent_in_flight.is_none() {
            self.register_agent();
        }
    }

    /// bluetoothd is gone (stopped, or restarting).
    fn bluez_vanished(&mut self) {
        if self.owner.take().is_none() {
            return;
        }
        self.service = Service::NotRunning;
        self.adapters.clear();
        self.devices.clear();
        self.agent_registered = false;
        self.agent_in_flight = None;
        self.discovery_started = false;
        self.discovery_op = false;
        // calls to the old owner: their NoReply errors are ignored
        self.pending
            .retain(|p| matches!(p.op, Op::Log(_) | Op::NameOwner));
        self.agent_calls.clear();
        self.agent_display = None;
        if let Some(job) = self.pair.take() {
            self.notice(
                Action::Pair,
                Some(&job.path),
                Some("bluetoothd stopped".into()),
            );
        }
        self.dirty = true;
    }

    fn load(&mut self, objects: &Value) {
        self.adapters.clear();
        self.devices.clear();
        for (path, ifaces) in objects.entries() {
            if let Some(path) = path.as_str() {
                self.interfaces_added(path, ifaces, false);
            }
        }
        self.service = Service::Running;
        self.dirty = true;
    }

    fn interfaces_added(&mut self, path: &str, ifaces: &Value, signal: bool) {
        if let Some(props) = ifaces.get(ADAPTER) {
            let a = self
                .adapters
                .entry(path.to_owned())
                .or_insert_with(|| Adapter {
                    path: path.to_owned(),
                    ..Adapter::default()
                });
            apply_adapter(a, props);
            self.dirty = true;
        }
        let mut seen = false;
        if let Some(props) = ifaces.get(DEVICE) {
            let paired = props
                .get("Paired")
                .and_then(|v| v.unwrap_variant().as_bool())
                == Some(true);
            if !self.devices.contains_key(path) && self.devices.len() >= MAX_DEVICES && !paired {
                return;
            }
            let d = self
                .devices
                .entry(path.to_owned())
                .or_insert_with(|| Device {
                    path: path.to_owned(),
                    adapter: parent_path(path).to_owned(),
                    ..Device::default()
                });
            apply_device(d, props);
            self.dirty = true;
            seen = true;
        }
        if let Some(props) = ifaces.get(BATTERY)
            && let Some(d) = self.devices.get_mut(path)
            && let Some(p) = props
                .get("Percentage")
                .and_then(|v| v.unwrap_variant().as_u8())
        {
            d.battery = Some(p);
            self.dirty = true;
        }
        if seen && signal {
            self.device_seen(path, true, true);
        }
    }

    fn interfaces_removed(&mut self, path: &str, list: &Value) {
        for iface in list.strs() {
            match iface {
                ADAPTER => {
                    self.adapters.remove(path);
                    let prefix = format!("{path}/");
                    self.devices.retain(|p, _| !p.starts_with(&prefix));
                    self.dirty = true;
                }
                DEVICE => {
                    if self.devices.remove(path).is_some() {
                        self.dirty = true;
                    }
                    if let Some(auto) = &mut self.auto {
                        // seen again later: considered again (`btctl`'s
                        // device cache keeps it; a removed device's next
                        // appearance is a new discovery)
                        auto.1.remove(path);
                    }
                }
                BATTERY => {
                    if let Some(d) = self.devices.get_mut(path) {
                        d.battery = None;
                        self.dirty = true;
                    }
                }
                _ => {}
            }
        }
    }

    fn properties_changed(
        &mut self,
        path: &str,
        iface: &str,
        changed: &Value,
        invalidated: Option<&Value>,
    ) {
        match iface {
            ADAPTER => {
                let Some(a) = self.adapters.get_mut(path) else {
                    return;
                };
                let was_powered = a.powered;
                if apply_adapter(a, changed) {
                    self.dirty = true;
                }
                let powered = a.powered;
                if was_powered && !powered {
                    // bluetoothd drops every discovery client on power off
                    self.discovery_started = false;
                } else if !was_powered && powered {
                    self.discovery_failed = false;
                    self.sync_discovery();
                }
            }
            DEVICE => {
                let Some(d) = self.devices.get_mut(path) else {
                    return;
                };
                let mut significant = apply_device(d, changed);
                if let Some(inv) = invalidated {
                    significant |= invalidate_device(d, inv);
                }
                let paired = d.paired;
                if significant {
                    self.dirty = true;
                }
                if paired
                    && self
                        .agent_display
                        .as_ref()
                        .is_some_and(|r| r.device == path)
                {
                    self.agent_display = None;
                    self.dirty = true;
                }
                let discovered = changed.get("RSSI").is_some();
                self.device_seen(path, discovered, false);
            }
            BATTERY => {
                if let Some(d) = self.devices.get_mut(path) {
                    if let Some(p) = changed
                        .get("Percentage")
                        .and_then(|v| v.unwrap_variant().as_u8())
                    {
                        d.battery = Some(p);
                        self.dirty = true;
                    } else if invalidated.is_some_and(|v| v.strs().any(|s| s == "Percentage")) {
                        d.battery = None;
                        self.dirty = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// A device appeared (`added`) or changed; `discovered`: an inquiry
    /// result (it is in pairing mode). Drives the automatic pairing and the
    /// re-pairing of a removed device.
    fn device_seen(&mut self, path: &str, discovered: bool, added: bool) {
        let Some(d) = self.devices.get(path) else {
            return;
        };
        if let Some(job) = &self.pair
            && job.stage == Operation::Rediscovering
        {
            // `btctl` waits for a change carrying the address: the device
            // object created again by the discovery
            if added && d.address == job.address {
                let path = path.to_owned();
                if let Some(job) = &mut self.pair {
                    job.path = path.clone();
                    job.stage = Operation::Pairing;
                }
                self.send_pair(&path);
                self.sync_discovery();
            }
            return;
        }
        if self.pair.is_some() || !(discovered || added) {
            return;
        }
        let Some((any_device, logged)) = &mut self.auto else {
            return;
        };
        // `btctl` logs a device once it has a name, an address and an icon
        let has_name = d.name.as_deref().is_some_and(|n| !n.is_empty());
        let complete = has_name && !d.address.is_empty() && (d.icon.is_some() || *any_device);
        if !complete || logged.contains(path) {
            return;
        }
        logged.insert(path.to_owned());
        if d.is_input() || *any_device {
            let path = path.to_owned();
            self.start_pair(&path);
        } else {
            log::info!("Bluetooth: skipping non-input device {}", d.label());
        }
    }

    // -- agent ---------------------------------------------------------------

    fn on_call(&mut self, call: Message) {
        let expects = call.expects_reply();
        let reply = |c: &mut Self, m: Message| {
            if expects {
                c.outbox.push((m, None));
            }
        };
        if call.path.as_deref() != Some(AGENT_PATH) {
            return reply(
                self,
                Message::error(&call, dbus::ERROR_UNKNOWN_METHOD, "Unknown object"),
            );
        }
        if let Some(r) = dbus::standard_reply(&call, Some(AGENT_INTROSPECTION)) {
            return reply(self, r);
        }
        if self.owner.is_none() || call.sender != self.owner {
            return reply(
                self,
                Message::error(
                    &call,
                    dbus::ERROR_ACCESS_DENIED,
                    "Only BlueZ may call the agent",
                ),
            );
        }
        if call.interface.as_deref().is_some_and(|i| i != AGENT) {
            return reply(
                self,
                Message::error(&call, dbus::ERROR_UNKNOWN_METHOD, "Unknown method"),
            );
        }
        let member = call.member.as_deref().unwrap_or("");
        let device = call.arg(0).and_then(Value::as_str).unwrap_or("").to_owned();
        let sig = call.signature();
        let kind = match (member, sig.as_str()) {
            ("Release", "") => {
                self.agent_registered = false;
                return reply(self, Message::method_return(&call));
            }
            ("Cancel", "") => {
                self.agent_calls.clear();
                self.agent_display = None;
                self.dirty = true;
                return reply(self, Message::method_return(&call));
            }
            ("RequestPinCode", "o") => AgentRequestKind::PinCode,
            ("RequestPasskey", "o") => AgentRequestKind::Passkey,
            ("RequestConfirmation", "ou") => {
                AgentRequestKind::Confirmation(call.arg(1).and_then(Value::as_u32).unwrap_or(0))
            }
            ("RequestAuthorization", "o") => AgentRequestKind::Authorization,
            ("AuthorizeService", "os") => AgentRequestKind::AuthorizeService(
                call.arg(1).and_then(Value::as_str).unwrap_or("").to_owned(),
            ),
            ("DisplayPinCode", "os") => AgentRequestKind::DisplayPinCode(
                call.arg(1).and_then(Value::as_str).unwrap_or("").to_owned(),
            ),
            ("DisplayPasskey", "ouq") => AgentRequestKind::DisplayPasskey {
                passkey: call.arg(1).and_then(Value::as_u32).unwrap_or(0),
                entered: call.arg(2).and_then(Value::as_u16).unwrap_or(0),
            },
            (
                "RequestPinCode"
                | "RequestPasskey"
                | "RequestConfirmation"
                | "RequestAuthorization"
                | "AuthorizeService"
                | "DisplayPinCode"
                | "DisplayPasskey"
                | "Release"
                | "Cancel",
                _,
            ) => {
                return reply(
                    self,
                    Message::error(&call, dbus::ERROR_INVALID_ARGS, "Invalid arguments"),
                );
            }
            _ => {
                return reply(
                    self,
                    Message::error(&call, dbus::ERROR_UNKNOWN_METHOD, "Unknown method"),
                );
            }
        };
        let id = self.next_agent_id;
        self.next_agent_id = self.next_agent_id.wrapping_add(1).max(1);
        let request = AgentRequest { id, device, kind };
        self.dirty = true;
        if !request.kind.needs_answer() {
            self.agent_display = Some(request);
            return reply(self, Message::method_return(&call));
        }
        if self.opts.auto_accept {
            // `btctl`'s agent
            let answer = match &request.kind {
                AgentRequestKind::PinCode => {
                    // shown: type the PIN on the device ("Type 0000 and <Enter>")
                    self.agent_display = Some(AgentRequest {
                        kind: AgentRequestKind::DisplayPinCode(self.opts.pin_code.clone()),
                        ..request.clone()
                    });
                    AgentAnswer::PinCode(self.opts.pin_code.clone())
                }
                AgentRequestKind::Passkey => AgentAnswer::Passkey(0),
                _ => AgentAnswer::Accept,
            };
            let m = agent_reply(&call, &request.kind, answer);
            return reply(self, m);
        }
        self.agent_calls.push(AgentCall { id, call, request });
    }

    fn answer(&mut self, id: u32, answer: AgentAnswer) {
        let Some(pos) = self.agent_calls.iter().position(|c| c.id == id) else {
            return;
        };
        let c = self.agent_calls.remove(pos);
        let m = agent_reply(&c.call, &c.request.kind, answer);
        if c.call.expects_reply() {
            self.outbox.push((m, None));
        }
        self.dirty = true;
    }

    // -- commands -------------------------------------------------------------

    fn handle_command(&mut self, cmd: Command) {
        self.dirty = true;
        if let Command::SetCapability(capability) = cmd {
            self.set_capability(capability);
            return;
        }
        if self.owner.is_none() {
            if let Command::Answer { id, answer } = cmd {
                self.answer(id, answer);
            }
            return;
        }
        match cmd {
            Command::SetPowered(on) => {
                if let Some(a) = self.default_adapter() {
                    let m = bluez_call(
                        &a,
                        dbus::PROPERTIES,
                        "Set",
                        vec![
                            Value::str(ADAPTER),
                            Value::str("Powered"),
                            Value::variant(Value::Bool(on)),
                        ],
                    );
                    self.queue(m, Op::Power, CALL_TIMEOUT);
                }
            }
            Command::StartDiscovery => {
                self.scan = true;
                self.discovery_failed = false;
                self.sync_discovery();
            }
            Command::StopDiscovery => {
                self.scan = false;
                self.sync_discovery();
            }
            Command::AutoPair { on, any_device } => {
                self.auto = on.then(|| (any_device, BTreeSet::new()));
                self.discovery_failed = false;
                self.sync_discovery();
            }
            Command::Pair(path) => {
                self.start_pair(&path);
            }
            Command::CancelPairing(path) => {
                let Some(job) = &self.pair else {
                    return;
                };
                if job.path != path {
                    return;
                }
                if job.stage == Operation::Pairing {
                    // the pending Pair() fails with AuthenticationCanceled
                    let m = bluez_call(&path, DEVICE, "CancelPairing", vec![]);
                    self.queue(m, Op::Log("CancelPairing"), CALL_TIMEOUT);
                } else if job.stage == Operation::Rediscovering {
                    self.pair = None;
                    self.set_busy(&path, None);
                    self.notice(Action::Pair, Some(&path), Some(ERROR_CANCELED.into()));
                    self.sync_discovery();
                }
            }
            Command::Connect(path) => self.connect(&path, false),
            Command::Disconnect(path) => {
                if self.devices.contains_key(&path) {
                    let m = bluez_call(&path, DEVICE, "Disconnect", vec![]);
                    self.queue(m, Op::Disconnect(path.clone()), CALL_TIMEOUT);
                    self.set_busy(&path, Some(Operation::Disconnecting));
                }
            }
            Command::SetTrusted(path, on) => self.trust(&path, on, false),
            Command::Remove(path) => self.remove(&path, false),
            Command::RemoveAll => {
                let all: Vec<String> = self
                    .devices
                    .values()
                    .filter(|d| d.paired || d.trusted)
                    .map(|d| d.path.clone())
                    .collect();
                for path in all {
                    self.remove(&path, false);
                }
            }
            Command::Answer { id, answer } => self.answer(id, answer),
            Command::ResetController => {
                let index = self
                    .default_adapter()
                    .and_then(|p| {
                        Adapter {
                            path: p,
                            ..Adapter::default()
                        }
                        .index()
                    })
                    .unwrap_or(0);
                let r = reset_controller(index);
                self.notice(Action::Reset, None, r.err().map(|e| e.to_string()));
            }
            Command::ResetBeforePair => {
                if (self.opts.reset_before_pair)() {
                    self.handle_command(Command::ResetController);
                }
            }
            Command::Refresh | Command::SetCapability(_) => {}
        }
    }

    /// Starts or stops the discovery as the menu needs it.
    fn sync_discovery(&mut self) {
        let Some(adapter) = self.default_adapter() else {
            return;
        };
        if self.discovery_op || self.owner.is_none() {
            return;
        }
        let rediscovering = self
            .pair
            .as_ref()
            .is_some_and(|j| j.stage == Operation::Rediscovering);
        let want = self.scan || self.auto.is_some() || rediscovering;
        if want && !self.discovery_started && !self.discovery_failed {
            // `btctl`: SetDiscoveryFilter({}) (the default filter), then
            // StartDiscovery
            let m = bluez_call(
                &adapter,
                ADAPTER,
                "SetDiscoveryFilter",
                vec![Value::dict_sv([])],
            );
            self.queue(m, Op::Log("SetDiscoveryFilter"), CALL_TIMEOUT);
            let m = bluez_call(&adapter, ADAPTER, "StartDiscovery", vec![]);
            self.queue(m, Op::StartDiscovery, CALL_TIMEOUT);
            self.discovery_op = true;
        } else if !want && self.discovery_started {
            let m = bluez_call(&adapter, ADAPTER, "StopDiscovery", vec![]);
            self.queue(m, Op::StopDiscovery, CALL_TIMEOUT);
            self.discovery_op = true;
        }
    }

    fn start_pair(&mut self, path: &str) {
        if self.pair.is_some() {
            self.notice(
                Action::Pair,
                Some(path),
                Some(format!(
                    "{ERROR_IN_PROGRESS}: another pairing is in progress"
                )),
            );
            return;
        }
        let Some(d) = self.devices.get(path) else {
            self.notice(Action::Pair, Some(path), Some("unknown device".into()));
            return;
        };
        let address = d.address.clone();
        let adapter = d.adapter.clone();
        if d.paired {
            // `btctl`: "Removing existing pair...", then waits to see the
            // device again
            self.pair = Some(PairJob {
                path: path.to_owned(),
                address,
                stage: Operation::Removing,
            });
            let m = bluez_call(&adapter, ADAPTER, "RemoveDevice", vec![Value::path(path)]);
            self.queue(
                m,
                Op::Remove {
                    path: path.to_owned(),
                    job: true,
                },
                CALL_TIMEOUT,
            );
            self.set_busy(path, Some(Operation::Removing));
        } else {
            self.pair = Some(PairJob {
                path: path.to_owned(),
                address,
                stage: Operation::Pairing,
            });
            self.send_pair(path);
        }
    }

    fn send_pair(&mut self, path: &str) {
        let m = bluez_call(path, DEVICE, "Pair", vec![]);
        self.queue(m, Op::Pair(path.to_owned()), PAIR_TIMEOUT);
        self.set_busy(path, Some(Operation::Pairing));
    }

    fn trust(&mut self, path: &str, on: bool, job: bool) {
        let m = bluez_call(
            path,
            dbus::PROPERTIES,
            "Set",
            vec![
                Value::str(DEVICE),
                Value::str("Trusted"),
                Value::variant(Value::Bool(on)),
            ],
        );
        self.queue(
            m,
            Op::Trust {
                path: path.to_owned(),
                job,
            },
            CALL_TIMEOUT,
        );
        self.set_busy(path, Some(Operation::Trusting));
    }

    fn connect(&mut self, path: &str, job: bool) {
        let m = bluez_call(path, DEVICE, "Connect", vec![]);
        self.queue(
            m,
            Op::Connect {
                path: path.to_owned(),
                job,
            },
            CALL_TIMEOUT,
        );
        self.set_busy(path, Some(Operation::Connecting));
    }

    fn remove(&mut self, path: &str, job: bool) {
        let Some(d) = self.devices.get(path) else {
            return;
        };
        let m = bluez_call(&d.adapter, ADAPTER, "RemoveDevice", vec![Value::path(path)]);
        self.queue(
            m,
            Op::Remove {
                path: path.to_owned(),
                job,
            },
            CALL_TIMEOUT,
        );
        self.set_busy(path, Some(Operation::Removing));
    }

    fn end_job(&mut self, path: &str) {
        if self.pair.as_ref().is_some_and(|j| j.path == path) {
            self.pair = None;
        }
        if self
            .agent_display
            .as_ref()
            .is_some_and(|r| r.device == path)
        {
            self.agent_display = None;
        }
        self.set_busy(path, None);
        self.dirty = true;
        self.sync_discovery();
    }

    // -- replies --------------------------------------------------------------

    fn on_result(&mut self, op: Op, r: Result<&Message, dbus::Error>) {
        let err = r.as_ref().err().map(ToString::to_string);
        let remote = r
            .as_ref()
            .err()
            .and_then(|e| e.remote_name().map(str::to_owned));
        match op {
            Op::Log(what) => {
                if let Some(e) = err {
                    log::warn!("Bluetooth: {what} failed: {e}");
                }
            }
            Op::NameOwner => match r {
                Ok(m) => {
                    if let Some(owner) = m.arg(0).and_then(Value::as_str) {
                        // a NameOwnerChanged may have come first
                        if self.owner.is_none() {
                            self.owner = Some(owner.to_owned());
                            self.bluez_appeared();
                        }
                    }
                }
                Err(_) => {
                    if self.owner.is_none() {
                        log::warn!("Bluetooth: bluetoothd is not running");
                        self.service = Service::NotRunning;
                        self.dirty = true;
                    }
                }
            },
            Op::RegisterAgent => {
                match err {
                    None => self.agent_registered = true,
                    // pairing still works without it (NoInputNoOutput)
                    Some(e) => log::warn!("Bluetooth: RegisterAgent failed: {e}"),
                }
                // the capability changed while this call was in flight
                let asked = self.agent_in_flight.take();
                if self.owner.is_some() && asked.is_some_and(|c| c != self.opts.capability) {
                    self.register_agent();
                }
            }
            Op::ManagedObjects => match r {
                Ok(m) => {
                    if let Some(objects) = m.arg(0) {
                        self.load(objects);
                    }
                    self.sync_discovery();
                }
                Err(e) => {
                    self.service = Service::Failed(e.to_string());
                    self.dirty = true;
                }
            },
            Op::Power => {
                if let Some(e) = err {
                    self.notice(Action::Power, None, Some(e));
                }
            }
            Op::StartDiscovery => {
                self.discovery_op = false;
                if err.is_none() || remote.as_deref() == Some(ERROR_IN_PROGRESS) {
                    self.discovery_started = true;
                } else {
                    self.discovery_failed = true;
                    self.notice(Action::Discovery, None, err);
                }
                self.dirty = true;
                self.sync_discovery();
            }
            Op::StopDiscovery => {
                self.discovery_op = false;
                self.discovery_started = false;
                self.dirty = true;
                self.sync_discovery();
            }
            Op::Pair(path) => {
                if err.is_none() || remote.as_deref() == Some(ERROR_ALREADY_EXISTS) {
                    // `btctl`: "Trusting...", "Connecting...", "Done."
                    self.notice(Action::Pair, Some(&path), None);
                    if let Some(job) = &mut self.pair {
                        job.stage = Operation::Trusting;
                    }
                    self.trust(&path, true, true);
                } else {
                    let timed_out = matches!(r, Err(dbus::Error::Timeout))
                        || remote.as_deref() == Some(dbus::ERROR_NO_REPLY);
                    if timed_out {
                        // `btctl`: "Timed out. Cancelling pairing."
                        let m = bluez_call(&path, DEVICE, "CancelPairing", vec![]);
                        self.queue(m, Op::Log("CancelPairing"), CALL_TIMEOUT);
                    }
                    self.notice(Action::Pair, Some(&path), err);
                    self.end_job(&path);
                }
            }
            Op::Trust { path, job } => {
                if job {
                    if err.is_none() {
                        if let Some(job) = &mut self.pair {
                            job.stage = Operation::Connecting;
                        }
                        self.connect(&path, true);
                    } else {
                        self.notice(Action::Trust, Some(&path), err);
                        self.end_job(&path);
                    }
                } else {
                    self.set_busy(&path, None);
                    if err.is_some() {
                        self.notice(Action::Trust, Some(&path), err);
                    }
                }
            }
            Op::Connect { path, job } => {
                let ok = err.is_none() || remote.as_deref() == Some(ERROR_ALREADY_CONNECTED);
                self.notice(Action::Connect, Some(&path), if ok { None } else { err });
                if job {
                    self.end_job(&path);
                } else {
                    self.set_busy(&path, None);
                }
            }
            Op::Disconnect(path) => {
                self.set_busy(&path, None);
                self.notice(Action::Disconnect, Some(&path), err);
            }
            Op::Remove { path, job } => {
                if job {
                    if err.is_none() {
                        if let Some(j) = &mut self.pair {
                            j.stage = Operation::Rediscovering;
                        }
                        self.set_busy(&path, Some(Operation::Rediscovering));
                        // the device object is gone; the discovery brings it
                        // back
                        self.sync_discovery();
                    } else {
                        self.notice(Action::Remove, Some(&path), err);
                        self.end_job(&path);
                    }
                } else {
                    self.set_busy(&path, None);
                    self.notice(Action::Remove, Some(&path), err);
                }
            }
        }
    }

    // -- output ---------------------------------------------------------------

    fn snapshot(&self) -> BtState {
        let mut devices: Vec<Device> = self.devices.values().cloned().collect();
        let mut supplies = None;
        for d in devices
            .iter_mut()
            .filter(|d| d.connected && d.battery.is_none())
        {
            let list = supplies.get_or_insert_with(|| power_supplies(&self.opts.roots));
            d.battery = hid_battery(&self.opts.roots, list, &d.address);
        }
        if let Some(job) = &self.pair
            && job.stage == Operation::Rediscovering
        {
            // the device object is gone while it is searched again: keep
            // it listed
            if !devices.iter().any(|d| d.address == job.address) {
                devices.push(Device {
                    path: job.path.clone(),
                    address: job.address.clone(),
                    busy: Some(Operation::Rediscovering),
                    ..Device::default()
                });
            }
        }
        BtState {
            service: self.service.clone(),
            adapters: self.adapters.values().cloned().collect(),
            devices,
            scanning: self.scan || self.auto.is_some(),
            auto_pair: self.auto.is_some(),
            agent: self
                .agent_calls
                .first()
                .map(|c| c.request.clone())
                .or_else(|| self.agent_display.clone()),
            notices: self.notices.iter().cloned().collect(),
        }
    }
}

/// A call to BlueZ.
fn bluez_call(path: &str, interface: &str, member: &str, body: Vec<Value>) -> Message {
    Message::method_call(BLUEZ, path, interface, member).with_body(body)
}

/// The reply to an agent call.
fn agent_reply(call: &Message, kind: &AgentRequestKind, answer: AgentAnswer) -> Message {
    let rejected = || Message::error(call, ERROR_REJECTED, "Rejected");
    match (kind, answer) {
        (AgentRequestKind::PinCode, AgentAnswer::PinCode(pin))
            if (1..=16).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_graphic()) =>
        {
            Message::method_return(call).with_body(vec![Value::Str(pin)])
        }
        (AgentRequestKind::Passkey, AgentAnswer::Passkey(n)) if n <= 999_999 => {
            Message::method_return(call).with_body(vec![Value::U32(n)])
        }
        (
            AgentRequestKind::Confirmation(_)
            | AgentRequestKind::Authorization
            | AgentRequestKind::AuthorizeService(_),
            AgentAnswer::Accept,
        ) => Message::method_return(call),
        _ => rejected(),
    }
}

/// `/org/bluez/hci0/dev_X` → `/org/bluez/hci0`.
fn parent_path(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

fn set<T: PartialEq>(slot: &mut T, value: T, changed: &mut bool) {
    if *slot != value {
        *slot = value;
        *changed = true;
    }
}

/// Applies `Adapter1` properties; whether something changed.
fn apply_adapter(a: &mut Adapter, props: &Value) -> bool {
    let mut changed = false;
    for (k, v) in props.entries() {
        let v = v.unwrap_variant();
        let s = || v.as_str().map(str::to_owned);
        match k.as_str() {
            Some("Address") => {
                if let Some(s) = s() {
                    set(&mut a.address, s, &mut changed);
                }
            }
            Some("Name") => {
                if let Some(s) = s() {
                    set(&mut a.name, s, &mut changed);
                }
            }
            Some("Alias") => {
                if let Some(s) = s() {
                    set(&mut a.alias, s, &mut changed);
                }
            }
            Some(name @ ("Powered" | "Discoverable" | "Pairable" | "Discovering")) => {
                let Some(b) = v.as_bool() else { continue };
                let slot = match name {
                    "Powered" => &mut a.powered,
                    "Discoverable" => &mut a.discoverable,
                    "Pairable" => &mut a.pairable,
                    _ => &mut a.discovering,
                };
                set(slot, b, &mut changed);
            }
            _ => {}
        }
    }
    changed
}

/// Applies `Device1` properties; whether something other than the RSSI
/// changed.
fn apply_device(d: &mut Device, props: &Value) -> bool {
    let mut changed = false;
    for (k, v) in props.entries() {
        let v = v.unwrap_variant();
        let s = || v.as_str().map(str::to_owned);
        match k.as_str() {
            Some("Address") => {
                if let Some(s) = s() {
                    set(&mut d.address, s, &mut changed);
                }
            }
            Some("AddressType") => {
                if let Some(s) = s() {
                    set(&mut d.address_type, s, &mut changed);
                }
            }
            Some("Adapter") => {
                if let Some(s) = s() {
                    set(&mut d.adapter, s, &mut changed);
                }
            }
            Some(name @ ("Name" | "Alias" | "Icon")) => {
                let Some(s) = s() else { continue };
                let slot = match name {
                    "Name" => &mut d.name,
                    "Alias" => &mut d.alias,
                    _ => &mut d.icon,
                };
                set(slot, Some(s), &mut changed);
            }
            Some("Class") => {
                if let Some(c) = v.as_u32() {
                    set(&mut d.class, Some(c), &mut changed);
                }
            }
            Some("Appearance") => {
                if let Some(a) = v.as_u16() {
                    set(&mut d.appearance, Some(a), &mut changed);
                }
            }
            Some("RSSI") => {
                if let Some(r) = v.as_i16() {
                    d.rssi = Some(r);
                }
            }
            Some(name @ ("Paired" | "Trusted" | "Blocked" | "Connected" | "LegacyPairing")) => {
                let Some(b) = v.as_bool() else { continue };
                let slot = match name {
                    "Paired" => &mut d.paired,
                    "Trusted" => &mut d.trusted,
                    "Blocked" => &mut d.blocked,
                    "Connected" => &mut d.connected,
                    _ => &mut d.legacy_pairing,
                };
                set(slot, b, &mut changed);
            }
            _ => {}
        }
    }
    changed
}

/// Drops invalidated `Device1` properties; whether something other than
/// the RSSI changed.
fn invalidate_device(d: &mut Device, names: &Value) -> bool {
    let mut changed = false;
    for n in names.strs() {
        match n {
            "RSSI" => d.rssi = None,
            "Name" => set(&mut d.name, None, &mut changed),
            "Alias" => set(&mut d.alias, None, &mut changed),
            "Icon" => set(&mut d.icon, None, &mut changed),
            "Class" => set(&mut d.class, None, &mut changed),
            "Appearance" => set(&mut d.appearance, None, &mut changed),
            _ => {}
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// sysfs

/// The entries of `/sys/class/power_supply`.
fn power_supplies(roots: &Roots) -> Vec<String> {
    std::fs::read_dir(roots.sys.join("class/power_supply"))
        .map(|dir| {
            dir.filter_map(|e| e.ok()?.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// The kernel's battery level of the HID device `address`: the power
/// supply whose name holds the address in lowercase (`hid-<addr>-battery`
/// of `HID_BATTERY_STRENGTH`, `sony_controller_battery_<addr>`,
/// `ps-controller-battery-<addr>`, `nintendo_switch_controller_battery_<addr>`).
pub fn hid_battery(roots: &Roots, supplies: &[String], address: &str) -> Option<u8> {
    if address.is_empty() {
        return None;
    }
    let needle = address.to_ascii_lowercase();
    let name = supplies.iter().find(|n| n.contains(&needle))?;
    let text = super::read_line(
        &roots
            .sys
            .join("class/power_supply")
            .join(name)
            .join("capacity"),
    )?;
    text.trim().parse::<u8>().ok().filter(|&p| p <= 100)
}

/// `_IOW('H', 201, int)`, `_IOW('H', 202, int)` (`hci_sock.h`).
/// `BTPROTO_HCI`.
const BTPROTO_HCI: u32 = 1;

/// `hciconfig hci<index> reset`, which Main runs before pairing when
/// `bt_reset_before_pair=1`: the controller down then up (`HCIDEVDOWN`,
/// `HCIDEVUP` on a raw HCI socket). Blocks while the controller
/// initializes (about a second).
pub fn reset_controller(index: u16) -> io::Result<()> {
    use crate::core::sys::ioctl::{self, ValueRequest};
    use rustix::net::{AddressFamily, Protocol, SocketFlags, SocketType};
    let protocol = std::num::NonZeroU32::new(BTPROTO_HCI).map(Protocol::from_raw);
    let fd = rustix::net::socket_with(
        AddressFamily::BLUETOOTH,
        SocketType::RAW,
        SocketFlags::CLOEXEC,
        protocol,
    )?;
    let request = |req: ValueRequest| -> io::Result<()> {
        if let Err(e) = ioctl::value(&fd, req, libc::c_int::from(index)) {
            // already up
            if e.raw_os_error() != Some(libc::EALREADY) {
                return Err(e);
            }
        }
        Ok(())
    };
    request(ValueRequest::HciDevDown)?;
    request(ValueRequest::HciDevUp)
}

/// The `hcireset` of MiSTer's `/bin/bluetoothd` wrapper (Main runs it when
/// no adapter shows up 6 s after start): de-authorizes and re-authorizes
/// every USB device that has `<interface>/bluetooth/<hci>`, which makes
/// the kernel probe the dongle again. Returns the number of devices reset.
pub fn reset_usb_adapter(roots: &Roots, hci: &str) -> io::Result<usize> {
    let devices = roots.sys.join("bus/usb/devices");
    let mut n = 0;
    for dev in std::fs::read_dir(&devices)? {
        let dev = dev?.path();
        let Ok(children) = std::fs::read_dir(&dev) else {
            continue;
        };
        let has = children
            .filter_map(Result::ok)
            .any(|c| c.path().join("bluetooth").join(hci).is_dir());
        if has {
            log::info!("Bluetooth: resetting {}", dev.display());
            write_sysfs(&dev.join("authorized"), b"0")?;
            write_sysfs(&dev.join("authorized"), b"1")?;
            n += 1;
        }
    }
    Ok(n)
}

fn write_sysfs(path: &Path, value: &[u8]) -> io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .write_all(value)
}

#[cfg(test)]
mod tests {
    use super::super::dbus::tests::{fixture, private_bus};
    use super::*;
    use std::fs;

    const OWNER: &str = ":1.4";
    const PAD: &str = "/org/bluez/hci0/dev_E4_17_D8_00_00_01";
    const NEW_PAD: &str = "/org/bluez/hci0/dev_98_B6_E9_00_00_06";
    const XBOX: &str = "/org/bluez/hci0/dev_C8_3F_26_00_00_03";
    const PHONE: &str = "/org/bluez/hci0/dev_5C_F3_70_00_00_04";

    /// A client driven by hand: what it sends is recorded with serials.
    struct Harness {
        c: Client,
        sent: Vec<(u32, Message)>,
        serial: u32,
    }

    impl Harness {
        fn new(opts: Options) -> Self {
            let mut h = Self {
                c: Client::new(opts),
                sent: Vec::new(),
                serial: 0,
            };
            h.c.start();
            h.flush();
            h
        }

        /// Connected to a running BlueZ with the fixture's objects.
        fn running(opts: Options) -> Self {
            let mut h = Self::new(opts);
            let owner = h.take_call(dbus::BUS_INTERFACE, "GetNameOwner");
            h.reply(&owner, vec![Value::str(OWNER)]);
            let capability = h.c.opts.capability.as_str();
            let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
            assert_eq!(
                reg.1.body,
                [Value::path(AGENT_PATH), Value::str(capability)]
            );
            h.reply(&reg, vec![]);
            let objs = h.take_call(dbus::OBJECT_MANAGER, "GetManagedObjects");
            let fixture = Message::unmarshal(&fixture("managed-objects.bin")).unwrap();
            h.reply(&objs, fixture.body);
            assert!(h.c.agent_registered);
            assert_eq!(h.c.service, Service::Running);
            h
        }

        fn flush(&mut self) {
            let (sent, serial) = (&mut self.sent, &mut self.serial);
            self.c
                .flush(Instant::now(), &mut |m| {
                    *serial += 1;
                    sent.push((*serial, m.clone()));
                    Ok(*serial)
                })
                .unwrap();
        }

        /// The first sent message `interface.member` not taken yet.
        fn take_call(&mut self, interface: &str, member: &str) -> (u32, Message) {
            let pos = self
                .sent
                .iter()
                .position(|(_, m)| m.is(interface, member))
                .unwrap_or_else(|| panic!("{interface}.{member} not sent: {:?}", self.members()));
            self.sent.remove(pos)
        }

        fn sent_call(&self, interface: &str, member: &str) -> bool {
            self.sent.iter().any(|(_, m)| m.is(interface, member))
        }

        fn members(&self) -> Vec<String> {
            self.sent
                .iter()
                .map(|(_, m)| format!("{:?}", m.member))
                .collect()
        }

        fn deliver(&mut self, mut m: Message) {
            if m.serial == 0 {
                m.serial = 1000;
            }
            self.c.handle_message(m);
            self.flush();
        }

        fn reply(&mut self, call: &(u32, Message), body: Vec<Value>) {
            let mut r = Message::new_return(call.0);
            r.body = body;
            r.sender = Some(OWNER.into());
            self.deliver(r);
        }

        fn fail(&mut self, call: &(u32, Message), name: &str) {
            let mut r = Message::new_return(call.0);
            r.kind = MessageType::Error;
            r.error_name = Some(name.into());
            r.body = vec![Value::str("failed")];
            r.sender = Some(OWNER.into());
            self.deliver(r);
        }

        fn signal(&mut self, path: &str, iface: &str, member: &str, body: Vec<Value>) {
            let mut s = Message::signal(path, iface, member).with_body(body);
            s.sender = Some(OWNER.into());
            self.deliver(s);
        }

        fn changed(&mut self, path: &str, iface: &str, props: Vec<(&str, Value)>) {
            self.signal(
                path,
                dbus::PROPERTIES,
                "PropertiesChanged",
                vec![
                    Value::str(iface),
                    Value::dict_sv(props),
                    Value::Array("s".into(), vec![]),
                ],
            );
        }

        fn command(&mut self, cmd: Command) {
            self.c.handle_command(cmd);
            self.flush();
        }

        fn agent_call(&mut self, member: &str, body: Vec<Value>, sender: &str) -> Message {
            let mut m = Message::method_call(":1.42", AGENT_PATH, AGENT, member).with_body(body);
            m.sender = Some(sender.into());
            m.serial = 77;
            let before = self.sent.len();
            self.deliver(m);
            let replies: Vec<_> = self.sent.drain(before..).map(|(_, m)| m).collect();
            assert!(replies.len() <= 1);
            replies
                .into_iter()
                .next()
                .unwrap_or_else(|| Message::new_return(0))
        }

        fn state(&self) -> BtState {
            self.c.snapshot()
        }
    }

    impl Message {
        fn new_return(reply_serial: u32) -> Self {
            let mut m = Message::signal("/", "a.b", "C");
            m.kind = MessageType::MethodReturn;
            m.path = None;
            m.interface = None;
            m.member = None;
            m.reply_serial = Some(reply_serial);
            m.serial = 900;
            m
        }
    }

    fn opts() -> Options {
        Options {
            roots: Roots::under(Path::new("/nonexistent")),
            ..Options::default()
        }
    }

    #[test]
    fn subscribes_then_loads_the_objects() {
        let mut h = Harness::new(opts());
        let rules: Vec<_> = h
            .sent
            .iter()
            .filter(|(_, m)| m.is(dbus::BUS_INTERFACE, "AddMatch"))
            .map(|(_, m)| m.arg(0).unwrap().as_str().unwrap().to_owned())
            .collect();
        assert_eq!(rules, MATCH_RULES);
        assert_eq!(h.state().service, Service::Connecting);
        let owner = h.take_call(dbus::BUS_INTERFACE, "GetNameOwner");
        assert_eq!(owner.1.body, [Value::str(BLUEZ)]);
        h.reply(&owner, vec![Value::str(OWNER)]);
        let objs = h.take_call(dbus::OBJECT_MANAGER, "GetManagedObjects");
        assert_eq!(objs.1.destination.as_deref(), Some(BLUEZ));
        assert_eq!(objs.1.path.as_deref(), Some("/"));
        let fixture = Message::unmarshal(&fixture("managed-objects.bin")).unwrap();
        h.reply(&objs, fixture.body);
        let s = h.state();
        assert_eq!(s.service, Service::Running);
        let a = s.adapter().unwrap();
        assert_eq!(
            a,
            &Adapter {
                path: "/org/bluez/hci0".into(),
                address: "00:1A:7D:DA:71:13".into(),
                name: "MiSTer".into(),
                alias: "MiSTer".into(),
                powered: true,
                discoverable: false,
                pairable: true,
                discovering: false,
            }
        );
        assert_eq!(a.index(), Some(0));
        assert_eq!(s.devices.len(), 5);
        let pad = s.device(PAD).unwrap();
        assert_eq!(pad.label(), "8BitDo SN30 Pro+");
        assert!(pad.paired && pad.trusted && pad.connected && pad.is_input());
        assert_eq!(pad.class, Some(0x002508));
        assert_eq!(pad.adapter, "/org/bluez/hci0");
        assert_eq!(s.device(XBOX).unwrap().battery, Some(80));
        assert_eq!(s.device(XBOX).unwrap().appearance, Some(964));
        let phone = s.device(PHONE).unwrap();
        assert!(!phone.is_input() && !phone.paired);
        assert_eq!(phone.rssi, Some(-67));
        let unnamed = s.device("/org/bluez/hci0/dev_70_88_6B_00_00_05").unwrap();
        assert_eq!(unnamed.name, None);
        assert_eq!(unnamed.label(), "70-88-6B-00-00-05");
        assert_eq!(unnamed.address_type, "random");
        assert_eq!(s.paired().count(), 3);
    }

    #[test]
    fn bluetoothd_not_running_then_started_then_restarted() {
        let mut h = Harness::new(opts());
        let owner = h.take_call(dbus::BUS_INTERFACE, "GetNameOwner");
        h.fail(&owner, "org.freedesktop.DBus.Error.NameHasNoOwner");
        assert_eq!(h.state().service, Service::NotRunning);
        // signals from anyone are ignored while BlueZ has no owner
        h.changed(
            "/org/bluez/hci0",
            ADAPTER,
            vec![("Powered", Value::Bool(false))],
        );
        assert!(h.state().adapters.is_empty());
        // started
        let mut noc = Message::unmarshal(&fixture("name-owner-changed.bin")).unwrap();
        noc.body = vec![Value::str(BLUEZ), Value::str(""), Value::str(OWNER)];
        h.deliver(noc.clone());
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        h.reply(&reg, vec![]);
        let objs = h.take_call(dbus::OBJECT_MANAGER, "GetManagedObjects");
        let fixture_body = Message::unmarshal(&fixture("managed-objects.bin"))
            .unwrap()
            .body;
        h.reply(&objs, fixture_body.clone());
        assert_eq!(h.state().devices.len(), 5);
        // a NameOwnerChanged forged by someone else is ignored
        let mut forged = noc.clone();
        forged.sender = Some(":1.99".into());
        forged.body = vec![Value::str(BLUEZ), Value::str(OWNER), Value::str("")];
        h.deliver(forged);
        assert_eq!(h.state().service, Service::Running);
        // a pairing in flight when bluetoothd goes away
        h.command(Command::Pair(PHONE.into()));
        let pair = h.take_call(DEVICE, "Pair");
        // Main's `bluetoothd renew`: stopped (the GDBus fixture), then a new owner
        h.deliver(Message::unmarshal(&fixture("name-owner-changed.bin")).unwrap());
        let n = h.state().notices.last().cloned().unwrap();
        assert_eq!(n.error.as_deref(), Some("bluetoothd stopped"));
        let s = h.state();
        assert_eq!(s.service, Service::NotRunning);
        assert!(s.devices.is_empty() && s.adapters.is_empty());
        assert!(!h.c.agent_registered);
        noc.body = vec![Value::str(BLUEZ), Value::str(""), Value::str(":1.5")];
        h.deliver(noc);
        assert!(h.sent_call(AGENT_MANAGER, "RegisterAgent"));
        // the bus answers the old call with NoReply: ignored
        let notices = h.state().notices.len();
        h.fail(&pair, dbus::ERROR_NO_REPLY);
        assert_eq!(h.state().notices.len(), notices);
        assert_eq!(h.state().service, Service::Connecting);
        assert_eq!(h.c.owner.as_deref(), Some(":1.5"));
    }

    #[test]
    fn signals_update_the_model() {
        let mut h = Harness::running(opts());
        h.c.dirty = false;
        // a new device (GDBus fixture)
        h.deliver(Message::unmarshal(&fixture("interfaces-added.bin")).unwrap());
        assert!(h.c.dirty);
        let d = h.state().device(NEW_PAD).cloned().unwrap();
        assert_eq!(d.label(), "Pro Controller");
        assert_eq!(d.rssi, Some(-52));
        assert!(!d.paired);
        // RSSI only: not posted
        h.c.dirty = false;
        h.changed(NEW_PAD, DEVICE, vec![("RSSI", Value::I16(-40))]);
        assert!(!h.c.dirty);
        assert_eq!(h.state().device(NEW_PAD).unwrap().rssi, Some(-40));
        // connected, TxPower invalidated (fixture)
        h.deliver(Message::unmarshal(&fixture("properties-changed.bin")).unwrap());
        assert!(h.c.dirty);
        assert!(h.state().device(NEW_PAD).unwrap().connected);
        // RSSI invalidated at the end of the discovery
        h.signal(
            NEW_PAD,
            dbus::PROPERTIES,
            "PropertiesChanged",
            vec![
                Value::str(DEVICE),
                Value::dict_sv([]),
                Value::Array("s".into(), vec![Value::str("RSSI")]),
            ],
        );
        assert_eq!(h.state().device(NEW_PAD).unwrap().rssi, None);
        // battery (fixture), then removed
        h.deliver(Message::unmarshal(&fixture("battery-changed.bin")).unwrap());
        assert_eq!(h.state().device(XBOX).unwrap().battery, Some(75));
        h.signal(
            "/",
            dbus::OBJECT_MANAGER,
            "InterfacesRemoved",
            vec![
                Value::path(XBOX),
                Value::Array("s".into(), vec![Value::str(BATTERY)]),
            ],
        );
        assert_eq!(h.state().device(XBOX).unwrap().battery, None);
        // the phone removed (fixture)
        h.deliver(Message::unmarshal(&fixture("interfaces-removed.bin")).unwrap());
        assert!(h.state().device(PHONE).is_none());
        // adapter properties
        h.changed(
            "/org/bluez/hci0",
            ADAPTER,
            vec![("Discovering", Value::Bool(true))],
        );
        assert!(h.state().adapter().unwrap().discovering);
        // wrong types are ignored
        h.changed(
            PAD,
            DEVICE,
            vec![("Paired", Value::str("yes")), ("Name", Value::U32(1))],
        );
        assert!(h.state().device(PAD).unwrap().paired);
        // a signal from someone else than BlueZ's owner is ignored
        let mut s = Message::signal(PAD, dbus::PROPERTIES, "PropertiesChanged").with_body(vec![
            Value::str(DEVICE),
            Value::dict_sv([("Connected", Value::Bool(false))]),
            Value::Array("s".into(), vec![]),
        ]);
        s.sender = Some(":1.66".into());
        h.deliver(s);
        assert!(h.state().device(PAD).unwrap().connected);
        // the adapter removed takes its devices along
        h.signal(
            "/",
            dbus::OBJECT_MANAGER,
            "InterfacesRemoved",
            vec![
                Value::path("/org/bluez/hci0"),
                Value::Array("s".into(), vec![Value::str(ADAPTER)]),
            ],
        );
        let s = h.state();
        assert!(s.adapters.is_empty() && s.devices.is_empty());
    }

    #[test]
    fn discovery_starts_and_stops_with_the_menu() {
        let mut h = Harness::running(opts());
        h.command(Command::StartDiscovery);
        let filter = h.take_call(ADAPTER, "SetDiscoveryFilter");
        assert_eq!(filter.1.body, [Value::dict_sv([])]);
        assert_eq!(filter.1.path.as_deref(), Some("/org/bluez/hci0"));
        let start = h.take_call(ADAPTER, "StartDiscovery");
        // asked again while the call is in flight: one call only
        h.command(Command::StartDiscovery);
        assert!(!h.sent_call(ADAPTER, "StartDiscovery"));
        h.reply(&filter, vec![]);
        h.reply(&start, vec![]);
        assert!(h.c.discovery_started);
        assert!(h.state().scanning);
        h.command(Command::StopDiscovery);
        let stop = h.take_call(ADAPTER, "StopDiscovery");
        h.reply(&stop, vec![]);
        assert!(!h.c.discovery_started);
        // a failure is reported and not retried until asked again
        h.command(Command::StartDiscovery);
        let _ = h.take_call(ADAPTER, "SetDiscoveryFilter");
        let start = h.take_call(ADAPTER, "StartDiscovery");
        h.fail(&start, "org.bluez.Error.NotReady");
        assert_eq!(h.state().notices.last().unwrap().action, Action::Discovery);
        assert!(!h.sent_call(ADAPTER, "StartDiscovery"));
        // powered on again: retried
        h.changed(
            "/org/bluez/hci0",
            ADAPTER,
            vec![("Powered", Value::Bool(false))],
        );
        h.changed(
            "/org/bluez/hci0",
            ADAPTER,
            vec![("Powered", Value::Bool(true))],
        );
        let start = h.take_call(ADAPTER, "StartDiscovery");
        // InProgress: this client already discovers
        h.fail(&start, ERROR_IN_PROGRESS);
        assert!(h.c.discovery_started);
        // closing the menu stops it and unregisters the agent, no replies awaited
        h.c.shutdown();
        h.flush();
        let stop = h.take_call(ADAPTER, "StopDiscovery");
        assert!(!stop.1.expects_reply());
        let unreg = h.take_call(AGENT_MANAGER, "UnregisterAgent");
        assert_eq!(unreg.1.body, [Value::path(AGENT_PATH)]);
    }

    #[test]
    fn the_agent_is_registered_again_with_a_new_capability() {
        let mut h = Harness::running(opts());
        // the same capability: nothing sent
        h.command(Command::SetCapability(Capability::DisplayYesNo));
        assert!(!h.sent_call(AGENT_MANAGER, "UnregisterAgent"));
        h.command(Command::SetCapability(Capability::NoInputNoOutput));
        let unreg = h.take_call(AGENT_MANAGER, "UnregisterAgent");
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        assert!(unreg.0 < reg.0, "unregistered first");
        assert_eq!(
            reg.1.body,
            [Value::path(AGENT_PATH), Value::str("NoInputNoOutput")]
        );
        assert!(!h.c.agent_registered);
        h.reply(&unreg, vec![]);
        h.reply(&reg, vec![]);
        assert!(h.c.agent_registered);

        // without bluetoothd, the next registration takes it
        let mut h = Harness::new(opts());
        h.command(Command::SetCapability(Capability::KeyboardOnly));
        assert!(!h.sent_call(AGENT_MANAGER, "RegisterAgent"));
        let owner = h.take_call(dbus::BUS_INTERFACE, "GetNameOwner");
        h.reply(&owner, vec![Value::str(OWNER)]);
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        assert_eq!(
            reg.1.body,
            [Value::path(AGENT_PATH), Value::str("KeyboardOnly")]
        );
    }

    #[test]
    fn quick_capability_changes_register_the_last_one_in_order() {
        let mut h = Harness::running(opts());
        h.command(Command::SetCapability(Capability::NoInputNoOutput));
        let unreg = h.take_call(AGENT_MANAGER, "UnregisterAgent");
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        // two more changes before the reply: nothing sent yet
        h.command(Command::SetCapability(Capability::KeyboardOnly));
        h.command(Command::SetCapability(Capability::DisplayOnly));
        assert!(!h.sent_call(AGENT_MANAGER, "UnregisterAgent"));
        assert!(!h.sent_call(AGENT_MANAGER, "RegisterAgent"));
        h.reply(&unreg, vec![]);
        h.reply(&reg, vec![]);
        // the reply registers the latest one, unregistering first
        let unreg = h.take_call(AGENT_MANAGER, "UnregisterAgent");
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        assert!(unreg.0 < reg.0);
        assert_eq!(
            reg.1.body,
            [Value::path(AGENT_PATH), Value::str("DisplayOnly")]
        );
        h.reply(&unreg, vec![]);
        h.reply(&reg, vec![]);
        assert!(h.c.agent_registered);
        assert!(!h.sent_call(AGENT_MANAGER, "RegisterAgent"));

        // back to the capability in flight before its reply: nothing more
        h.command(Command::SetCapability(Capability::KeyboardDisplay));
        let _ = h.take_call(AGENT_MANAGER, "UnregisterAgent");
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        h.command(Command::SetCapability(Capability::NoInputNoOutput));
        h.command(Command::SetCapability(Capability::KeyboardDisplay));
        h.reply(&reg, vec![]);
        assert!(h.c.agent_registered);
        assert!(!h.sent_call(AGENT_MANAGER, "UnregisterAgent"));
        assert!(!h.sent_call(AGENT_MANAGER, "RegisterAgent"));

        // a failed registration still registers the latest capability
        h.command(Command::SetCapability(Capability::KeyboardOnly));
        let _ = h.take_call(AGENT_MANAGER, "UnregisterAgent");
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        h.command(Command::SetCapability(Capability::DisplayYesNo));
        h.fail(&reg, "org.bluez.Error.AlreadyExists");
        let reg = h.take_call(AGENT_MANAGER, "RegisterAgent");
        assert_eq!(
            reg.1.body,
            [Value::path(AGENT_PATH), Value::str("DisplayYesNo")]
        );
    }

    #[test]
    fn capabilities_by_name() {
        for c in Capability::ALL {
            assert_eq!(Capability::parse(c.as_str()), Some(c));
        }
        assert_eq!(Capability::ALL[0], Capability::default());
        assert_eq!(Capability::parse("displayyesno"), None);
    }

    #[test]
    fn power_and_simple_device_commands() {
        let mut h = Harness::running(opts());
        h.command(Command::SetPowered(false));
        let set = h.take_call(dbus::PROPERTIES, "Set");
        assert_eq!(
            set.1.body,
            [
                Value::str(ADAPTER),
                Value::str("Powered"),
                Value::variant(Value::Bool(false))
            ]
        );
        h.fail(&set, "org.bluez.Error.Failed");
        assert_eq!(h.state().notices.last().unwrap().action, Action::Power);

        h.command(Command::Disconnect(PAD.into()));
        assert_eq!(
            h.state().device(PAD).unwrap().busy,
            Some(Operation::Disconnecting)
        );
        let d = h.take_call(DEVICE, "Disconnect");
        assert_eq!(d.1.path.as_deref(), Some(PAD));
        h.reply(&d, vec![]);
        let n = h.state().notices.last().cloned().unwrap();
        assert_eq!(
            (n.action, n.device.as_deref(), n.error),
            (Action::Disconnect, Some(PAD), None)
        );
        assert_eq!(h.state().device(PAD).unwrap().busy, None);

        h.command(Command::Connect(PAD.into()));
        let c = h.take_call(DEVICE, "Connect");
        h.fail(&c, ERROR_ALREADY_CONNECTED);
        assert_eq!(h.state().notices.last().unwrap().error, None);

        h.command(Command::SetTrusted(PAD.into(), false));
        let t = h.take_call(dbus::PROPERTIES, "Set");
        assert_eq!(
            t.1.body,
            [
                Value::str(DEVICE),
                Value::str("Trusted"),
                Value::variant(Value::Bool(false))
            ]
        );
        h.reply(&t, vec![]);

        h.command(Command::Remove(PAD.into()));
        let r = h.take_call(ADAPTER, "RemoveDevice");
        assert_eq!(r.1.path.as_deref(), Some("/org/bluez/hci0"));
        assert_eq!(r.1.body, [Value::path(PAD)]);
        h.reply(&r, vec![]);
        assert_eq!(h.state().notices.last().unwrap().action, Action::Remove);

        h.command(Command::RemoveAll);
        let removed: Vec<_> = h
            .sent
            .iter()
            .filter(|(_, m)| m.is(ADAPTER, "RemoveDevice"))
            .map(|(_, m)| m.arg(0).unwrap().as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            removed,
            [
                "/org/bluez/hci0/dev_A0_5A_5D_00_00_02",
                "/org/bluez/hci0/dev_C8_3F_26_00_00_03",
                PAD
            ]
        );
    }

    #[test]
    fn pairing_trusts_then_connects() {
        let mut h = Harness::running(opts());
        h.deliver(Message::unmarshal(&fixture("interfaces-added.bin")).unwrap());
        h.command(Command::Pair(NEW_PAD.into()));
        let pair = h.take_call(DEVICE, "Pair");
        assert_eq!(pair.1.path.as_deref(), Some(NEW_PAD));
        assert_eq!(
            h.state().device(NEW_PAD).unwrap().busy,
            Some(Operation::Pairing)
        );
        // the deadline is the pairing timeout
        let deadline =
            h.c.pending
                .iter()
                .find(|p| matches!(p.op, Op::Pair(_)))
                .unwrap()
                .deadline;
        assert!(deadline > Instant::now() + PAIR_TIMEOUT - Duration::from_secs(5));
        // a second pairing is refused
        h.command(Command::Pair(PHONE.into()));
        assert!(
            h.state()
                .notices
                .last()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("InProgress")
        );
        h.changed(NEW_PAD, DEVICE, vec![("Paired", Value::Bool(true))]);
        h.reply(&pair, vec![]);
        let trust = h.take_call(dbus::PROPERTIES, "Set");
        assert_eq!(trust.1.path.as_deref(), Some(NEW_PAD));
        assert_eq!(
            trust.1.body,
            [
                Value::str(DEVICE),
                Value::str("Trusted"),
                Value::variant(Value::Bool(true))
            ]
        );
        h.reply(&trust, vec![]);
        let connect = h.take_call(DEVICE, "Connect");
        h.reply(&connect, vec![]);
        let s = h.state();
        let actions: Vec<_> = s
            .notices
            .iter()
            .map(|n| (n.action, n.error.is_none()))
            .collect();
        assert_eq!(
            actions[actions.len() - 2..],
            [(Action::Pair, true), (Action::Connect, true)]
        );
        assert_eq!(s.device(NEW_PAD).unwrap().busy, None);
        assert!(h.c.pair.is_none());
    }

    #[test]
    fn pairing_timeout_cancels_and_errors_end_the_job() {
        let mut h = Harness::running(opts());
        h.deliver(Message::unmarshal(&fixture("interfaces-added.bin")).unwrap());
        h.command(Command::Pair(NEW_PAD.into()));
        let _pair = h.take_call(DEVICE, "Pair");
        h.c.expire(Instant::now() + PAIR_TIMEOUT + Duration::from_secs(1));
        h.flush();
        let cancel = h.take_call(DEVICE, "CancelPairing");
        assert_eq!(cancel.1.path.as_deref(), Some(NEW_PAD));
        let n = h.state().notices.last().cloned().unwrap();
        assert_eq!(n.action, Action::Pair);
        assert_eq!(n.error.as_deref(), Some("D-Bus timeout"));
        assert!(h.c.pair.is_none());
        // an error reply (GDBus fixture: AuthenticationFailed)
        h.command(Command::Pair(NEW_PAD.into()));
        let pair = h.take_call(DEVICE, "Pair");
        let mut err = Message::unmarshal(&fixture("error-reply.bin")).unwrap();
        err.reply_serial = Some(pair.0);
        h.deliver(err);
        let n = h.state().notices.last().cloned().unwrap();
        assert_eq!(
            n.error.as_deref(),
            Some("org.bluez.Error.AuthenticationFailed: Authentication Failed")
        );
        assert!(!h.sent_call(DEVICE, "CancelPairing"));
        // cancelled by the menu
        h.command(Command::Pair(NEW_PAD.into()));
        let pair = h.take_call(DEVICE, "Pair");
        h.command(Command::CancelPairing(NEW_PAD.into()));
        let _ = h.take_call(DEVICE, "CancelPairing");
        h.fail(&pair, "org.bluez.Error.AuthenticationCanceled");
        assert!(h.c.pair.is_none());
    }

    #[test]
    fn a_paired_device_is_removed_and_paired_again_when_seen() {
        let mut h = Harness::running(opts());
        h.command(Command::Pair(PAD.into()));
        let remove = h.take_call(ADAPTER, "RemoveDevice");
        assert_eq!(remove.1.body, [Value::path(PAD)]);
        h.reply(&remove, vec![]);
        // searching again: the discovery is started for it
        let _ = h.take_call(ADAPTER, "SetDiscoveryFilter");
        let start = h.take_call(ADAPTER, "StartDiscovery");
        h.reply(&start, vec![]);
        h.signal(
            "/",
            dbus::OBJECT_MANAGER,
            "InterfacesRemoved",
            vec![
                Value::path(PAD),
                Value::Array("s".into(), vec![Value::str(DEVICE)]),
            ],
        );
        let s = h.state();
        assert_eq!(s.device(PAD).unwrap().busy, Some(Operation::Rediscovering));
        assert!(!h.sent_call(DEVICE, "Pair"));
        // seen again in pairing mode
        let props = Value::dict_sv([
            ("Address", Value::str("E4:17:D8:00:00:01")),
            ("Name", Value::str("8BitDo SN30 Pro+")),
            ("Icon", Value::str("input-gaming")),
            ("RSSI", Value::I16(-50)),
        ]);
        h.signal(
            "/",
            dbus::OBJECT_MANAGER,
            "InterfacesAdded",
            vec![
                Value::path(PAD),
                Value::Array(
                    "{sa{sv}}".into(),
                    vec![Value::Entry(Box::new((Value::str(DEVICE), props)))],
                ),
            ],
        );
        let pair = h.take_call(DEVICE, "Pair");
        assert_eq!(pair.1.path.as_deref(), Some(PAD));
        // the discovery only ran for the search: stopped
        let stop = h.take_call(ADAPTER, "StopDiscovery");
        h.reply(&stop, vec![]);
        h.reply(&pair, vec![]);
        assert!(h.sent_call(dbus::PROPERTIES, "Set"));
    }

    #[test]
    fn automatic_pairing_takes_input_devices_once() {
        let mut h = Harness::running(opts());
        h.command(Command::AutoPair {
            on: true,
            any_device: false,
        });
        assert!(h.state().auto_pair);
        let start = h.take_call(ADAPTER, "StartDiscovery");
        h.reply(&start, vec![]);
        // the phone shows up: not an input device
        h.changed(PHONE, DEVICE, vec![("RSSI", Value::I16(-60))]);
        assert!(!h.sent_call(DEVICE, "Pair"));
        // a paired pad changes without being discovered: ignored
        h.changed(PAD, DEVICE, vec![("Connected", Value::Bool(false))]);
        assert!(!h.sent_call(ADAPTER, "RemoveDevice"));
        // a new pad in pairing mode
        h.deliver(Message::unmarshal(&fixture("interfaces-added.bin")).unwrap());
        let pair = h.take_call(DEVICE, "Pair");
        assert_eq!(pair.1.path.as_deref(), Some(NEW_PAD));
        h.fail(&pair, "org.bluez.Error.ConnectionAttemptFailed");
        // logged once: further inquiry results do not start it again
        h.changed(NEW_PAD, DEVICE, vec![("RSSI", Value::I16(-30))]);
        assert!(!h.sent_call(DEVICE, "Pair"));
        // the paired pad seen in pairing mode: removed, paired again
        h.changed(PAD, DEVICE, vec![("RSSI", Value::I16(-30))]);
        let _ = h.take_call(ADAPTER, "RemoveDevice");
        // any device
        h.c.pair = None;
        h.command(Command::AutoPair {
            on: true,
            any_device: true,
        });
        h.changed(PHONE, DEVICE, vec![("RSSI", Value::I16(-60))]);
        assert!(h.sent_call(DEVICE, "Pair"));
        // off: discovery stopped
        h.c.pair = None;
        h.command(Command::AutoPair {
            on: false,
            any_device: false,
        });
        assert!(h.sent_call(ADAPTER, "StopDiscovery"));
    }

    #[test]
    fn the_reset_before_pairing_is_decided_on_the_worker() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        // (a real reset is not tried here: it would act on the host)
        fn no() -> bool {
            ASKED.fetch_add(1, Ordering::SeqCst);
            false
        }
        let mut h = Harness::running(Options {
            reset_before_pair: no,
            ..opts()
        });
        h.command(Command::AutoPair {
            on: true,
            any_device: false,
        });
        assert_eq!(ASKED.load(Ordering::SeqCst), 0);
        h.command(Command::ResetBeforePair);
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
        // not asked: no reset, no notice
        assert!(h.state().notices.is_empty());
    }

    #[test]
    fn agent_answers_like_btctl() {
        let mut h = Harness::running(opts());
        // GDBus fixture: RequestConfirmation from BlueZ, accepted
        let mut call = Message::unmarshal(&fixture("request-confirmation.bin")).unwrap();
        call.sender = Some(OWNER.into());
        let before = h.sent.len();
        h.deliver(call);
        let reply = &h.sent[before].1;
        assert_eq!(reply.kind, MessageType::MethodReturn);
        assert_eq!(reply.reply_serial, Some(305));
        assert_eq!(reply.destination.as_deref(), Some(OWNER));

        let r = h.agent_call("RequestPinCode", vec![Value::path(PAD)], OWNER);
        assert_eq!(r.body, [Value::str("0000")]);
        assert_eq!(
            h.state().agent.unwrap().kind,
            AgentRequestKind::DisplayPinCode("0000".into())
        );
        let r = h.agent_call("RequestPasskey", vec![Value::path(PAD)], OWNER);
        assert_eq!(r.body, [Value::U32(0)]);
        let r = h.agent_call("RequestAuthorization", vec![Value::path(PAD)], OWNER);
        assert_eq!(r.kind, MessageType::MethodReturn);
        let r = h.agent_call(
            "AuthorizeService",
            vec![
                Value::path(PAD),
                Value::str("00001124-0000-1000-8000-00805f9b34fb"),
            ],
            OWNER,
        );
        assert_eq!(r.kind, MessageType::MethodReturn);
        let r = h.agent_call(
            "DisplayPasskey",
            vec![Value::path(PAD), Value::U32(123456), Value::U16(2)],
            OWNER,
        );
        assert_eq!(r.kind, MessageType::MethodReturn);
        assert_eq!(
            h.state().agent.unwrap().kind,
            AgentRequestKind::DisplayPasskey {
                passkey: 123456,
                entered: 2
            }
        );
        // paired: the passkey is no longer shown
        h.changed(PAD, DEVICE, vec![("Paired", Value::Bool(true))]);
        assert!(h.state().agent.is_none());
        // someone else than BlueZ
        let r = h.agent_call("RequestPinCode", vec![Value::path(PAD)], ":1.66");
        assert_eq!(r.error_name.as_deref(), Some(dbus::ERROR_ACCESS_DENIED));
        // bad arguments, unknown methods, other paths
        let r = h.agent_call("RequestPinCode", vec![Value::U32(1)], OWNER);
        assert_eq!(r.error_name.as_deref(), Some(dbus::ERROR_INVALID_ARGS));
        let r = h.agent_call("Hack", vec![], OWNER);
        assert_eq!(r.error_name.as_deref(), Some(dbus::ERROR_UNKNOWN_METHOD));
        let mut m = Message::method_call(":1.42", "/other", AGENT, "Cancel");
        m.sender = Some(OWNER.into());
        m.serial = 5;
        let before = h.sent.len();
        h.deliver(m);
        assert_eq!(
            h.sent[before].1.error_name.as_deref(),
            Some(dbus::ERROR_UNKNOWN_METHOD)
        );
        // Introspect and Ping, from anyone
        let mut m = Message::method_call(":1.42", AGENT_PATH, dbus::INTROSPECTABLE, "Introspect");
        m.sender = Some(":1.66".into());
        m.serial = 6;
        let before = h.sent.len();
        h.deliver(m);
        assert!(
            h.sent[before]
                .1
                .arg(0)
                .unwrap()
                .as_str()
                .unwrap()
                .contains("org.bluez.Agent1")
        );
        // Release
        let r = h.agent_call("Release", vec![], OWNER);
        assert_eq!(r.kind, MessageType::MethodReturn);
        assert!(!h.c.agent_registered);
    }

    #[test]
    fn agent_asks_when_not_automatic() {
        let mut h = Harness::running(Options {
            auto_accept: false,
            capability: Capability::KeyboardDisplay,
            ..opts()
        });
        let before = h.sent.len();
        let r = h.agent_call(
            "RequestConfirmation",
            vec![Value::path(PAD), Value::U32(42)],
            OWNER,
        );
        assert_eq!(r, Message::new_return(0)); // no reply yet
        assert_eq!(h.sent.len(), before);
        let req = h.state().agent.unwrap();
        assert_eq!(req.kind, AgentRequestKind::Confirmation(42));
        assert!(req.kind.needs_answer());
        assert_eq!(req.device, PAD);
        h.command(Command::Answer {
            id: req.id,
            answer: AgentAnswer::Accept,
        });
        let reply = h.sent.pop().unwrap().1;
        assert_eq!(
            (reply.kind, reply.reply_serial),
            (MessageType::MethodReturn, Some(77))
        );
        assert!(h.state().agent.is_none());

        h.agent_call("RequestPinCode", vec![Value::path(PAD)], OWNER);
        let req = h.state().agent.unwrap();
        // a PIN must be 1 to 16 printable characters
        h.command(Command::Answer {
            id: req.id,
            answer: AgentAnswer::PinCode("".into()),
        });
        assert_eq!(
            h.sent.pop().unwrap().1.error_name.as_deref(),
            Some(ERROR_REJECTED)
        );

        h.agent_call("RequestPasskey", vec![Value::path(PAD)], OWNER);
        let req = h.state().agent.unwrap();
        h.command(Command::Answer {
            id: req.id,
            answer: AgentAnswer::Passkey(123456),
        });
        assert_eq!(h.sent.pop().unwrap().1.body, [Value::U32(123456)]);

        h.agent_call("RequestAuthorization", vec![Value::path(PAD)], OWNER);
        let req = h.state().agent.unwrap();
        h.command(Command::Answer {
            id: req.id,
            answer: AgentAnswer::Reject,
        });
        assert_eq!(
            h.sent.pop().unwrap().1.error_name.as_deref(),
            Some(ERROR_REJECTED)
        );

        // BlueZ cancels: the request is dropped; a late answer sends nothing
        h.agent_call("RequestAuthorization", vec![Value::path(PAD)], OWNER);
        let req = h.state().agent.unwrap();
        h.agent_call("Cancel", vec![], OWNER);
        assert!(h.state().agent.is_none());
        let before = h.sent.len();
        h.command(Command::Answer {
            id: req.id,
            answer: AgentAnswer::Accept,
        });
        assert_eq!(h.sent.len(), before);

        // closing the menu rejects what is still waiting
        h.agent_call("RequestAuthorization", vec![Value::path(PAD)], OWNER);
        h.c.shutdown();
        h.flush();
        assert!(
            h.sent
                .iter()
                .any(|(_, m)| m.error_name.as_deref() == Some(ERROR_CANCELED))
        );
    }

    #[test]
    fn device_count_is_bounded() {
        let mut h = Harness::running(opts());
        for i in 0..MAX_DEVICES + 10 {
            let path = format!(
                "/org/bluez/hci0/dev_00_00_00_00_{:02X}_{:02X}",
                i / 256,
                i % 256
            );
            let props = Value::dict_sv([("Address", Value::str("00:00:00:00:00:00"))]);
            h.signal(
                "/",
                dbus::OBJECT_MANAGER,
                "InterfacesAdded",
                vec![
                    Value::path(&path),
                    Value::Array(
                        "{sa{sv}}".into(),
                        vec![Value::Entry(Box::new((Value::str(DEVICE), props)))],
                    ),
                ],
            );
        }
        assert_eq!(h.state().devices.len(), MAX_DEVICES);
    }

    #[test]
    fn notices_are_bounded_and_numbered() {
        let mut h = Harness::running(opts());
        for _ in 0..MAX_NOTICES + 3 {
            h.c.notice(Action::Reset, None, None);
        }
        let s = h.state();
        assert_eq!(s.notices.len(), MAX_NOTICES);
        assert!(s.notices.windows(2).all(|w| w[1].id == w[0].id + 1));
        assert_eq!(s.notices.last().unwrap().id, MAX_NOTICES as u64 + 3);
    }

    #[test]
    fn hid_batteries_from_sysfs() {
        let t = tempfile::tempdir().unwrap();
        let roots = Roots::under(t.path());
        let ps = roots.sys.join("class/power_supply");
        for (name, cap) in [
            ("hid-e4:17:d8:00:00:01-battery", "55\n"),
            ("ps-controller-battery-a0:5a:5d:00:00:02", "100\n"),
            ("sony_controller_battery_00:11:22:33:44:55", "bad\n"),
            ("BAT0", "90\n"),
        ] {
            fs::create_dir_all(ps.join(name)).unwrap();
            fs::write(ps.join(name).join("capacity"), cap).unwrap();
        }
        let list = power_supplies(&roots);
        assert_eq!(list.len(), 4);
        assert_eq!(hid_battery(&roots, &list, "E4:17:D8:00:00:01"), Some(55));
        assert_eq!(hid_battery(&roots, &list, "A0:5A:5D:00:00:02"), Some(100));
        assert_eq!(hid_battery(&roots, &list, "00:11:22:33:44:55"), None);
        assert_eq!(hid_battery(&roots, &list, "99:99:99:99:99:99"), None);
        assert_eq!(hid_battery(&roots, &list, ""), None);
        // the snapshot fills it for connected devices without Battery1
        let mut h = Harness::running(Options {
            roots: roots.clone(),
            ..opts()
        });
        assert_eq!(h.state().device(PAD).unwrap().battery, Some(55));
        // not connected: not read
        h.changed(PAD, DEVICE, vec![("Connected", Value::Bool(false))]);
        assert_eq!(h.state().device(PAD).unwrap().battery, None);
        assert_eq!(
            h.state()
                .device("/org/bluez/hci0/dev_A0_5A_5D_00_00_02")
                .unwrap()
                .battery,
            None
        );
    }

    #[test]
    fn usb_adapter_reset_toggles_authorized() {
        let t = tempfile::tempdir().unwrap();
        let roots = Roots::under(t.path());
        let usb = roots.sys.join("bus/usb/devices");
        // the dongle: 1-1 with its interface 1-1:1.0 holding hci0
        fs::create_dir_all(usb.join("1-1/1-1:1.0/bluetooth/hci0")).unwrap();
        fs::write(usb.join("1-1/authorized"), "1").unwrap();
        fs::create_dir_all(usb.join("1-2/1-2:1.0")).unwrap();
        fs::write(usb.join("1-2/authorized"), "1").unwrap();
        fs::create_dir_all(usb.join("usb1")).unwrap();
        assert_eq!(reset_usb_adapter(&roots, "hci0").unwrap(), 1);
        // a regular file keeps the last value written
        assert_eq!(fs::read_to_string(usb.join("1-1/authorized")).unwrap(), "1");
        assert_eq!(reset_usb_adapter(&roots, "hci1").unwrap(), 0);
        assert!(reset_usb_adapter(&Roots::under(&t.path().join("none")), "hci0").is_err());
    }

    #[test]
    fn hci_ioctl_numbers_and_capabilities() {
        // _IOW('H', 201, int) and _IOW('H', 202, int)
        let iow = |nr: u32| (1u32 << 30) | (4 << 16) | ((b'H' as u32) << 8) | nr;
        use crate::core::sys::ioctl::ValueRequest;
        assert_eq!(ValueRequest::HciDevUp as u32, iow(201));
        assert_eq!(ValueRequest::HciDevDown as u32, iow(202));
        assert_eq!(Capability::default().as_str(), "DisplayYesNo");
        assert_eq!(Capability::NoInputNoOutput.as_str(), "NoInputNoOutput");
        assert_eq!(parent_path(PAD), "/org/bluez/hci0");
        assert_eq!(
            Adapter {
                path: "/org/bluez/hci12".into(),
                ..Adapter::default()
            }
            .index(),
            Some(12)
        );
    }

    #[test]
    fn fuzzed_signals_and_calls_never_panic() {
        // random BlueZ-shaped messages through the state machine
        use super::super::dbus::tests::{Rng, random_value};
        let mut rng = Rng::new(99);
        let mut h = Harness::running(opts());
        let members = [
            (dbus::OBJECT_MANAGER, "InterfacesAdded"),
            (dbus::OBJECT_MANAGER, "InterfacesRemoved"),
            (dbus::PROPERTIES, "PropertiesChanged"),
            (AGENT, "RequestPinCode"),
            (AGENT, "DisplayPasskey"),
        ];
        let paths = [PAD, NEW_PAD, "/org/bluez/hci0", AGENT_PATH, "/"];
        for i in 0..super::super::dbus::tests::fuzz_iterations() / 4 {
            let (iface, member) = members[rng.below(members.len())];
            let body: Vec<Value> = (0..rng.below(4))
                .map(|_| random_value(&mut rng, 3))
                .collect();
            let path = paths[rng.below(paths.len())];
            let mut m = if iface == AGENT {
                Message::method_call(":1.42", path, iface, member)
            } else {
                Message::signal(path, iface, member)
            }
            .with_body(body);
            m.sender = Some(OWNER.into());
            m.serial = i as u32 + 1;
            h.deliver(m);
            h.sent.clear();
            let _ = h.state();
        }
    }

    /// The whole thing on a real `dbus-daemon` with a fake bluetoothd
    /// owning `org.bluez`.
    #[test]
    fn end_to_end_on_a_private_bus() {
        let Some(bus) = private_bus() else {
            return;
        };
        let address = bus.address.clone();
        let mut bluez = Connection::open(&address).unwrap();
        bluez
            .call(
                &Message::method_call(
                    dbus::BUS_NAME,
                    dbus::BUS_PATH,
                    dbus::BUS_INTERFACE,
                    "RequestName",
                )
                .with_body(vec![Value::str(BLUEZ), Value::U32(4)]),
                Duration::from_secs(5),
            )
            .unwrap();
        let objects = Message::unmarshal(&fixture("managed-objects.bin"))
            .unwrap()
            .body;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let fake = {
            let (stop, calls) = (Arc::clone(&stop), Arc::clone(&calls));
            std::thread::spawn(move || {
                let mut got = Vec::new();
                let mut agent_owner = None;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    bluez.read(&mut got).unwrap();
                    for m in got.drain(..) {
                        if m.kind != MessageType::MethodCall {
                            continue;
                        }
                        let member = m.member.clone().unwrap_or_default();
                        calls.lock().unwrap().push(member.clone());
                        let mut reply = Message::method_return(&m);
                        match member.as_str() {
                            "GetManagedObjects" => reply.body = objects.clone(),
                            "RegisterAgent" => agent_owner = m.sender.clone(),
                            "Pair" => {
                                // ask the agent first, as bluetoothd does
                                let ask = Message::method_call(
                                    agent_owner.as_deref().unwrap(),
                                    AGENT_PATH,
                                    AGENT,
                                    "RequestConfirmation",
                                )
                                .with_body(vec![Value::path(PAD), Value::U32(123456)]);
                                let answer = bluez.call(&ask, Duration::from_secs(5));
                                assert!(answer.is_ok(), "{answer:?}");
                                let changed =
                                    Message::signal(PAD, dbus::PROPERTIES, "PropertiesChanged")
                                        .with_body(vec![
                                            Value::str(DEVICE),
                                            Value::dict_sv([("Paired", Value::Bool(true))]),
                                            Value::Array("s".into(), vec![]),
                                        ]);
                                bluez.send(&changed).unwrap();
                            }
                            _ => {}
                        }
                        bluez.send(&reply).unwrap();
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
        };
        let bt = Bluetooth::start(
            Options {
                address: Some(address),
                ..opts()
            },
            None,
        )
        .unwrap();
        let wait_for = |what: &str, f: &dyn Fn(&BtState) -> bool| -> BtState {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(s) = bt.take()
                    && f(&s)
                {
                    return s;
                }
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let s = wait_for("running", &|s| s.service == Service::Running);
        assert_eq!(s.devices.len(), 5);
        bt.send(Command::Pair(
            "/org/bluez/hci0/dev_A0_5A_5D_00_00_02".into(),
        ));
        // paired device: removed first
        wait_for("removal", &|s| {
            s.device("/org/bluez/hci0/dev_A0_5A_5D_00_00_02")
                .is_some_and(|d| d.busy == Some(Operation::Rediscovering))
        });
        bt.send(Command::CancelPairing(
            "/org/bluez/hci0/dev_A0_5A_5D_00_00_02".into(),
        ));
        // an unpaired device: Pair (the agent answers BlueZ), Trust, Connect
        bt.send(Command::Pair(PHONE.into()));
        let s = wait_for("pairing done", &|s| {
            s.notices
                .iter()
                .any(|n| n.action == Action::Connect && n.device.as_deref() == Some(PHONE))
        });
        assert!(
            s.notices
                .iter()
                .any(|n| n.action == Action::Pair && n.error.is_none())
        );
        drop(bt);
        // the calls sent when the menu closes reach the fake bluetoothd
        let deadline = Instant::now() + Duration::from_secs(10);
        while !calls.lock().unwrap().iter().any(|c| c == "UnregisterAgent") {
            assert!(Instant::now() < deadline, "UnregisterAgent not received");
            std::thread::sleep(Duration::from_millis(2));
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        fake.join().unwrap();
        let calls = calls.lock().unwrap().clone();
        for expected in [
            "RegisterAgent",
            "GetManagedObjects",
            "RemoveDevice",
            "StartDiscovery",
            "Pair",
            "Set",
            "Connect",
            "StopDiscovery",
            "UnregisterAgent",
        ] {
            assert!(
                calls.iter().any(|c| c == expected),
                "{expected} not in {calls:?}"
            );
        }
    }

    #[test]
    fn unreachable_bus_is_reported() {
        let t = tempfile::tempdir().unwrap();
        let bt = Bluetooth::start(
            Options {
                address: Some(format!("unix:path={}", t.path().join("nobus").display())),
                ..opts()
            },
            None,
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let s = loop {
            if let Some(s) = bt.take() {
                break s;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(matches!(s.service, Service::Failed(_)));
        while !bt.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
