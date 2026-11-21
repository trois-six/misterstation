---
type: Porting Notes
title: "Batocera input: configuration lookup, automatic pads, players, light guns, controller menu"
description: "How MiSTerStation adds Batocera's input features (I2-I4, I6, I7, I9-I14, M24): Batocera input names, the es_input.cfg lookup and system file, pads configured from GameController mappings, controller toasts, player assignments and FirstJoystickOnly, trigger resting values, wheels, the light gun manager and Sinden border, and the CONTROLLER SETTINGS menu, with their costs, deviations and what is left to other files."
tags: [porting, batocera, input, joystick, players, light-gun, sinden, mister, controllers]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-23T12:02:29Z }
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
  - { id: b-gcs-43, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiControllersSettings.cpp, title: "Batocera 43.1 GuiControllersSettings.cpp (openControllersSpecificSettings_sindengun)" }
  - { id: b-sinden, resource: https://github.com/batocera-linux/batocera.linux/tree/batocera-43.1/package/batocera/controllers/guns/sinden-guns, title: "Batocera 43.1 sinden-guns package (udev rules, virtual-sindenlightgun-add, -remap)" }
  - { id: main-input, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp, title: "Main_MiSTer input.cpp (Sinden quirk)" }
  - { id: b-gcs, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiControllersSettings.cpp, title: "Batocera GuiControllersSettings.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: es-im, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp, title: "EmulationStation InputManager.cpp" }
  - { id: udev-db, resource: "https://github.com/systemd/systemd/blob/main/src/libsystemd/sd-device/device-private.c", title: "systemd sd-device (udev database files under /run/udev/data)" }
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
  input device has a Sinden's USB ids (`device/id/vendor` `16c0` or
  `16d0`, `product` `0f01`, `0f02`, `0f38` or `0f39`: the ids Main_MiSTer
  gives its Sinden quirk[^main-input]) belongs to a Sinden
  (`sysfs::gun_node`; `sysfs::gun`, the evdev source's `is_gun`, for each
  node); not on a Batocera installation, whose rules
  merge the Sinden's raw nodes into one virtual gun, and where the ids are
  never read (an atomic load per node instead of a read);
* a raw Sinden (no Batocera rules) is several event nodes with the same
  USB ids: a mouse (the absolute position and the trigger, pump and rear
  left as mouse buttons 1, 3 and 2), a keyboard (`KEY_1`, `KEY_2` and the
  arrows) and, with the firmware's joystick mode MrLightgun's MiSTer
  driver asks for, a joystick. Batocera's rules disable the raw nodes
  (`ID_INPUT_MOUSE=0`, `ID_INPUT_KEYBOARD=0`, `ID_INPUT_KEY=0`) and
  `virtual-sindenlightgun-add` merges the two with `evsieve` into one
  "Sinden lightgun" gun, mapping `key:1`/`key:2` and the arrows to
  `btn:1`/`btn:2` and `btn:5`..`btn:8`[^b-sinden]. Nothing merges them
  elsewhere: on MiSTer the gun's position and its three left-hand buttons
  are the gun's, while its d-pad and its two right-hand buttons stay
  keyboard keys (they navigate the menus as a keyboard, they are not
  `DEVICE_GUN` inputs). The scan keeps one gun per Sinden, in every
  build (the Sinden cores and `has_sinden` need it without the native
  driver): its nodes are grouped by their USB device (`sysfs::usb_device`,
  the sysfs ancestor holding `idVendor`, also what the native driver
  takes), and the gun is the node udev marks if it marks one (rules
  installed outside Batocera), else the first node, by event number,
  reporting absolute X and Y axes (`sysfs::has_abs_xy`,
  `device/capabilities/abs`); a Sinden node without a USB device is a gun
  of its own (see [to check on hardware](#to-check-on-hardware));
* its d-pad (`BTN_5`..`BTN_8`), start (`BTN_MIDDLE`) and select (`BTN_1`)
  are inputs of the fixed gun configuration (`DEVICE_GUN`); the trigger
  and the second button are mouse buttons 1 and 3, the mouse
  configuration's confirm and back (on Linux, SDL reports the gun as a
  mouse to Batocera; without its pointer hit-testing, a click is always
  the button);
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

## Sinden border (I13)

`render_borders` draws Batocera's border when a gun needs it, unless
`controllers.guns.bordersmode` is `hidden` or `gameonly` (or always with
`force`): an outer black and an inner white (or red, green, blue) frame,
thin (1 %), medium (2 %) or big (1 % + 2 % of the screen width), over a
4:3 area or the full width. It returns the margin Batocera shrinks the UI
by (`Renderer::setScreenMargin`). The mode is cached (read at the scan
and when the menu changes it); the other keys are read only while the
border is drawn.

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

## CONTROLLER SETTINGS

The main menu's CONTROLLER SETTINGS (after CONFIGURE INPUT) opens
`gui_controllers_settings::open`[^b-gcs], in ES's menu look[^menus]:

| Group | Rows |
|---|---|
| SETTINGS | CONTROLLER MAPPING (message, device detection, then back to a rebuilt menu); SINDEN GUN SETTINGS when a Sinden is plugged: BORDER SIZE, MODE, COLOR, RATIO, CAMERA CONTRAST, CAMERA BRIGHTNESS, CAMERA EXPOSURE, RECOIL (below) |
| BLUETOOTH | BLUETOOTH DEVICES, when the MiSTer system menus provide Bluetooth (`menu_stubs::mister_bluetooth`) |
| DISPLAY OPTIONS | SHOW CONTROLLER NOTIFICATIONS, SHOW CONTROLLER ACTIVITY, SHOW CONTROLLER BATTERY LEVEL, SHOW GUN NOTIFICATIONS, DRAW GUN CROSSHAIR |
| PLAYER ASSIGNMENTS | P1'S CONTROLLER ... P8'S CONTROLLER: "default" or a configured pad, `#<device index> <name>` (as Batocera: no battery level, it is in the activity bar) |
| MAIN_MISTER MAPPINGS | MiSTer mode with the system menus on: each pad and where Main's mapping comes from (DEFINED, GAMECONTROLLERDB, MAIN'S DEFAULT); A on a defined pad deletes its mapping files (system and per-core) after a confirmation |

SINDEN GUN SETTINGS are Batocera 43.1's rows[^b-gcs-43], in its order,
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
| RECOIL | `controllers.guns.recoil` | AUTO, DISABLED, GUN, MACHINE GUN (`machinegun`), QUIET GUN (`gun-quiet`), QUIET MACHINE GUN (`machinegun-quiet`) |

The border rows change MiSTerStation's own drawing (`gun_manager`
reloads its mode). When the ratio, a camera row or the recoil was changed
in the menu,
the menu saves the keys and, on a Batocera installation, runs Batocera's
`/usr/bin/virtual-sindenlightgun-remap`
(`api_system::replug_controllers_sinden_guns`, Batocera's
`replugControllers_sindenguns`), which restarts its Sinden software with
them; Batocera's `virtual-sindenlightgun-add` reads these keys
(`batocera-settings-get`)[^b-sinden]. On MiSTer and in plain ES mode the
values are kept in MiSTerStation's settings and nothing runs (MiSTer's
Sinden driver, MrLightgun's, has its own `LightgunMono.exe.config`).

