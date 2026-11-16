---
type: Porting Notes
title: "Porting notes: Bluetooth on MiSTer Linux (src/app/mister/system/{dbus,bluetooth}.rs)"
description: The in-tree D-Bus client and the BlueZ backend of the MiSTer Bluetooth menus (adapters, power, discovery, pairing agent, pair/trust/connect/remove, batteries), their cost, robustness and coexistence with Main_MiSTer's own Bluetooth handling, wave 4 of the system integration.
tags: [porting, mister, system, bluetooth, dbus, bluez, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-16T14:32:13Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: image, resource: "https://github.com/MiSTer-devel/Linux_Image_creator_MiSTer/tree/f86912bf2b1889489f323874248811864fd45f81", title: "Linux_Image_creator_MiSTer at f86912b (addon.tar: /usr/sbin/btctl, /usr/sbin/btpair, /bin/bluetoothd, /etc/bluetooth/main.conf; rootfs: dbus system.conf, dbus-1/system.d/bluetooth.conf)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp", title: "Main_MiSTer menu.cpp (BT icon, hcireset, MENU_BTPAIR)" }
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/input.cpp", title: "Main_MiSTer input.cpp (bt_auto_disconnect)" }
  - { id: bluez, resource: "https://github.com/bluez/bluez/tree/5.61/doc", title: "BlueZ 5.61 D-Bus API (adapter-api.txt, device-api.txt, agent-api.txt, battery-api.txt)" }
  - { id: dbus-spec, resource: "https://dbus.freedesktop.org/doc/dbus-specification.html", title: "D-Bus Specification 0.41" }
  - { id: kernel, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/tree/3726e2ebac45f7856892f418be01d821d1d72345", title: "Linux-Kernel_MiSTer MiSTer-v6.18 at 3726e2e (MiSTer_defconfig, include/net/bluetooth/hci_sock.h)" }
---

# Scope

Wave 4 of the [system integration study](../research/mister-system.md)[^study]:
the backend the "CONTROLLER & BLUETOOTH SETTINGS" menus will call (the
owner's decision: Bluetooth pairing is done in MiSTerStation[^decisions]). The
menus call it (`src/app/guis/mister/bluetooth.rs`); its size in the binary
is under [Binary size](#binary-size). Built on the
[foundations](mister-system.md)[^foundations] (`Worker`, `Roots`),
behind the `mister-system` feature like them.

| File | Content |
|---|---|
| `dbus.rs` | the minimal D-Bus client: `Connection`, `Message`, `Value`, signature and object-path checks, bus addresses |
| `bluetooth.rs` | BlueZ: `Bluetooth` (the menu's handle), `Command`, `BtState` and its model, the pairing agent, `reset_controller`, `reset_usb_adapter`, `hid_battery` |
| `tests/fixtures/mister-system/dbus/*.bin` | D-Bus messages written by GLib's GDBus (see [Tests](#tests)) |

# How MiSTer does Bluetooth

From the Linux image[^image] and Main_MiSTer[^main-menu][^main-input]:

* `S45bluetooth` runs `/bin/bluetoothd`, a shell wrapper: it creates and
  mounts `/media/fat/linux/bluetooth` (a 2 MiB ext4 image) on
  `/var/lib/bluetooth` with `sync,dirsync`, then starts
  `/usr/libexec/bluetooth/bluetoothd -n -E -C` (BlueZ 5.61).
  `main.conf`: `Name = MiSTer`, `FastConnectable`, `Privacy = off`,
  `JustWorksRepairing = always`, `AutoEnable = true`.
* The system bus listens on `/run/dbus/system_bus_socket`, `EXTERNAL`
  authentication only. `bluetooth.conf` lets root own `org.bluez` and call
  the agent interfaces, and anyone call `org.bluez`.
* Main's OSD: F11 or a long press opens "BT Pairing", which optionally runs
  `hciconfig hci0 reset` (`bt_reset_before_pair`) then `popen("/usr/sbin/btpair")`
  (a bash script that runs `btctl pair`). Cancel sends `SIGINT` to
  `btpair btctl`; Backspace runs `/bin/bluetoothd renew` (stop, delete the
  pairing image, start: every pairing forgotten).
* `btctl` (Python, dbus-python):
  1. `GetManagedObjects`, the first adapter.
  2. `RegisterAgent("/test/agent", "KeyboardDisplay" | "DisplayOnly")`:
     PIN `0000` ("Type 0000 and <Enter>"), passkey 0, every
     confirmation and authorization accepted.
  3. `SetDiscoveryFilter({})`, `StartDiscovery`.
  4. For each `Device1` seen through `InterfacesAdded` or
     `PropertiesChanged` once it has a name, an address and an icon
     ("logged" once): an input device (`Icon` starts with `input-`) is
     paired, others are skipped.
  5. A device already paired is removed first (`RemoveDevice`), then
     awaited again (a change carrying its address).
  6. `Pair()` with a 60 s timeout (`NoReply`: `CancelPairing`), then
     `Trusted = true`, then `Connect()`; then back to 4.
  7. `StopDiscovery` on exit.
* Main's input layer disconnects idle Bluetooth pads after
  `bt_auto_disconnect` minutes with `btctl disconnect <mac>`
  (`input.cpp`); its menu polls `hci_get_route(0)` every 3 s for the BT
  icon and runs `/bin/bluetoothd hcireset &` (USB re-authorization of the
  dongle) when no adapter showed up 6 s after start.
* The kernel has `BT_HIDP`, `UHID`, `HID_BATTERY_STRENGTH` and the Sony,
  PlayStation, Nintendo, Microsoft and Steam HID drivers[^kernel].

# D-Bus client (`dbus.rs`)

The study rejected `zbus` (+1.12 MB, an async executor) and libdbus-based
crates (C)[^study].

* **Connection**: `Connection::system()` (`DBUS_SYSTEM_BUS_ADDRESS`, else
  `/run/dbus/system_bus_socket`) or `Connection::open(address)`
  (`unix:path=`, `unix:abstract=`, `%xx` escapes, `;` alternatives). The
  handshake is `\0AUTH EXTERNAL <hex(euid)>`, `OK <guid>`, `BEGIN`
  (5 s timeout), then `Hello` gives the unique name.
* **I/O model**: writes block with a 5 s timeout (messages are a few
  hundred bytes). `read(&mut Vec<Message>)` never blocks: it reads the
  socket chunk by chunk (16 KiB, `recv(MSG_DONTWAIT)`) and parses each
  complete message, so a worker sleeps in `poll(2)` on `as_fd()`.
  `call(msg, timeout)` is a blocking call with a deadline that queues the
  other messages it reads, for the handshake and the tests only.
* **Messages**: the four types, every header field, flags; marshalled
  little-endian (as libdbus on ARM), unmarshalled in both byte orders.
  `Message::error`/`method_return` build replies, `standard_reply` answers
  `Peer.Ping` and `Introspect`.
* **Values**: every type of the specification (`y b n q i u x t d s o g h
  v a ( ) { }`)[^dbus-spec]; `ay` is kept as bytes. Writing is driven by the
  signature, so a value that does not fit it is an error, not a broken
  message.

## Robustness of the unmarshaller

The client runs as root and parses what another process wrote. The rules
(those of the specification and libdbus, tightened where noted):

* Every length and offset is checked against the message (no index can
  go out of bounds; arithmetic is checked); `MAX_MESSAGE` = 1 MiB (the
  specification allows 128 MiB): a bigger message is read and dropped
  chunk by chunk without being buffered, so the receive buffer stays
  below 1 MiB + 16 KiB.
* Padding must be zero; booleans 0 or 1; strings NUL-terminated, UTF-8,
  without NUL; object paths and signatures validated (255 bytes, 32
  nested arrays, 32 nested structs, dict entries only in arrays with a
  basic key); a variant holds exactly one type.
* Containers (arrays, structs, dict entries, variants) nest at most
  `MAX_DEPTH` = 32 deep (the specification: 64): BlueZ never exceeds 7, and
  it bounds the recursion to a few kilobytes of the worker's 64 KiB stack.
* Arrays end exactly at their length; the body ends exactly at the body
  length; required header fields per type; duplicate header fields
  rejected; unknown header fields ignored; `UNIX_FDS` > 0 rejected (no
  descriptor passing is negotiated).
* Memory: each array element consumes at least one byte of the message,
  so the parsed tree is bounded by the message size (`ay` stays a byte
  vector; the worst case, an array of 4-byte values, is about 10 times the
  message).
* A malformed message is logged and dropped; only a broken frame header
  (byte order, version) closes the connection, since the stream can no
  longer be resynchronized.

# BlueZ backend (`bluetooth.rs`)

## API for the menus

| Call | Thread | Blocks | Cost |
|---|---|---|---|
| `Bluetooth::start(Options, waker)` | GUI, when the menu is pushed | no (creates an `eventfd`, spawns the worker) | 1 thread (64 KiB stack), 1 `eventfd` |
| `bt.send(Command)` | GUI | no (queue + `eventfd` write) | |
| `bt.take() -> Option<BtState>` | GUI `update()` | no | the state is moved, not copied |
| drop | GUI, when the menu is popped | joins the worker (a few writes, bounded by the 5 s write timeout) | everything closed |
| `reset_controller(index)` | worker (`Command::ResetController`) | about a second (controller init) | one raw HCI socket |
| `reset_usb_adapter(roots, "hci0")` | worker or a one-off | sysfs writes | |
| `hid_battery(roots, list, address)` | worker | sysfs read | |

`Options`: bus address (tests), `Roots` (`/sys`), `Capability` (default
`DisplayYesNo`), `auto_accept` (default `true`, `btctl`'s agent),
`pin_code` (default `0000`), `reset_before_pair` (a `fn() -> bool`,
default never: the menus give one reading Main's `bt_reset_before_pair`
from the INI, which `Command::ResetBeforePair` calls on the worker so the
SD card is never read on the GUI thread; wave 6).

`BtState` (posted after each change): `service` (`Connecting`, `Running`,
`NotRunning` when `org.bluez` has no owner, `Failed` when the bus is
unreachable: the worker has stopped), `adapters`, `devices` (path order;
each with address, name, alias, icon, class, appearance, paired, trusted,
blocked, connected, RSSI, battery and `busy`: the operation in progress),
`scanning`, `auto_pair`, `agent` (the request to show) and the last 16
`notices` (`id`, `action`, device, error or success) for toasts.

`Command`s: `SetPowered`, `StartDiscovery`/`StopDiscovery`,
`AutoPair { on, any_device }` (`btctl pair`), `Pair` (pair, trust,
connect), `CancelPairing`, `Connect`, `Disconnect`, `SetTrusted`, `Remove`,
`RemoveAll`, `Answer { id, AgentAnswer }`, `ResetController`,
`ResetBeforePair` (`ResetController` when `Options::reset_before_pair`
says so), `Refresh`, `SetCapability` (the agent unregistered and
registered again with another IO capability, in that order on the bus;
while a registration awaits its reply nothing is sent, and the reply
registers again with the latest capability, so quick changes never send
a second `RegisterAgent` BlueZ would refuse (wave-1 review, finding 2);
the requests it was asking are answered `Canceled`; without bluetoothd,
the next registration uses it). BLUETOOTH's PAIRING AGENT sends it, and
A on a device being paired sends `CancelPairing` (see the
[menus notes](mister-system-menus.md)). `Capability::ALL` and
`Capability::parse` (BlueZ's names) serve the setting
`MiSTerBluetoothAgent`.

## Worker

The worker connects, sends the four `AddMatch` rules (signals of
`org.bluez` only, plus `NameOwnerChanged` for `org.bluez`), then
`GetNameOwner(org.bluez)`; with an owner, `RegisterAgent` and
`GetManagedObjects`. Then it sleeps in `poll(2)` on the bus socket and the
command `eventfd`, with a timeout only while a call is in flight (its
deadline: 60 s for `Pair`, 25 s otherwise). Every call is asynchronous: a
pending call table matches replies by serial, so the agent can answer
BlueZ while `Pair()` is in flight, and closing the menu never waits for a
reply.

The state machine (`Client`) does no I/O: messages and commands in,
messages out. That is what the unit tests drive.

* **Sender checks**: signals and agent calls are accepted only from
  BlueZ's current unique name (`GetNameOwner`, then `NameOwnerChanged`);
  `NameOwnerChanged` only from the bus. Agent calls from anyone else get
  `AccessDenied`.
* **bluetoothd restarts** (Main's `renew`, a crash): `NameOwnerChanged`
  clears the model (`NotRunning`); the new owner gets the agent, the
  objects and the discovery again.
* **Discovery**: started (`SetDiscoveryFilter({})`, `StartDiscovery`, as
  `btctl`) while the menu scans, auto-pairs or waits for a removed
  device; stopped otherwise and when the menu closes. `InProgress` means
  this client already discovers. A failure (adapter off) is reported once
  and retried only when asked again or when the adapter is powered on;
  powering off drops the discovery (bluetoothd forgets its clients).
* **Pairing** follows `btctl` (one at a time): a paired device is removed
  and paired again when seen; `Pair()` (60 s, then `CancelPairing`),
  `Trusted = true`, `Connect()`. Each step's result is a notice.
* **Agent** (`org.bluez.Agent1`[^bluez]), at `/misterstation/agent`: with `auto_accept`, `btctl`'s
  answers (PIN `0000`, shown as "type 0000 and Enter"; passkey 0;
  confirmations and authorizations accepted); otherwise each request
  waits in `BtState::agent` for `Command::Answer` (a PIN is 1 to 16
  printable characters, a passkey at most 999999). `DisplayPasskey` and
  `DisplayPinCode` are shown until the device is paired or BlueZ calls
  `Cancel`. Requests still waiting when the menu closes are answered
  `Canceled`. `Introspect` and `Peer.Ping` are answered.
* **Batteries**: `Battery1.Percentage` (BLE pads such as the Xbox
  controller), else the kernel power supply whose name holds the address
  (`hid-<addr>-battery`, `sony_controller_battery_<addr>`,
  `ps-controller-battery-<addr>`, `nintendo_switch_controller_battery_<addr>`),
  read for connected devices when a state is posted (one directory
  listing and one small sysfs read per such device; power supplies have no
  event channel without a uevent socket, so `Command::Refresh` re-reads).
* **Bounds**: at most 256 devices (newly discovered unpaired devices past
  that are ignored), 16 notices.

## Coexistence with Main_MiSTer

MiSTerStation never starts, stops or reconfigures bluetoothd and writes no
file: bluetoothd keeps writing the pairing image as it does for `btctl`.

* **Pads paired here work in cores right away**: Main's input layer opens
  every evdev device, Bluetooth ones included; mappings stay Main's.
* **`bt_auto_disconnect`**: Main keeps disconnecting idle pads with
  `btctl disconnect`; the menu sees `Connected = false`.
* **`bt_reset_before_pair`**: the pairing menu reads it (`ini.rs`) and
  sends `Command::ResetController` before `AutoPair`, as Main does before
  `btpair` (`HCIDEVDOWN` then `HCIDEVUP` on hci0, what `hciconfig hci0
  reset` does).
* **Main's own BT Pairing** (F11, a long OSD press) can run while a
  MiSTerStation menu is open behind the OSD: two discovery clients
  (BlueZ counts them, discovery stays on until both stop) and two agents
  (BlueZ uses the agent of the connection that called `Pair()`, so each
  answers its own pairings). `btctl` removes and re-pairs any input
  device it sees in pairing mode, so both may try the same pad; the loser
  gets `InProgress`, `AlreadyExists` or `AuthenticationCanceled`, shown as
  a notice. There is no lock to share with `btctl`.
* **Main's `renew`** (Backspace in its BT Pairing) restarts bluetoothd:
  handled as a restart (above).
* **Main's `hcireset`** (no adapter 6 s after Main starts) and its 3 s
  `hci_get_route` poll are Main's; `reset_usb_adapter` offers the same USB
  re-authorization to the menus, for a dongle that did not come up.
* **No default agent**: like `btctl`, the agent is not requested as the
  default one, so pairings started from a device (rare for pads) use
  bluetoothd's default handling, and Main's pairing is unaffected when the
  menu closes.

## Deviations from `btctl` and choices

* **Capability `DisplayYesNo`** (`btctl`: `KeyboardDisplay` on a
  terminal, `DisplayOnly` from Main's menu): the screen can show a
  passkey and the pad can answer yes or no. Pads pair with Just Works as
  before; passkey keyboards get `DisplayPasskey`; legacy devices still
  get `RequestPinCode`. `NoInputNoOutput` (Batocera's agent) would refuse
  keyboards that require MITM protection; it and `btctl`'s capabilities
  are BLUETOOTH's PAIRING AGENT expert choices.
* **Automatic pairing only takes discovered devices**: a change carrying
  `RSSI` (an inquiry result) or a new device object. `btctl` takes any
  `Device1` change, so a paired pad reconnecting during its pairing mode
  is removed and never seen again (it is not in pairing mode).
* **`AlreadyExists`** from `Pair()` and **`AlreadyConnected`** from
  `Connect()` count as success (`btctl` prints "Failed!").
* **"Pair any device"** (`AutoPair { any_device: true }`, asked by the
  study): devices without an icon are taken once they have a name.
* **Forget all** removes each paired or trusted device with
  `RemoveDevice`; Main's `renew` deletes the image and restarts the
  daemon, which needs the init script.
* The agent lives at `/misterstation/agent` (`/test/agent` in `btctl`).
* RSSI-only changes do not post a state (discovery sends several per
  second); the RSSI is current in the next posted state.

# Cost

| State | Threads | fds | Timers | Reads | Writes |
|---|---|---|---|---|---|
| Feature off | not compiled | | | | |
| No Bluetooth menu open | 0 | 0 | 0 | 0 | 0 |
| Bluetooth menu open, idle | 1 worker (64 KiB stack), asleep in `poll` | 1 bus socket, 1 `eventfd` | 0 | 0 | 0 |
| Opening | same | same | 0 | `GetManagedObjects` (5 KB with 5 devices, measured on the fixture; 2 to 20 KB, estimate) | 0 |
| Discovering | same | same | 0 | a signal per inquiry result (a few hundred bytes); one posted state per non-RSSI change (a clone of the model: about 300 B per device) | 0 |
| A call in flight | same | same | its deadline only | | |
| State posted with connected pads without `Battery1` | | | | one `/sys/class/power_supply` listing + one sysfs read per pad (RAM) | |

Memory while open: the receive buffer (16 KiB, up to one message), the
model (about 300 B per device, at most 256 devices), the posted state.
bluetoothd itself writes a few small synchronous files per pairing on the
ext4 image (`sync,dirsync`).

## Binary size

Measured on the release ARM build (`armv7-unknown-linux-musleabihf`,
`--no-default-features --features mister-system`, fat LTO, stripped):

* as committed, nothing references the modules yet: **+128 bytes**
  (6,591,864 without them, 6,591,992 with them);
* with a call site that keeps the whole API alive (`Bluetooth::start`,
  every command, `reset_usb_adapter`): **+123,488 bytes** (6,591,992 to
  6,715,480; `.text` +117 KB, `.rodata` +5 KB). By symbol (unstripped
  build): the D-Bus client about 33 KB, the BlueZ state machine and
  worker about 74 KB (opt-level 3 inlines most of `Client` into the
  worker loop), BTree instantiations about 9 KB of it. The study
  estimated 40 to 80 KB for the D-Bus client, which holds; `rustbus` was
  +110 KB and `zbus` +1.12 MB for the client alone.

No dependency was added.

# Tests

37 unit tests (`dbus` 18, `bluetooth` 19), on the host and
under `qemu-arm` (`scripts/test-arm.sh`):

* **Fixtures** (`tests/fixtures/mister-system/dbus/`), written by GLib's
  GDBus (`Gio.DBusMessage.to_blob`), an independent marshaller, from
  BlueZ-shaped content (no real device data): a `GetManagedObjects`
  reply (adapter, 8BitDo, DualSense, Xbox with `Battery1`, a phone with
  `ManufacturerData`/`ServiceData`, an unnamed LE device) in both byte
  orders, `InterfacesAdded`, `InterfacesRemoved`, two
  `PropertiesChanged`, an agent `RequestConfirmation`, an error reply and
  `NameOwnerChanged`. Generated with
  `python3 -I gen_fixtures.py tests/fixtures/mister-system/dbus` (kept out
  of the repository; the files are the reference).
* **Wire format**: `Hello` byte for byte as libdbus writes it; every type
  round-trips; values that do not fit their signature are refused.
* **Malformed input**: hand-made cases (byte order, type, version, serial
  0, truncation, trailing bytes, missing or duplicate header fields, wrong
  field types, booleans, UTF-8, NULs, padding, `UNIX_FDS`, nesting past 32).
* **Fuzzing**: mutated fixtures (bit flips, byte changes, insertions,
  removals, truncations, length words set to 0, 1, 0xFF, 2^26, 2^31-1,
  2^32-1) and random bytes with plausible headers, through the frame and
  message parsers; anything that parses must write back to the same
  bytes. 4,000 cases per test by default;
  `MISTERSTATION_FUZZ_ITERATIONS=5000000` ran clean. Random values of
  random types (depth 4) round-trip (property test). Random BlueZ-shaped
  signals and agent calls go through the state machine.
* **Connections**: a socket pair with a fake bus (handshake, queued
  signals during a call, an oversized message skipped, a malformed one
  dropped, end of stream), a rejected authentication, a call timeout, an
  unreachable bus.
* **Real bus**: when `dbus-daemon` is installed (Debian package
  `dbus-daemon`), a private bus checks every message we send, routes calls
  between two of our connections and applies our match rules. The
  end-to-end test runs `Bluetooth` against a fake bluetoothd that owns
  `org.bluez` on that bus (it asks our agent during `Pair()`); without
  `dbus-daemon` these two tests are skipped with a note.
* **State machine**: loading, bluetoothd absent then started then
  restarted, forged senders, every signal, RSSI-only updates not posted,
  discovery start/stop/failure/`InProgress`/power cycle, each command,
  pairing (trust, connect), timeout with `CancelPairing`, error replies,
  cancel, re-pairing of a paired device, a new agent capability (with and
  without bluetoothd), automatic pairing (input only,
  once, any device), agent automatic and asked (each answer, `Cancel`,
  menu closed), bounds; HID batteries and USB reset on a fake `/sys`.

# To validate on a DE10-Nano

* The bus socket path (`/run/dbus/system_bus_socket`, or `/var/run/dbus`)
  and `EXTERNAL` as root.
* Pairing, reconnection after reboot, `Trusted` kept in the image, with an
  8BitDo, a DualShock 4, a DualSense, a Switch Pro and an Xbox (BLE) pad,
  a PIN keyboard and a passkey keyboard (the `DisplayYesNo` choice).
* Batteries: `Battery1` on the Xbox pad, the HID power supply names of the
  Sony, PlayStation and Nintendo drivers.
* `reset_controller` (the ioctls with bluetoothd running) and
  `reset_usb_adapter` on a stuck dongle.
* Coexistence with Main's F11 pairing and `renew`, and `bt_auto_disconnect`.
* The worker's 64 KiB stack with the deepest BlueZ messages (debug and
  release).

# Follow-ups

* The menus are done (`src/app/guis/mister/bluetooth.rs`, see the
  [system menus notes](mister-system-menus.md)); the Bluetooth
  options of `MiSTer.ini` are in VIDEO & AUDIO > INPUT.
* The System information page can show the paired and connected counts
  by starting a short-lived `Bluetooth` only when that page is open.

[^study]: Native MiSTer Linux system integration
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^foundations]: Porting notes: MiSTer system integration foundations
[^image]: Linux_Image_creator_MiSTer
[^main-menu]: Main_MiSTer menu.cpp
[^main-input]: Main_MiSTer input.cpp
[^bluez]: BlueZ 5.61 D-Bus API
[^dbus-spec]: D-Bus Specification
[^kernel]: Linux-Kernel_MiSTer
