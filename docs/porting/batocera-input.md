---
type: Porting Notes
title: "Batocera input: configuration lookup, automatic pads, players, light guns, controller menu"
description: "How MiSTerStation adds Batocera's input features (I2-I4, I6, I7, I9-I14, M24): Batocera input names, the es_input.cfg lookup and system file, pads configured from GameController mappings, controller toasts, player assignments and FirstJoystickOnly, trigger resting values, wheels, the light gun manager and Sinden border, and the CONTROLLER SETTINGS menu, with their costs, deviations and what is left to other files."
tags: [porting, batocera, input, joystick, players, light-gun, sinden, mister, controllers]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T14:31:13Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: core-input, resource: /porting/core-input.md, title: "Core input (InputConfig, InputManager, CECInput)" }
  - { id: mister-input, resource: /porting/mister-system-input.md, title: "Porting notes: controller mappings shared with Main_MiSTer (src/app/mister/system/input_map)" }
  - { id: menus, resource: /porting/app-guis-menu.md, title: "Main menu porting notes" }
  - { id: b-im, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputManager.cpp, title: "Batocera InputManager.cpp" }
  - { id: b-ic, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputConfig.cpp, title: "Batocera InputConfig.cpp" }
  - { id: b-gic, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiInputConfig.cpp, title: "Batocera GuiInputConfig.cpp" }
  - { id: b-gdd, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiDetectDevice.cpp, title: "Batocera GuiDetectDevice.cpp" }
  - { id: b-gun, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/GunManager.cpp, title: "Batocera GunManager.cpp" }
  - { id: b-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp, title: "Batocera Window.cpp" }
  - { id: b-gs, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiSettings.cpp, title: "Batocera GuiSettings.cpp (onMouseClick)" }
  - { id: b-cl, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentList.cpp, title: "Batocera ComponentList.cpp (onMouseClick)" }
  - { id: b-gcs-43, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiControllersSettings.cpp, title: "Batocera 43.1 GuiControllersSettings.cpp (openControllersSpecificSettings_sindengun)" }
  - { id: b-sinden, resource: https://github.com/batocera-linux/batocera.linux/tree/batocera-43.1/package/batocera/controllers/guns/sinden-guns, title: "Batocera 43.1 sinden-guns package (udev rules, virtual-sindenlightgun-add, -remap)" }
  - { id: main-input, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp, title: "Main_MiSTer input.cpp (Sinden quirk)" }
  - { id: main-gun, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/input.cpp, title: "Main_MiSTer input.cpp at ac2e102 (the light gun quirks, lines 5280-5403)" }
  - { id: b-guns, resource: https://github.com/batocera-linux/batocera.linux/tree/batocera-43.1/package/batocera/controllers/guns, title: "Batocera 43.1 gun packages (udev rules and merge scripts)" }
  - { id: b-gcs, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiControllersSettings.cpp, title: "Batocera GuiControllersSettings.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: es-im, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp, title: "EmulationStation InputManager.cpp" }
  - { id: udev-db, resource: "https://github.com/systemd/systemd/blob/main/src/libsystemd/sd-device/device-private.c", title: "systemd sd-device (udev database files under /run/udev/data)" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera input

Batocera's input features[^features], re-implemented from their behavior
with Batocera's behavior by default[^decisions]. The base port and the
earlier additions (confirm / cancel helpers, players' controllers,
Main_MiSTer mappings) are in [the core input notes](core-input.md)[^core-input].

## Files

| File | Content |
|---|---|
| `src/core/input_config.rs` | Batocera input names (I2), `DEVICE_MOUSE`, `DEVICE_GUN` |
| `src/core/input_manager.rs` | lookup (I3), automatic pads (I4), toasts (I6), players and `FirstJoystickOnly` (I7, M24), resting values (I11), wheels (I14), gun and mouse configurations |
| `src/core/input_manager/sdl_mapping.rs` | SDL GameController mapping to ES names, `gamecontrollerdb.txt` lookup |
| `src/core/input_manager/sysfs.rs` | udev properties, USB / Bluetooth parent, battery level, from sysfs and udev's database |
| `src/core/input_manager/mister_map.rs` | Main_MiSTer's `gamecontrollerdb` entry for unknown pads, Main mapping status and reset |
| `src/core/gun_manager.rs` | light guns (I12) and the Sinden border (I13) |
| `src/core/guis/gui_input_config.rs` | per-device skippable rows, trigger axis (I9) |
| `src/core/guis/gui_detect_device.rs` | hotkey cancel, mouse ignored (I10) |
| `src/app/guis/gui_controllers_settings.rs` | CONTROLLER SETTINGS, the OTHER SETTINGS control rows |
| `src/app/guis/menu_stubs.rs` | `controllers_settings`, `input_options_rows` |
| `resources/gun.png` | the crosshair, Batocera's (MIT) |

## Batocera input names (I2)

`InputConfig::load_from_xml` also maps an input Batocera names
differently under ES's name when the entry has no input of that
name[^b-gic]: `l2` / `r2`, `l3` / `r3`,
`hotkey` (`hotkeyenable`), and `joystick1up` / `joystick1left` /
`joystick2up` / `joystick2left`, each of which gives both of ES's
directions (`leftanalogup` and, with the axis reversed, `leftanalogdown`).
Batocera's shoulders, `pageup` / `pagedown`, are ES's own older names,
which ES's `isMappedLike` already accepts: they are read exactly as ES
reads them, so ES's `loadFromXML` results are unchanged for every name
ES knows (checked by the reference test `es_reference_data::input_config`).
Batocera's names are kept, so writing the file back loses nothing; ES's
names are always written. Batocera's `a` / `b` are ES's (east / south).

## Configuration lookup (I3)

`loadInputConfig` follows Batocera[^b-im]: the user's `es_input.cfg`, then
a system-wide `es_input.cfg` next to the binary (never written), each
first **exactly** (GUID and name, then the GUID without SDL 2.26's name
CRC and the name), then **approximately** (the GUID, then the name, then
the GUID without the CRC on both sides, the earlier ES bug fix). ES looked
the GUID up, then the name[^es-im]: two pads sharing a GUID (common with
cheap pads) now get their own entries. The system file costs one `stat`
for a device the user's file has no exact entry for.

## Automatic configuration (I4)

A joystick without configuration is configured, then saved with
`writeDeviceConfig` like one made in ES's screen, from:

1. Main_MiSTer's mapping file (MiSTer mode, existing behavior);
2. MiSTer mode: Main's own `gamecontrollerdb` entry of the pad (its user
   file, then its database), through Main's conversion
   (`mister_map::read_gamecontrollerdb`): ES and the cores then use the
   same mapping[^mister-input];
3. a `gamecontrollerdb.txt` in `~/.emulationstation`, then next to the
   binary: the last line for the pad's GUID (or the GUID without the
   name CRC) for `platform:Linux` or no platform.

`load_from_sdl_mapping` turns SDL's names into ES's (Batocera wrote its
own names): SDL's `a` (south) is ES's `b`, `b` (east) ES's `a`, `x` /
`y` are ES's `y` / `x`, `back` is `select`, `dpup`... the d-pad, a stick
axis gives both directions (`leftx:a0`: `leftanalogleft` axis 0 -1 and
`leftanalogright` +1), triggers and thumbs ES's names. `select` becomes
the hotkey when the mapping has none. The fields of a mapping ES does not
use (`guide`, `misc1`, `platform`...) are skipped quietly, others logged.
Batocera bug fixed: the GUID and the name fields are skipped by position
(a name with a `:` was read as an input).

SDL's own database (`SDL_GameControllerMappingForDeviceIndex`) needs the
SDL event source to expose it, see "Left to other files".

Cost: per pad without configuration, at hotplug: two `stat`s, a file
read only when present (a full `gamecontrollerdb.txt` is about 600 KB,
read and scanned once, under 50 ms on the DE10-Nano, estimate); in
MiSTer mode Main's two text files the same way.

## Controller toasts (I6)

A joystick that was not open (not the second "added" event of a pad
present at startup) shows `<pad icon> <name> connected`, a removed one
`... disconnected`, a wheel icon for wheels, when
`ShowControllerNotifications` is on (Batocera's default, on). One toast
per hotplug.

## Players (I7) and FirstJoystickOnly (M24)

* `compute_last_known_players_device_indexes` (Batocera's
  `computeLastKnownPlayersDeviceIndexes`) gives each player its joystick
  with `file_data::controllers::assign_players` (path, GUID + name, name,
  free pads, holes filled), on every hotplug and when the menu saves the
  assignment: a few settings lookups.
* The players are sorted, and `INPUT P<n>PATH` matched, by Batocera's
  `getSortDevicePath`: the sysfs path of the pad's Bluetooth parent, else
  its USB parent (stable across reboots for a pad in the same port), else
  the device node or `<index>@<GUID>`. `%CONTROLLERSCONFIG%` uses the
  same path.
* `FirstJoystickOnly`: `window_input` drops a joystick input when the
  joystick is not player 1's (or, without players, not device index 0),
  as Batocera's `Window::input`; the keyboard, CEC and the guns are never
  filtered. One settings lookup per joystick input.
* `player_input_configs` (`getInputConfigs`), `joysticks()`,
  `joystick_battery_level` and `last_known_players_device_indexes` serve
  the menu and the controller activity of the overlays.
* Keypad Enter acts as Return (upstream 07e76e75[^upstream]): a keyboard
  key event for keypad Enter reaches the window as Return unless the
  keyboard configuration maps keypad Enter itself, so remotes that pair as
  a keyboard and send keypad Enter for OK can select. The lookup runs only
  for that key.

## Resting values (I11)

Batocera subtracts each axis' resting value (`SDL_JoystickGetAxisInitialState`)
before the dead zone test, so a trigger resting at -32768 is not a
pressed "minus" direction[^b-im]. Here the resting value is the axis'
value when a pad of that GUID is first opened (`EventSource::joystick_axis`
at open time), kept per `<axis>@<GUID>` for the session like Batocera's
cache. One map lookup per axis event.

## Wheels and the parent device (I14)

`sysfs.rs` reads, for a `/dev/input/eventN` node only:
`/sys/class/input/eventN/dev` and udev's database entry
`/run/udev/data/c<major>:<minor>`[^udev-db] (`ID_INPUT_WHEEL`,
`ID_INPUT_GUN`, `ID_INPUT_GUN_NEED_BORDERS`, set by Batocera's udev
rules); the device's sysfs ancestors and their `subsystem` links (the
parent); a `power_supply` below the USB / Bluetooth device (`capacity`,
else `capacity_level`) for the battery. No libudev, no enumeration of
every input device: a few small reads in RAM file systems per hotplug
(battery: when a controller of the activity bar changes, and on
`power_supply` uevents). Without udev or Batocera's rules, nothing is a
wheel or a gun.

### Pad battery (`batocera-padsinfo`, `ScriptId::PadsInfo`)

Batocera reads the pads' batteries with `batocera-padsinfo`, forked
every 15 s by its watcher thread when the script exists
(`CheckPadsBatteryLevelComponent`), and shows them in the controller
activity bar only (SHOW CONTROLLER BATTERY LEVEL); its controller menu
has the switch, not the levels[^b-gcs]. The script lists
`/sys/class/power_supply/*/device/input/input*/event*` with each
supply's `POWER_SUPPLY_CAPACITY` (else `CAPACITY_LEVEL`) and `STATUS`.
`sysfs::battery_level` reads the same files for the node asked about,
on the overlays' `power_supply` uevents ([overlay notes](batocera-overlays.md)),
on every installation; `ScriptId::PadsInfo` stays for
`isScriptingSupported`'s parity only (nothing forks the script). A
charging pad shows no level (Batocera's `-1`).

* Batocera bug fixed: the charging pad's level was made `-1` only when
  the number of pads had not changed since the previous check, so a
  pad plugged in to charge showed a level until the next check.
* Batocera bug fixed (no effect here): `updateBatteryLevel` compares the
  script's `device` (the `/dev/input/eventN` node, the script prints no
  `path`) with the pads' GUIDs, so on Batocera Linux no level reached
  the bar; the node is matched here.

## Light guns (I12)

`gun_manager` re-implements Batocera's Linux `GunManager`[^b-gun]:

* a gun is an event node with `ID_INPUT_GUN=1` and absolute X and Y
  axes; `ID_INPUT_GUN_NEED_BORDERS=1` marks a Sinden. Without Batocera's
  udev rules (MiSTer Linux runs eudev without them, a PC), a node whose
  input device is one of the guns Batocera 43.1's rules or Main_MiSTer's
  quirks know, by its USB ids or its name, belongs to that gun
  (`sysfs::gun_node`; `sysfs::gun`, the evdev source's `is_gun`, for each
  node; the table and its sources in
  [light guns without Batocera's udev rules](#light-guns-without-batoceras-udev-rules));
  not on a Batocera installation, whose rules merge a gun's raw nodes
  into one virtual gun, and where the devices are never read (an atomic
  load per node instead of a read);
* a raw Sinden (no Batocera rules) is several event nodes with the same
  USB ids: a mouse (the absolute position and the trigger, pump and rear
  left as mouse buttons 1, 3 and 2), a keyboard (`KEY_1`, `KEY_2` and the
  arrows) and, with the firmware's joystick mode MrLightgun's MiSTer
  driver asks for, a joystick. Batocera's rules disable the raw nodes
  (`ID_INPUT_MOUSE=0`, `ID_INPUT_KEYBOARD=0`, `ID_INPUT_KEY=0`) and
  `virtual-sindenlightgun-add` merges the two with `evsieve` into one
  "Sinden lightgun" gun, mapping `key:1`/`key:2` and the arrows to
  `btn:1`/`btn:2` and `btn:5`..`btn:8`[^b-sinden]. Nothing merges them
  elsewhere; see [a raw Sinden's nodes](#a-raw-sindens-nodes)
  for what the gun manager reads of it. The scan keeps one gun per raw gun (a Sinden or
  any other gun of the table), in every build (the light gun cores and
  `has_sinden` need it without the Sinden driver): its nodes are
  grouped by their USB device (`sysfs::usb_device`, the sysfs ancestor
  holding `idVendor`, also what the Sinden driver reports), and the gun is
  the node udev marks if it marks one (rules installed outside Batocera),
  else the first node, by event number, that aims: absolute X and Y axes
  (`ABS=` of the input device's `uevent`) and not a node Batocera's rules
  disable (`GunMatch::aims`), and for a raw Sinden every node that aims
  (its mouse and its joystick); a gun's node without a USB device is a gun
  of its own (see [to check on hardware](#to-check-on-hardware));
* its d-pad (`BTN_5`..`BTN_8`), start (`BTN_MIDDLE`) and select (`BTN_1`)
  are inputs of the fixed gun configuration (`DEVICE_GUN`); the trigger
  and the second button are mouse buttons 1 and 3, the mouse
  configuration's confirm and back (on Linux, SDL reports the gun as a
  mouse to Batocera; without its pointer hit-testing, a click is always
  the button);
* the guns are numbered by sysfs path and by the names chosen in
  [LIGHTGUNS](#lightguns);
* a crosshair (`:/gun.png`, tinted per gun when there are several, mixed
  with another color while a button is down) where it aims, hidden 5 s
  after its last event (`DrawGunCrosshair`);
* `KEY_CONFIG` shows "CALIBRATING GUN" over a dark screen until released;
* toasts on plug and unplug (`ShowGunsNotifications`), none for the guns
  present at startup.

Lean design: Batocera keeps a udev monitor polled every frame and two
`ioctl`s per gun per frame. Here the scan (`rescan`) lists
`/sys/class/input` and reads the udev entry of each event node, at
`input_manager::init` (start, return from a game), on each joystick
hotplug and when the event source requests it (`request_rescan`). With
guns, one thread (64 KiB stack) waits in `poll` on their nodes, collects
their events and wakes the UI thread once per burst (coalesced), plus
once 5 s after the last event to hide the crosshairs; positions come
from the `ABS_X` / `ABS_Y` events. Without a gun: no thread, no
descriptor. Each event is applied in order, so a press and its release
read together are two inputs (Batocera compared states once per frame
and lost such clicks). The node's `EVIOCG*` requests, its events and the
thread's stop `eventfd` go through `core::sys` (`input`, `EventFd`,
`poll`): `gun_manager` holds no `unsafe` code, and the thread owns a
clone of its stop descriptor instead of a raw number.

## A raw Sinden's nodes

MiSTerStation supports the Sinden's **joystick mode only** (the owner's
decision of 2026-11-26): its driver, which MiSTerStation runs (the
[Sinden notes](sinden.md)), forces it for both players
(`--set Joystick=1`), with Sinden's default `JoystickModeButton*` table
(custom button keys are not supported, MiSTerStation never writes a
button key; a layout is set in MiSTerStation's own mapping). The gun's
three HID interfaces (mouse, keyboard, joystick) are always there; in
joystick mode the joystick reports:

| | Joystick mode |
|---|---|
| Position | joystick node, `ABS_X` / `ABS_Y` 0 to 65535 |
| Trigger | button 1, `0x120` (off screen button 2, `0x121`) |
| Pump, front left | buttons 2 and 3, `0x121`, `0x122` |
| Front right | button 4, `0x123` |
| Rear left, rear right | buttons 5 and 6, `0x124`, `0x125` |
| D-pad | buttons 7 to 10, `0x126` to `0x129` |

What MiSTerStation does with them (`gun_manager`, `input_manager`),
without any mapping by the user:

* **Both aiming nodes are the gun**: the scan makes a raw Sinden one gun
  read from every node that aims (`Gun::inputs`: the mouse and the
  joystick node, each with its own axis range). The mouse node is still
  read for the pointer: the gun reports on its mouse (Sinden's default,
  `ABS_X` / `ABS_Y` 0 to 32767, the trigger `BTN_LEFT`) until the driver
  set it up, and a system's driver (a desktop with the sinden-ui
  package, whose configuration MiSTerStation does not force) may keep
  the mouse mode. One more descriptor in the gun thread's `poll`, only
  while a Sinden is plugged. The node naming the gun is the first by
  event number (Main_MiSTer's ids and the toasts are read from it).
* **The joystick mode's buttons** (`light_guns::SINDEN_JOYSTICK_BUTTONS`,
  read only for a gun needing the border, so another gun's `BTN_TRIGGER`
  is not one) get Main_MiSTer's menu map's roles (`gun_manager::joy_role`):
  the trigger confirms (mouse button 1 where the gun aims), the off
  screen trigger, the pump and the left side buttons go back (mouse
  button 3; several held are one press), front right is Start and rear
  right Select (`DEVICE_GUN`'s `BTN_MIDDLE` and `BTN_1`), the d-pad is
  `DEVICE_GUN`'s up, down, left, right (`BTN_5`..`BTN_8`). The gun
  manager sends the two mouse buttons on every platform (SDL reports a
  gun's mouse buttons only, not its joystick's).
* **The joystick node is not a pad**: `input_manager` closes a joystick
  with a Sinden's USB ids as soon as it is opened (outside a Batocera
  installation): no player, no "connected" toast, no configuration.
  Before, in joystick mode, the gun was also an unconfigured pad, which
  the device detection could take, and in MiSTer mode
  `read_main_mapping` configured it from the menu map a Sinden launch
  writes (`input_<vid>_<pid>_v3.map`), so its buttons would have navigated
  a second time as a pad's and the gun taken a player.
* `es_input.cfg` holds nothing for the gun: `DEVICE_GUN` and the mouse
  keep their fixed configurations (Batocera's), and nothing is written.

Batocera's own Sinden configuration gives the buttons other roles
(`virtual-sindenlightgun-add`: rear left `BTN_MIDDLE`, Start; front
right `KEY_2`, nothing for `GunManager`; rear right `KEY_1`, Select);
MiSTerStation follows Sinden's defaults and Main_MiSTer's menu map, so a
button does the same in the menus and in Main's OSD. `joy_role` is the
one place to change if the owner prefers Batocera's.

## Light guns without Batocera's udev rules

Batocera finds its guns through udev: its rules (one package per gun
family, `package/batocera/controllers/guns/*/99-*.rules`[^b-guns]) mark
the raw event nodes of a gun, run a script that merges them with
`evsieve` into one virtual gun, and mark that virtual device
`ID_INPUT_GUN=1`. Outside Batocera neither the rules nor the scripts
exist. `input_manager::light_guns` re-implements what the rules
recognise as one table (`FAMILIES`), joined with the guns Main_MiSTer
gives a light gun quirk[^main-gun] (the MiSTer launch needs those, see
the [MiSTer notes](mister.md)). Batocera 43.1 is the reference: tag
`batocera-43.1` (commit `155c2d8`); the 17 rule files are identical on
`master` (checked 2026-11-24). Main_MiSTer's `input.cpp` is at
`ac2e102`.

**Cost**: for each event node udev does not mark a gun (never on a
Batocera installation), one read of its input device's `uevent`
(`/sys/class/input/eventN/device/uevent`: `PRODUCT=` bus/vendor/
product/version, `NAME=`, `UNIQ=`, `ABS=`), at a scan or when the evdev
source asks `sysfs::gun` about a pointer. It replaces the former reads of
`id/vendor`, `id/product` and `capabilities/abs`: one read per node as
before, the axes included. A `batocera.conf` key is read only for a node
whose name needs one (the Samco Leonardo).

| Family | USB ids (Main_MiSTer `input.cpp` line) | Names (Batocera 43.1 rule, line) | Gun node | Border | Main quirk |
|---|---|---|---|---|---|
| Sinden | `16c0`/`16d0` with `0f01`, `0f02`, `0f38`, `0f39` (5389-5403) | `Unknown SindenLightgun*` (`99-sinden.rules`:3) | first aiming node | yes (`99-sinden.rules`:7) | `LIGHTGUN` |
| GunCon 2 | `0b9a:016a` (5299-5309; `99-guncon.rules`:2) | | the kernel driver's single node | | `LIGHTGUN_CRT` |
| GunCon 3 | `0b9a:0800` (5311-5321; `99-guncon3.rules`:2) | | the driver's node | | `LIGHTGUN` |
| GunCon through RetroZord / Reflex Adapt | `2341:*` or `1209:595a` with `RZordPsGun` in `UNIQ` or the name; `16d0:127e` with `ReflexPSGun` (5286-5297) | | first aiming node | | `LIGHTGUN` |
| X-Gunner | `1209:0001`-`0004` (5323-5333) | `HONGWEIHUA XGUNNER-P[1-4] *` (`99-xgunner-lightguns.rules`:4-7) | not `HONGWEIHUA XGUNNER-P[1-4]` (line 13) | | `LIGHTGUN_MOUSE` |
| GUN4IR | `2341:8042`-`8049` (5335-5345) | `Arduino LLC GUN4IR Pro Micro P*`, `Arduino LLC GUN4IR Micro P*`, `Arduino LLC GUN4IR P*` (`99-gun4ir.rules`:3-5) | first aiming node | | `LIGHTGUN` |
| OpenFIRE | `f143:*` with `OpenFIRE ` in the name (5347-5363) | `OpenFIRE FIRECon P[1-4] *` (`99-openfire-guns.rules`:3-6) | not `OpenFIRE FIRECon P[1-4]` (line 9) | | `LIGHTGUN` |
| Blamcon | `3673:0100`-`0103`, `0200`-`0203` (5365-5375) | `Props3D Blamcon Lightgun - P[1-4]*` (`99-blamcon.rules`:3-6) | first aiming node | | `LIGHTGUN` |
| Retro Shooter | `0483:5750`-`5753` (5377-5387) | `3AGAME 3A-3H Retro Shooter [1-4]*` (`99-retroshooter-guns.rules`:4-7) | not `3AGAME 3A-3H Retro Shooter [1-4]` (line 14) | | `LIGHTGUN_MOUSE` |
| AimTrak | `d209:1601` (5280-5284: the `lightgun` flag, no quirk) | `Aimtrak ATRAK Device #*`, `Ultimarc Ultimarc`, `Ultimarc ATRAK Device #*` (`99-Aimtrak_ATRAK.rules`:3-5) | first aiming node | | (none) |
| AE lightgun | | `Arduino LLC Arduino Micro*` (`99-aelightgun.rules`:2) | first aiming node | | |
| DolphinBar | | `HJZ Mayflash Wiimote PC Adapter Mouse` (`99-dolphinbar.rules`:1) | the node itself | | |
| Fusion | | `Fusion Mini P[1-2]*` (lines 3-4), `Fusion Piggie [1-4]*` (lines 7-10) of `99-fusion-lightguns.rules` | not `Fusion Piggie [1-4]` (line 14) | | |
| OneHit | | `OneHit OneHit #*` (`99-onehit.rules`:2) | first aiming node | | |
| Samco | | `Adafruit ItsyBitsy 32u4 3V 8MHz` (`99-samco-guns.rules`:3); `Arduino LLC Arduino Leonardo` when `controllers.samco-guns.mode` is `gun` (line 2) | first aiming node | | |

* **Matching**: a node belongs to a family when its ids match one of
  Main's rules (with its name or `UNIQ` tag) or its name matches one of
  Batocera's `ATTRS{name}` globs (`*` and `[a-b]`, udev's `fnmatch` for
  these patterns). The families are tried in order; the tagged adapters
  come before the AE lightgun and Samco, whose Arduino names they may
  share.
* **One gun per device**: the raw nodes Batocera's scripts merge
  (`evsieve-helper children` of the USB parent) are the nodes of one USB
  device here; the gun manager keeps one gun per device, the first node
  by event number with absolute X and Y axes that is not a node the
  rules disable (`ID_INPUT_MOUSE=0` and `ID_INPUT_JOYSTICK=0` on the
  gamepad nodes of OpenFIRE, Fusion Piggie, Retro Shooter and X-Gunner).
* **Buttons**: Batocera's scripts also rename the raw buttons to what
  `GunManager` reads (`KEY_1` to `BTN_MIDDLE` for Start, `KEY_5` to
  `BTN_1` for Select, the arrows to `BTN_5`..`BTN_8`...). Without a
  daemon the raw node's own codes reach the gun manager: the trigger and
  the mouse buttons a raw mouse node reports (`BTN_LEFT`, `BTN_RIGHT`,
  `BTN_MIDDLE`) are the gun's, as for the raw Sinden above; the buttons a
  gun sends as keyboard keys stay keyboard keys.
* **Batocera bug fixed**: `virtual-samco-gun-status` reads the mode into
  `SAMCOGUNMODE` but tests `SAMCOGUN`, so a Leonardo was never a gun in
  Batocera 43.1; here it is one when `controllers.samco-guns.mode` is
  `gun`, as the script means.
* **ES quirk kept** (Batocera's): every node named `Arduino LLC Arduino
  Micro*` is an AE lightgun's (its pointer is not a mouse for the evdev
  source), as Batocera's rule disables every Arduino Micro's mouse.

Gaps (need Batocera's daemons, not reproduced):

* **Wiimote** (`pads/wiimotes-rules/99-wiimote.rules`): Batocera merges
  the remote, its IR camera and accelerometer into a `Wii Gun` with
  `virtual-wii-mouse-bar-add` (gun mode of `controllers.wiimote.mode`),
  then calibrates it (`batocera-gun-calibrator-daemon`). The IR node
  reports the camera's dots on `ABS_HAT*`, no `ABS_X`/`ABS_Y`, so
  without the daemon there is no gun. Main_MiSTer drives a Wiimote
  itself (`QUIRK_WIIMOTE`, a light gun when its user toggles it); its
  menus are a documented class-B gap.
* **Steam Deck** (`steamdeckgun`): its gun is the trackpad remapped to
  absolute axes by `steamdeckgun-add` (`controllers.steamdeckmouse.gun`);
  the raw node's `ABS_X`/`ABS_Y` are the left stick: not a gun here.
* **Calibration daemons** (`batocera-gun-calibrator`, the GunCon 3's and
  the Retro Shooter's): their output (`* calibrated`, `Retro Shooter
  Lightgun`) does not exist here; the raw gun is used uncalibrated.
* `ID_INPUT_GUN_NEED_CROSS` (DolphinBar, Steam Deck), set by the rules,
  is not read by this port (the crosshair is drawn for every gun with
  `DrawGunCrosshair`).
* A gun's gamepad node (OpenFIRE, Fusion Piggie, Retro Shooter,
  X-Gunner) is still a pad for the input manager: Batocera's
  `ID_INPUT_JOYSTICK=0` has no equivalent without udev's rules.
* The OneHit's d-pad node also reports `ABS_X`/`ABS_Y`
  (`onehit-add` reads it as a d-pad): the first aiming node is assumed to
  be its mouse (to check on hardware).
* With Batocera's rules and daemons installed outside Batocera, a gun's
  raw nodes are found by the table besides the virtual gun udev marks
  (two guns, the virtual one having no USB device to group them by).

## Sinden border (I13)

`render_borders` draws Batocera's border when a gun needs it, unless
`controllers.guns.bordersmode` is `hidden` or `gameonly` (or always with
`force`): an outer black and an inner white (or red, green, blue) frame,
thin (1 %), medium (2 %) or big (1 % + 2 % of the screen width), over a
4:3 area or the full width. The mode is cached (read at the scan and when
the menu changes it); the other keys are read only while the border is
drawn.

### The UI inside the border

Batocera shrinks the whole UI inside the border[^b-window]: after the
border, `renderSindenBorders` calls `Renderer::setScreenMargin(offset +
outer + inner, outer + inner)`, which keeps the screen's projection and
sets the GL viewport to the screen less that margin on each side. The UI
is therefore **scaled**, not cropped or moved: laid out on the whole
screen as without a border and shown in the border's inside, scaled by
`dx = (width - 2 * marginX) / width` across and `dy` down (anisotropic
with the 4:3 ratio, whose horizontal margin is larger), every scissor
mapped by `screenToviewport` (the same scale and offset, truncated to
integers). The margin stays set between frames; the border itself and the
crosshairs are drawn at `setScreenMargin(0, 0)`, on the whole screen.

Here (`src/core/renderer/margin.rs`, `renderer::set_screen_margin`):

* **Window** (`window_impl::render`): `gun_manager::border_margin` decides
  at the frame's start whether the border is drawn (the same rule) and
  gives its margin; the window sets it before drawing the GUIs, so the
  views, the menus, the popups, the help bar, the FPS box, the clock and
  indicators, the notifications, the screensaver's fade, the `screen`
  extras, the volume box and the calibration screen are inside it;
  `render_borders` draws the border at margin 0 and sets the margin back;
  the crosshairs and the pointer the window draws are at margin 0. Under
  the screensaver (no border) the margin is 0. The margin stays set after
  the frame, so the hit tests between frames see it.
* **Renderer**: the vertices are recorded in the screen's pixels, so the
  scale and offset are folded into the matrix the vertices are transformed
  by (`Viewport::map_matrix`: GL's viewport transform `x * w / W + vx`
  is that product), the scissor of each clip rectangle is Batocera's
  `screenToviewport` kept inside the viewport (GL clips every primitive to
  the viewport), and the scissor with no clip rectangle is the viewport.
  Every backend (software, GL, GLES, Vulkan) gets the same list, already
  in pixels: no backend has a viewport of its own (see the
  [native backend notes](backend-native.md)). `current_matrix` returns the
  layout's matrix (a component reading it back and setting it again is
  not scaled twice); offscreen recording (text glows, shader passes) has
  no margin; screen effects (`screenshader`) cover the pixels showing
  their rectangle; the FPGA compositor's video placement and the
  scanlines of `scanlines.glsl` (screen rows, as `gl_FragCoord`) are
  computed in pixels (`renderer::screen_transform`,
  `renderer::in_screen_pixels`). On MiSTer's menu core, whose half-size
  motion frames are scaled by the FPGA, the renderer also records the
  frame on the layout screen (as without a margin) and the core scales
  the half-size frame of it into the inside (`renderer::margin::Layout`,
  see the [native backend notes](backend-native.md), "Half-size frames
  inside a margin, from the layout screen").
* **Input**: the gun's position, the mouse and touch stay in the screen's
  pixels (Batocera's); the hit tests compare them with the rectangles
  where the margin shows the components (`mouse::screen_rect`, Batocera's
  `getScreenRect(..., viewPort = true)`), so a shot hits what is drawn
  where the gun aims, a row of a menu as an element of a view
  (`gun_menu_shot` keeps its rule: a shot on no element of a menu
  confirms the selected row). The help bar's own test keeps Batocera's
  mix of the mapped rectangle and the screen's height. Drags (lists,
  grids, carousels, the image viewer) move by the pointer's pixels, as
  Batocera's: inside a margin the content follows the pointer about 4 %
  faster (a harmless quirk kept).
* **Free when unused**: without a border, `border_margin` is the one test
  it was in `render_borders`, `set_screen_margin(0, 0)` returns at its
  first comparison, and the renderer adds one branch per `set_matrix`,
  `push_clip_rect` and `pop_clip_rect` (the margin's `Option`); the
  frames are bit for bit the same (tests below). With a border: no
  allocation, the matrix product once per `set_matrix`; the software
  renderer draws every picture scaled (no 1:1 copies: the backgrounds,
  the fonts and the images are resampled, as Batocera's GPU does), see
  the costs in the [native backend notes](backend-native.md).

Batocera bugs fixed (classified as deviations):

* The margin is the frame's own: Batocera set it after the GUIs, for the
  next frame, so the frame where the border appeared had the UI on the
  whole screen under it and the one where it went away the UI shrunk
  without a border.
* The frozen screen behind the menus (`fadeShader`) and a menu frame's
  `menuShader` were read back in pixels and drawn back through the
  viewport, shrunk a second time (and the `menuShader` read the frame's
  place as laid out, not where it is shown): they are read and drawn in
  the screen's pixels.
* A `screenshader` covered the component's rectangle as laid out (its
  `getScreenRect` without the viewport): it covers the pixels showing it.
* The slider's knob, dragged, compared the pointer's pixel with the
  line's place as laid out (the knob ran away from the pointer): the
  pointer is taken back to the layout (`mouse::layout_point`).
* Batocera's `setScreenMargin` ignores `ScreenRotate` (its viewport is
  the unrotated one): the margin is applied on the screen before the
  rotation.
* Batocera maps scissors and hit rectangles only when both margins are
  non-zero; the border always gives both, the mapping is applied for any
  margin.

Not done: omxplayer (ES's Raspberry Pi player, no Batocera counterpart)
places its video window from the layout when the video starts, not inside
the margin.

## Input configuration and device detection (I9, I10)

* `GuiInputConfig`: a pad without hats may skip the d-pad rows (its
  directions are on the stick), a device with one button (or five
  buttons and nothing else) may skip `A`[^b-gic]; keyboards and CEC keep
  ES's list. A button held while one axis moved two or more times (a
  trigger reporting both) is mapped to the axis. ES's list, names and
  hotkey question are kept.
* `GuiDetectDevice`: outside the first run, a joystick's hotkey cancels
  too ("PRESS ESC OR A HOTKEY TO CANCEL."); mouse inputs are ignored.
  Batocera bug not kept: its operator precedence let the hotkey cancel
  the first run[^b-gdd].
* **A light gun is never configured as a pad.** Batocera sends a gun's
  d-pad, Start and Select as inputs of `DEVICE_GUN` (`GunManager`)[^b-gun],
  and `GuiDetectDevice::input` only ignores `DEVICE_MOUSE`[^b-gdd]: holding
  one of those buttons for a second opened `GuiInputConfig` for the fixed
  gun configuration, titled "GAMEPAD -3" (the device id, `-4`, plus one,
  as for any pad), where a gun cannot press anything the screen waits for.
  Batocera bug not kept: `DEVICE_GUN`'s inputs configure nothing
  (`input_config::is_configurable_device` is false for the gun and the
  mouse), so no screen opens for the gun. A raw Sinden's own nodes were
  already out of reach (its joystick is closed, see
  [a raw Sinden's nodes](#a-raw-sindens-nodes)).
* **The way back of a user holding only a gun** (MiSTerStation's, Batocera
  has none: its screens leave by a pad's or the keyboard's buttons). The
  mouse's cancel button (`button_back()`, mouse button 3: the gun's
  second button, off screen trigger, pump or left side button, or a
  mouse's right button) leaves `GuiDetectDevice` outside the first run,
  and, on the first run, skips the configuration while no gamepad is
  plugged (the done callback runs: the start screen opens; the next start
  asks again, there is still no `es_input.cfg`). It also leaves
  `GuiInputConfig`, for a pad whose screen was opened before the user
  was left with the gun: nothing is saved and the mappings that
  reconfiguring everything had cleared are put back
  (`InputConfig::snapshot` / `restore`, taken when the screen opens).
  The trigger (mouse button 1) still configures and confirms nothing in
  `GuiDetectDevice`.

## CONTROLLER SETTINGS

The main menu's CONTROLLER SETTINGS (after CONFIGURE INPUT) opens
`gui_controllers_settings::open`[^b-gcs], in ES's menu look[^menus]:

| Group | Rows |
|---|---|
| SETTINGS | CONTROLLER MAPPING (message, device detection, then back to a rebuilt menu); LIGHTGUNS ([below](#lightguns)), last of BEHAVIOR on a Batocera installation, as Batocera has it |
| BLUETOOTH | BLUETOOTH DEVICES, when the MiSTer system menus provide Bluetooth (`menu_stubs::mister_bluetooth`) |
| DISPLAY OPTIONS | SHOW CONTROLLER NOTIFICATIONS, SHOW CONTROLLER ACTIVITY, SHOW CONTROLLER BATTERY LEVEL |
| PLAYER ASSIGNMENTS | P1'S CONTROLLER ... P8'S CONTROLLER: "default" or a configured pad, `#<device index> <name>` (as Batocera: no battery level, it is in the activity bar) |
| MAIN_MISTER MAPPINGS | MiSTer mode with the system menus on: each pad and where Main's mapping comes from (DEFINED, GAMECONTROLLERDB, MAIN'S DEFAULT); A on a defined pad deletes its mapping files (system and per-core) after a confirmation |

### LIGHTGUNS

Upstream a6988509[^upstream]: the guns' rows of CONTROLLER SETTINGS in
their own menu, always offered.

| Group | Rows |
|---|---|
| DISPLAY OPTIONS | SHOW GUN NOTIFICATIONS, DRAW GUN CROSSHAIR; NAVIGATE THE MENUS WITH A LIGHT GUN when a gun is plugged (MiSTerStation's, [below](#navigating-the-menus-with-a-light-gun)) |
| SPECIFIC GUNS OPTIONS | when a Sinden is plugged: SINDEN GUN SETTINGS (BORDER SIZE, MODE, COLOR, RATIO, CAMERA CONTRAST, BRIGHTNESS, EXPOSURE, ENABLE RECOIL, RECOIL STRENGTH, RAPID FIRE DELAY, then MiSTerStation's AIMED-AWAY DELAY while a Sinden driver answers) |
| PLAYER ASSIGNMENTS | GUN #1 to GUN #4 (`global.lightgun1` to `4`): AUTO (`""`), the names of the guns plugged and those already chosen |

**The order** (`gun_manager::renumber_guns`): the guns are sorted by
sysfs path (`VIRTUAL_SYSPATH` when udev gives it: the device behind a
virtual gun), then by node; then, for each of GUN #1 to #4, the first
gun left with that name goes first. A chosen gun that is not plugged
gives its place to the next. Before, the guns were in the order of their
event nodes, which changes with the order they are plugged in.

* A raw Sinden (no Batocera rules) is named as Batocera names its virtual
  gun (`Sinden lightgun BLACK`, `BLUE`, `RED`, `P2`, by its USB id): its
  own name is the same whatever the model, so the menu could not tell two
  of them apart. Two guns with the same id have the same name: they stay
  in the order of their USB ports, as in Batocera.
* **Crosshair color**: with several guns, the gun's own
  (`ID_INPUT_GUN_COLOR`: `red`, `blue`, `black`; for a raw Sinden, its
  model's), else the palette by gun number.
* **On a MiSTer** the order is also the guns' players in the cores, with
  a Sinden or any other gun Main_MiSTer knows: written for Main before a
  light gun launch, see the [MiSTer notes](mister.md), "The guns'
  players".
* Batocera's WIIMOTE GUN SETTINGS and STEAMDECK MOUSE/GUN SETTINGS are
  not in the menu (their daemons are Batocera's).

Cost: at the scan that finds a gun, two small reads (udev's entry, the
`uevent`); nothing without a gun.

### SINDEN GUN SETTINGS

SINDEN GUN SETTINGS are Batocera 43.1's rows[^b-gcs-43], in its order,
under their own title, SINDEN GUN SETTINGS, the label of the row that
opens them (Batocera bug fixed: its Sinden, Wiimote and Steamdeck
submenus are all built with `controllers_settings_label`, the
controllers settings' title, so the screen read like its parent[^b-gcs]),
with its choices and `SystemConf` keys (`batocera.conf` on a Batocera
installation, `es_settings.cfg` elsewhere, as every `core::system_conf`
key):

| Row | Key | Choices (value) |
|---|---|---|
| BORDER SIZE | `controllers.guns.borderssize` | AUTO, THIN, MEDIUM, BIG |
| BORDER MODE | `controllers.guns.bordersmode` | AUTO, NORMAL, IN GAME ONLY (`gameonly`), HIDDEN |
| BORDER COLOR | `controllers.guns.borderscolor` | AUTO, WHITE, RED, GREEN, BLUE |
| BORDER RATIO | `controllers.guns.bordersratio` | AUTO (`""`), 4:3 |
| CAMERA CONTRAST | `controllers.guns.sinden.contrast` | AUTO (`""`), Daytime/Bright Sunlight (40), Default (50), Dim Display/Evening (60) |
| CAMERA BRIGHTNESS | `controllers.guns.sinden.brightness` | AUTO (`""`), Daytime/Bright Sunlight (80), Default (100), Dim Display/Evening (120) |
| CAMERA EXPOSURE | `controllers.guns.sinden.exposure` | AUTO (`""`), Projector/CRT (-5), Projector/CRT (-6), Default (-7), Other (-8), Other (-9) |
| ENABLE RECOIL | `controllers.guns.sinden.recoil` | a switch; never chosen: off, but on with a Batocera whose script reads this key |
| RECOIL STRENGTH | `controllers.guns.sinden.recoilstrength` | 10 to 100 % by 10, 100 by default and for a value out of range |
| RAPID FIRE DELAY | `controllers.guns.sinden.rapidfiredelay` | 0 to 200 by 5, 150 by default and for a value out of range: how long the trigger is held before the recoil repeats |

The three recoil rows replace the RECOIL list of 43.1 (upstream
ed5d79e4[^upstream]). While none of their keys is set, the list's saved
value (`controllers.guns.recoil`) gives what they show: `disabled` off,
`gun` 100 and 150, `machinegun` 100 and 1, `gun-quiet` 40 and 150,
`machinegun-quiet` 40 and 1; `auto` or nothing, the default (Batocera
ignores the old key: a user who had turned the recoil off found it on).
On a Batocera installation a change also writes the old key, with the
nearest of its choices: the scripts of Batocera 43.1 read only that one.

With nothing ever chosen, ENABLE RECOIL shows what the guns really do
(the owner's decision of 2026-12-22: the recoil works on MiSTer once the
option is on). On MiSTer and in plain ES mode it is off, the driver's
default, until the user turns it on; the driver then makes the gun recoil
at each shot, in the menus and in the cores alike. On Batocera it is off
with 43.1's script (`auto` means no recoil) and on with a script reading
the new key, which turns it on unless `0`
(`gui_controllers_settings::recoil_default`, one read of the script when
the menu opens). A gun without the recoil hardware ignores it: neither the
gun nor the driver's API says whether it has one, so the rows are always
there.

The border rows change MiSTerStation's own drawing (`gun_manager`
reloads its mode). When the ratio, a camera row or the recoil was changed
in the menu,
the menu saves the keys and, on a Batocera installation, runs Batocera's
`/usr/bin/virtual-sindenlightgun-remap`
(`api_system::replug_controllers_sinden_guns`, Batocera's
`replugControllers_sindenguns`), which restarts its Sinden software with
them; Batocera's `virtual-sindenlightgun-add` reads these keys
(`batocera-settings-get`)[^b-sinden]. On MiSTer and in plain ES mode the
values are kept in MiSTerStation's settings and go to the Sinden driver
MiSTerStation runs (the [Sinden notes](sinden.md)) through its control
API:

* when the menu opens, while a driver answers, its configuration is read
  (`get_config`, one local request); each of these rows shows the stored
  choice when the driver's file has its values, else the choice matching
  the driver's values (a value with no choice: the stored one); the
  recoil rows show the driver's recoil (within the sliders' ranges), so
  a recoil the user never touched stays as the driver has it;
* a row changed in the menu sets, in one `set_config` (on a short-lived
  thread), the keys `virtual-sindenlightgun-add` sets for it
  (`gui_controllers_settings::driver_values`): CAMERA CONTRAST,
  BRIGHTNESS and EXPOSURE `CameraContrast`, `CameraBrightness`,
  `CameraExposure` (AUTO: Batocera's 60, 120 and -7); a recoil row, all of
  `EnableRecoil`, `TriggerRecoilNormalOrRepeat`, `AutoRecoilStrength`,
  `AutoRecoilStartDelay`, `AutoRecoilDelayBetweenPulses` (the switch, 1,
  RECOIL STRENGTH, RAPID FIRE DELAY, 10: `Recoil::driver_values`; also in
  their `...P2` form when the file has one, so that the switch is both
  guns'); BORDER RATIO 4:3 `OffsetX`
  12.5, `OffsetXRatio` 0.75, `OffsetY` 0, `OffsetYRatio` 1 (AUTO 0, 1,
  0, 1). The driver writes its file (under the ES folder; the system's
  file when a system's service is used) and restarts the guns. No mode
  and no button key is ever written (joystick mode only, Sinden's
  default buttons);
* with no driver able to run (no program, given up, a gun's camera that
  cannot be opened) the Sinden is disabled and the gun is not listed
  (the owner's decision of 2026-11-27, [Sinden notes](sinden.md), "The
  Sinden without its driver"): SINDEN GUN SETTINGS is not offered, as
  with no Sinden plugged; its former SINDEN DRIVER: NOT INSTALLED row is
  gone (the menu was only reachable while a gun is listed, so the row
  could no longer be seen).

**AIMED-AWAY DELAY** is a MiSTerStation addition, not Batocera's (its
Sinden software has no such key; never on a Batocera installation). It
needs `sinden-driver` 0.2.3 or later, whose `AimedAwayDelay` key is the
time without the screen in sight (no border, or the aim off the screen)
before the driver takes a gun for aimed away and decodes a frame each
quarter second only, to spare the CPU; a position, a trigger press, a
button change or a calibration brings the full rate back. The row has no
MiSTerStation setting: the driver's file is the truth.

* shown only while a driver answers (`get_config` when the menu opens,
  the request the other rows use), after the recoil rows, with a description
  line; choices NEVER (`0`), 2 S, 5 S (the driver's default), 10 S,
  20 S, 30 S; the driver's value matched as a number, a value of the
  file without a choice shown in its place as the file has it (`7.5`
  as 7.5 S, so the menu never changes it unasked), a value the driver
  does not take (negative, unreadable) shown as its default, 5 S;
* a different choice when the menu closes is sent with `set_config` on
  the short-lived thread, in the same request as the other rows changed
  (one restart of the guns);
* a driver older than 0.2.3 does not report the key (`get_config`
  reports every key the driver reads, and only the file's other keys);
  its `set_config` would accept the key (any well-formed key), write it
  into the file and restart the guns for nothing, so the row is then a
  plain label saying NEEDS DRIVER 0.2.3 and sends nothing;
* without a driver answering (starting, a system's service gone) the row
  is not there; with no driver able to run the whole menu is not
  offered.

* Fixed (this port's bug): BORDER RATIO used to be a plain row, so
  changing it on a Batocera installation never ran the remap script,
  which Batocera runs for it.
* Only a choice changed in the menu writes the keys and re-plugs the
  guns (Batocera 43.1 did it at the first close of the menu, its RECOIL
  list's `auto` being compared with the unset key; the list is gone).

### Navigating the menus with a light gun

NAVIGATE THE MENUS WITH A LIGHT GUN (`GunMenuNavigation`, a boolean of
`es_settings.cfg`, on by default, not saved while on) is **the owner's
decision of 2026-11-26**, against the project's rule that Batocera's
features have no switch to turn them off: a gun lying on a table or
aimed away moves the pointer and fires stray clicks, and a user with a
pad may want the gun for the games only.

* **On** (default): Batocera's behavior, unchanged: a gun moving by more
  than GUN MOVE TOLERENCE moves the pointer, its trigger and second
  button are mouse buttons 1 and 3 where it aims, its d-pad, Start and
  Select are `DEVICE_GUN` inputs.
* **Off**: the guns neither move the pointer nor send any input
  (`gun_manager::on_events` keeps applying their events, so the crosshair,
  DRAW GUN CROSSHAIR's, and the calibration screen still follow them).
  Exceptions: where the platform reports a gun's mouse buttons itself
  (SDL: a desktop, a Pi with SDL, Batocera), they stay the mouse's,
  since SDL merges the mice; and a Sinden's keyboard keys in mouse and
  keyboard mode stay the keyboard's (above). On a MiSTer (framebuffer,
  evdev source, a Sinden in joystick mode by default) every input of the
  gun is the gun manager's, so the switch covers them all.
* **Shown** only while a gun is plugged (`gun_manager::gun_count`), in
  SETTINGS under SINDEN GUN SETTINGS; its value is kept while no gun is
  plugged and has no effect then. Changed in the menu, the gun manager
  reads it again (`gun_manager::reload_settings`, called by the switch).
* **Cost**: none without a gun: the value is read with the border mode
  at `gun_manager::init` (an in-memory lookup, not per event) and tested
  only when a gun's events arrive; the menu tests the gun count when it
  opens.

### A gun's shot in a menu

**The owner's decision of 2026-11-27, a documented deviation from
Batocera.** Batocera's gun clicks where it aims, as a mouse: on Linux
its trigger reaches `Window::processMouseButton` as SDL's mouse button 1
(`GunManager` only moves the pointer, and sends the button itself on
Windows)[^b-gun][^b-im]. The window hit-tests the top GUI and its
components take the click from the deepest up[^b-window]; a button
nobody takes is an input of the mouse's configuration (button 1 OK, 3
BACK). In a menu that means[^b-gs][^b-cl]:

* on a selectable row of a menu's list: the row is selected and, on the
  release, confirmed (`ComponentList::onMouseClick`);
* anywhere else in a menu GUI (`GuiSettings`, `GuiMenu` and the other
  full-screen menu GUIs are hit everywhere): the title and empty list
  space take the click and do nothing (`onMouseClick` returns true for
  button 1); a press outside the menu's frame **closes the menu**
  (`delete this`). A user who selected a row with the gun's d-pad and
  fires anywhere else did not confirm it.
* In the views (as ported, I8): the system view takes any click in the
  view as the carousel's, a press and a release without a drag send OK
  on the selected system; a game list's text list takes a press inside
  its area and sends OK only for a click on the selected row, a shot
  elsewhere in the view falls through to the mouse's OK (or to the
  element under the pointer, a theme `onclick`).
* The off-screen trigger is the gun's second button, mouse button 3,
  BACK.

**Here**, a gun's shot (button 1 sent by the gun manager:
`input_manager::parse_gun_button`, which marks the dispatch,
`mouse::as_gun_shot`) with a GUI stacked over the views
(`getGuiStackSize() > 1`, as `VideoComponent`'s test):

* on a selectable row (or any element: a button, a slider, a tab, a help
  prompt): unchanged;
* on no element: the menu GUI does not take it (a menu list's empty
  space, the title, the frame's inside and outside, the help bar's blank
  part; `mouse::menu_background_click`, `ComponentList::mouse_click`,
  `HelpComponent::on_mouse_click`, `GuiSaveState`: not on a state's tile)
  and the mouse's OK follows, so the selected row (the focused button of
  a message box, the selected state) is confirmed as the accept button
  would. **Outside the menu's frame it confirms too** and no longer
  closes the menu: a gun's aim is imprecise, and the decision's intent
  is that a shot confirms the selection; the way out with a gun is the
  off-screen trigger (BACK, mouse button 3, unchanged) or the menu's
  BACK button, not a stray shot. A real mouse's click outside still
  closes the menu, as Batocera's;
* with no selectable row the OK reaches a list with nothing to confirm:
  nothing happens, and the menu stays open;
* the views (no GUI over them) are Batocera's, unchanged, as are the
  off-screen trigger and a real mouse (the flag is set only around the
  gun manager's own button events). The image viewer, which has no
  selection, keeps Batocera's clicks.

Limit: where the platform reports the gun's mouse buttons itself (SDL),
the shot of a gun in mouse mode is an SDL mouse event, indistinguishable
from a mouse's, so it keeps Batocera's behavior; the gun manager's own
shots (the framebuffer, and a Sinden in joystick mode on every platform,
MiSTerStation's only mode) get the decision.

**Cost**: none while idle: a thread-local flag read in the click
handlers of a menu, set around the gun manager's button events.

The players' lists follow Batocera's non-Windows menu: the pad the
settings name (path, else name and GUID) and no earlier player took is
selected; saving writes `INPUT P<n>NAME` / `GUID` / `PATH` (`DEFAULT`
and empty for "default", unchanged rows untouched), saves the settings
file and recomputes the players.

OTHER SETTINGS gains SWITCH CONFIRM & CANCEL BUTTONS IN MISTERSTATION
(`InvertButtons`, views reloaded), CONTROL MISTERSTATION WITH FIRST
JOYSTICK ONLY and RIGHT ANALOG STICK CHANGES VOLUME[^b-menu] (Batocera's
labels name EmulationStation; MiSTerStation's name its own, see the
[translation notes](batocera-locale.md)).

Cost: built when opened (the joystick list; in
MiSTer mode Main's files of each pad: two directory listings and up to
three small reads), dropped when closed.

## Deviations

| Batocera | Here | Why |
|---|---|---|
| Writes its own input names | ES's names written, Batocera's read | `es_input.cfg` stays ES's file |
| libudev enumeration and monitor | sysfs and udev database reads, on hotplug | no libudev, no per-frame polling |
| Gun position by `ioctl` each frame | `ABS` events, reader thread only with a gun | free when no gun |
| SHOW CONTROLLER ACTIVITY rebuilds the menu to show or hide the battery row | the battery row is always shown | switches have no change callback; the row has no effect while the activity is off |
| Wiimote and Steam Deck guns, joystick / global hotkeys, keyboard-to-pads, LEDs | not added | class B (Batocera's daemons) |
| Sinden camera and recoil | Batocera's rows; Batocera's script runs on a Batocera installation only; elsewhere they go to the Sinden driver through its control API ([Sinden notes](sinden.md)) | the same keys as Batocera's script; the driver runs only while a Sinden is plugged |
| Guns only from udev's `ID_INPUT_GUN` | also a Sinden's USB ids, read only where the rules are missing (never on a Batocera installation) | MiSTer Linux has no gun rules |
| A Sinden's raw nodes merged into one virtual gun by `evsieve` | not merged: the gun is read from its mouse and joystick nodes (joystick mode, forced by its driver); its joystick node is not a pad | Batocera's daemon (class B) |
| No switch for the guns in the menus | NAVIGATE THE MENUS WITH A LIGHT GUN (`GunMenuNavigation`, on by default) | the owner's decision (2026-11-26), see [above](#navigating-the-menus-with-a-light-gun) |
| A gun's shot on no element of a menu: taken by the menu (title, empty list space) or closing it (outside the frame) | confirms the selected row, inside the frame or outside it; the views, the off-screen trigger and a real mouse are Batocera's | the owner's decision (2026-11-27), see [above](#a-guns-shot-in-a-menu) |
| `es_last_input.cfg` copy of each saved configuration | not written | ES's `es_temporaryinput.cfg` role kept |
| SDL mapping ids read with `toInteger`: an inverted axis (`a2~`) is axis 0 | the leading number (`c_num::atoi`): axis 2 | Batocera bug fixed |
| Mouse: hit test composed `getTransform() * parentTransform` (reverse of rendering) | the rendering's order | Batocera bug fixed: a scaled element in a moved parent was hit away from where it is drawn |
| Mouse: the window position taken as the screen position (`physicalScreenToRotatedScreen`) | the renderer's window-to-screen mapping | Batocera bug fixed: `ScreenOffsetX/Y` ignored, rotated positions a pixel off |
| Mouse: a click under the screensaver reached the hidden element under the pointer | it only ends the screensaver | Batocera bug fixed |
| Mouse: the wheel under the screensaver or the sleeping screen scrolled the hidden list | it only wakes them | Batocera bug fixed (review W2-10) |
| Mouse: a capture kept on a deleted component (dangling pointer), also when its GUI is removed | the capture ends with the component or its GUI | Batocera bug fixed |
| Mouse: clicks ignored the view controller's input lock (a second launch during the launch animation, a cursor moved during a rollover) | nothing is under the pointer while the input is locked | Batocera bug fixed (owner's decision, review W2-4) |
| A click outside a GuiSettings, the metadata editor: `delete this` (changes discarded) | the same path as BACK: saved and finalized (the collections, scraper and keyboard-to-pads menus applied); the editor asks to save its changes | owner's decision (review W2-3); RetroPie's destructor saved without finalizing |
| A long press on the selected grid tile: the release clicked OK in the game menu just opened | as Batocera, the press is forgotten at the long click | review W2-2 (the port had kept it) |
| Absolute mice (a virtual machine's tablet): SDL 2.26 takes the raw axis values as pixels ("FIXME: Normalize") | scaled to the window, as touch screens | SDL's places the pointer anywhere |
| Help prompts carry their action (`HelpPrompt::action`) | the prompts stay ES's (button, label); a click asks the top GUI for the action of the prompt's button (`help_prompt_action`) | same actions; no change to every prompt list |
| Every mouse motion hit-tested at once | the last motion of a burst, at the next frame | one hit test per frame; nothing drawn in between |
| The pointer is the system's (SDL) | the same with SDL and the desktop window; on the framebuffer (MiSTer, Pi without SDL), Batocera's `cursor.png` drawn by the window while shown | the framebuffer has no pointer |
| Text lists: a drag scrolls the rows (Batocera has only its own layout, with a free camera) | so with Batocera's layout; with RetroPie themes (ES's rows paged around the cursor) the drag moves the cursor a row per row height crossed | ES's layout has no free camera: its rows follow the cursor |
| Image grids: a drag moves Batocera's camera with the pointer | the drag moves the cursor a row (a column) per tile distance crossed, ES's camera scrolling after it | the grid keeps ES's camera, which follows the cursor |
| Image viewer: a grid of the pages (a drag scrolls them, the wheel and a click on the shown page as the grid's) | the viewer shows one page: a drag across half the screen turns a page, the wheel turns one per notch, a click without a drag zooms (OK) | the viewer is a single picture here |
| Slider: the value is `min + t * max` | `min + t * (max - min)` | Batocera bug fixed: past the range for a slider not starting at 0 |
| Slider: the knob, once under the pointer, stays "hot" (`mIsKnobHot` never cleared) | follows the pointer | Batocera bug fixed |
| Sinden border: the screen margin set after the GUIs, for the next frame | the frame's own margin, set before the GUIs | Batocera bug fixed: a frame of the UI at the wrong size when the border appears or goes |
| Sinden border: `fadeShader`, `menuShader` and `screenshader` areas read or drawn as laid out, through the viewport | in the screen's pixels showing them | Batocera bug fixed: shrunk twice, or off the drawn frame |
| Sinden border: the slider's drag compares the pointer's pixel with the layout | the pointer taken back to the layout | Batocera bug fixed |
| Sinden border: the margin's viewport ignores `ScreenRotate` | applied before the rotation | Batocera bug fixed |
| Tab bar: the release compares the tab with the hover it has just cleared, so no OK follows | kept | Batocera quirk kept: A on a tab bar does nothing anyway |
| `DebugMouse` is a static setting | a runtime flag of `core::mouse` | it is never saved (Batocera's "don't save" list); ES's files stay unchanged |

## Mouse and touch (I8)

Batocera's mouse input[^b-window][^b-im], with Batocera's behavior by
default and no switch, free while no pointer device is present.

* **Sources** (`backend::Event::MouseMotion` / `MouseButton` /
  `MouseWheel`): SDL's mouse events (a touch screen's are marked `touch`,
  `SDL_TOUCH_MOUSEID`; its wheels ignored); the desktop window's polled
  mouse; the evdev source (framebuffer builds) reads mice (relative and
  absolute) and touch screens as SDL's evdev layer and its touch-to-mouse
  emulation do (`backend/evdev/pointer.rs`: SDL's button numbers, the
  pointer clamped to the window, a touch moving the pointer and pressing
  button 1, the kernel's single-touch emulation for multi-touch screens),
  only when given a window (`EvdevOptions::pointer_area`, the framebuffer
  does). Light guns are left to the gun manager, which clicks where the
  gun aims (`send_inputs`) when the platform does not report gun buttons
  itself (SDL and the desktop window do), and moves the pointer (as a
  touch: hovering, not shown) when the gun moves by more than GUN MOVE
  TOLERENCE (`GunMoveTolerence`, 2.5 % of the screen, the slider in
  OTHER SETTINGS' control rows), as Batocera's `GunManager` does.
* **Dispatch** (`core/mouse.rs`): Batocera's `Window` hit test (the top
  GUI, then the help bar), mouse capture, moves, buttons and wheel, and
  `GuiComponent`'s defaults (`hitTest`, `onMouseClick` running the theme
  element's `onclick` action, `onAction` handed up the hit path). A
  button no component takes is an input of the mouse's fixed
  configuration (button 1 OK, 3 BACK, `parse_mouse_button`). On a Batocera
  installation only touch screens move the pointer (Batocera's
  Buildroot rule: a mouse clicks where SDL's hidden pointer is).
* **Pointer**: shown by a move (not SDL's first motion at 0, 0, never by a
  touch), hidden 5 s after the last move (`power_saver::wake_in`, no
  timer); drawn by the window where the platform has none.
* **Components**: views (`ViewController` with its camera, the system
  view's extras and carousel: click, drag, wheel, button 2 quick search,
  button 3 navigation bar; the game list views' `onclick` actions, list
  wheel), text lists (hover row, click, second click OK, long click = A
  held, drag, wheel), image grids (tile click, long click, wheel), the
  game carousel (click, drag, wheel), menu lists (hover row with the
  menu theme, click = select + OK, drag, wheel), buttons (hover and
  pressed shades, click), the help bar (a prompt clicked runs its
  action), the menus (a click outside closes GuiMenu, GuiSettings, the
  list options, the game menu, the metadata editor, the save states and
  the netplay lobby; they are hit everywhere), the slider (the knob
  dragged), the tab bar (a press selects the tab under the pointer, the
  hovered tab darker), the save states (a tile clicked is selected, a
  click on the selected one launches, the wheel moves), the image viewer
  and its zoom (wheel zoom, drag pan, L / R prompts), the grids' drag.
* **Ctrl-M (I15)**: with `--debug`, as Ctrl-G / T / I, toggles the mouse
  debug view: the box of the text under the pointer, the hovered menu
  row's texts in yellow (menu theme rows), the help prompt under the
  pointer (Batocera's button branch of it is unreachable and not drawn).

Cost: no pointer device, nothing (no file descriptor, no state beyond
the window's few words, no timer); a mouse plugged and idle, one
descriptor in the main loop's `poll`. While moving, one hit test of the
top GUI per frame (the views: every component of the loaded views, as
Batocera; a few microseconds per hundred components on the PC).

## Left to other files

All done: `window_impl::render` sets the screen margin
(`gun_manager::border_margin`), draws the gun borders
(`gun_manager::render_borders`) and overlays
(`gun_manager::render_overlays`); the evdev source's `inotify_detect`
calls `gun_manager::request_rescan`; `EventSource::game_controller_mapping`
(SDL: `SDL_GameControllerMappingForDeviceIndex`) is tried by
`input_manager::add_joystick_by_device_index` before
`sdl_mapping::mapping_from_files`; `LICENSES/batocera-data.txt` lists
`resources/gun.png`.

## Tests

* `input_config`: Batocera names read, ES's names winning, both stick
  directions.
* `input_manager`: lookup order (GUID and name first, GUID, CRC-less,
  name), the system file, resting trigger values, hotplug toasts and
  their setting, `FirstJoystickOnly` with and without an assignment,
  `gamecontrollerdb.txt` and Main's `gamecontrollerdb` configuring
  unknown pads, players sorted by USB parent, wheels and battery (fake
  sysfs tree), gun and mouse configurations; `sdl_mapping` names and
  database lines; `sysfs` properties, parents and battery.
* The UI inside the Sinden border (I13): `renderer::margin` (the scale,
  the inside and Batocera's rectangle mapping for margins of odd and even
  widths and the 4:3 frame's; the frames without a margin, or after one,
  bit for bit the ones before, with ES's and Batocera's rendering; every
  vertex, scissor and bound of a scene inside the margin, nothing drawn
  outside it; the layout's matrix read back, offscreen lists, screen
  effects, the margin kept over the frames and dropped by a new screen),
  `window_impl::sinden_tests` (the GUI and the help bar inside thin,
  medium, big and 4:3 borders of a 1280x720 screen, the border's eight
  rectangles on the whole screen, the frame after the border bit for bit
  the frame before it, no margin with `gameonly`),
  `gun_manager::the_ui_margin_is_the_border_s_inside` (13, 26, 39, 186 x
  26 and 173 x 13 at 1280x720, 20, 39, 59 at 1920x1080; none under the
  screensaver or without a gun), `mouse` (the hit rectangles where the
  margin shows them for margins of 13, 26, 39, the border hitting
  nothing, the layout's point of a pixel; a gun's shot at the drawn place
  of an element runs its action, at its laid-out place misses), the
  half-size frames, the box cache and the source cache with the scene
  recorded inside a margin ([native backend notes](backend-native.md)).
* `gun_manager`: event decoding, crosshair timeout and calibration,
  border geometry and modes, colors, and the scan of a fake udev tree
  with fake devices (startup without toast, plug with toast, inputs,
  unplug, rescan requested by the source, no thread without a gun), the
  new-Sinden hook (not for a plain gun nor a Sinden already there, a
  Sinden found by its USB ids); `sysfs`: a gun from udev or from a
  gun's ids or name, not on a Batocera installation, how many nodes had
  their device read (none for a gun udev marks, none at all on a
  Batocera installation), the USB device and the axes of a node, the gun
  Main_MiSTer sets up (`main_gun`); one gun per raw Sinden whatever its
  number of nodes (two Sindens, two guns), the node udev marks winning,
  none on Batocera; a raw Sinden read from its mouse and joystick nodes
  (each node's range, the joystick mode's buttons as confirm, back, Start,
  Select and the d-pad, several back buttons held as one), joystick
  buttons a Sinden's only, NAVIGATE THE MENUS WITH A LIGHT GUN off (no
  input, no pointer move, the gun's state still followed) and on again; a GunCon 2, an OpenFIRE (its gamepad node never
  the gun), a Fusion by its name alone and a Retro Shooter whose only
  node is disabled, next to a Sinden (the only one with the border).
  `light_guns`: the `uevent` parsing, the globs, every family by Main's
  ids (and the ids next to them, not guns), the tagged ids, every family
  by Batocera's names (and names that are not guns), the disabled
  gamepad nodes, the Samco Leonardo in gun mode only, the border for the
  Sinden only.
* A gun's shot in a menu (`mouse`, `component_list`, `gui_settings`): on
  a row it selects and confirms it; on the title and outside the frame
  it confirms the selected row and the menu stays open (a mouse click
  outside still closes it); with no row it does nothing; the off-screen
  trigger is BACK; with no GUI over the views a list's shot is a mouse's
  (taken, no OK), over them only a row's shot is the list's.
* `GuiInputConfig`: skippable rows per device, d-pad skipped on a pad
  without hat, trigger mapped to its axis, the mouse's cancel button
  leaving without saving and restoring the mappings; `GuiDetectDevice`:
  hotkey and mouse, a gun's d-pad, Start and Select held for longer than
  the hold time opening nothing while a pad's still does, the mouse's
  cancel button leaving (and skipping the first run only without a
  gamepad).
* `gui_controllers_settings`: the player lists, saving an assignment,
  CONTROLLER MAPPING, Main_MiSTer's mapping status and reset, the OTHER
  SETTINGS rows, SINDEN GUN SETTINGS' rows and choices, a camera row kept
  in the settings outside Batocera, and on a Batocera installation the
  remap script run after BORDER RATIO or a recoil row changed, not after the
  border size nor with nothing changed; the driver's keys of each row
  (never a button key) and the choice shown for the driver's values; the
  menu with the fake Sinden driver (its values read, a change sent); AIMED-AWAY DELAY's choices for
  the driver's value (as numbers, a value without a choice kept, the
  default for a value the driver does not take) and the row with the
  fake driver (the file's 7.5 shown, nothing sent when unchanged, 10 s
  and NEVER written, NEEDS DRIVER 0.2.3 with an older driver, no row
  without the program); NAVIGATE THE MENUS WITH A LIGHT
  GUN shown only with a gun, under SINDEN GUN SETTINGS, saved and taken
  by the gun manager.
* `input_manager`: a Sinden's joystick is closed, never a pad (at
  startup and on a hotplug, no toast).

## To check on hardware

Checked by the owner on the DE10-Nano with two Sindens (2026-11-26 and
2026-11-27): the guns found, their crosshairs, the menus navigated with
the gun, the OSD combo, Time Crisis on the PSX core, SINDEN GUN
SETTINGS' camera rows through the driver, and the Sinden disabled
without its driver (see the [Sinden notes](sinden.md), "What needs the
board"). The items below are what is left, those parts included only
where they name something else (calibration, recoil, the other gun
families, the changes made after that run).

* A gun on MiSTer Linux: a Sinden found by its USB ids, crosshair
  latency with the reader thread, the Sinden border with the software
  renderer and the UI shrunk inside it (the steps in the
  [Sinden notes](sinden.md#the-ui-inside-the-border-on-the-board)); the other families of the table are known from the sources
  only (no gun but the Sinden to test with).
* **A raw Sinden in joystick mode** (the gun read from every node with
  absolute X and Y, so the node order does not matter). On the MiSTer,
  with `--debug`: plug the gun; the log shows `Gun found at
  /dev/input/eventN` once, `Sinden driver: started ...` and `Sinden gun
  1: joystick mode` and, for the joystick node, `Joystick
  'SindenLightgun...' (device index: N) is a Sinden light gun: left to
  the gun manager`, and no "connected" controller toast. The crosshair
  follows the aim, the trigger selects, the pump or a left side button
  goes back, the d-pad moves, front right is Start (the main menu), rear
  right Select, also with `<add key="Joystick" value="0" />` in
  `sinden.config` (the driver forces the joystick mode). CONTROLLER
  SETTINGS' players lists and MAIN_MISTER MAPPINGS show no Sinden pad.
  `evtest` on each node confirms which reports what (expected: the table
  of [a raw Sinden's nodes](#a-raw-sindens-nodes)).
* **CONFIGURE INPUT with only a gun**: CONTROLLER SETTINGS > CONTROLLER
  MAPPING (or the main menu's CONFIGURE INPUT), hold the gun's Start,
  Select or a d-pad direction for two seconds: nothing happens (before,
  "GAMEPAD -3" opened); the gun's second button or off screen trigger
  closes the screen.
* **SINDEN GUN SETTINGS through the driver**: CAMERA CONTRAST changed,
  the log says `Sinden driver: configuration changed`, `sinden.config`
  under the ES folder has the new `CameraContrast` and the gun keeps
  aiming after the driver restarted its thread; the menu opened again
  shows the choice. Without `/media/fat/misterstation/sinden-driver`
  (and nothing downloaded), the Sinden is disabled: no SINDEN GUN
  SETTINGS, no crosshair, no border, as with no gun.
* **NAVIGATE THE MENUS WITH A LIGHT GUN**: shown in CONTROLLER SETTINGS
  only with the gun plugged; off, the gun's trigger, d-pad and buttons do
  nothing in the menus and the pointer does not follow it, the crosshair
  still does; on again, everything back.
* **A gun's shot in a menu** (a Sinden in joystick mode): open SETTINGS,
  move to a row with the gun's d-pad, then fire at the title, at the
  blank space around the menu and at the border of the screen: the
  selected row is confirmed each time (a switch toggles, a submenu
  opens) and the menu is not closed; fire at another row: it is
  selected and confirmed; fire at the gun's off-screen trigger: back. In
  the system view and a game list, fire at an empty part of the screen
  (as before: OK on the selection, or the element under it).
* Battery levels of a DS4 / Xbox pad over Bluetooth (`power_supply`
  under the HID device).
* `getSortDevicePath` stability across reboots for USB and Bluetooth
  pads.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^core-input]: Core input (InputConfig, InputManager, CECInput)
[^mister-input]: Porting notes: controller mappings shared with Main_MiSTer (src/app/mister/system/input_map)
[^menus]: Main menu porting notes
[^b-im]: Batocera InputManager.cpp
[^b-ic]: Batocera InputConfig.cpp
[^b-gic]: Batocera GuiInputConfig.cpp
[^b-gdd]: Batocera GuiDetectDevice.cpp
[^b-gun]: Batocera GunManager.cpp
[^b-window]: Batocera Window.cpp
[^b-gs]: Batocera GuiSettings.cpp (onMouseClick)
[^b-cl]: Batocera ComponentList.cpp (onMouseClick)
[^b-gcs]: Batocera GuiControllersSettings.cpp
[^b-gcs-43]: Batocera 43.1 GuiControllersSettings.cpp (openControllersSpecificSettings_sindengun)
[^b-sinden]: Batocera 43.1 sinden-guns package (udev rules, virtual-sindenlightgun-add, -remap)
[^main-input]: Main_MiSTer input.cpp (Sinden quirk)
[^main-gun]: Main_MiSTer input.cpp at ac2e102 (the light gun quirks, lines 5280-5403)
[^b-guns]: Batocera 43.1 gun packages (udev rules and merge scripts)
[^b-menu]: Batocera GuiMenu.cpp
[^es-im]: EmulationStation InputManager.cpp
[^udev-db]: systemd sd-device (udev database files under /run/udev/data)
[^upstream]: Batocera upstream review, December 2026
