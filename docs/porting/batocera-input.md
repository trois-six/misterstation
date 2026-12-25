---
type: Porting Notes
title: "Batocera input: configuration lookup, automatic pads, players, light guns, controller menu"
description: "How MiSTerStation handles pads, players, light guns, the mouse and touch the way Batocera does: configuration lookup, automatic pad setup, the Sinden border and the controller menus."
tags: [batocera, input, joystick, players, light-gun, sinden, mouse, touch, controllers]
status: draft
sources:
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
  - { id: main-gun, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/input.cpp, title: "Main_MiSTer input.cpp at ac2e102 (the light gun quirks, lines 5280-5403)" }
  - { id: b-guns, resource: https://github.com/batocera-linux/batocera.linux/tree/batocera-43.1/package/batocera/controllers/guns, title: "Batocera 43.1 gun packages (udev rules and merge scripts)" }
  - { id: b-gcs, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiControllersSettings.cpp, title: "Batocera GuiControllersSettings.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: es-im, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp, title: "EmulationStation InputManager.cpp" }
  - { id: udev-db, resource: "https://github.com/systemd/systemd/blob/main/src/libsystemd/sd-device/device-private.c", title: "systemd sd-device (udev database files under /run/udev/data)" }
---

# Batocera input

Batocera's input features, added to ES's with Batocera's behavior by
default. ES's own part and Main_MiSTer's mappings are in the [core input
notes](core-input.md)[^core-input].

## Files

| File | Content |
|---|---|
| `src/core/input_config.rs` | Batocera's input names, `DEVICE_MOUSE`, `DEVICE_GUN` |
| `src/core/input_manager.rs` | the configuration lookup, automatic pads, toasts, players and `FirstJoystickOnly`, resting values, wheels |
| `src/core/input_manager/sdl_mapping.rs` | SDL GameController mappings to ES's names, `gamecontrollerdb.txt` |
| `src/core/input_manager/sysfs.rs` | udev properties, USB / Bluetooth parent and battery level, from sysfs and udev's database |
| `src/core/input_manager/light_guns.rs` | the table of the known light guns |
| `src/core/input_manager/mister_map.rs` | Main_MiSTer's mappings |
| `src/core/gun_manager.rs` | light guns and the Sinden border |
| `src/core/mouse.rs` | mouse and touch |
| `src/core/guis/gui_input_config.rs`, `gui_detect_device.rs` | the configuration screens |
| `src/app/guis/gui_controllers_settings.rs` | CONTROLLER SETTINGS and the control rows of OTHER SETTINGS |

## Batocera input names

`InputConfig::load_from_xml` also accepts an input under Batocera's
name[^b-ic][^b-gic] when the entry has none under ES's: `l2` / `r2`,
`l3` / `r3`, `hotkey`, and `joystick1up`, `joystick1left`, `joystick2up`
and `joystick2left`, each giving both of ES's directions. ES already
accepts Batocera's `pageup` / `pagedown`. Batocera's names are kept, so
writing the file back loses nothing; ES's names are always written, because
`es_input.cfg` stays ES's file.

## Configuration lookup

A pad is looked up in the user's `es_input.cfg`, then in a system-wide one
next to the binary, which is never written[^b-im]. In each file, an exact
match comes first (GUID and name, then the GUID without SDL 2.26's name CRC
and the name), then an approximate one (the GUID, the name, the GUID without
the CRC on both sides). ES looks the GUID up, then the name[^es-im], so two
cheap pads sharing a GUID get the same entry there. Cost: one `stat` for a
pad the user's file has no exact entry for.

## Automatic configuration

A pad without configuration is configured, then saved as if made in ES's
screen, from the first of:

1. in MiSTer mode, Main_MiSTer's mapping file;
2. in MiSTer mode, Main's own `gamecontrollerdb` entry of the pad, through
   Main's conversion: ES and the cores then use the same
   mapping[^mister-input];
3. SDL's own database, when the platform is SDL;
4. a `gamecontrollerdb.txt` in `~/.emulationstation`, then next to the
   binary: the last line for the pad's GUID and `platform:Linux` or no
   platform.

`load_from_sdl_mapping` turns SDL's names into ES's: SDL's `a` (south) is
ES's `b`, `x` is ES's `y`, a stick axis gives both directions, and `select`
becomes the hotkey when the mapping has none. Batocera bugs fixed: a pad name
with a `:` was read as an input, and an inverted axis (`a2~`) as axis 0.

Cost: at hotplug, for a pad without configuration only, two `stat`s and the
file read once when present (600 KB for a full `gamecontrollerdb.txt`, under
50 ms on the DE10-Nano, estimated).

## Controller toasts

A pad plugged or removed shows a toast with its name, unless
`ShowControllerNotifications` is off. The pads present at startup show none.

## Players and FirstJoystickOnly

* Each player gets the pad the settings name (path, then GUID and name, then
  name), and the free pads fill the holes. This is computed at each hotplug
  and when the menu saves an assignment.
* `INPUT P<n>PATH` holds Batocera's `getSortDevicePath`: the sysfs path of
  the pad's Bluetooth parent, else of its USB parent, which stays the same
  for a pad in the same port, else its device node. `%CONTROLLERSCONFIG%`
  uses the same path.
* With `FirstJoystickOnly`, only player 1's pad controls the menus. The
  keyboard, CEC and the guns are never filtered.
* Keypad Enter acts as Return unless the keyboard configuration maps it, for
  remotes that pair as a keyboard and send it for OK.

## Resting values

Each axis' resting value is subtracted before the dead zone test, so a
trigger resting at -32768 is not a pressed "minus" direction[^b-im]. It is
the axis' value when a pad of that GUID is first opened, kept for the
session.

## Wheels, the parent device and batteries

`sysfs.rs` reads udev's database entry of an event node[^udev-db]
(`ID_INPUT_WHEEL`, `ID_INPUT_GUN`, `ID_INPUT_GUN_NEED_BORDERS`, set by
Batocera's rules), its USB or Bluetooth ancestor, and the `power_supply`
below that ancestor. There is no libudev and no enumeration of the devices:
a few small reads in RAM file systems at hotplug. Without Batocera's rules
nothing is a wheel.

Battery levels are shown in the controller activity bar only, as in
Batocera[^b-gcs]. Batocera forks `batocera-padsinfo` every 15 s; here the
same files are read when the bar's controllers change and on the kernel's
`power_supply` events ([overlay notes](batocera-overlays.md)). A charging
pad shows no level. Batocera bugs fixed: a pad plugged in to charge showed a
level until the next check, and the levels were compared with the pads'
GUIDs instead of their nodes, so none reached the bar.

## Light guns

`gun_manager` re-implements Batocera's `GunManager`[^b-gun]:

* A gun is an event node with `ID_INPUT_GUN=1` and absolute axes, or, where
  Batocera's udev rules are missing, a device of [the
  table](#light-guns-without-batoceras-udev-rules). On a Batocera
  installation the table is not used: its rules already merge a gun's nodes
  into one virtual gun.
* The trigger and the second button are mouse buttons 1 and 3 (confirm and
  back) where the gun aims. The d-pad, Start and Select are inputs of the
  fixed configuration `DEVICE_GUN`.
* A crosshair (`:/gun.png`, tinted per gun when there are several) shows
  where it aims, until 5 s after its last event (`DrawGunCrosshair`).
* The gun's calibration key shows "CALIBRATING GUN" over a dark screen until
  released.
* Toasts on plug and unplug (`ShowGunsNotifications`).

Batocera polls a udev monitor every frame and asks each gun its position
with two `ioctl`s per frame. Here `/sys/class/input` is scanned at startup,
at the return from a game and at a hotplug. With a gun, one thread (64 KiB of
stack) sleeps on its nodes and wakes the UI once per burst of events; without
one there is no thread and no descriptor. The events are applied in order, so
a press and its release read together are both seen, where Batocera, which
compares states once per frame, loses such a click.

## A raw Sinden's nodes

A Sinden shows three devices: a mouse, a keyboard and a joystick. On Batocera
a script merges them into one virtual gun[^b-sinden]. Elsewhere
MiSTerStation reads them itself, in Sinden's **joystick mode** only: the
driver it runs forces that mode ([Sinden notes](sinden.md)), with Sinden's
default buttons.

| | Joystick mode | Role in the menus |
|---|---|---|
| Position | `ABS_X` / `ABS_Y`, 0 to 65535 | pointer |
| Trigger | button 1, `0x120` | confirm |
| Trigger off screen, pump, front left | buttons 2 and 3, `0x121`, `0x122` | back |
| Front right | button 4, `0x123` | Start |
| Rear left | button 5, `0x124` | back |
| Rear right | button 6, `0x125` | Select |
| D-pad | buttons 7 to 10, `0x126` to `0x129` | up, down, left, right |

* The roles (`gun_manager::joy_role`) are those of Sinden's defaults and
  Main_MiSTer's menu, so a button does the same in the menus and in Main's
  OSD. Batocera's script gives some buttons other roles.
* The gun is read from every node that aims: until the driver has set the
  joystick mode, the gun reports on its mouse.
* The joystick node is never a pad: it is closed as soon as it is opened.
  Otherwise the gun would take a player and its buttons would navigate
  twice.
* `es_input.cfg` holds nothing for the gun.

## Light guns without Batocera's udev rules

`input_manager::light_guns` recognizes the guns of Batocera 43.1's
rules[^b-guns] and those Main_MiSTer gives a quirk[^main-gun], which a
light gun game on MiSTer needs ([MiSTer notes](mister.md)).

| Family | USB ids | Names | Gun node | Main_MiSTer's quirk |
|---|---|---|---|---|
| Sinden (needs the border) | `16c0`/`16d0` with `0f01`, `0f02`, `0f38`, `0f39` | `Unknown SindenLightgun*` | every node that aims | `LIGHTGUN` |
| GunCon 2 | `0b9a:016a` | | the kernel driver's node | `LIGHTGUN_CRT` |
| GunCon 3 | `0b9a:0800` | | the driver's node | `LIGHTGUN` |
| GunCon through RetroZord / Reflex Adapt | `2341:*` or `1209:595a` with `RZordPsGun` in `UNIQ` or the name; `16d0:127e` with `ReflexPSGun` | | first aiming node | `LIGHTGUN` |
| X-Gunner | `1209:0001`-`0004` | `HONGWEIHUA XGUNNER-P[1-4] *` | not `HONGWEIHUA XGUNNER-P[1-4]` | `LIGHTGUN_MOUSE` |
| GUN4IR | `2341:8042`-`8049` | `Arduino LLC GUN4IR Pro Micro P*`, `... Micro P*`, `... P*` | first aiming node | `LIGHTGUN` |
| OpenFIRE | `f143:*` with `OpenFIRE ` in the name | `OpenFIRE FIRECon P[1-4] *` | not `OpenFIRE FIRECon P[1-4]` | `LIGHTGUN` |
| Blamcon | `3673:0100`-`0103`, `0200`-`0203` | `Props3D Blamcon Lightgun - P[1-4]*` | first aiming node | `LIGHTGUN` |
| Retro Shooter | `0483:5750`-`5753` | `3AGAME 3A-3H Retro Shooter [1-4]*` | not `3AGAME 3A-3H Retro Shooter [1-4]` | `LIGHTGUN_MOUSE` |
| AimTrak | `d209:1601` | `Aimtrak ATRAK Device #*`, `Ultimarc Ultimarc`, `Ultimarc ATRAK Device #*` | first aiming node | none (a light gun flag) |
| AE lightgun | | `Arduino LLC Arduino Micro*` | first aiming node | |
| DolphinBar | | `HJZ Mayflash Wiimote PC Adapter Mouse` | the node itself | |
| Fusion | | `Fusion Mini P[1-2]*`, `Fusion Piggie [1-4]*` | not `Fusion Piggie [1-4]` | |
| OneHit | | `OneHit OneHit #*` | first aiming node | |
| Samco | | `Adafruit ItsyBitsy 32u4 3V 8MHz`; `Arduino LLC Arduino Leonardo` when `controllers.samco-guns.mode` is `gun` | first aiming node | |

* A node belongs to a family by its ids or by its name; the families are
  tried in order. The nodes of one USB device make one gun, read from the
  first node with absolute X and Y axes that Batocera's rules do not disable.
  A gun's node without a USB device is a gun of its own.
* The mouse buttons of the raw node are the gun's. The buttons it sends as
  keyboard keys stay keyboard keys: Batocera's scripts, which rename them, do
  not exist here.
* Batocera bug fixed: its Samco script tests the wrong variable, so a
  Leonardo is never a gun there.
* Quirk kept: every `Arduino LLC Arduino Micro*` is taken for an AE lightgun,
  as Batocera's rule does.
* Cost: one read of the device's `uevent` per event node that udev does not
  mark as a gun, at a scan.

What needs Batocera's daemons is not there: a Wiimote as a gun (Main_MiSTer
drives it itself in the cores), the Steam Deck's trackpad as a gun, and the
calibration of the GunCon 3 and the Retro Shooter, which are used
uncalibrated. The second node of an OpenFIRE, Fusion Piggie, Retro Shooter or
X-Gunner is a gamepad, and is still one here.

## Sinden border

`render_borders` draws Batocera's border when a gun needs it
(`controllers.guns.bordersmode`: not when `hidden` or `gameonly`, always with
`force`): an outer black and an inner white, red, green or blue frame, thin
(1 % of the screen's width), medium (2 %) or big (1 % and 2 %), over the full
width or a 4:3 area.

### The UI inside the border

Batocera shrinks the whole UI inside the border[^b-window]: it is laid out on
the whole screen, then scaled into the border's inside
(`Renderer::setScreenMargin`). The scale differs across and down with the 4:3
ratio. The border and the crosshairs are drawn on the whole screen.

Here (`src/core/renderer/margin.rs`):

* **Window**: `gun_manager::border_margin` gives the frame's margin before
  anything is drawn; views, menus, popups, overlays and the calibration screen
  are all inside it. There is none under the screensaver, which has no border.
* **Renderer**: the scale is folded into the matrix of the vertices and into
  the scissors. Every backend gets the same list, already in pixels, so none
  has a viewport of its own ([native backend notes](backend-native.md)). Text
  glows and shader passes, recorded off screen, have no margin; screen
  effects, scanlines and the FPGA's video cover the pixels where their
  rectangle is shown. In motion on MiSTer's menu core, the FPGA scales the
  half-size frame into the inside
  ([frames in motion](software-renderer-motion.md#inside-a-light-guns-border)).
* **Input**: the gun, the mouse and touch stay in the screen's pixels, and
  the hit tests use the rectangles where the components are shown
  (`mouse::screen_rect`), so a shot hits what is drawn where the gun aims.
  Quirk kept: a drag moves the content by the pointer's pixels, so about 4 %
  faster than the pointer inside a margin.
* **Cost**: without a border, one test per frame and one branch per matrix
  and clip change; the frames are the same bit for bit. With one, the
  software renderer draws every picture scaled, as Batocera's GPU does
  ([software renderer notes](software-renderer.md#the-screen-margin)).

Batocera bugs fixed:

* the margin was set after the UI, for the next frame, so one frame had the
  wrong size when the border appeared or went away;
* the frozen screen behind the menus and the `menuShader` were shrunk twice,
  and a `screenshader` covered the rectangle as laid out, not as shown;
* a slider's knob ran away from the pointer when dragged;
* the margin ignored `ScreenRotate`; it is applied before the rotation;
* scissors and hit rectangles were mapped only when both margins were
  non-zero.

## Input configuration and device detection

* `GuiInputConfig`: a pad without hats may skip the d-pad rows, a device with
  one button may skip `A`[^b-gic]. A trigger that reports both a button and an
  axis is mapped to the axis. ES's list, names and hotkey question are kept.
* `GuiDetectDevice`: outside the first run, a pad's hotkey cancels too. Mouse
  inputs are ignored. Batocera bug fixed: the hotkey could cancel the first
  run[^b-gdd].
* **A light gun is never configured as a pad.** Batocera bug fixed: holding
  one of its buttons for a second opened the configuration of a "GAMEPAD -3",
  which a gun cannot complete.
* **A user holding only a gun can leave these screens** (Batocera has no
  such way): the gun's back button, or a mouse's right button, leaves
  `GuiDetectDevice`, and on the first run skips the configuration while no
  gamepad is plugged; the next start asks again. In `GuiInputConfig` it saves
  nothing and puts the former mappings back.

## CONTROLLER SETTINGS

`gui_controllers_settings::open`[^b-gcs], in ES's menu look[^menus]:

| Group | Rows |
|---|---|
| SETTINGS | CONTROLLER MAPPING; [LIGHTGUNS](#lightguns) (last of BEHAVIOR on a Batocera installation) |
| BLUETOOTH | BLUETOOTH DEVICES, with the MiSTer system menus |
| DISPLAY OPTIONS | notifications, controller activity and battery level |
| PLAYER ASSIGNMENTS | the pad of players 1 to 8, saved as `INPUT P<n>NAME` / `GUID` / `PATH` |
| MAIN_MISTER MAPPINGS | in MiSTer mode, each pad and where Main's mapping comes from; confirm on a defined one deletes its mapping files after a question |

On a Batocera installation the menu also has Batocera's Bluetooth and hotkey
rows ([installation notes](batocera-installation.md)). OTHER SETTINGS has the
swap of the confirm and cancel buttons, `FirstJoystickOnly`, the volume on
the right stick and GUN MOVE TOLERENCE[^b-menu].

### LIGHTGUNS

| Group | Rows |
|---|---|
| DISPLAY OPTIONS | SHOW GUN NOTIFICATIONS, DRAW GUN CROSSHAIR; with a gun plugged, [NAVIGATE THE MENUS WITH A LIGHT GUN](#navigating-the-menus-with-a-light-gun) |
| SPECIFIC GUNS OPTIONS | with a Sinden plugged, [SINDEN GUN SETTINGS](#sinden-gun-settings) |
| PLAYER ASSIGNMENTS | GUN #1 to GUN #4 (`global.lightgun1` to `4`): AUTO or a gun's name |

* **The order**: the guns are sorted by the sysfs path of their port, so that
  it does not depend on the order they are plugged in. Then the gun named for
  each number goes first. A chosen gun that is not plugged gives its place to
  the next.
* A raw Sinden is named as Batocera names its virtual gun (`Sinden lightgun
  BLACK`, `BLUE`, `RED`, `P2`, by its USB id), because all models report the
  same name. Two guns with the same id stay in the order of their ports.
* With several guns, a crosshair has the gun's own color (`ID_INPUT_GUN_COLOR`
  or the Sinden's model), else a color by number.
* On a MiSTer this order is also the guns' players in the cores ([MiSTer
  notes](mister.md)).

### SINDEN GUN SETTINGS

Batocera's rows[^b-gcs-43] and keys, kept in `batocera.conf` on a Batocera
installation and in `es_settings.cfg` elsewhere. The menu is offered only
while a Sinden is plugged and its driver can run.

| Row | Key | Choices (value) |
|---|---|---|
| BORDER SIZE | `controllers.guns.borderssize` | AUTO, THIN, MEDIUM, BIG |
| BORDER MODE | `controllers.guns.bordersmode` | AUTO, NORMAL, IN GAME ONLY (`gameonly`), HIDDEN |
| BORDER COLOR | `controllers.guns.borderscolor` | AUTO, WHITE, RED, GREEN, BLUE |
| BORDER RATIO | `controllers.guns.bordersratio` | AUTO (`""`), 4:3 |
| CAMERA CONTRAST | `controllers.guns.sinden.contrast` | AUTO (`""`), Daytime/Bright Sunlight (40), Default (50), Dim Display/Evening (60) |
| CAMERA BRIGHTNESS | `controllers.guns.sinden.brightness` | AUTO (`""`), Daytime/Bright Sunlight (80), Default (100), Dim Display/Evening (120) |
| CAMERA EXPOSURE | `controllers.guns.sinden.exposure` | AUTO (`""`), Projector/CRT (-5), Projector/CRT (-6), Default (-7), Other (-8), Other (-9) |
| ENABLE RECOIL | `controllers.guns.sinden.recoil` | a switch |
| RECOIL STRENGTH | `controllers.guns.sinden.recoilstrength` | 10 to 100 %, 100 by default |
| RAPID FIRE DELAY | `controllers.guns.sinden.rapidfiredelay` | 0 to 200, 150 by default: how long the trigger is held before the recoil repeats |
| AIMED-AWAY DELAY | the driver's `AimedAwayDelay` | NEVER, 2, 5 (default), 10, 20, 30 S |

**On a Batocera installation**, changing the ratio, a camera row or the recoil
saves the keys and runs Batocera's `virtual-sindenlightgun-remap`, which
restarts its Sinden software with them.

**On MiSTer and in plain ES mode**, the values go to the Sinden driver through
its control API:

* the rows show the driver's configuration, read when the menu opens;
* the rows changed are sent in one request when the menu closes, with the
  values Batocera's script would set (`driver_values`). The driver writes its
  file and restarts the guns. No mode and no button key is ever written.

**Recoil**: the three rows are those of later Batocera versions.

* While none is set, they show what Batocera 43.1's single key
  (`controllers.guns.recoil`) says; on a Batocera installation a change writes
  that key too, the only one 43.1's scripts read. Batocera itself ignores the
  old key, which turns the recoil back on for a user who had turned it off.
* With nothing chosen, ENABLE RECOIL shows what the guns do: off with the
  MiSTer's driver and with 43.1's script, on with a Batocera script that reads
  the new key.
* Neither the gun nor the driver says whether the gun has the recoil
  hardware, so the rows are always there.

**AIMED-AWAY DELAY** is MiSTerStation's, not on a Batocera installation: the
time without the screen in sight before the driver decodes only four frames a
second, to spare the CPU. It has no setting of its own, the driver's file is
the truth. A driver older than 0.2.3 does not know the key: the row then says
NEEDS DRIVER 0.2.3 and sends nothing.

Batocera bug fixed: its Sinden submenu has the title of its parent menu.

### Navigating the menus with a light gun

`GunMenuNavigation`, on by default, is the one switch added to a Batocera
behavior: a gun lying on a table or aimed away moves the pointer and fires
stray clicks, and a user with a pad may want the gun for the games only.

* **On**: Batocera's behavior.
* **Off**: the guns move no pointer and send no input; the crosshair and the
  calibration still follow them. Under SDL a gun's mouse buttons stay the
  mouse's, since SDL merges the mice.
* The row is shown only while a gun is plugged, and its value is kept
  otherwise. It costs nothing without a gun.

### A gun's shot in a menu

Batocera treats a gun's shot as a mouse click where it aims[^b-gun]: in a menu,
a shot on a row selects and confirms it, a shot on empty space does nothing,
and a shot outside the frame closes the menu[^b-gs][^b-cl]. A gun's aim is
imprecise, and a user who picked a row with the gun's d-pad then fires without
aiming at it. So here, deliberately:

* a shot on a row, a button or another element does as in Batocera;
* a shot on no element of a menu, inside or outside its frame, confirms the
  selected row, as the accept button would. With nothing selected it does
  nothing. It never closes the menu: the way out is the off-screen trigger or
  the BACK button.

The views, the off-screen trigger, the image viewer and a real mouse keep
Batocera's behavior. Under SDL, the shot of a gun in mouse mode cannot be told
from a mouse's click and stays one.

## Mouse and touch

Batocera's mouse input[^b-window][^b-im], with no switch, free while no
pointer device is present.

* **Sources**: SDL's mouse and touch events, the desktop window's mouse, and
  on the framebuffer the evdev source, which reads mice and touch screens as
  SDL does (`backend/evdev/pointer.rs`). A light gun moves the pointer when it
  moves by more than GUN MOVE TOLERENCE (2.5 % of the screen).
* **Dispatch** (`core/mouse.rs`): the top GUI and the help bar are hit-tested;
  a component can capture the mouse; a theme element's `onclick` action runs.
  A button nobody takes is an input of the mouse's fixed configuration (1 OK,
  3 BACK). On a Batocera installation only touch screens move the pointer, as
  in Batocera.
* **Pointer**: shown by a move of the mouse, hidden 5 s later. On the
  framebuffer the window draws Batocera's `cursor.png`.
* **What answers**: carousels, text lists, grids and menu lists (click, drag,
  wheel), buttons, sliders, tabs, the help bar, the save states, the image
  viewer (wheel zoom, drag pan). In the system view button 2 opens the quick
  search and button 3 the navigation bar. In a list, a click selects and a
  click on the selected row confirms; a long click opens the game's menu. A
  click outside a menu closes it.
* **Ctrl-M**, with `--debug`, shows the element under the pointer.
* **Cost**: an idle mouse is one descriptor in the main loop's `poll`. While
  it moves, one hit test per frame.

## Deliberate differences

| Batocera | Here | Why |
|---|---|---|
| `es_last_input.cfg`, a copy of each saved configuration | not written | ES's `es_temporaryinput.cfg` has that role |
| SHOW CONTROLLER ACTIVITY shows or hides the battery row | the row is always shown | it has no effect while the activity is off |
| Clicking outside a settings menu or the metadata editor drops the changes | the same as BACK: saved, and the editor asks | nothing lost by a stray click |
| Absolute mice (a virtual machine's tablet) with SDL 2.26: raw values taken as pixels | scaled to the window | SDL puts the pointer anywhere |
| Every mouse motion hit-tested | the last of a burst, at the next frame | nothing is drawn in between |
| Text lists: a drag scrolls the rows | with RetroPie themes, it moves the cursor row by row | ES's list has no free camera |
| Image grids: a drag moves the camera | it moves the cursor, the camera follows | the grid keeps ES's camera |
| Image viewer: a scrolling grid of pages | a drag across half the screen or a wheel notch turns a page, a click zooms | the viewer shows one page |

## Batocera bugs fixed with the mouse

* A scaled element inside a moved parent was hit away from where it is drawn;
  `ScreenOffsetX/Y` was ignored and rotated positions were a pixel off.
* Under the screensaver, a click reached the hidden element and the wheel
  scrolled the hidden list; they only wake the screen.
* The mouse stayed captured by a deleted component (a dangling pointer).
* Clicks ignored the input lock during a launch or a transition, so a game
  could be started twice.
* A slider that does not start at 0 went past its range, and its knob stayed
  highlighted.

Quirk kept: a click on a tab selects it and sends no OK.

[^core-input]: Core input (InputConfig, InputManager, CECInput)
[^b-ic]: Batocera InputConfig.cpp
[^b-gic]: Batocera GuiInputConfig.cpp
[^b-im]: Batocera InputManager.cpp
[^es-im]: EmulationStation InputManager.cpp
[^mister-input]: Porting notes: controller mappings shared with Main_MiSTer (src/app/mister/system/input_map)
[^udev-db]: systemd sd-device (udev database files under /run/udev/data)
[^b-gcs]: Batocera GuiControllersSettings.cpp
[^b-gun]: Batocera GunManager.cpp
[^b-sinden]: Batocera 43.1 sinden-guns package (udev rules, virtual-sindenlightgun-add, -remap)
[^b-guns]: Batocera 43.1 gun packages (udev rules and merge scripts)
[^main-gun]: Main_MiSTer input.cpp at ac2e102 (the light gun quirks, lines 5280-5403)
[^b-window]: Batocera Window.cpp
[^b-gdd]: Batocera GuiDetectDevice.cpp
[^menus]: Main menu porting notes
[^b-menu]: Batocera GuiMenu.cpp
[^b-gcs-43]: Batocera 43.1 GuiControllersSettings.cpp (openControllersSpecificSettings_sindengun)
[^b-gs]: Batocera GuiSettings.cpp (onMouseClick)
[^b-cl]: Batocera ComponentList.cpp (onMouseClick)