* Fixed (this port's bug): BORDER RATIO used to be a plain row, so
  changing it on a Batocera installation never ran the remap script,
  which Batocera runs for it.
* Batocera bug fixed: its save compared RECOIL's `auto` with the unset
  key (`""`), so the first close of the menu re-plugged the guns
  (killing and restarting the Sinden software) with nothing changed; here
  only a choice changed in the menu does. The keys are still written as
  Batocera writes them (`auto`, `""`).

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
| Sinden camera and recoil | Batocera's rows; Batocera's script runs on a Batocera installation only; elsewhere the native driver (feature `sinden`, [Sinden notes](sinden.md)) reads its own `sinden.config` | elsewhere the rows' values are only kept (no Batocera daemon); the driver runs only while a Sinden is plugged |
| Guns only from udev's `ID_INPUT_GUN` | also a Sinden's USB ids, read only where the rules are missing (never on a Batocera installation) | MiSTer Linux has no gun rules |
| A Sinden's raw nodes merged into one virtual gun by `evsieve` | not merged: the position and the mouse buttons are the gun's, the d-pad and the two right-hand buttons stay keyboard keys | Batocera's daemon (class B); the keys still navigate the menus |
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

## Not done (deferred)

* **UI shrunk inside the Sinden border**: needs a screen margin in the
  renderer (`Renderer::setScreenMargin`); `render_borders` returns it.

## Left to other files

All done: `window_impl::render` draws the gun borders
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
* `gun_manager`: event decoding, crosshair timeout and calibration,
  border geometry and modes, colors, and the scan of a fake udev tree
  with fake devices (startup without toast, plug with toast, inputs,
  unplug, rescan requested by the source, no thread without a gun), the
  new-Sinden hook (not for a plain gun nor a Sinden already there, a
  Sinden found by its USB ids); `sysfs`: the Sinden ids, a gun from
  udev or from a Sinden's ids, not on a Batocera installation, how
  many nodes had their ids read (none for a gun udev marks, none at all on
  a Batocera installation), the USB device and the absolute axes of a
  node; one gun per raw Sinden whatever its number of nodes (two Sindens,
  two guns), the node udev marks winning, none on Batocera.
* `GuiInputConfig`: skippable rows per device, d-pad skipped on a pad
  without hat, trigger mapped to its axis; `GuiDetectDevice`: hotkey and
  mouse.
* `gui_controllers_settings`: the player lists, saving an assignment,
  CONTROLLER MAPPING, Main_MiSTer's mapping status and reset, the OTHER
  SETTINGS rows, SINDEN GUN SETTINGS' rows and choices, a camera row kept
  in the settings outside Batocera, and on a Batocera installation the
  remap script run after BORDER RATIO or RECOIL changed, not after the
  border size nor with nothing changed.

## To check on hardware

* A gun on MiSTer Linux: a Sinden found by its USB ids, crosshair
  latency with the reader thread, the Sinden border with the software
  renderer; other guns need udev rules setting `ID_INPUT_GUN`.
* **Which of a Sinden's nodes report absolute X and Y axes on MiSTer**
  (with the firmware's joystick mode and MrLightgun's driver running).
  The scan keeps one gun per Sinden (its first node with the axes), so a
  second node with axes no longer makes two guns; but Main_MiSTer reads
  the gun's position from `ABS_X` / `ABS_Y` and passes its
  `BTN_MOUSE`..`BTN_JOYSTICK` buttons to the mouse (its
  `QUIRK_LIGHTGUN`[^main-input]), so the mouse node is the usable one: if
  the joystick node also reports the axes and comes first, the scan
  should prefer, of a Sinden's nodes, the one that also reports
  `BTN_LEFT` (where `Gun::apply` reads the trigger). Left to the board,
  which says which nodes exist and in which order.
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
[^b-gcs]: Batocera GuiControllersSettings.cpp
[^b-gcs-43]: Batocera 43.1 GuiControllersSettings.cpp (openControllersSpecificSettings_sindengun)
[^b-sinden]: Batocera 43.1 sinden-guns package (udev rules, virtual-sindenlightgun-add, -remap)
[^main-input]: Main_MiSTer input.cpp (Sinden quirk)
[^b-menu]: Batocera GuiMenu.cpp
[^es-im]: EmulationStation InputManager.cpp
[^udev-db]: systemd sd-device (udev database files under /run/udev/data)
