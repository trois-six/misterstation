---
type: Porting Notes
title: "Bluetooth on a MiSTer (dbus.rs, bluetooth.rs)"
description: "How MiSTerStation pairs and manages Bluetooth controllers on a MiSTer by talking to BlueZ directly, and how it shares Bluetooth with Main_MiSTer."
tags: [porting, mister, system, bluetooth, dbus, bluez, batocera]
status: draft
sources:
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: image, resource: "https://github.com/MiSTer-devel/Linux_Image_creator_MiSTer/tree/f86912bf2b1889489f323874248811864fd45f81", title: "Linux_Image_creator_MiSTer at f86912b (addon.tar: /usr/sbin/btctl, /usr/sbin/btpair, /bin/bluetoothd, /etc/bluetooth/main.conf; rootfs: dbus system.conf, dbus-1/system.d/bluetooth.conf)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp", title: "Main_MiSTer menu.cpp (BT icon, hcireset, MENU_BTPAIR)" }
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/input.cpp", title: "Main_MiSTer input.cpp (bt_auto_disconnect)" }
  - { id: bluez, resource: "https://github.com/bluez/bluez/tree/5.61/doc", title: "BlueZ 5.61 D-Bus API (adapter-api.txt, device-api.txt, agent-api.txt, battery-api.txt)" }
  - { id: dbus-spec, resource: "https://dbus.freedesktop.org/doc/dbus-specification.html", title: "D-Bus Specification 0.41" }
  - { id: kernel, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/tree/3726e2ebac45f7856892f418be01d821d1d72345", title: "Linux-Kernel_MiSTer MiSTer-v6.18 at 3726e2e (MiSTer_defconfig, include/net/bluetooth/hci_sock.h)" }
---

# Scope

Bluetooth pairing is done in MiSTerStation, not in Main_MiSTer's menu nor by
a script. This page describes the backend; the screens are in the
[system menus' notes](mister-system-menus.md). It is built on the
[shared parts of the system integration](mister-system.md)[^foundations].

| File | Content |
|---|---|
| `src/app/mister/system/dbus.rs` | a minimal D-Bus client |
| `src/app/mister/system/bluetooth.rs` | BlueZ: `Bluetooth` (the menu's handle), its commands and state, the pairing agent, the reset of an adapter, batteries |

# How MiSTer does Bluetooth

From the Linux image[^image] and Main_MiSTer[^main-menu][^main-input]:

* `S45bluetooth` runs `/bin/bluetoothd`, a shell wrapper. It mounts
  `/media/fat/linux/bluetooth`, a 2 MiB ext4 image, on `/var/lib/bluetooth`,
  where the pairings are kept, then starts BlueZ 5.61 with the name `MiSTer`
  and `AutoEnable`.
* The system bus is `/run/dbus/system_bus_socket`, with `EXTERNAL`
  authentication only.
* Main's "BT Pairing" (F11 or a long press) optionally resets the adapter
  (`bt_reset_before_pair`), then runs `btpair`, which runs `btctl pair`.
  Backspace there runs `bluetoothd renew`, which forgets every pairing.
* `btctl`, in Python, registers an agent that answers everything by itself
  (PIN `0000`, passkey 0, every confirmation accepted) and discovers. Each
  device whose icon starts with `input-` is paired (60 s at most), trusted
  and connected; one already paired is removed first and paired again.
* Main disconnects idle pads after `bt_auto_disconnect` minutes with `btctl
  disconnect`, and re-authorizes the USB dongle when no adapter showed up
  6 s after its start.
* The kernel has the HID drivers of the Sony, Nintendo, Microsoft and Steam
  pads, and their batteries[^kernel].

# D-Bus client (`dbus.rs`)

Written for this use. The `zbus` crate adds 1.12 MB and an async executor,
`rustbus` 110 KB, and the others need libdbus, in C. This client is about
33 KB.

* It connects to a Unix socket, authenticates and says `Hello`. Reads never
  block, so a worker sleeps in `poll` on the socket; writes have a 5 s
  timeout.
* It writes and reads every type of the specification[^dbus-spec], in both
  byte orders. Writing follows the signature: a value that does not fit is
  an error, not a broken message.
* **It runs as root and parses what another process wrote**, so every length
  and offset is checked, padding must be zero, strings, paths and signatures
  are validated. It is stricter than the specification on two points:
  messages over 1 MiB (128 MiB allowed) are skipped without being held, and
  containers nest at most 32 deep (64), which bounds the recursion on the
  worker's 64 KiB of stack. BlueZ never goes past 7.
* A malformed message is logged and dropped. Only a broken frame header
  closes the connection, since the stream cannot be followed any more.

# BlueZ backend (`bluetooth.rs`)

`Bluetooth::start` opens the worker with the menu; the menu sends commands,
which never block, and takes the latest state: service, adapters, devices
(each with its battery and the operation in progress), the agent's question
and the last 16 results. Dropping it closes everything.

The worker sleeps in `poll` on the bus and the commands, with a timeout only
while a call is in flight (60 s for a pairing, 25 s otherwise). Every call is
asynchronous, so the agent can answer BlueZ while a pairing is in flight.
The logic (`Client`) does no I/O: messages and commands go in, messages come
out.

* **Senders are checked**: signals and agent calls count only from BlueZ's
  current bus name.
* **bluetoothd restarted** (Main's `renew`, a crash): the list is cleared,
  and the new daemon gets the agent and the discovery again.
* **Discovery** runs while the menu scans or pairs, and stops with it. A
  failure is reported once and tried again only when asked, or when the
  adapter is powered on.
* **Pairing** follows `btctl`, one device at a time: pair, trust, connect. A
  device already paired is removed and paired again when seen.
* **Agent**[^bluez]: by default it answers as `btctl` does. Otherwise each
  question waits for the user. Questions still open when the menu closes are
  answered `Canceled`.
* **Batteries**: BlueZ's own value, else the kernel's power supply whose
  name holds the address, read when a state is posted.
* **Bounds**: at most 256 devices.

# Coexistence with Main_MiSTer

MiSTerStation never starts, stops or configures bluetoothd and writes no
file: bluetoothd writes the pairings as it does for `btctl`.

* **Pads paired here work in cores right away**: Main opens every input
  device, and the mappings stay Main's.
* **`bt_reset_before_pair`** is followed: the adapter is reset before an
  automatic pairing, as `hciconfig hci0 reset` does.
* **Main's own BT Pairing** can run behind a MiSTerStation menu. BlueZ
  counts the clients that discover, and each agent answers its own
  pairings. Both may try the same pad; the loser gets an error, shown as a
  notice. There is no lock to share with `btctl`.
* **No default agent**: as with `btctl`, a pairing started from the device,
  rare for a pad, gets bluetoothd's default handling.

# Differences from `btctl`

* **The agent says `DisplayYesNo`** (`btctl`: `DisplayOnly` or
  `KeyboardDisplay`): the screen can show a passkey and a pad can answer yes
  or no. Pads still pair without a question, and keyboards that need a
  passkey get one shown. `NoInputNoOutput`, Batocera's, would refuse those
  keyboards. The other values are BLUETOOTH's PAIRING AGENT choices
  (`MiSTerBluetoothAgent`).
* **Automatic pairing only takes devices just discovered.** `btctl` takes
  any change, so a paired pad that reconnects while it pairs is removed and
  never seen again.
* **Already paired or connected** counts as a success; `btctl` prints
  "Failed!".
* **Pair any device** takes devices without an icon too, once they have a
  name.
* **Forget all** removes the devices one by one. Main's `renew` deletes the
  image and restarts the daemon.
* A change of signal strength alone does not refresh the menu: discovery
  sends several per second.

# Cost

| State | Cost |
|---|---|
| No Bluetooth menu open | none |
| Menu open | one worker (64 KiB of stack), the bus socket and an `eventfd`, no timer, no read while idle; 16 KiB of buffer and about 300 bytes per device |
| Opening | BlueZ's object list (5 KB with 5 devices) |
| Discovering | a few hundred bytes per device seen |
| Binary | about 120 KB, no dependency added |

# Tests

The fixtures in `tests/fixtures/mister-system/dbus/` are messages written by
GLib's GDBus, an independent implementation. The parser is fuzzed with them;
`MISTERSTATION_FUZZ_ITERATIONS` sets the number of cases (4,000 by default).
With `dbus-daemon` installed, a private bus checks every message sent; the
tests that need it are skipped, with a note, when it is missing.

[^foundations]: Porting notes: MiSTer system integration foundations
[^image]: Linux_Image_creator_MiSTer at f86912b (addon.tar: /usr/sbin/btctl, /usr/sbin/btpair, /bin/bluetoothd, /etc/bluetooth/main.conf; rootfs: dbus system.conf, dbus-1/system.d/bluetooth.conf)
[^main-menu]: Main_MiSTer menu.cpp (BT icon, hcireset, MENU_BTPAIR)
[^main-input]: Main_MiSTer input.cpp (bt_auto_disconnect)
[^bluez]: BlueZ 5.61 D-Bus API (adapter-api.txt, device-api.txt, agent-api.txt, battery-api.txt)
[^dbus-spec]: D-Bus Specification 0.41
[^kernel]: Linux-Kernel_MiSTer MiSTer-v6.18 at 3726e2e (MiSTer_defconfig, include/net/bluetooth/hci_sock.h)
