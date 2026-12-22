---
type: Porting Notes
title: "Porting notes: MiSTer system menus (src/app/guis/mister)"
description: The SYSTEM SETTINGS screens of the MiSTer system integration (network and Wi-Fi, Bluetooth, controllers, services, security, storage and network shares, MiSTer.ini video and audio options, date and time, updates and the Linux update, MiSTer scripts, system information), their Batocera-like structure with ES's menu look, how they follow their backends, what they cost and what to validate on a DE10-Nano.
tags: [porting, mister, system, menus, network, wifi, bluetooth, controllers, services, security, storage, mister-ini, time, updates, scripts, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T17:00:00Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: network, resource: /porting/mister-system-network.md, title: "Porting notes: MiSTer Wi-Fi and network configuration" }
  - { id: bluetooth, resource: /porting/mister-system-bluetooth.md, title: "Porting notes: MiSTer Bluetooth" }
  - { id: input, resource: /porting/mister-system-input.md, title: "Porting notes: controller mappings shared with Main_MiSTer" }
  - { id: services, resource: /porting/mister-system-services.md, title: "Porting notes: MiSTer services, security, network shares and persistence" }
  - { id: settings, resource: /porting/mister-system-settings.md, title: "Porting notes: MiSTer system settings writers" }
  - { id: update, resource: /porting/mister-system-update.md, title: "Porting notes: native MiSTer updater" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp", title: "Main_MiSTer menu.cpp (System Settings storage entries)" }
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.cpp", title: "Main_MiSTer cfg.cpp (cfg_parse, ini_parse, cfg_get_name, cfg_error)" }
  - { id: menus, resource: /porting/batocera-menus.md, title: "Settings-menu framework and file browser" }
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue" }
  - { id: crt, resource: /porting/mister-crt.md, title: "Porting notes: MiSTer display rows and CRT output (phase 1)" }
  - { id: perf-baseline, resource: /research/performance-baseline.md, title: "Performance baseline (wave 6, phase A)" }
  - { id: app-guis-menu, resource: /porting/app-guis-menu.md, title: "Main menu and settings menus porting notes" }
  - { id: b-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (openNetworkSettings, openWifiNetworks, getCountryCodes)" }
  - { id: b-wifi, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiWifi.cpp", title: "Batocera GuiWifi.cpp" }
  - { id: b-bt, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiBluetoothDevices.cpp", title: "Batocera GuiBluetoothDevices.cpp, GuiBluetoothDeviceOptions.cpp, GuiBluetoothPair.cpp" }
  - { id: b-pads, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiControllersSettings.cpp", title: "Batocera GuiControllersSettings.cpp" }
  - { id: tzdata, resource: "https://data.iana.org/time-zones/tzdb/iso3166.tab", title: "IANA time zone database iso3166.tab (public domain)" }
  - { id: main-scripts, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/menu.cpp", title: "Main_MiSTer menu.cpp at ac2e102 (MENU_SYSTEM_SUB_SCRIPTS, MENU_SCRIPTS_PRE, MENU_SCRIPTS_FB, MENU_SCRIPTS_FB2), file_io.cpp (ScanDirectory, DirentComp, get_display_name, FileSaveConfig), video.cpp (video_chvt, video_fb_enable, video_cmd), input.cpp (pad keys while the framebuffer is shown)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/f1f0d53/README.md", title: "Degauss README, Running MiSTer scripts (PolyForm Noncommercial: behaviour only)" }
  - { id: linux-vt, resource: "https://github.com/torvalds/linux/blob/master/drivers/tty/vt/vt_ioctl.c", title: "Linux vt_ioctl.c (change_console ignores switches in KD_GRAPHICS) and vt.c (redraw_screen notifies tty0/active)" }
---

# Scope

The screens of SYSTEM SETTINGS (MiSTer mode, always: no setting
hides them; feature `mister-system`) built on the backends of
`src/app/mister/system/`[^foundations]. None is an ES file: they follow
Batocera's menu structure and texts[^b-menu], keep ES's menu look and are
built with the `GuiSettings` framework[^menus]. The owner's decisions:
everything in MiSTerStation's UI, controllers and Bluetooth pairing
included[^decisions], as the study proposed[^study].

| File | Content |
|---|---|
| `src/app/guis/mister/mod.rs` | module declarations |
| `src/app/guis/mister/live.rs` | `LiveMenu`, `Screen`, `Builder` (menus rebuilt from backend states), `PumpKey` (worker → UI thread), dialogs (`edit_text`, `confirm`, `ask`, `message`, `message_fmt` for "...:\n{error}", `toast`) |
| `src/app/guis/mister/network.rs` | NETWORK SETTINGS, WI-FI NETWORKS, a saved network's menu, ETHERNET / WI-FI IP SETTINGS |
| `src/app/guis/mister/countries.rs` | the WI-FI COUNTRY list (ISO 3166 codes and names from tzdata's `iso3166.tab`[^tzdata]) |
| `src/app/guis/mister/bluetooth.rs` | BLUETOOTH, DEVICE OPTIONS, the pairing agent's dialogs |
| `src/app/guis/mister/system_screen.rs` | `Loaded` (menus built from a state loaded in the background), `busy`, `confirm`, `pick`, `add_info`, `add_action` |
| `src/app/guis/mister/services.rs` | SERVICES |
| `src/app/guis/mister/security.rs` | SECURITY |
| `src/app/guis/mister/storage.rs` | STORAGE, NETWORK SHARES |
| `src/app/guis/mister/ini_settings.rs` | VIDEO & AUDIO (`MiSTer.ini`) and its option groups |
| `src/app/guis/mister/date_time.rs` | DATE & TIME, MAC ADDRESS |
| `src/app/guis/mister/updates.rs` | UPDATES, UPDATES & DOWNLOADS, LINUX UPDATE |
| `src/app/guis/mister/scripts.rs` | SCRIPTS (MiSTer scripts, see [SCRIPTS](#scripts-scriptsrs)) |
| `src/app/guis/mister/optional_databases.rs` | OPTIONAL DATABASES (UPDATES) |
| `src/app/guis/mister/info.rs` | INFORMATION |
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
| MAC ADDRESS | always | DATE & TIME's MAC ADDRESS screen (`date_time::open_mac_address`) |
| ETHERNET SETTINGS | always | IP SETTINGS of the Ethernet interface (`eth0` when none is up) |
| NETWORK SHARES | always | STORAGE's NETWORK SHARES screen (`storage::open_shares`) |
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
worker starts with the agent asking the user (`auto_accept: false`), with
the IO capability of PAIRING AGENT (`DisplayYesNo` by default).

| Row | Shown | Does |
|---|---|---|
| STATUS | until BlueZ answers, or without it | `PLEASE WAIT...`, `SERVICE NOT RUNNING`, `UNAVAILABLE` |
| BLUETOOTH ADAPTER `NONE`, RESET THE USB BLUETOOTH ADAPTER | no adapter | MiSTer's `hcireset` (`reset_usb_adapter`) in the background |
| ENABLE BLUETOOTH | an adapter | `SetPowered` |
| PAIR BLUETOOTH PADS AUTOMATICALLY | powered | `AutoPair` (Main's `btpair`), after `ResetBeforePair` (the worker reads the INI Main reads and resets the controller when it has `bt_reset_before_pair=1`); a toast asks to put the pad in pairing mode |
| SEARCH FOR DEVICES | powered | `StartDiscovery` / `StopDiscovery` |
| PAIRED DEVICES | always | each paired device (`CONNECTED  80 %`, `NOT CONNECTED`, or the operation in progress); A opens DEVICE OPTIONS |
| DEVICES IN RANGE | while searching | named, unpaired devices, strongest first, with their kind (`GAMEPAD`, `KEYBOARD`...); A pairs (pair, trust, connect) |
| FORGET ALL DEVICES | a paired or trusted device | YES / NO, then `RemoveAll` |
| RESET THE BLUETOOTH ADAPTER | an adapter | `ResetController` (`hciconfig hci0 reset`) |
| PAIRING AGENT (EXPERT group) | an adapter | the agent's IO capability: DISPLAY AND YES/NO (DEFAULT), NO INPUT, NO OUTPUT (JUST WORKS: Batocera's agent, keyboards needing MITM protection fail), KEYBOARD AND DISPLAY (`btctl` on a terminal), DISPLAY ONLY (`btctl` from Main's OSD), KEYBOARD ONLY; saved as `MiSTerBluetoothAgent` in `es_settings.cfg` (BlueZ's name; not saved at its default), applied at once (`SetCapability`: the agent is unregistered and registered again, the questions it was asking are cancelled) and when the worker starts |

REFRESH (button) re-reads the HID batteries.

A device being paired shows `PAIRING...`: A on its row (DEVICES IN RANGE)
cancels the pairing (`CancelPairing`: BlueZ's `CancelPairing` while
`Pair()` runs, or the wait for a removed pad to show up again), as
Batocera's pairing screen has CANCEL[^b-bt]; its toast is `PAIRING WITH
<device> CANCELED`.

DEVICE OPTIONS (subtitle: the device): ADDRESS, STATUS, BATTERY, TRUSTED
(switch), CONNECT or DISCONNECT (CONNECT pairs a device that is not
paired; CANCEL PAIRING while it pairs), FORGET THIS DEVICE (YES / NO). The menu closes when the device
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
be read), `NOT CONFIGURED` (no `es_input.cfg` configuration), then BLUETOOTH
SETTINGS (opens BLUETOOTH, as Batocera's CONTROLLER & BLUETOOTH
SETTINGS groups them).

Then two more groups, read with the pads:

* NOT CONNECTED: the joysticks of `es_input.cfg` (the user's file) whose
  GUID matches no connected pad (`guid_eq_ignoring_crc`), with the state
  of the files their id names (`offline_id_from_guid`: `vvvv_pppp`); a
  GUID without vendor and product names no file and is not listed. When
  Main names the device's files from more than the GUID (its special
  ids, `controller_unique_mapping`), the state is `UNKNOWN` and the
  pad's menu only says to connect it: the files of that id could be
  another device's.
* KEYBOARDS: the keyboards of `/proc/bus/input/devices` (`kbd` handler,
  `EV_REP`, `KEY_A`: not the power button or a pad's few keys), each with
  `NOT REMAPPED` or `<n> KEYS REMAPPED`, then the remap files
  (`config/kbd_<id>.map`) of keyboards not plugged in, shown as `KEYBOARD
  <ID> (NOT CONNECTED)`; A opens KEYBOARD REMAP for either (the file is
  all it needs). Without any device, only Main's root is read
  (`device.bin`) to list them.

A pad's menu: MISTERSTATION CONFIGURATION (its `es_input.cfg`
configuration; ES CONFIGURATION before the owner's decision to name
MiSTerStation everywhere[^decisions]), MISTER MAPPING (`DEFINED`, `MAIN'S
DEFAULT`, `UNREADABLE`, `NOT A MISTER INPUT DEVICE` for a device the
event source cannot describe), CONTROLLER `NOT CONNECTED` for a pad of
`es_input.cfg`, PER-CORE MAPPINGS (count of the per-core files made in
Main's OSD; A opens them), ARCADE GAME BUTTONS, BUTTON/KEY REMAP, then:

* DEFINE BUTTONS: ES's input configuration screen for the pad
  (`GuiInputConfig`, every input asked again); its OK writes
  `es_input.cfg` and Main's mapping (`mister_map::save_main_mapping`,
  followed by the message box naming the OSD button);
* RESET MISTER MAPPINGS (when the pad has files): `DELETE THE <n> MISTER
  MAPPING FILES OF '<pad>'? MAIN_MISTER WILL USE ITS DEFAULT MAPPING.`
  YES deletes every file `MapFiles::device_files` lists for the device
  (system, per-core, advanced, legacy), in the background.

DEFINE BUTTONS is offered for connected pads only (ES's screen needs the
device); a pad not plugged in keeps the rest.

PER-CORE MAPPINGS (subtitle: the pad): one entry per core with a
per-core file (`<core>_input_<id>[_m]_v3.map`), then DELETE ALL PER-CORE
MAPPINGS. A core asks `DELETE THE <core> MAPPING OF '<pad>'? THE CORE
WILL FOLLOW THE MISTER MAPPING AGAIN.`; YES runs Main's
`delete_map(get_map_name(dev, 0))` for both of its names (`_m` too) and
both locations (`MapFiles::delete_map`, `core_map_name`), so Main derives
the core's mapping from the pad's again (`map_joystick`)[^input].

ARCADE GAME BUTTONS: the `.mra` files at the top of `_Arcade` (Main's
root), then, for the one picked, each button its `<buttons names
default>` gives and the pad button Main assigns it without a per-core
file (`core_map::default_core_map`, Main's quirk after a `-` name kept):
`A`, `B`, `X`, `Y`, `L`, `R`, `SELECT`, `START` or `NOT MAPPED`. The
core's own positional names (`jp`, used with `gamepad_defaults=1`) exist
only while it runs, so they are not followed. An MRA without names says
that its core's own names apply.

BUTTON/KEY REMAP (`controllers/remap.rs`), Main's OSD "Button/Key
remap" and its "Advanced" list (the advanced button maps,
`[<core>_]advanced_input_<id>_v1.map`[^input]), in the style of
Batocera's PAD TO KEYBOARD CONFIGURATION:

* CORE: MAIN MENU (the menu core's map), each core named in a mapping
  file of `config/inputs/` or `config/`, OTHER CORE... (its name typed,
  as `/tmp/CORENAME` shows it; a name with `/`, starting with `.`, longer
  than 31 bytes or `MENU` is refused).
* The list (subtitle: `<pad> - <core>`): a row per remap, its inputs as
  the label (ES's name of the input when the pad is connected and
  configured, `D-PAD UP`, `L1`..., else its evdev name: `SOUTH`, `TL`,
  `HAT0 RIGHT`, `AXIS 2+`) and `-> <keys or buttons>, CORE: <buttons>,
  AUTOFIRE <rate>` under it; FROM THE OLD JOYSTICK-TO-KEYBOARD MAP when
  Main would convert a `_jk.map`; NEW REMAP (a connected pad; NO MORE
  REMAPS at 32; CONNECT THE CONTROLLER TO ADD REMAPS otherwise); CLEAR ALL
  REMAPS (YES / NO).
* A remap (EDIT REMAP / NEW REMAP): INPUTS (the capture popup: up to 4 of
  the pad's inputs pressed together, taken on the first release; Escape
  clears, another controller or 10 seconds without a press cancels),
  SENDS (PRESS BUTTONS OR KEYS: the same capture with any keyboard's keys
  too; ADD A KEYBOARD KEY from the list of KEYBOARD REMAP; CLEAR), CORE
  BUTTONS (not for a keyboard's map: RIGHT, LEFT, DOWN, UP, BUTTON 1 to
  28, A toggles ON / OFF), AUTOFIRE (Main's rates from `autofire_rates`),
  DELETE (a listed remap). Leaving it stores it with Main's rules (an
  incomplete new remap is dropped with a toast, the same inputs replace a
  remap).
* Leaving the list with changes asks SAVE THE CHANGES? (Batocera's
  editor): YES writes the 768-byte map in the background, or removes the
  file after CLEAR ALL REMAPS with nothing added (Main's "Clear"); NO
  keeps the file as it was.

KEYBOARD REMAP (subtitle: the keyboard), Main's "Remap keyboard"
(`kbd_<id>.map` in `config/`, 256 bytes, `remap[from] = to`):

* REMAPPED KEYS: each remapped key and what it types; A picks what it
  types (NOT REMAPPED first, then every key);
* REMAP A KEY: the key (every evdev code below 256 with a name, named as
  SDL names its scancode: `CAPSLOCK`, `LEFT CTRL`), then what it types
  (any key but itself, as Main ignores a key mapped to itself);
* CLEAR ALL REMAPS (YES / NO).

Main's screen asks to press the keys on the keyboard; here they are
picked from lists, so a pad can edit it and nothing depends on the
keyboard layout. Edits are kept until the menu closes, then written
atomically in the background (Main's "Finish"), or the file removed when
nothing is remapped (Main's "Clear": the same as no file for Main).

The list is read again (busy popup) when the menu comes back on top
after a change (define, reset, a per-core deletion, a remap saved).

The device id comes from the pad's event node (`DeviceIdentity::read`)
and `controller_unique_mapping` of the INI Main reads (`MiSTer.ini`, or
the alternative its OSD selected, `read_altcfg`); no mapping file is
read, the directory listings say what exists.

# Services, security, storage, video and audio, date and time, updates, information

## Gating and entries

* Compiled with the cargo feature `mister-system` (and in test builds):
  `src/app/guis/mod.rs` declares `mister` under
  `cfg(any(feature = "mister-system", test))`.
* The hooks of `menu_stubs.rs` return an entry only when
  `mister::system::enabled()` (MiSTer mode, detected once per process):
  showing the entries loads nothing until a screen opens.

| Hook | Entry | Screen |
|---|---|---|
| `system_information` | SYSTEM SETTINGS > INFORMATION, main menu INFORMATION (Kid and Kiosk modes) | `info::open` |
| `mister_services` | SYSTEM SETTINGS > SERVICES | `services::open` |
| `mister_security` | SYSTEM SETTINGS > SECURITY | `security::open` |
| `mister_storage` | SYSTEM SETTINGS > STORAGE (NETWORK SHARES inside) | `storage::open` |
| `mister_video_audio` | SYSTEM SETTINGS > VIDEO & AUDIO | `ini_settings::open` |
| `mister_display` | SYSTEM SETTINGS > DISPLAY (SCREEN ROTATION, SCREEN OFFSET X/Y, CRT OUTPUT) | `display::open` |
| `mister_date_time` | SYSTEM SETTINGS > DATE & TIME (MAC ADDRESS inside) | `date_time::open` |
| `mister_updates` | SYSTEM SETTINGS > UPDATES | `updates::open` |
| `mister_scripts` | SYSTEM SETTINGS > SCRIPTS | `scripts::open` |
| `updates_and_downloads` | main menu UPDATES & DOWNLOADS (Batocera's place for updates) | `updates::open_downloads` |

`date_time::open_mac_address` and `storage::open_shares` are also NETWORK
SETTINGS' MAC ADDRESS and NETWORK SHARES rows.

## Shared helpers (`system_screen.rs`)

* `Loaded<St>`: a settings menu built from a state loaded in the
  background. `open` shows Batocera's busy popup (`GuiLoading`) while the
  load runs on the shared background worker, then pushes the menu;
  `act(title, action, done)` runs an action and the reload in one
  background call, gives the result to `done`, then rebuilds the rows in
  place (cursor kept). `show(state)` rebuilds from a state at hand (a
  worker's post). Nothing happens once the menu is closed.
* `busy`, `message`, `confirm`, `toast`, `pick` (a list of choices, the
  cursor on the current one), `edit_text` (the text popup, the on-screen
  keyboard when it is on), `value_text`, `add_info`, `add_action`,
  `post_waker` (a worker's waker posting a plain function to the GUI
  thread, which finds its state in a thread-local).
* The message, toast, value and text entry helpers are `live.rs`'s.
* Every backend call blocks (process starts, `/proc` scans, SD writes,
  remounts): no screen makes one on the GUI thread. Each screen reaches the
  system through a small trait (`ServicesBackend`, `SecurityBackend`,
  `StorageBackend`, `TimeBackend`, `UpdatesBackend`; INFORMATION takes a
  collect function, VIDEO & AUDIO a root directory) with a `System*`
  implementation over the backends, so the tests drive the screens with
  fakes.

## SERVICES (`services.rs`)

* One row per service (SSH, FTP, SAMBA (FILE SHARING)): its state
  ("RUNNING, STARTED AT BOOT"...) and a switch showing whether it starts
  at boot; "NOT INSTALLED" without its binary.
* A on a row turns it on or off at once and at boot (`services::set`,
  what `ssh_on.sh`/`ssh_off.sh` and the FTP and Samba scripts do), under
  the busy popup, then reloads the states. Turning SSH off asks first
  (it also ends the open sessions), as decided.
* Batocera's services list saves on close; here each change applies at
  once (the task's "immediate start/stop"), so a failure is reported on
  the row's action.

## SECURITY (`security.rs`)

Neutral, as decided: for each item its state and the fix, never a
warning by itself.

* ROOT PASSWORD ("THE DEFAULT PASSWORD, KEPT AFTER LINUX UPDATES") and
  SAMBA PASSWORD: the row shows the mask; A opens the text editor (the
  on-screen keyboard) starting empty, so no password is ever shown. The
  Samba password is checked (`check_samba_password`) before anything
  runs.
* SSH HOST KEYS: shared by every MiSTer install, or unique; GENERATE NEW
  HOST KEYS after a confirmation (clients will report a changed key).
* ANONYMOUS FTP: off, downloads only, or downloads and uploads; DENY
  ANONYMOUS UPLOADS when uploads are allowed ("KEPT AFTER LINUX
  UPDATES": re-applied at the first start after an update, see the
  [services notes](mister-system-services.md)).
* The services' states, and MANAGE SERVICES (the SERVICES screen).

## STORAGE and NETWORK SHARES (`storage.rs`)

* STORAGE: Main's storage state[^main-menu] laid out as Batocera's
  storage row (a label and a short value: Batocera never puts a value
  text beside a long line under the label): SD CARD or USB as the value,
  under the label what the row means, or Main's `No USB found, using SD
  card` when it fell back to the SD card. Main's label as the value
  ("STORAGE: SD CARD", repeating the row's label) left a few pixels
  between it and the line under the label at 640x360, where they read as
  one text (a port bug fixed). Then SWITCH TO USB / SWITCH TO SD
  CARD when Main offers it (greyed as "NO USB DRIVE FOUND" otherwise).
  The switch warns that the drive must be there at startup (Main waits
  30 s, then falls back to the SD card), writes `device.bin`, then
  offers to restart.
* DRIVES: the SD card, USB drives and shares with their file system and
  free space (Main's "mb"/"gb" format), Main's storage marked; EJECT
  (confirmed) for USB drives and shares.
* OPTICAL DRIVE > PHYSICAL DISCS: OFF, ASK, AUTO-LAUNCH, what a game
  disc in a USB optical drive does; applied and saved as soon as it
  changes (the screen rebuilds on mount changes). See the
  [physical discs notes](mister-physical-discs.md).
* While the screen is open, `DriveMonitor` (a worker sleeping in `poll`
  on `/proc/self/mounts`) posts a new list after each mount or unmount;
  the screen rebuilds with it and recomputes which USB drive Main would
  use, without any I/O on the GUI thread. Closing the screen (B, BACK or
  START) stops the worker (its save function).
* NETWORK SHARES: the status (mounted or not, the CIFS mounts, kernel
  support), MOUNT NOW / UNMOUNT (the configured shares), UNMOUNT ALL
  (every CIFS mount, set here or not: `cifs_umount.sh --all`,
  `cifs::unmount_all`; shown while any is mounted, also without a server
  set), and every key of `cifs_mount.ini` that
  matters (server, share, folder, user, password masked, domain, local
  folders, base folder, mount options, mount at boot, wait for the
  server, single connection). Edits show at once and are written when
  the screen closes (only when changed, keeping the file's other lines),
  or before a mount.
* A mount or unmount runs on its own `Job` with a progress card: a CIFS
  `mount(2)` on an unreachable server cannot be interrupted, so the menus
  stay usable and can be closed; the result is a toast or a message, and
  the screen reloads if it is still open.

## VIDEO & AUDIO (`ini_settings.rs`)

* INI FILE: `MiSTer.ini` or an alternative INI Main lists
  (`AltInis`); switching saves the changes first. The menu opens on the
  INI Main reads (`read_altcfg`: the choice of its OSD, one page of
  `/dev/mem`), else `MiSTer.ini`, and the row names what is in effect:
  * no `MiSTer.ini` (Main reads it): NONE (MAIN'S DEFAULTS). Main never
    reads `MiSTer_example.ini` in its place (`ini_parse` returns when
    `FileOpen` fails, `cfg_parse` keeps its defaults)[^main-cfg]; the
    menu shows the example (`IniFile::template`) and says the first
    change saves it as `MiSTer.ini` (the Scripts' `ini_settings.sh`
    convention), which is what `IniFile::save` does;
  * another file than the one Main reads: "MAIN_MISTER USES
    MISTER_CRT.INI (CHOSEN IN ITS MENU)", or "MAIN_MISTER USES ITS
    DEFAULTS (ITS INI FILE IS GONE)" when Main's choice was deleted.
* PROFILE IN USE: the INI Main reads; choosing another one selects it as
  Main's OSD does (`altcfg()`), restarts Main's menu, and comes back to
  the previous one after 15 seconds without KEEP. No file is changed. See
  [INI profiles](degauss-system-features.md#ini-profiles).
* Problems in the file: ERRORS IN THE FILE lists the values Main cannot
  read (`Parsed::value_errors`, in Main's `cfg_check_errors` form). The
  options Main does not know (`Parsed::unknown_options`, every one, once;
  Main ignores them) are listed apart, so they are not presented as the
  user's mistakes: OPTIONS OF ANOTHER MAIN_MISTER RELEASE for the example
  (a newer release's example names options, such as
  `vrr_min_framerate`, that an older Main lacks), OPTIONS MAIN_MISTER
  IGNORES ("A TYPO, OR AN OPTION OF ANOTHER RELEASE") for the user's
  file. Main's own error list (`Parsed::errors`, 4 at most) is
  unchanged.
* SETTINGS FOR: ALL CORES (`[MiSTer]`), a section of the file, or
  ANOTHER CORE... (a name checked with `validate_section`); the groups
  then edit that section, with the section in their subtitle.
* The study's groups (VIDEO OUTPUT, ANALOG OUTPUT, PICTURE, AUDIO, then
  MENU AND OSD, BOOT, INPUT, HDMI-CEC) and EXPERT (every other option of
  Main's table). Each option row tells where else it is set ("ALSO SET FOR
  SNES") or, in a core's section, what every core uses ("ALL CORES: 1"),
  and when it applies when that is not the next core start ("USED AT THE
  NEXT RESTART" for `bootcore`, `bootcore_timeout`, `bootscreen`,
  `waitmount`, `main`; "MISTERSTATION'S SCREEN FOLLOWS AT THE NEXT
  RESTART" for `video_mode`, `fb_size`).
* Editors: named choices for `vsync_adjust`, `vscale_mode`, `vrr_mode`,
  `hdr`, `hdmi_limited`, `ntsc_mode`, `direct_video`, `dvi_mode` (DEFAULT
  is Main's auto), `vga_mode` (keywords); OFF/ON for 0-1 numbers; the
  values of numbers with fewer than 32 of them; the files of `Filters/`,
  `Shadow_Masks/`, `Presets/`, `Filters_Audio/` (listed on the worker when
  the group opens); the text editor for the rest, lists separated with
  `|`. Every list starts with DEFAULT (AS FOR ALL CORES in a core's
  section): the line is commented out (`IniDocument::unset`). A value the
  menu does not know stays selectable. `fb_terminal` is shown, not
  editable.
* Choice changes are applied to the document when the group closes, text
  edits at once (a value Main would not read back, e.g. with `;`, is
  refused with Main's reason). Changes are kept as operations.
* When VIDEO & AUDIO closes, a changed file is saved with the editor's
  conflict check (`IniFile::save`: `MiSTer.ini.bak`, atomic write). When
  another program changed the file meanwhile, the user chooses APPLY (the
  operations are applied to its new content and saved) or DISCARD. The
  toast says the changes apply when the next core starts; boot and
  screen options also show Batocera's "REBOOT REQUIRED" toast.

## DISPLAY (`display.rs`)

* SCREEN ROTATION (Batocera's display rotation row: AUTO, the default,
  then 0, 90, 180 or 270 degrees clockwise) and SCREEN OFFSET X / Y (-100
  to 100 pixels): ES's `ScreenRotate` and `ScreenOffsetX/Y`, which ES
  takes from its command line only and never saves, kept in
  `SavedScreenRotate` and `SavedScreenOffsetX/Y` (written only when not
  at their defaults, AUTO and 0, as `SavedVSync` keeps the VSYNC row) and
  applied at startup unless `--screenrotate` / `--screenoffset` is given
  (`es_main::apply_saved_screen`). AUTO follows Main_MiSTer's
  `osd_rotate` (`1` rotate right: 270 degrees; `2` rotate left: 90; else
  0), resolved at each opening of the display.
* Applied when the menu closes: the live settings set, then
  `es_main::request_screen_placement` and `framebuffer::request_reclaim`:
  the main loop takes the screen again as `SIGUSR1` does, and
  `PlatformState::open` puts the rotation and offsets in the display
  configuration (the display is recreated at each acquisition).
* A quarter turn turns the screen's size (`VideoConfig::turn_screen_size`,
  read by `fbdev::geometry_for` when `ScreenWidth/Height` are not set): a
  portrait screen, as Batocera's display rotation gives ES a turned
  display. ES's `--screenrotate` keeps the window's size (its quirk, kept
  for the option).
* When the screen comes back at another size, the next main loop step
  closes the GUIs above the view controller (laid out for the old size)
  and rebuilds the views with their themes (`rebuild_for_new_screen_size`;
  Batocera restarts or reboots after such a change). A folder's own
  rotation keeps its own rebuild; the new global rotation becomes its
  base.
* A new rotation is previewed (Degauss's 15 seconds,
  `gui_rotation_preview`): saved only when kept, the previous one back
  with REVERT, back or the end of the countdown.
* Deviation from Batocera: AUTO follows Main's `osd_rotate` (Batocera's
  is the display's default); applied at the menu's close, previewed,
  instead of after a reboot. SCREEN OFFSET is a MiSTer addition.
* CRT OUTPUT (OFF, 15 KHZ, 31 KHZ): MiSTerStation on the analog output
  with stock Main and the official menu core (phase 1): `[Menu]` options
  of `MiSTer.ini` written with their rollback, then Main reloads its menu
  core; the screen state is loaded on the background worker when the
  menu opens. See the [display and CRT notes](mister-crt.md)[^crt].
* Cost: opening reads and parses `MiSTer.ini` (about 20 KB) on the
  background worker; a rotation or offset change takes the screen again
  once (an F9 round trip at most, the display recreated); a CRT OUTPUT
  change writes the INI and restarts Main's menu core.

## DATE & TIME and MAC ADDRESS (`date_time.rs`)

* TIME ZONE: the region list, then the region's zones (cities shown with
  spaces), as `timezone.sh`; applying copies the zone file, then
  `reload_local_time` runs on the GUI thread before the screen is rebuilt,
  so the dates shown use the new zone. "NOT USED" when `/etc/localtime`
  does not point to the setting.
* DATE AND TIME with the synchronization state ("SYNCHRONIZED, NTP
  RUNNING"), SYNC CLOCK NOW (one SNTP exchange with `0.pool.ntp.org`, 5 s
  at most; the correction is shown), NTP SERVERS (the `server` / `pool`
  lines of `/etc/ntp.conf` under the label; A edits them as one line,
  names separated by spaces or commas, each checked as `ntpd` resolves it
  (`valid_server_name`), then `services::set_ntp_servers` writes
  `server <name> iburst` lines, restarts `ntpd` when it runs and keeps a
  copy for Linux updates (`persist::record_ntp`); unchanged servers write
  nothing; `/ETC/NTP.CONF IS MISSING` without the file), REAL-TIME CLOCK
  ("NOT FITTED" without an RTC board), SAVE TIME TO THE RTC once the
  clock is synchronized.
* MAC ADDRESS: the current address and the next restart's (marked when it
  is the address every MiSTer shares, or when it changes at the next
  restart), USE A RANDOM ADDRESS (locally administered) and ENTER AN
  ADDRESS (multicast and zero addresses refused); a change shows the
  "REBOOT REQUIRED" toast.

## UPDATES and UPDATES & DOWNLOADS (`updates.rs`)

* LINUX VERSION, CHECK FOR UPDATES (its last result under it), START
  UPDATE, and the databases of `downloader.ini` with their last check
  ("3 FILES TO UPDATE", "UP TO DATE", "FAILED: ...").
* CHECK FOR UPDATES AUTOMATICALLY (Batocera's CHECK FOR UPDATES switch,
  `updates.enabled`, on by default; named apart from the manual check
  above it), applied when the menu closes. The last automatic check's
  report fills the rows above as a manual check does, when the screen
  opens. See the [updater notes](mister-system-update.md) ("Automatic
  check for updates").
* OPTIONAL DATABASES (`optional_databases.rs`), first in the DATABASES
  group: Batocera's content downloader on MiSTer, the optional databases
  of Downloader / Update_All in Update_All's groups with INSTALLED or NOT
  INSTALLED, added to or removed from `downloader.ini` after a
  confirmation; the list in use, UPDATE THE LIST and LOAD THE LIST FROM A
  FILE (Update_All's latest list, only when asked), ADD A DATABASE (the
  user's own), and the other databases of `downloader.ini` (gone from
  Update_All's list, or the user's own); not selectable while a job runs.
  Catalog, editing rules and cost: the
  [updater notes](mister-system-update.md) ("Optional databases").
* CORE UPDATES (`core_updates.rs`): the cores the updates installed, and
  what the databases list compared with the last list seen; the network
  only on its REFRESH. See
  [Core updates](degauss-system-features.md#core-updates).
* A check or an update is an `UpdateTask` (its own thread for the job's
  duration) with Batocera's progress card; it keeps running when the
  menus close, and reopening the screen shows it (CHECKING... or
  UPDATING..., and CANCEL). The result is handed to the GUI thread.
* After an update: a toast with the counts, or a message listing what
  failed; when Main_MiSTer or its menu core was replaced, "MISTER MUST
  RESTART BEFORE A GAME CAN START. RESTART NOW?", and RESTART MISTER stays
  in the menu until then (`update::reboot_pending`).
* LINUX UPDATE (feature `mister-linux-update`, and test builds): offered
  after an update brings another release (the release of the database
  whose version the updater picked). The screen shows every safeguard
  with its state: MEMORY and FREE SPACE (available against needed, OK or
  NOT MET), BOOT DISK (`check_boot_disk`), DOWNLOAD (MD5, size, every
  member verified before anything is replaced), PREVIOUS SYSTEM (kept as
  `.prev`), BOOTLOADER (read back), SETTINGS (carried over and re-applied),
  RESTART (through init). INSTALL LINUX is shown only when every check
  passes, and asks a last explicit question ("INSTALL" / "NO"; B is NO).
  The update runs on its own thread with a progress card; success asks to
  restart; a refusal or failure says nothing installed was changed; a
  critical error shows the updater's instructions.
* Without the Linux update feature, a release found by a check is shown
  as "AVAILABLE, NOT IN THIS BUILD".

## INFORMATION (`info.rs`)

VERSIONS (MiSTerStation's version, `MISTERSTATION_VERSION_STRING` as in
the main menu's footer (ES's `2.12.0rp-dev` before), with its build
date, Main_MiSTer, Linux, kernel),
SYSTEM (CPU, load, temperature "N/A", memory, uptime, display), STORAGE
(each drive's free space, Main's storage marked), NETWORK (hostname,
Main's IP address and link, each interface's state and MAC, gateway,
DNS), BLUETOOTH (adapters), all read once by `info::collect` on the
background worker.

## Cost of these screens

| State | Threads | Reads | Writes |
|---|---|---|---|
| Feature off | not compiled | | |
| Setting off, or no screen open | 0 | one setting read per main menu build | 0 |
| A screen opening, or an action | the shared background worker while it runs (`GuiLoading`) | the backend's (see its notes): a `/proc` scan, `/etc/shadow`..., `downloader.ini`, the INI (20 KB) | only the action's |
| STORAGE open | the drive monitor (64 KiB stack) | `/proc/self/mounts` (1 to 2 KB, RAM) and one `statvfs` per drive per mount change | 0 |
| A share mount or unmount | one `Job` (128 KiB stack) until it returns | the backend's | `cifs_mount.ini` when edited |
| A check or update | one `UpdateTask` thread (512 KiB stack) for its duration, whether menus are open or not | the updater's | the updater's |
| VIDEO & AUDIO open | 0 | the INI once, and once one page of `/dev/mem` (the INI Main reads, `read_altcfg`) and a `stat` of that INI when another is edited; the pickers' directories once per open | 2 atomic writes on close, only when changed |

Memory: a screen holds its rows (a few text caches each) while open;
VIDEO & AUDIO also holds the INI's lines and the file lists; nothing is
kept after a screen closes, except the updates' last check result and
offered Linux release (a few hundred bytes) and a running job's state.

## Performance and the free-when-unused review (wave 6)

Group I of the [performance baseline](../research/performance-baseline.md)[^perf-baseline]
(scenario `mister-menus`); nothing visible changes.

Changed:

* SERVICES, SECURITY, DATE & TIME: the `/proc` scans read `comm` and
  `ntpd`'s pid file; SECURITY's SHA-crypt of the default password runs
  once per root hash (see [the services notes](mister-system-services.md)[^services]).
* DATE & TIME: `timezone::current_zone` remembers its answer while
  `linux/timezone` is unchanged (one `stat` instead of about 1,800
  `stat`s, 30 directory listings and 600 allocations per opening and
  after each action; see [the settings notes](mister-system-settings.md)[^settings]).
* STORAGE: `storage::main_storage` reads `device.bin` and checks the USB
  drives once instead of twice.
* BLUETOOTH: turning PAIR BLUETOOTH PADS AUTOMATICALLY on read Main's INI
  (`device.bin`, `/dev/mem`, the 20 KB `MiSTer.ini` from the SD card,
  parsed) on the GUI thread; the screen now sends
  `Command::ResetBeforePair` and the Bluetooth worker reads the INI
  before resetting (same order: reset, then automatic pairing).
* VIDEO & AUDIO: an option group listed the INI's sections
  (`IniDocument::sections`: the whole document copied and scanned) once
  per option for the "ALSO SET FOR" note; now once per group (about 100
  copies of 20 KB fewer for the biggest group on the GUI thread).

Reviewed and kept (cheap, or bounded and outside a hot path):

* STORAGE opens `/proc/self/mounts` and the network screens open their
  netlink sockets on the GUI thread when they open: non-blocking system
  calls on RAM file systems; the reads run on the workers.
* `timezone::reload_local_time` (`tzset`) must run on the GUI thread
  (environment change); one call per time zone change.
* VIDEO & AUDIO's notes still look each option up in each section
  (`IniDocument::get` walks the lines): a few sections in practice.
* The live menus rebuild their rows on each worker post (event-driven,
  not per frame); `check_watchers` clones the selected option values on
  each input event.
* Start-up and main menu: nothing of `src/app/mister/system/` runs before
  a screen opens, except the boot tasks (setting on, first start since
  boot, on a `Job`); `system::enabled()` reads the setting first and only
  then asks for the `MiSTer_fb` node.

Found outside these files at the time, and since done (MiSTer screens
I/O work package): CONTROLLER SETTINGS shows BLUETOOTH DEVICES only with
`system::enabled()`; the rest is below.

## MiSTer screens I/O

Nothing visible changes, except the busy popup ("PLEASE WAIT") over the
screens that now read or write the SD card off the GUI thread.

* **`MiSTer_fb` detected once per process**
  (`framebuffer::is_mister`, behind `system::enabled()` and every MiSTer
  mode check): the driver is built into MiSTer's kernel and cannot
  appear or go while MiSTerStation runs; one `stat` at the first call
  instead of one per call (about ten per SYSTEM SETTINGS build). Tests
  fake it per thread (`framebuffer::set_test_is_mister`).
* **CONTROLLER SETTINGS, MAIN_MISTER MAPPINGS**
  (`gui_controllers_settings.rs`): the state of each pad was read on the
  GUI thread while the menu was built (`mister_map::main_status`: the
  pad's event node, `/proc/bus/input/devices`, and `device.bin`,
  `/dev/mem` and the 20 KB `MiSTer.ini` twice per pad). Now
  `mister_map::status_query` collects the pads' nodes and capabilities
  from the input manager (memory only), the busy popup runs
  `StatusQuery::run` on its shared background thread (Main's root and INI
  read once for all the pads, through `input_map::MainLookup`), then the
  menu is built with the result. Without MiSTer mode or without pads,
  the menu opens at once as before. DE10-Nano: with two pads, about 4 SD
  card reads (one 20 KB) and two `mmap`s of `/dev/mem` fewer, and none
  on the GUI thread (estimate: 5 to 20 ms of menu opening moved off the
  UI thread; the popup's fade-in shows only if it takes longer).
* **The reset of a pad's mappings** deletes the files behind the busy
  popup, then shows the same message.
* **Saving a controller configuration in MiSTer mode**
  (`gui_input_config.rs`): `mister_map::save_job` copies what the
  conversion reads and the busy popup writes Main's mapping on its
  thread (the event node, `/proc/bus/input/devices`, `device.bin`,
  `/dev/mem`, `MiSTer.ini`, the existing map, one atomic write with two
  `fsync`s: 10 to 50 ms on the SD card, estimate); the screen's callback
  and its closing follow, then the message box, as before. The callback
  running after the write, a controller menu reopened by it reads the new
  file.
* **Closing SOUND SETTINGS** (`gui_menu.rs`) re-opened the volume control
  twice (ES's two save functions), re-reading `device.bin` and
  `Volume.dat` on a MiSTer; it is re-opened once, only when AUDIO CARD or
  AUDIO DEVICE changed (see [the menu notes](app-guis-menu.md)[^app-guis-menu]).
* **Closing NETWORK SETTINGS** no longer waits for the Wi-Fi worker: the
  worker saves and detaches on its own thread (`Worker::stop_detached`),
  and `wpa::wait_closed()` joins it before the next Wi-Fi menu starts and
  before a reboot or power-off. The worker's lifetime rules hold: it only
  blocks in bounded requests, owns everything it uses, and its last posts
  reach no menu. Up to 2 s per request (6 s at worst) no longer freeze the
  UI when `wpa_supplicant` hangs (see [the network notes](mister-system-network.md)[^network]).
* **Duplicates merged**: `controllers::main_ini` and `MainEnv`'s INI
  reading are `ini::main_config`; the device ids and file names of both
  controller menus come from `input_map::MainLookup`; their resets share
  `input_map::delete_files`; `main_root_dir` uses
  `storage::read_device_bin`; `info.rs` uses `storage::space`
  (`statvfs`).
* `InputManager`'s unconfigured pads (`mister_map::read_main_mapping`)
  stay on the GUI thread (their configuration is needed at once), with
  Main's root and INI read once per pad instead of twice when the
  `gamecontrollerdb` is tried.

## Deviations of these screens

* Storage switch: Main's System Settings writes `device.bin` and reloads
  its menu core (`load_core menu.rbf`)[^main-menu]. Here `device.bin` is
  written and the menu offers to restart the system: MiSTerStation must
  release the screen while Main restarts and take it back afterwards, and
  the launch code that does this (`file_data::launch_platform`) is not
  public; a restart also renews MiSTerStation's own view of Main's root
  (cores scan, `MiSTer.ini` path). The FIFO is still checked first, so the
  setting is not changed behind a Main that is not running.
* Services apply at once instead of when the menu closes (Batocera).
* KEYBOARD REMAP picks the keys from lists where Main's "Remap keyboard"
  asks to press them, and writes when the menu closes (Main: on Finish);
  an empty remap removes the file, which Main reads the same as an empty
  table. NTP SERVERS, UNMOUNT ALL, PER-CORE MAPPINGS and PAIRING AGENT are
  MiSTer additions (Batocera has no equivalent).
* The text editor does not mask what is typed (the on-screen keyboard has
  no password mode); the rows always show the mask and the editor starts
  empty.
* Group headers follow the framework: shown only when the theme styles
  them.

## Tests of these screens

30 unit tests (`cargo test --lib guis::mister::{services,security,storage,ini_settings,date_time,updates,info}`), on the host and under
`qemu-arm`, drive the screens through the window like a user (cursor, A,
B, message box buttons, typed text) on fake backends:

* services: rows and states, a toggle applied and reloaded, the SSH
  confirmation (NO changes nothing, YES passes the confirmation), a
  failure message;
* security: rows, passwords typed into an editor that starts empty, the
  Samba password refused before any call, host keys and FTP fixes and the
  page following them;
* storage: free space text, the drive list following mount events and
  closing stopping the watch, eject, the switch warning and the restart,
  Main's USB choice from a drive list;
* network shares: invalid values refused, edits shown and masked, MOUNT
  NOW saving first and mounting on its job, closing saving changes only,
  UNMOUNT ALL for a share mounted elsewhere without a server set, no
  unmount row with nothing mounted;
* VIDEO & AUDIO (on temporary INI files): named choices checked against
  Main's values and the INI validator, editors per option type, values
  and "also set for" notes, edits saved on close byte-exact elsewhere with
  the backup, a new core section, a conflict applied again, file pickers,
  a missing `MiSTer.ini` named as Main's defaults and created from the
  example by the first change, the example's unknown options not shown as
  errors, the INI Main reads opened first and named when another is
  edited;
* date and time: region then city, the zone written then the clock
  reloaded, sync then save to the RTC, no RTC rows without an RTC, NTP
  servers typed, refused (a bad name, none at all), unchanged and saved,
  no editor without `ntp.conf`, MAC addresses typed, refused and random;
* updates: a check per database, an update running across a closed menu,
  CANCEL, the restart prompt and RESTART MISTER, the Linux safeguards
  (NOT MET hides the install), the final confirmation, the restart after
  the Linux update, the release picked from the update's report;
* information: every row and its format.

## To check on a DE10-Nano (these screens)

* The busy popup and progress cards over the menus with the software
  renderer; the drive list updating when a USB drive is plugged in and
  pulled out with STORAGE open; the STORAGE row's short value for each
  of Main's states, with room left before it at 640x360.
* The storage switch, then the restart, with Main finding the USB root.
* A share mount on an unreachable server: the menus stay usable, the card
  stays until `mount(2)` returns.
* The on-screen keyboard for the passwords; the time zone change shown at
  once in MiSTerStation's clock (musl's `TZ` reload).
* An update replacing `MiSTer`, the restart prompt, and no game launch
  before the restart; the Linux update screen's checks on the real disk.

## Follow-ups of these screens

* A public way to reload Main's menu core with the screen released and
  taken back (in `file_data::launch_platform`), which would let the
  storage switch (and an "apply now" of `MiSTer.ini`) reload the menu core
  as Main does instead of restarting.
* A password mode for `GuiTextEditPopup` / the on-screen keyboard.

# SCRIPTS (`scripts.rs`)

MiSTer's scripts (`Scripts/*.sh` on Main's storage: update_all,
downloader, mrext's tools...) run from MiSTerStation's own menu, as
Main's System menu > Scripts runs them[^main-scripts], and the user comes
back to the same row. The owner's decisions (2026-12-14): an entry of the
MiSTer menus only (SYSTEM SETTINGS > SCRIPTS, Main's place; no system in
`es_systems.cfg`), with the script feature of Degauss[^degauss] (a
competing frontend; behaviour only) under MiSTerStation's rules. Stock
Main_MiSTer, unchanged. Backend: `src/app/mister/system/scripts.rs`;
screen: `src/app/guis/mister/scripts.rs`.

## What the user sees

1. **Main's warning**, once per opening (`MENU_SCRIPTS_PRE`): its text,
   with NO (first, and on B), YES and YES, AND DON'T ASK AGAIN. The last
   one writes the SD card's CID (the first 32 bytes of
   `/sys/block/mmcblk0/device/cid`) to Main's own
   `config/script_confirm`, as Main does: a choice made in either menu
   holds in both. When the CID cannot be read, that button is not shown
   (Main would store zeros, which never match: it would ask again).
2. **The list** of the Scripts folder (`<Main's root>/Scripts`: the SD
   card, or the USB drive Main uses as its storage), as Main's browser
   lists it (`ScanDirectory` with `SH` and `SCANO_DIR`, `DirentComp`):
   folders first, then the scripts without `.sh`; hidden entries and
   `System Volume Information` left out, links followed; the extension
   `sh` exactly, ignoring case; Main's order (the labels compared ignoring
   ASCII case over the shorter length, a label ending in a dot and three
   characters counting without them, the shorter first).
   `misterstation.sh` is left out of the top folder (run from here it
   would only ask MiSTerStation to take the screen back; Degauss leaves
   out its own `degauss.sh`). A folder opens its own list (titled with its
   name); B goes back to the parent. An empty or unreadable folder is said
   ("NO SCRIPTS FOUND IN ...", "COULD NOT READ ...:" with the error).
3. **A script runs at once** (A on its row), as from Main's menu: the
   owner's decision (2026-12-14) is no confirmation per script (Degauss
   asks one), Main's one-time warning being enough.
4. **The script's terminal**: tty2, in Main's console mode, exactly what
   Main shows (`agetty`'s issue line, the script's output, then "Press any
   key to continue"; a failure adds "Script exited with status N", as
   Degauss does). The keyboard types into it; pads too, through Main's
   own virtual keys while the framebuffer is shown (arrows, Enter, Esc,
   Space, Tab, Page Up/Down, `input.cpp`): scripts using `dialog` work
   with a pad. Ctrl-C stops the script, not the prompt.
5. **Back**: after the key, MiSTerStation takes the screen again; the
   menus never left the stack, so the cursor is on the script's row. The
   music starts again; the file caches are dropped (a script may change
   files), as after Batocera's external programs.

## The hand-over

`file_data::run_console_session` releases the UI as for a game (sound,
input, window, display platform) through
`LaunchPlatform::release_console`, which calls
`FbOwner::release_for_console`:

1. as before a core: the compositor's table off, Main's mode written back
   (if the two pages or the wide mode were on), then tty1 given back in
   `KD_TEXT` with its keyboard (`Hold::release`). The kernel ignores a
   VT switch away from a VT in `KD_GRAPHICS` (`change_console`)[^linux-vt],
   so this comes first;
2. `fb_cmd1 8888 1 <w> <h>` at the console size Main chose when it showed
   the framebuffer (`FbGeometry::native_width/height`), waited for in the
   driver's `mode`: the terminal size a script gets from Main's menu (its
   columns and lines, which `dialog` uses), and the size the next
   acquisition divides from (otherwise it would divide our own smaller
   mode again). The framebuffer stays shown: Main keeps every input
   device ungrabbed.

Then `scripts::run` (the GUI thread blocks, as during a game):

1. the wrapper is written to `/tmp/misterstation/script` (mode `0700`):
   Main's (`MENU_SCRIPTS_FB`: `LC_ALL=en_US.UTF-8`, `HOME=/root`, `cd` to
   the script's folder, the script, "Press any key to continue"), plus
   `LAUNCH_ORIGIN_ID=misterstation` (Degauss sets `degauss`), `trap : INT`
   (not inherited by the script), the status line, a script without its
   `x` bit run with `/bin/bash`, and the key read here (`read -r -s -n
   1`: Main reads it itself once `agetty` ended);
2. `VT_ACTIVATE 2` on `/dev/tty0` (opened `O_NOCTTY`: MiSTerStation leads
   its session without a terminal), and the switch waited for on
   `/sys/class/tty/tty0/active` (`POLLPRI`, notified by `redraw_screen`),
   at most 2 s: no `VT_WAITACTIVE`, which waits forever when the kernel
   ignores the switch. Not shown: nothing runs, "THE SCRIPT'S TERMINAL
   COULD NOT BE SHOWN";
3. `/sbin/agetty -a root -l <wrapper> --nohostname -L tty2 linux`,
   Main's command line, through `/usr/bin/setsid` (a session of its own:
   see the deviations), started with `SIGINT` and `SIGQUIT` at their
   default actions (`signal::DefaultInterrupts`): `misterstation.sh`
   starts MiSTerStation as a background job of a non-interactive shell,
   which ignores both, and an ignored signal stays ignored across `exec`
   (`agetty` hands its own to the login program): Ctrl-C would do
   nothing and the wrapper could not even trap it;
4. one `poll(2)` on the child's pidfd, the inotify watch of
   `/tmp/CORENAME` (`CoreNameWatcher`) and `tty0/active`; no timer but
   the one below. The state machine (`scripts::Machine`):
   * the script ends: the session ends;
   * Main's F9 (a keyboard's) does `video_chvt(1)` (Main believes its VT
     is 1: only its own Scripts session sets 2, which also mutes its
     global keys): tty2 is brought back 300 ms later (`SETTLE`: after
     Main's own `VT_WAITACTIVE 1` returned, which would otherwise wait
     for tty1 until the script ends). F12 hides the framebuffer and opens
     the OSD: the script goes on unseen, F9 shows it again;
   * `CORENAME` other than `MENU` (the script loaded a core, or the user
     did from Main's OSD): the session waits for the menu core, as after
     a game; then the screen is taken again. A script still running then
     goes on unseen on tty2 ("THE SCRIPT IS STILL RUNNING IN THE
     BACKGROUND."); its `agetty` is reaped later, and no other script
     starts while it runs (they would share tty2: "A SCRIPT IS STILL
     RUNNING: ...");
   * `SIGTERM` (`misterstation.sh --stop`) ends the wait; the main loop
     then quits as usual;
5. `VT_ACTIVATE 1`, waited for the same way; then `reacquire(true)`:
   `FbOwner::acquire` (F9 only if Main hid the framebuffer meanwhile; our
   mode, the console held in `KD_GRAPHICS` again, the two pages), the
   display reopened, a full repaint.

## Concurrency with the updater

A script session holds the native updater's run lock
(`/tmp/misterstation-update.lock`, `flock`, `update::lock_file`) for its
whole duration, and does not start while it is held ("AN UPDATE IS
RUNNING. TRY AGAIN ONCE IT IS DONE."): our update, database and Linux
runs and the optional databases' edits take the same lock. The lock file
alone, not `acquire_lock`'s `/proc` scan: the script may well be
update_all or downloader itself. The other direction already exists: an
update of ours refuses to start while update_all, downloader or
`update.sh` runs (`concurrent_updater`, `/proc/<pid>/cmdline`), which
also covers a script left running in the background. The automatic
check is read-only and starts from the GUI thread's timers, which do not
run during a session.

## Edge cases

* A script that reboots or powers off: as from Main's menu.
* A script that runs `misterstation.sh`: it only sends `SIGUSR1` to us,
  which ends nothing (the wait goes on); left out of the top folder.
* Main restarted on the menu while the script runs (`CORENAME` rewritten
  with `MENU`): ignored; Main shows its menu, F9 brings the framebuffer
  back on tty1, then tty2.
* A script reading the keyboard after F12 (Main's OSD has the input):
  stuck until F9 or F12, as with Main.

## Deviations from Main

* No `..` row and no way above the Scripts folder (Main's browser walks
  the whole card from there); `.zip` files are not shown as folders (a
  script inside an archive cannot run); `menu.rbf` and `menu_20*` files
  are hidden as Main hides them (Main quirk kept).
* Main bug fixed: the wrapper quotes the paths (Main's `cd $(dirname %s)`
  and `%s` break on a space).
* Main bug fixed: Main forks `agetty` from its own process, which leads
  no session (`app_restart` forks twice; on the board Main's pid is its
  session's plus one), so `agetty` cannot make tty2 its controlling
  terminal (`TIOCSCTTY` needs a session leader): Main's scripts run with
  no controlling terminal, Ctrl-C reaches nothing, and the script stays
  in Main's process group. Started the same way from MiSTerStation, the
  script was in MiSTerStation's session and process group (seen on the
  board: `tpgid` -1, the script's group MiSTerStation's pid). `setsid(1)`
  (not a group leader here: it calls `setsid()` and `exec`s `agetty` in
  the same process, which the pidfd follows) gives the script tty2 as its
  controlling terminal and keeps its signals away from MiSTerStation;
  without `/usr/bin/setsid`, `agetty` is started directly.
* Degauss's additions: the status line,
  `LAUNCH_ORIGIN_ID`, non-executable scripts run with Bash, Ctrl-C keeping
  the prompt.
* Without `fb_terminal` Main runs scripts in its OSD (`MENU_SCRIPTS`,
  `popen`, output only): not ported, MiSTerStation needs `fb_terminal`
  to show at all.
* With `fb_terminal=2` (analog CRT console, 640x240), Main shows the
  console scaled to the whole output; `fb_cmd1` integer-scales and
  centres it. A deliberate deviation, accepted by the owner
  (2026-12-14).
* Degauss's SHOW SCRIPTS FOLDER option is not ported: the entry is in
  SYSTEM SETTINGS, which MiSTer mode always shows (Batocera's rule).

## Cost

Nothing until SCRIPTS opens: the entry is a function pointer. Opening:
the CID and `config/script_confirm` (32 bytes each) and one `readdir` of
the folder on the background worker; one `readdir` per folder opened.
While a script runs: the UI released as during a game (textures freed,
evdev closed), the GUI thread asleep in one `poll` on three descriptors
(pidfd, inotify, sysfs), a 300 ms timeout only after someone else's VT
switch; the wrapper (about 400 bytes) in `/tmp`. Everything is closed
when the session ends; a script left running keeps only its `Child`
(a pid) until reaped.

## Tests

`cargo test scripts` (backend and screen): Main's listing rules on a
temporary folder (hidden entries, links, broken links, `.SH`, `.sh.bak`,
`.zip`, `menu_20*`, `misterstation.sh` at the top only), `DirentComp`'s
order and quirks, the extension rule; the warning (no CID, a short CID,
another card's file, remembered as Main writes it, a short file compared
with zeros); the wrapper's exact text and quoting, the wrapper run by
Bash (folder, environment, status line, prompt); Main's `agetty` command
line, through `setsid` or not; the wrapper's mode; the state machine (end, F9 and the settle
time, a core then the menu with the script ended or still running, a
quit); whole sessions on a fake `SessionOps` (the calls in order: switch,
spawn, wait, switch back; tty2 not shown runs nothing; a failed start
gives tty1 back; signals that are not a quit ignored); the run lock
shared both ways with the updater; the screen on a fake backend (the
warning and its buttons with and without a CID, NO leaves, YES lists,
DON'T ASK AGAIN remembered then skipped, a folder and B, a script
run at once with the cursor kept, every
refusal and failure message, an empty and an unreadable folder). The
`VT_ACTIVATE` encoding and its failure on a non-console are in
`core::sys`.

## On the DE10-Nano (2026-12-14)

MiSTerStation's menu core, 1080p output, the two UI pages on; a test
script of our own in a scratch subfolder of `Scripts` (printing its
terminal and environment, a `dialog` box, a key read, exit status 3),
keys sent by a uinput keyboard, tty2's text read from `/dev/vcs2` (no
framebuffer read); everything removed afterwards:

* SYSTEM SETTINGS > SCRIPTS: Main's warning, YES, the folders first,
  the test folder, the script (then with a confirmation per script, since
  dropped): the session switches to
  tty2 with the framebuffer in Main's console mode (`8888 1 1920 1080`,
  one page; the doubled mode before and after), the script sees
  `/dev/tty2`, 240 columns and 67 lines (Main's console),
  `LAUNCH_ORIGIN_ID=misterstation`, `SIGINT` not ignored (MiSTerStation
  itself has it ignored, inherited from `misterstation.sh`'s background
  start: `SigIgn` 0x1002); `dialog` draws and takes Enter.
* `chvt 1` during the script (what Main's F9 does): tty1 at once, tty2
  back within the settle time ("tty2 to the front again").
* The first build started `agetty` without a session: the script was in
  MiSTerStation's session and process group, without a controlling
  terminal (`tpgid` -1). Main's own process leads no session either
  (Main's pid is its session's plus one), so Main's scripts have none.
  With `setsid`: the wrapper leads its session, tty2 is its controlling
  terminal; `SIGINT` to the foreground group (Ctrl-C) during the
  script's `read` ends it ("Script exited with status 130") and the
  prompt stays; `dialog` handles `SIGINT` itself, as on any terminal.
* "Script exited with status 3", "Press any key to continue", a key:
  tty1, the two pages and the compositor back, a full repaint; Return
  twice runs the same script again (the cursor stayed on its row, the
  second of the folder).
* YES, AND DON'T ASK AGAIN wrote Main's `config/script_confirm` (32
  bytes: the CID's first 32); the next opening went straight to the list;
  the file was removed afterwards (it did not exist before).
* With `/tmp/misterstation-update.lock` held (as during an update), the
  script was refused and nothing started.
* No kernel oops; Main's mode and the console as before the test.

Not tried on the board (the owner's state or scripts): a script loading
a core (the core path is the unit tests' and the launcher's), F9 and F12
from a real keyboard, a pad in `dialog`, update_all and downloader.
`SIGQUIT` reaches the script ignored (`SigIgn` 0x4 inside it while
MiSTerStation spawns `agetty` with it at its default action): set by
`agetty` or Bash, not checked further (Ctrl-\ only).

# Cost

| State | Threads | fds | Reads | Writes |
|---|---|---|---|---|
| Feature off | not compiled | | | |
| Setting off, or no system menu open | 0 | 0 | 0 (the hooks are function pointers) | 0 |
| NETWORK SETTINGS open | 1 worker (the Wi-Fi worker, which also keeps the network status), 64 KiB stack, asleep in `poll` | control socket, `eventfd`, netlink | the backends' (see their notes); the rows are rebuilt per posted state (about 15 rows; the WI-FI COUNTRY list holds 250 short strings, about 6 KB, rebuilt with them) | 0 |
| A hostname or IP change | the busy popup's shared thread, while it runs | | `dhcpcd.conf` (1.4 KB) or `hostname` + `hosts` | the backends' atomic writes |
| BLUETOOTH open | 1 worker | bus socket, `eventfd` | the backend's | 0 (bluetoothd writes its pairing files) |
| CONTROLLERS open | the busy popup's thread while reading | 1 transient per pad and keyboard | `es_input.cfg` (3-6 KB), `/proc/bus/input/devices` (about 2 KB); per pad and keyboard: three `ioctl`s; per keyboard its remap (256 B); two directory listings for every device together; `device.bin`, `/dev/mem` and the INI (about 20 KB) once, only when a device can be described | only RESET, a per-core deletion and a changed KEYBOARD REMAP (on close) write (same thread) |
| ARCADE GAME BUTTONS | the busy popup's thread | | `device.bin`, one listing of `_Arcade` (a few hundred names), then the MRA picked (a few KB) | 0 |
| CONTROLLER SETTINGS open, MiSTer mode with pads | the busy popup's thread while reading | 1 transient per pad | the same, plus the `gamecontrollerdb` files of a pad without mapping file | only a confirmed reset deletes files (same thread) |
| NETWORK SETTINGS closed | the Wi-Fi worker until it has saved and detached (bounded requests), not waited for | its sockets until then | 0 | the daemon's `SAVE_CONFIG` when changed |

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
queue-backed fakes of the Wi-Fi worker (states and network statuses)
and of the Bluetooth worker (commands recorded, states posted by the test), the network
writers' `FakeOps` on a fake MiSTer root (release `dhcpcd.conf`,
`hostname`, `hosts`, dhcpcd as pid 321), a fake Main tree for the
mapping files and a fake `/sys` for the USB reset. They cover the rows
of every state, cursor kept across rebuilds, switches and lists acting
at once, the commands sent, toasts shown once, keys and hidden networks
through the text entry, invalid values, hostname and static IP written
then reverted byte for byte, the MAC ADDRESS and NETWORK SHARES links,
agent dialogs (answers, cancellation under another menu through the
posted pump, closing with the menu), a pairing cancelled from its row and
from DEVICE OPTIONS, the PAIRING AGENT setting sent and saved (removed at
its default), device options closing when the device is gone, mapping
state with `controller_unique_mapping`, reset, DEFINE BUTTONS, the pads
of `es_input.cfg` not plugged in (listed, reset; nothing offered when
Main needs the device), per-core mappings deleted one by one and all,
the arcade buttons of an MRA, the keyboards and a remap edited, written
on close and cleared, and the workers dropped when a menu closes; and
the waker posting one pump per burst.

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
* A per-core mapping made in Main's OSD, deleted in PER-CORE MAPPINGS:
  the core follows the pad's mapping again; the ARCADE GAME BUTTONS of a
  game against what the core does with the pad.
* BUTTON/KEY REMAP: see the advanced maps in [the input notes](mister-system-input.md)
  ("To validate on the DE10-Nano").
* KEYBOARD REMAP: the keyboard's id against Main's `kbd_<id>.map`, a
  remap made here used in a core and in Main's OSD, CLEAR ALL then the
  keyboard back to normal; a keyboard and a mouse receiver not mistaken
  for each other.
* PAIRING AGENT `NoInputNoOutput` with a keyboard asking a passkey (the
  pairing should fail, as Batocera's), CANCEL of a pad in pairing mode.
* `connected_pads` (`input_manager::joystick_ids`) with pads hot-plugged many times.

# Follow-ups

* Bluetooth options and controller options of `MiSTer.ini`
  (`bt_auto_disconnect`, `bt_reset_before_pair`, `player_N_controller`)
  are in VIDEO & AUDIO > INPUT; NETWORK SHARES is in STORAGE.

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
[^services]: Porting notes: MiSTer services, security, network shares and persistence
[^settings]: Porting notes: MiSTer system settings writers
[^update]: Porting notes: native MiSTer updater
[^main-menu]: Main_MiSTer menu.cpp (System Settings storage entries)
[^perf-baseline]: Performance baseline (wave 6, phase A)
[^app-guis-menu]: Main menu and settings menus porting notes
[^main-cfg]: Main_MiSTer cfg.cpp (cfg_parse, ini_parse, cfg_get_name, cfg_error)
[^main-scripts]: Main_MiSTer menu.cpp at ac2e102 (MENU_SYSTEM_SUB_SCRIPTS, MENU_SCRIPTS_PRE, MENU_SCRIPTS_FB, MENU_SCRIPTS_FB2), file_io.cpp (ScanDirectory, DirentComp, get_display_name, FileSaveConfig), video.cpp (video_chvt, video_fb_enable, video_cmd), input.cpp (pad keys while the framebuffer is shown)
[^degauss]: Degauss README, Running MiSTer scripts (PolyForm Noncommercial: behaviour only)
[^linux-vt]: Linux vt_ioctl.c (change_console ignores switches in KD_GRAPHICS) and vt.c (redraw_screen notifies tty0/active)
[^crt]: Porting notes: MiSTer display rows and CRT output (phase 1)
