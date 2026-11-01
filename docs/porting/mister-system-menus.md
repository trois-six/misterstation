---
type: Porting Notes
title: "Porting notes: MiSTer system menus (src/app/guis/mister)"
description: The SYSTEM SETTINGS screens of the MiSTer system integration (network and Wi-Fi, Bluetooth, controllers), their Batocera-like structure with ES's menu look, how they follow their backend workers live, what they cost and what to validate on a DE10-Nano.
tags: [porting, mister, system, menus, network, wifi, bluetooth, controllers, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T23:30:00Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: network, resource: /porting/mister-system-network.md, title: "Porting notes: MiSTer Wi-Fi and network configuration" }
  - { id: bluetooth, resource: /porting/mister-system-bluetooth.md, title: "Porting notes: MiSTer Bluetooth" }
  - { id: input, resource: /porting/mister-system-input.md, title: "Porting notes: controller mappings shared with Main_MiSTer" }
  - { id: menus, resource: /porting/batocera-menus.md, title: "Settings-menu framework and file browser" }
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue" }
  - { id: b-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (openNetworkSettings, openWifiNetworks, getCountryCodes)" }
  - { id: b-wifi, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiWifi.cpp", title: "Batocera GuiWifi.cpp" }
  - { id: b-bt, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiBluetoothDevices.cpp", title: "Batocera GuiBluetoothDevices.cpp, GuiBluetoothDeviceOptions.cpp, GuiBluetoothPair.cpp" }
  - { id: b-pads, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiControllersSettings.cpp", title: "Batocera GuiControllersSettings.cpp" }
  - { id: tzdata, resource: "https://data.iana.org/time-zones/tzdb/iso3166.tab", title: "IANA time zone database iso3166.tab (public domain)" }
---

# Scope

The screens of SYSTEM SETTINGS (MiSTer mode with the `MiSTerSystemMenus`
option on, feature `mister-system`) built on the backends of
`src/app/mister/system/`[^foundations]. None is an ES file: they follow
Batocera's menu structure and texts[^b-menu], keep ES's menu look and are
built with the `GuiSettings` framework[^menus]. The owner's decisions:
everything in MiSTerStation's UI, controllers and Bluetooth pairing
included[^decisions], as the study proposed[^study].

| File | Content |
|---|---|
| `src/app/guis/mister/mod.rs` | module declarations |
| `src/app/guis/mister/live.rs` | `LiveMenu`, `Screen`, `Builder` (menus rebuilt from backend states), `PumpKey` (worker → UI thread), dialogs (`edit_text`, `confirm`, `ask`, `message`, `toast`) |
| `src/app/guis/mister/network.rs` | NETWORK SETTINGS, WI-FI NETWORKS, a saved network's menu, ETHERNET / WI-FI IP SETTINGS |
| `src/app/guis/mister/countries.rs` | the WI-FI COUNTRY list (ISO 3166 codes and names from tzdata's `iso3166.tab`[^tzdata]) |
| `src/app/guis/mister/bluetooth.rs` | BLUETOOTH, DEVICE OPTIONS, the pairing agent's dialogs |
| `src/app/guis/mister/controllers.rs` | CONTROLLERS and a pad's menu |

The SYSTEM SETTINGS entries are the hooks `mister_network`,
`mister_bluetooth` and `mister_controllers` of `menu_stubs.rs`; the main
menu shows SYSTEM SETTINGS only when `mister::system::enabled()`.

# Shared machinery (`live.rs`)

## Menus that follow a worker

A `LiveMenu<S>` is a `GuiSettings` (ES look: title, rows, BACK, B closes,
START closes everything) whose rows a `Screen` builds:

* after each input, each update while on top and each return to the top
  of the stack, `Screen::poll` takes what the backends posted; `Rebuild`
  clears the rows and builds them again, `Close` closes the menu (a
  device that disappeared);
* every row has a key: after a rebuild the cursor goes back to the row
  with the same key (else the same index), and stays on the buttons if it
  was there, so a list growing as a scan reports networks does not move
  the selection;
* switches and option lists act as soon as their value changes
  (`watchers`, Batocera's `setOnChangedCallback`): the backends apply
  them at once, so these menus have no save functions and never write
  `es_settings.cfg`;
* rows run actions through closures holding the screen's shared state;
  an action that changes what the rows show sets the builder's `dirty`
  flag and the rows are rebuilt right after it.

## From a worker thread to the UI thread

Backend workers post their latest state into a one-value slot and call a
`Waker`. `PumpKey::waker` posts one function to the UI thread
(`window::UiThread::post`, which ends the main loop's wait), coalesced
while one is pending; on the UI thread it calls the session's
`Pumped::pump`, which takes the state, turns new notices into toasts and
shows or closes agent dialogs, even when a message box or the keyboard
covers the menu (`Window::update` only updates the top GUI). The menu's
rows follow when it is on top again. A session unregisters its key when
dropped; a function posted after that finds nothing and does nothing.

## Dialogs

* Text entry: `edit_text` opens `GuiTextEditPopup`, which is Batocera's
  on-screen keyboard while `UseOSK` is on (its default) and ES's popup
  otherwise. Tests answer it through `set_test_editor`.
* `confirm` (YES / NO), `ask` (two named answers), `message` (OK):
  ES's `GuiMsgBox`.
* `toast`: Batocera's notification[^notifications] (`window::display_notification_message`)
  for results that need no answer.
* Slow file writes run in Batocera's busy popup (`GuiLoading`) on its
  shared background thread.

# NETWORK SETTINGS (`network.rs`)

Batocera's `openNetworkSettings` with MiSTer's backends[^network].

| Row | Shown | Does |
|---|---|---|
| IP ADDRESS | always | Main's `getNet` address (Wi-Fi first, then Ethernet), `NOT CONNECTED` |
| NETWORK STATUS | always | `CONNECTED (ETHERNET)` / `CONNECTED (WI-FI)` / `NOT CONNECTED` |
| ETHERNET | always | `CONNECTED (<speed> MB/S)`, `NOT CONNECTED`, `NO ADAPTER` |
| WI-FI | once the Wi-Fi worker answered | `<SSID> (<quality> %)`, the connection state, `OFF`, `NO ADAPTER` |
| HOSTNAME | always | text entry; the name is checked, then written in the background (`apply_hostname`) |
| ETHERNET SETTINGS | always | IP SETTINGS of the Ethernet interface (`eth0` when none is up) |
| ENABLE WI-FI | a wireless adapter | `WifiCommand::Enable { country }` / `Disable` at once |
| WI-FI NETWORKS | Wi-Fi running | the scan list below |
| WI-FI COUNTRY | Wi-Fi running | `N/A` then 249 countries by name; `SetCountry` at once |
| WI-FI IP SETTINGS | Wi-Fi running | IP SETTINGS of the wireless interface |

Group headers (INFORMATION, SETTINGS, WI-FI) are Batocera's; they show
when the menu theme styles groups.

## WI-FI NETWORKS

Opening it sends a scan; REFRESH (Batocera's button[^b-wifi]) scans again.

* CONNECTION: STATUS (`CONNECTED`, `CONNECTING...`, `SCANNING...`,
  `NOT CONNECTED`, `OFF`), then while connected NETWORK, SIGNAL
  (`80 % (-60 DBM)`) and IP ADDRESS.
* SAVED NETWORKS: each configured network (`CONNECTED`, `DISABLED`); A
  opens its menu: CONNECT or DISCONNECT, FORGET THIS NETWORK (YES / NO).
* AVAILABLE NETWORKS: one row per SSID in range, strongest first, with
  its security and quality (`WPA2/WPA3  80 %`), updated as scans report
  them; `SEARCHING WI-FI NETWORKS...` while the first scan runs, `NO
  WI-FI NETWORKS FOUND` (A scans) after. A on a saved SSID connects to
  it; on an open network adds it; on a protected one asks for the key
  with the on-screen keyboard (8 to 63 characters or 64 hexadecimal
  digits, `NetworkKey::parse`); WEP, enterprise and OWE networks get a
  message (the backend does not join them).
* ADD A HIDDEN NETWORK: the SSID (1 to 32 bytes), then the key (empty:
  open network), added with `scan_ssid=1`.

Results come back as toasts: `CONNECTED TO <SSID>`, `WRONG KEY FOR
<SSID>` (the backend removes the network it added), `<SSID> IS NOT IN
RANGE`, `THE ACCESS POINT REFUSED THE CONNECTION`, `WI-FI SCAN FAILED`,
`NO WI-FI ADAPTER FOUND`, `WI-FI: <ACTION> FAILED (<error>)`. Each
notice is shown once (its sequence number).

## IP SETTINGS

ETHERNET SETTINGS and WI-FI IP SETTINGS read the interface's block of
`/etc/dhcpcd.conf` in the background, then show:

* IP CONFIGURATION: `AUTOMATIC (DHCP)` or `MANUAL`; MANUAL adds IP
  ADDRESS (`a.b.c.d/len`, `/24` when no length is given) and GATEWAY
  (optional);
* DNS SERVERS: up to three addresses separated by spaces or commas
  (empty: the DHCP server's), with DHCP too;
* APPLY: the values are checked (`IpSettings::validate`: host address,
  gateway in the subnet...), written in the background
  (`apply_ip_settings`: `/etc` and its `/media/fat/linux/` copy, dhcpcd
  `SIGHUP`), then a box asks KEEP or REVERT; REVERT puts the previous
  file back (`restore_dhcpcd_conf`). Unchanged values only give a toast.

A root left read-write (failed remount) or a copy that could not be
written under `/media/fat/linux/` (lost at the next Linux update) is
reported in a message box instead of a toast. The hostname works the
same way.

# BLUETOOTH (`bluetooth.rs`)

Batocera's Bluetooth entries of CONTROLLER & BLUETOOTH SETTINGS and its
device list and device options[^b-bt][^b-pads], on BlueZ[^bluetooth]. The
worker starts with the agent asking the user (`auto_accept: false`,
capability `DisplayYesNo`).

| Row | Shown | Does |
|---|---|---|
| STATUS | until BlueZ answers, or without it | `PLEASE WAIT...`, `SERVICE NOT RUNNING`, `UNAVAILABLE` |
| BLUETOOTH ADAPTER `NONE`, RESET THE USB BLUETOOTH ADAPTER | no adapter | MiSTer's `hcireset` (`reset_usb_adapter`) in the background |
| ENABLE BLUETOOTH | an adapter | `SetPowered` |
| PAIR BLUETOOTH PADS AUTOMATICALLY | powered | `AutoPair` (Main's `btpair`), after `ResetController` when the INI Main reads has `bt_reset_before_pair=1`; a toast asks to put the pad in pairing mode |
| SEARCH FOR DEVICES | powered | `StartDiscovery` / `StopDiscovery` |
| PAIRED DEVICES | always | each paired device (`CONNECTED  80 %`, `NOT CONNECTED`, or the operation in progress); A opens DEVICE OPTIONS |
| DEVICES IN RANGE | while searching | named, unpaired devices, strongest first, with their kind (`GAMEPAD`, `KEYBOARD`...); A pairs (pair, trust, connect) |
| FORGET ALL DEVICES | a paired or trusted device | YES / NO, then `RemoveAll` |
| RESET THE BLUETOOTH ADAPTER | an adapter | `ResetController` (`hciconfig hci0 reset`) |

REFRESH (button) re-reads the HID batteries.

DEVICE OPTIONS (subtitle: the device): ADDRESS, STATUS, BATTERY, TRUSTED
(switch), CONNECT or DISCONNECT (CONNECT pairs a device that is not
paired), FORGET THIS DEVICE (YES / NO). The menu closes when the device
is gone.

Pairing agent requests:

| Request | Dialog |
|---|---|
| `RequestConfirmation` | `PAIR WITH '<device>'? CHECK THAT IT SHOWS <passkey>.` YES / NO |
| `RequestAuthorization` | `ACCEPT THE PAIRING OF '<device>'?` YES / NO |
| `AuthorizeService` | `ALLOW '<device>' TO USE THE SERVICE <uuid>?` YES / NO |
| `RequestPinCode` | keyboard, starting from `0000` (1 to 16 printable characters, else rejected) |
| `RequestPasskey` | keyboard (at most 999999, else rejected) |
| `DisplayPinCode`, `DisplayPasskey` | `TYPE <code> ON '<device>', THEN PRESS ENTER.` |

A request is shown once; a request BlueZ cancels or replaces closes its
dialog; closing BLUETOOTH closes it too (the worker answers `Canceled`).

Toasts: `PAIRED WITH`, `PAIRING WITH ... FAILED (<error>)`, `CONNECTED
TO`, `CONNECTION TO ... FAILED`, `<device> DISCONNECTED`, `<device>
FORGOTTEN`, power, search and reset failures, `BLUETOOTH ADAPTER RESET`.
A removed device keeps its name (looked up in the previous state).

# CONTROLLERS (`controllers.rs`)

The connected pads with the state of their Main_MiSTer mapping[^input]:
`DEFINED` (a system mapping file exists), `NOT DEFINED` (Main uses its
`gamecontrollerdb` or built-in default), `UNKNOWN` (the device could not
be read), `NOT CONFIGURED` (no ES configuration), then BLUETOOTH
SETTINGS (opens BLUETOOTH, as Batocera's CONTROLLER & BLUETOOTH
SETTINGS groups them).

A pad's menu: ES CONFIGURATION, MISTER MAPPING (`DEFINED`, `MAIN'S
DEFAULT`, `UNREADABLE`, `NOT A MISTER INPUT DEVICE` for a device the
event source cannot describe), PER-CORE MAPPINGS (count of the per-core
files made in Main's OSD), then:

* DEFINE BUTTONS: ES's input configuration screen for the pad
  (`GuiInputConfig`, every input asked again); its OK writes
  `es_input.cfg` and Main's mapping (`mister_map::save_main_mapping`,
  followed by the message box naming the OSD button);
* RESET MISTER MAPPINGS (when the pad has files): `DELETE THE <n> MISTER
  MAPPING FILES OF '<pad>'? MAIN_MISTER WILL USE ITS DEFAULT MAPPING.`
  YES deletes every file `MapFiles::device_files` lists for the device
  (system, per-core, advanced, legacy), in the background.

The list is read again (busy popup) when the menu comes back on top
after either.

The device id comes from the pad's event node (`DeviceIdentity::read`)
and `controller_unique_mapping` of the INI Main reads (`MiSTer.ini`, or
the alternative its OSD selected, `read_altcfg`); no mapping file is
read, the directory listings say what exists.

# Cost

| State | Threads | fds | Reads | Writes |
|---|---|---|---|---|
| Feature off | not compiled | | | |
| Setting off, or no system menu open | 0 | 0 | 0 (the hooks are function pointers) | 0 |
| NETWORK SETTINGS open | 2 workers (Wi-Fi, network status), 64 KiB stacks, asleep in `poll` | Wi-Fi: control socket, `eventfd`, netlink; status: netlink, `eventfd` | the backends' (see their notes); the rows are rebuilt per posted state (about 15 rows; the WI-FI COUNTRY list holds 250 short strings, about 6 KB, rebuilt with them) | 0 |
| A hostname or IP change | the busy popup's shared thread, while it runs | | `dhcpcd.conf` (1.4 KB) or `hostname` + `hosts` | the backends' atomic writes |
| BLUETOOTH open | 1 worker | bus socket, `eventfd` | the backend's | 0 (bluetoothd writes its pairing files) |
| CONTROLLERS open | the busy popup's thread while reading | 1 transient per pad | per pad: three `ioctl`s, `/proc/bus/input/devices` (about 2 KB); the INI (about 20 KB) once; two directory listings | only RESET deletes files |

Per state posted while a menu is open: one function posted to the UI
thread per burst (coalesced), one clone of the backend state (a few
hundred bytes per network or device), one rebuild of the visible menu
(text caches of its rows; estimated 1 to 3 ms on the DE10-Nano for 15
rows, more the first time each font size is used). Nothing polls on a
timer: a menu left open costs nothing while the backends are quiet.

Code size (estimate): about 30 to 50 KB of armv7 code for the screens,
plus 6 KB of country names. The backends' sizes are in their notes.

# Deviations from Batocera

* **NETWORK STATUS** replaces Batocera's INTERNET STATUS: Batocera pings
  a server each time the menu opens; here the status comes from the
  addresses and default route the backend already has (no network I/O).
* **SHOW NETWORK INDICATOR** is not on this screen: it is an ES setting
  of the UI (the indicator belongs to the UI settings work).
* **Wi-Fi networks**: Batocera keeps up to three SSID/key slots in
  `batocera.conf` and rewrites the daemon's file; here the networks are
  wpa_supplicant's own (saved by `SAVE_CONFIG`), joined from the scan
  list. The scan list updates live instead of a busy popup per refresh.
* **Static IP, DNS, hostname and the keep/revert question** are not in
  Batocera's menu (it has the hostname only).
* **Bluetooth**: Batocera's "pair manually" screen and device list are
  one live screen (search on, devices appear as found); the agent asks
  the user (Batocera's agent accepts everything); unnamed devices in
  range are not listed.
* **Controllers**: Batocera's CONTROLLER MAPPING runs ES's detection
  screen; here DEFINE BUTTONS configures the selected pad directly, and
  the Main_MiSTer mapping state and reset are MiSTer additions. Player
  order, Bluetooth options (`bt_auto_disconnect`, `bt_reset_before_pair`
  in `MiSTer.ini`) and guns are not here (see Follow-ups).

# Tests

`cargo test guis::mister` (22 tests), with the backends' test doubles:
queue-backed fakes of the Wi-Fi worker, status monitor and Bluetooth
worker (commands recorded, states posted by the test), the network
writers' `FakeOps` on a fake MiSTer root (release `dhcpcd.conf`,
`hostname`, `hosts`, dhcpcd as pid 321), a fake Main tree for the
mapping files and a fake `/sys` for the USB reset. They cover the rows
of every state, cursor kept across rebuilds, switches and lists acting
at once, the commands sent, toasts shown once, keys and hidden networks
through the text entry, invalid values, hostname and static IP written
then reverted byte for byte, agent dialogs (answers, cancellation under
another menu through the posted pump, closing with the menu), device
options closing when the device is gone, mapping state with
`controller_unique_mapping`, reset, DEFINE BUTTONS, and the workers
dropped when a menu closes; and the waker posting one pump per burst.

# To validate on a DE10-Nano

* Responsiveness of live rebuilds during a Bluetooth search and a Wi-Fi
  scan with many networks (software renderer, dirty rectangles).
* Toasts and agent dialogs appearing while the main loop sleeps
  (power-saver standby woken by the posted function).
* The on-screen keyboard for Wi-Fi keys and PINs with a pad.
* Pairing a keyboard that asks for a passkey (`DisplayPasskey`) and a
  legacy PIN device.
* DEFINE BUTTONS then a core launch using the new mapping; RESET then
  Main's OSD falling back to its default.
* `connected_pads` (see Follow-ups) with pads hot-plugged many times.

# Follow-ups

* `input_manager` could expose its joystick ids (`joystick_ids()`):
  `connected_pads` tries ids from 0 upwards until it has found
  `get_num_joysticks()` of them (bounded at 4096 lookups).
* `mister_map::MainEnv` could expose the mapping file name of a device;
  `controllers::MainFiles` reproduces its `main_ini` and id logic with
  the public `input_map` APIs.
* Bluetooth options and controller options of `MiSTer.ini`
  (`bt_auto_disconnect`, `bt_reset_before_pair`, `player_N_controller`)
  belong with the MiSTer.ini menus; NETWORK SHARES with STORAGE.

[^study]: Native MiSTer Linux system integration
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^foundations]: Porting notes: MiSTer system integration foundations
[^network]: Porting notes: MiSTer Wi-Fi and network configuration
[^bluetooth]: Porting notes: MiSTer Bluetooth
[^input]: Porting notes: controller mappings shared with Main_MiSTer
[^menus]: Settings-menu framework and file browser
[^notifications]: Batocera notifications, busy popup, UI-thread queue
[^b-menu]: Batocera GuiMenu.cpp (openNetworkSettings, openWifiNetworks, getCountryCodes)
[^b-wifi]: Batocera GuiWifi.cpp
[^b-bt]: Batocera GuiBluetoothDevices.cpp, GuiBluetoothDeviceOptions.cpp, GuiBluetoothPair.cpp
[^b-pads]: Batocera GuiControllersSettings.cpp
[^tzdata]: IANA time zone database iso3166.tab (public domain)
