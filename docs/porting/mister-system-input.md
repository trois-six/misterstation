---
type: Porting Notes
title: "Controller mappings shared with Main_MiSTer (src/app/mister/system/input_map)"
description: "How a pad configured once, in MiSTerStation or in Main_MiSTer, works in both: Main's mapping files, how the configurations are converted, and the button and key remaps."
tags: [porting, mister, system, input, controllers, batocera]
status: draft
sources:
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/input.cpp", title: "Main_MiSTer input.cpp (devInput, load_map, save_map, get_unique_mapping, get_map_name, def_mmap, input_cb, mergedevs, device opening)" }
  - { id: main-input-h, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/input.h", title: "Main_MiSTer input.h (SYS_BTN_*, SYS_AXIS*, KEY_EMU)" }
  - { id: main-joymapping, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/joymapping.cpp", title: "Main_MiSTer joymapping.cpp (read_buttons, map_joystick)" }
  - { id: main-gcdb, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/gamecontroller_db.cpp", title: "Main_MiSTer gamecontroller_db.cpp" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp", title: "Main_MiSTer file_io.cpp (FileLoad, FileSave, FileLoadConfig, FileSaveConfig, make_fullpath)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp", title: "Main_MiSTer menu.cpp (Define joystick buttons, joy_button_map, joy_ana_map)" }
  - { id: main-str, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/str_util.cpp", title: "Main_MiSTer str_util.cpp (str_hash)" }
  - { id: main-mra, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/support/arcade/mra_loader.cpp", title: "Main_MiSTer mra_loader.cpp (buttons names/default)" }
  - { id: main-advanced, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/fb7d444c81e0598abe74c41a5210ab0bacde1b8d/input.cpp", title: "Main_MiSTer input.cpp at fb7d444c (advancedButtonMap handling: input_advanced_load/save/clear/delete/save_entry/find_match, advanced_convert_jkmap, update_advanced_state)" }
  - { id: main-advanced-h, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/fb7d444c81e0598abe74c41a5210ab0bacde1b8d/input.h", title: "Main_MiSTer input.h at fb7d444c (advancedButtonMap, ADVANCED_MAP_MAX)" }
  - { id: main-advanced-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/fb7d444c81e0598abe74c41a5210ab0bacde1b8d/menu.cpp", title: "Main_MiSTer menu.cpp at fb7d444c (Button/Key remap: MENU_JOYKBDMAP, MENU_ADVANCED_MAP_*)" }
  - { id: main-advanced-capture, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/fb7d444c81e0598abe74c41a5210ab0bacde1b8d/joymapping.cpp", title: "Main_MiSTer joymapping.cpp at fb7d444c (map_advanced_key, get_jkmap_name, load_map, finish_map_setting)" }
  - { id: main-autofire, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/fb7d444c81e0598abe74c41a5210ab0bacde1b8d/autofire.cpp", title: "Main_MiSTer autofire.cpp at fb7d444c (autofire rates and their names)" }
  - { id: es-inputconfig, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputConfig.cpp", title: "EmulationStation InputConfig.cpp" }
  - { id: es-guiinputconfig, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiInputConfig.cpp", title: "EmulationStation GuiInputConfig.cpp" }
  - { id: sdl, resource: "https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/joystick/linux/SDL_sysjoystick.c", title: "SDL 2.26.5 Linux joystick driver (button, axis and hat numbering)" }
---

# Scope

`src/app/mister/system/input_map/` is not an ES file. A pad is configured
once: when the user does it in MiSTerStation, Main_MiSTer's mapping file is
written too, so no pad has to be defined in Main's OSD; and a pad already
defined there works in MiSTerStation without ES's input configuration
screen.

Everything here is re-implemented from Main_MiSTer's observable behavior
and file formats (Main_MiSTer is GPL-3.0; no code is copied). It is
behind the `mister-system` feature like the rest of
`src/app/mister/system/` (see [the foundations](mister-system.md)).

| File | Content |
|---|---|
| `mod.rs` | the map layout (`MainMap`, `slot`), Main's codes (`MainCode`), the files (`MapFiles`), the keyboard remap (`KbdRemap`) |
| `identity.rs` | the device id of the file names (`DeviceIdentity`, `parse_proc_devices`, `proc_keyboards`, `offline_id_from_guid`, `unique_mapping_values`) |
| `convert.rs` | ES `InputConfig` to Main's system mapping (`system_map_from_es`) and back (`es_inputs_from_system_map`), Main's analog sticks (`sticks`) |
| `core_map.rs` | per-core default mapping (`CoreButtons`, `default_core_map`) |
| `advanced.rs` | the advanced button maps of Main's "Button/Key remap" (`AdvancedMap`, `AdvancedEntry`, `MapFiles::load_advanced` / `save_advanced` / `delete_advanced` / `mapped_cores`, `autofire_rate_names`) |
| `gcdb.rs` | what Main uses without a file: `gamecontrollerdb`, then its built-in default (`effective_system_map`, `parse_mapping`) |


# The mapping file

## Layout

A mapping is `uint32_t map[32]`, written raw by Main: **128 bytes, 32
little-endian words** (the DE10-Nano's byte order)[^main-input]. Each word
holds two 16-bit codes: the low half is the code, the high half an
alternative code in per-core mappings, "Menu: Back" in entry 23, or the
flag `0x2` (word `0x20000`) in the axis entries.

| Entry | `input.h` name | System mapping meaning |
|---|---|---|
| 0-3 | `SYS_BTN_RIGHT`, `LEFT`, `DOWN`, `UP` | d-pad |
| 4-11 | `SYS_BTN_A`, `B`, `X`, `Y`, `L`, `R`, `SELECT`, `START` | the "virtual SNES" buttons |
| 12-15 | `SYS_MS_RIGHT`, `LEFT`, `DOWN`, `UP` | mouse emulation moves |
| 16-19 | `SYS_MS_BTN_L`, `R`, `M`, `EMU` | mouse emulation buttons, "Mouse Emu/Sniper" |
| 20 | `SYS_BTN_OSD_KTGL` | OSD key of a keyboard (0 for pads) |
| 21, 22 | `SYS_BTN_OSD_KTGL+1`, `+2` | OSD button of a pad, second button of a two-button combo (the same code when there is no combo) |
| 23 | `SYS_BTN_MENU_FUNC` | low: "Menu: OK", high: "Menu: Back" (0: entries 4 / 5) |
| 24-27 | `SYS_AXIS1_X`, `AXIS1_Y`, `AXIS2_X`, `AXIS2_Y` | the (up to four) analog axes, `axis | 0x20000`, in the order the define procedure found them |
| 28, 29 | `SYS_AXIS_X`, `SYS_AXIS_Y` | the core's analog stick ("Stick 1: Tilt RIGHT / DOWN"); 0 means entries 24 / 25 |
| 30, 31 | `SYS_AXIS_MX`, `SYS_AXIS_MY` | analog axes of the mouse emulation |

In a **per-core** mapping, entries 0-3 are the d-pad (low: the system
d-pad, high: the core stick's directions) and entries 4.. are the core's
buttons in the order of its `J` configuration string, each with a code
and an alternative.

## Codes

A code is an evdev `EV_KEY` code (`BTN_SOUTH` = 0x130...) or one
direction of an absolute axis: `KEY_EMU + axis * 2` for its minimum,
`KEY_EMU + axis * 2 + 1` for its maximum, `KEY_EMU` = `KEY_MAX + 1` =
0x300 (`MainCode`)[^main-input-h]. Hats are axes too: hat 0 left is
`0x320` (`ABS_HAT0X` minimum), right `0x321`, up `0x322` (`ABS_HAT0Y`
minimum), down `0x323`.

Main makes these direction codes from `EV_ABS` events: axes whose range
is exactly `-1..1` or `0..2` (hats, digital d-pads) report both
directions; other axes report their maximum past `dpad_threshold`, and
their minimum **only if the axis is one of entries 24-27**. So a d-pad on
analog axes works only when those axes are stick axes, and the minimum
of a trigger never exists. Key codes below 256 are keyboard keys for Main,
even on a pad (they never reach the joystick mapping).

## Loading and saving

Mapping files live under Main's root directory (the SD card, or the USB
drive `config/device.bin` selects: `system::main_root_dir`)[^main-file-io]:

* `load_map(name)` reads `config/inputs/<name>`, and when that gives
  nothing (missing **or empty**) `config/<name>`, the location of older
  Main versions. `FileLoad` reads at most 128 bytes; a shorter file
  leaves the rest of the buffer as it was (zero for a newly opened device).
* `save_map(name)` deletes `config/<name>` then writes
  `config/inputs/<name>` (creating `inputs/`) through `FileSave`: a
  `.tmp` file opened `O_SYNC`, renamed over the target.
* `delete_map(name)` removes both.

`MapFiles` does the same, with the strict atomic writer
(`system::atomic::write_atomic`: temporary file, `fsync`, `rename`,
directory `fsync`) and the legacy file removed **after** the write, so a
failed write keeps the old mapping. It writes only when a caller saves.

## File names

| File | Name | Directory |
|---|---|---|
| System mapping (menu core: OSD, and the defaults of every core) | `input_<id>[_m]_v3.map` | `config/inputs/` |
| Per-core mapping (Main's OSD "Define joystick buttons" in a core) | `<core>_input_<id>[_m]_v3.map` | `config/inputs/` |
| Old joystick-to-keyboard mapping (converted to an advanced mapping by Main) | `<core>_input_<id>_jk.map` | `config/inputs/` |
| Advanced button mappings (combos, autofire), menu / core | `advanced_input_<id>[_m]_v1.map`, `<core>_advanced_input_<id>[_m]_v1.map` | `config/inputs/` |
| Keyboard remap | `kbd_<id>.map` | `config/` |

`<core>` is the name of the core's configuration string (`SNES`), not
its file name. `_m` marks the alternative mode of a device; only the Atari
VCS joystick (3250:1001) toggles it, at run time (5/8-button mode), so
MiSTerStation writes the plain name. `MapFiles::device_files(id)` lists
every file of a device (two directory listings, no file read) for a
"reset this pad's mappings" action; `devices_files(ids)` does it for
several devices with one listing of each directory (the CONTROLLERS
screen: connected pads, pads not plugged in, keyboards).

# Device identification

## Main's id

When Main opens `/dev/input/eventN` it reads `EVIOCGID` (bus, vendor,
product, version), `EVIOCGNAME` (`char[128]`) and `EVIOCGUNIQ`
(`char[32]`), and builds `idstr`[^main-input]:

* `vvvv_pppp`: vendor and product, 4 lowercase hex digits each;
* `vvvv_pppp_<uniq>` for Arduino (2341:*), Teensy (16c0:04xx), Reflex
  Adapt (16d0:127e, 16d0:1460) and RetroZord (1209:595a) devices that
  have a `uniq` (`/`, space, `*` and `:` replaced by `_`), because these
  share VID:PID across very different devices;
* `vvvv_pppp_<n>` for ControllaBLE (1209:face, 1209:faca), `n` being the
  sum of the name's bytes.

Then, from `/proc/bus/input/devices`, the block whose `H: Handlers=`
contains `eventN ` gives `id` = `Phys/Uniq` (or the one present; each cut
to 63 bytes, the result too) and `unique_hash` =
`str_hash(Uniq, str_hash(id, 5381))`, `str_hash` being djb2 over unsigned
bytes[^main-str]. Blocks without phys nor uniq are ignored (hash 0).

The id in file names is `get_unique_mapping(dev, 0)`: `idstr`, plus
`_%08x` of the hash when `controller_unique_mapping` in `MiSTer.ini`
holds 1 (every device) or the device's `0xVVVVPPPP` (the list stops at
the first 0). `DeviceIdentity` reproduces all of it
(`DeviceIdentity::read(event_path, proc_devices)`, `idstr`,
`unique_hash`, `mapping_id(&unique_mapping_values(&ini))`).

Main merges the event nodes of one physical device (same `id`: a DS4's
pad, motion and touchpad nodes) and uses the mapping of the first one;
they share VID:PID, so the id is the same. Main also merges a left and a
right Joy-Con into one pad named `057e_2009`; SDL (hence ES) sees two
devices: such a pair is out of scope (left to Main's OSD).

## ES's id and how both meet

ES knows a joystick by its SDL GUID and name (`deviceGUID`,
`deviceName` in `es_input.cfg`; `vendorId` / `productId` are written,
never read)[^es-inputconfig]. The GUID holds the bus, (with SDL >= 2.26)
a CRC16 of the name, the vendor, the product and the version. So:

* **live device** (the normal case: the user saves in the input
  configuration screen, the pad is connected): the evdev backend knows
  the event node of the joystick; `DeviceIdentity::read` gives Main's
  exact id.
* **offline** (an `es_input.cfg` entry, no device):
  `offline_id_from_guid` gives `vvvv_pppp` and says when it may be wrong
  (`needs_device`: the uniq / name special cases, or
  `controller_unique_mapping` selects the device). GUIDs without VID:PID
  (some Bluetooth devices) have no offline id. SYSTEM SETTINGS >
  CONTROLLERS lists such pads (NOT CONNECTED) with their files, and offers
  nothing for the ones whose id `needs_device`.

Two pads ES tells apart (different GUID: version or name) but with the
same VID:PID share one Main file unless `controller_unique_mapping`
selects them: the last saved wins, as when they are defined in Main's
OSD.

`controller_unique_mapping` is read with the INI section Main uses for
the running core; MiSTerStation runs while Main is in the menu core, so
it reads it with `ini::ParseContext::menu` (a value set only in a core's
section changes that core's file names: Main's behavior, not followed).

# How Main uses the mappings

## System mapping, and when a pad is "configured"

On the first event of a device after it is opened, Main loads its system
mapping (`mmap`): the file `input_<id>_v3.map`, else the device's entry in
`/media/fat/linux/gamecontrollerdb/gamecontrollerdb_user.txt` then
`gamecontrollerdb.txt`, else the built-in `def_mmap`[^main-input][^main-gcdb].
Paddle/spinner devices, touch guns and wheels get special handling. In
Main, a pad therefore always has a system mapping: "configured" only
means "has a file". `effective_system_map`
returns the mapping Main uses and its `MapSource` (`File`,
`GameControllerDb`, `BuiltIn`).

After loading, Main fills entry 22 with entry 21 when it is 0, takes
entries 24 / 25 for 28 / 29 when these are 0, and derives the analog
sticks: the left stick is the pair of entries equal to 28 / 29, the right
stick the other pair if flagged (`convert::sticks`).

The OSD uses the system mapping only: entries 0-11 (compared with the
whole word, so their high halves must be 0), 21 / 22, 23, and 28 / 29 as
digital directions.

Main reads the files again only when the device list changes (any
create/delete in `/dev/input` reopens every device), after a mapping is
defined in its OSD, or when Main restarts, which it does on every core
load (`app_restart`). A mapping MiSTerStation writes is therefore used by
the next core launched, or right away after a reconnection.

## gamecontrollerdb

The lookup GUID is the bus, vendor, product and version, each byte-swapped
and followed by `0000` (no name CRC), e.g. `030000005e0400008e02000014010000`
(`gcdb_guid`). The version is the input version, except for Reflex Adapt
and RetroZord adapters (USB `bcdDevice`: the caller passes it). Rules
reproduced by `gcdb.rs`:

* lines starting with `#` are skipped; the GUID field is compared
  case-insensitively over its own length (a shorter field matches as a
  prefix: Main quirk kept); the last matching line of a file wins; the
  user file is searched first;
* `platform:` must be `Linux`, or `MiSTer` without `mistercore:`, or with
  a `mistercore:<prefix>[*],` matching the core name (`MENU` here);
* the string is cut at `platform:`; a `name:code` pair is used only when a
  `,` follows it; names and codes are cut at 20 bytes (Main's buffers),
  at a character boundary: a character crossing byte 20, only possible
  in a broken line, is dropped whole (Main keeps its first bytes, which match nothing
  either). SDL names map to entries with **`a` / `b` and `x` / `y`
  swapped** (SDL's `a` is the south button, MiSTer's A the east one),
  `back` = Select, `guide` = OSD, `guide2` = combo, `menuok` /
  `menuesc` = entry 23, `leftx` / `lefty` / `rightx` / `righty` = 24-27,
  `asysx` / `asysy` = 28 / 29;
* codes: `bN` = the N-th button in SDL's order (`BTN_JOYSTICK..KEY_MAX`,
  then `0..BTN_JOYSTICK`), `aN` = the N-th axis among `ABS_X..ABS_HAT0X`
  (raw axis code for the axis entries), `+aN` / `-aN` a direction, `hN.D`
  a hat direction (1 up, 2 right, 4 down, 8 left);
* then entry 23 defaults to A / B, 22 to 21, 24 / 25 to the axes of a
  d-pad on axes, 28 / 29 to 24 / 25.

## Per-core mappings

A core declares its buttons in its configuration string: `J1,<names>`,
optionally `jn,<names>` (the "virtual SNES" name of each button for the
default mapping) and `jp,<names>` (positional names, used when
`gamepad_defaults=1`). An arcade `.mra` overrides `J` with
`<buttons names="...">` and `jn` with `default="..."`[^main-mra].
Without a per-core file, Main derives the core's mapping from the system
mapping each time the core starts (`map_joystick`)[^main-joymapping],
reproduced by `core_map::default_core_map`:

* d-pad: entries 0-3 of the system mapping, plus (except on the PSX core)
  the directions of the system's core stick (28 / 29) as alternatives;
* each core button `i` takes the system entry named by its default name:
  A, "Jump", "Fire"/"Fire 1"/"Button 1" → A; B, "Fire 2" → B; X, C,
  "Fire 3" → X; Y, D, "Fire 4" → Y; R, RT, "Coin" → R; L, LT → L; Select,
  "Mode", "Game Select", "Start 2P" → Select; Start, "Run", "Pause",
  "Start 1P" → Start (case-insensitive; the text from `(` and from `|` is
  ignored). Main quirk kept: names `-` are skipped but not counted, so
  after a `-` the names are taken one position behind.

**What MiSTerStation can do offline**: the core's names exist only while
the core runs (read from the FPGA), so per-core mappings cannot be
written for console cores in general. It does not need to: writing the
system mapping changes every core that has no per-core file. Per-core
files the user made in Main's OSD override it; `MapFiles::device_files` lists them and `delete_map` removes them:
CONTROLLERS > a pad > PER-CORE MAPPINGS
deletes one core's (`delete_map(core_map_name(core, id, modded))`, both
names and locations, as Main's `delete_map(get_map_name(dev, 0))`) or
every core's. For arcade games, the `.mra` gives the names, so
`default_core_map` shows what each button will do: CONTROLLERS > a pad >
ARCADE GAME BUTTONS runs it on a system mapping whose entries are their
own index, which gives the system button each game button follows. The menu only shows them: it does not write a
per-core file.

# ES to Main (`system_map_from_es`)

The conversion replays Main's "Define joystick buttons" of the menu
core[^main-menu] with the presses the ES configuration describes, so the
file is the one the user would get by answering Main's prompts with the
same buttons. ES numbers the device's inputs like SDL (buttons
`BTN_JOYSTICK..KEY_MAX` then `0..BTN_JOYSTICK`, axes in code order without
the digital hats, hats per pair)[^sdl]; `convert::Device` translates them
with the evdev backend's own `JoyConfig`, so they are the numbers ES
recorded. The ES names read are the lowercase names of
`GuiInputConfig`[^es-guiinputconfig].

| Main step | Taken from ES | Main's rule kept |
|---|---|---|
| DPAD test: Press RIGHT / DOWN | `right` (or the other direction of `left`), `down` | only an axis with a range above 2 (above 1 for DOWN) pressed to its maximum is recorded, as stick axis |
| Stick 1 / 2 test: Tilt RIGHT / DOWN | `leftanalogright` (or `leftanalogleft` reversed), `leftanalogdown`; same with `rightanalog*` | analog maximum, axis not yet recorded; skipping X skips Y; four axes at most |
| RIGHT ... START (12 buttons) | `right`, `left`, `down`, `up`, `a`, `b`, `x`, `y`, `leftshoulder`, `rightshoulder`, `select`, `start` | a code an earlier button has is refused; a direction Main never reports is impossible |
| Mouse moves / buttons | none | the existing file's entries 12-19, 30, 31 are kept |
| Menu (OSD) | `hotkeyenable` | see below |
| Menu: OK / Back | `a` / `b` (ES's accept / back) | no duplicate check |
| Stick 1: Tilt RIGHT / DOWN | the left stick | analog maximum; DOWN must differ from RIGHT |

ES has no OSD question. `OsdChoice` tells the menu what was chosen:

1. ES's hotkey on a button no other entry uses: the OSD button
   (`Hotkey`); when the existing file's OSD button is that same button,
   its combo is kept (`Kept`);
2. a hotkey shared with another button (RetroPie's usual Select): the
   combo hotkey + Start, or hotkey + Select when the hotkey is Start
   (`HotkeyCombo`);
3. no hotkey: the existing file's OSD (`Kept`), else the guide button
   `BTN_MODE` when the pad has one (Main's own default, `Guide`), else
   Select + Start (`SelectStart`), else none. Rule 3's fallback is
   `mister::osd::no_hotkey_osd`, also what gives a light gun's menu map
   its OSD combo ([Leaving a core with the pad](mister.md#leaving-a-core-with-the-pad)).

`Conversion::skipped` lists the configured ES inputs left out, with a
`SkipReason`: `NotOnDevice`, `KeyboardCode`, `Diagonal`, `NotJoystick`,
`AlreadyMapped`, `NeverFires`, `NoSlot` (triggers and thumb buttons have
no entry in Main's system mapping; a stick on buttons; a fifth stick
axis). The menu shows them so the user knows what Main will ignore.

A full ES configuration of an Xbox 360 pad gives exactly Main's
`def_mmap`, and the way back gives the same configuration.

# Main to ES (`es_inputs_from_system_map`)

Each entry is read the way Main uses it and turned into ES's numbering
(hat axes SDL treats as a hat become hat inputs, others axis inputs):
entries 0-11 give `up` ... `rightshoulder`, Main's left / right sticks
(`convert::sticks`) give `leftanalog*` / `rightanalog*`, entry 21 gives
`hotkeyenable`. They are assigned in the order of ES's screen with its
rule (an input already mapped to another name is refused, except for the
hotkey), so a d-pad on stick axes does not reappear as a stick.
`ReadBack::missing` lists the non-skippable ES inputs (`up`, `down`,
`left`, `right`, `a`) the mapping does not give; `apply_to` fills an
`InputConfig`. Entry 23 is not read when it differs from A / B, and the
mouse emulation has no ES equivalent.

# Keyboards

`kbd_<id>.map` is a 256-byte key remap (`remap[from] = to`, 0 =
unchanged) Main applies to every key below 256 of that keyboard
("Remap keyboard" in the OSD); `MapFiles` reads, writes and deletes it.
An ES keyboard configuration is not a remap (it only says which keys ES
uses), so it is not converted, and keyboards keep Main's fixed OSD keys
(F12...).

CONTROLLERS lists the keyboards of `/proc/bus/input/devices`
(`proc_keyboards`: the `kbd` handler, an event node, `EV_REP` and
`KEY_A` in the last word of the `KEY` bitmap, which holds the lowest
bits whether a word is 32 or 64 bits) and opens KEYBOARD REMAP for each:
the id is `DeviceIdentity::read` of its event node with
`controller_unique_mapping` (`get_kbdmap_name` uses
`get_unique_mapping(dev)`, the same id as the mappings). Main's "Remap
keyboard" records the first key pressed on a keyboard, then the key
released on any keyboard, and writes the whole table on Finish or
deletes the file on Clear[^main-input][^main-menu]; KEYBOARD REMAP picks
both keys from lists (named after SDL's scancode names) and writes the
table when the menu closes, or deletes the file when nothing is remapped.
`KbdRemap::is_empty` and `remapped` serve it. Keyboards used as a joystick (`keyboard_as_joystick`) are left
to Main's OSD.

# Advanced button maps

Main's OSD "Button/Key remap" (System or core menu, entry 3 of the
controller section) and its "Advanced" list make **advanced button
maps**[^main-advanced-menu]: chords of a pad's inputs that send keyboard
keys, buttons of the same pad or buttons of the core, with an optional
autofire. MiSTerStation edits them from BUTTON/KEY REMAP in a pad's menu
(see [the menus](mister-system-menus.md)), byte-compatible with what Main
reads and writes (`input_map/advanced.rs`).

## Layout

The file is the raw array Main keeps per device, `advancedButtonMap
advanced_map[32]`, written whole by `input_advanced_save`: **768 bytes,
32 entries of 24 bytes**, little-endian (ARM EABI: no
padding)[^main-advanced-h]:

| Offset | Field | Meaning |
|---|---|---|
| 0 | `uint32_t button_mask` | core buttons pressed: bit `n` is entry `n` of the per-core mapping (0-3 the d-pad right, left, down, up; 4.. the core's buttons in its `J` order) |
| 4 | `uint16_t output_codes[4]` | 0-ended: keyboard keys (codes up to 256) or codes of the same pad (Main turns them into core buttons through the per-core mapping) |
| 12 | `uint16_t input_codes[4]` | 0-ended: the pad's codes held together (a chord), in press order; codes up to 256 make a keyboard's map |
| 20 | `int32_t autofire_idx` | autofire rate, an index in Main's rates (0: off) |

Codes are Main's ([Codes](#codes): evdev `EV_KEY` codes, `KEY_EMU`
axis directions for hats and sticks). The list ends at the first entry
whose `input_codes[0]` is 0; the slots after it are zero.

## Names and loading

* `advanced_input_<id>[_m]_v1.map` while the menu core runs (Main's OSD
  over the menu), `<core>_advanced_input_<id>[_m]_v1.map` in a core,
  `<core>` being `user_io_get_core_name()`: the core's configuration
  string name or the MRA's `setname` override, what Main writes to
  `/tmp/CORENAME`; always in `config/inputs/`, no legacy
  location[^main-advanced].
* `input_advanced_load` runs at a device's first event after Main
  started (Main restarts for each core): it reads the file into a zeroed
  768-byte buffer; a missing **or empty** file instead converts the old
  joystick-to-keyboard map `<core>_input_<id>_jk.map` (`MENU_input_...`
  in the menu core; `load_map`: `config/inputs/`, then `config/`), one
  entry per mapped code (`input_codes[0] = code`, `output_codes[0] =
  key`)[^main-advanced-capture]. A core's file is the only one read in
  that core: the menu's map does not apply to cores.
* Saving writes the whole array (`FileSaveConfig`, the map emptied
  included: a zero file stops the jk conversion); "Clear" (holding Menu
  in the quick remap) deletes it (`input_advanced_clear`).

`MapFiles::load_advanced` / `save_advanced` / `delete_advanced` do the
same (atomic write, `inputs/` created); `AdvancedSource` tells whether the
map came from the file, the jk map or nothing.

## Editing rules

`AdvancedMap` reproduces Main's list operations:

* `save_entry` (`input_advanced_save_entry`, Main's "Done" and the end of
  each quick remap): an entry without input, or without output and core
  button, is deleted (a new one is dropped); a listed entry being edited
  is stored in place; a new entry with the same inputs as a listed one,
  in any order (`input_advanced_find_match`), replaces it; otherwise it
  takes the first free slot, and is dropped when the 32 are used (Main
  greys "New" out then).
* `delete` (`input_advanced_delete`): the next entries move up.
* The capture (`map_advanced_key`): codes in press order, a fifth
  replacing the fourth, taken when the first input is released; Escape
  clears. MiSTerStation's capture popup does the same with the pad's ES
  inputs turned into Main's codes (`convert::Device::main_code`) and,
  for the outputs, any keyboard's keys (SDL keycode to evdev code,
  `keycodes::keycode_from_linux` reversed over 1..255).
* Autofire names (`autofire_rate_names`): `autofire.cpp`'s
  `parse_autofire_cfg` on the INI's `autofire_rates` (default
  `10,15,30`): "disabled", then per comma-separated token the named
  patterns `GUNFRONTIER` / `GAREGGA`, `0b` patterns ("custom"), or rates
  `0 < hz <= 30` turned into a cycle of `ceil(60 / hz)` frames (2 to 64),
  named `"<60 / cycle>hz"` with one decimal; Main's defaults when no token
  is valid; an index past the rates shows "disabled"
  (`get_autofire_rate_hz`)[^main-autofire].

Main bugs fixed:

* `advanced_convert_jkmap` writes one entry per mapped code without a
  bound (past the 32 entries for a jk map with more codes) and reads a
  short jk file into an uninitialized buffer: the first 32 codes are kept
  and missing bytes are zero.
* `input_advanced_delete` moves the entries up without clearing the
  last slot: deleting from a full map left the last entry twice; the
  freed slot is cleared.

## Core names

A core's name exists only while it runs (its configuration string), and
it is not always its file name (the TurboGrafx-16 core is `TGFX16`).
BUTTON/KEY REMAP therefore offers MAIN MENU, the cores named in mapping
files of `config/inputs/` and `config/` (any device: names Main wrote,
`MapFiles::mapped_cores`, one name per core whatever its case since the
SD card's exFAT ignores it), and OTHER CORE (the name typed, at most 31
bytes, no `/`, not `MENU`). The core's button names are also only known
while it runs: CORE BUTTONS shows RIGHT, LEFT, DOWN, UP, then BUTTON 1 to
28 in the core's order (Main shows the names, or the number for unnamed
ones).

When Main picks a change up: a core's file at the next start of that
core (Main restarts for each core, which loads the map at the pad's
first event); the menu core's file when Main restarts (it was loaded at
the pad's first event in the menu).

# In the program

`src/core/input_manager/mister_map.rs` (`MainEnv`) joins this module to
the input manager, in MiSTer mode only. An open joystick's event node and
capabilities come from `EventSource::joystick_device`; with the SDL input
backend there are none, and nothing is converted. What names a device's
files (Main's root, `controller_unique_mapping`) is read once per
operation, in an `input_map::MainLookup`.

* **When a pad is configured in MiSTerStation** (the OK of
  `GuiInputConfig`): ES writes `es_input.cfg`, then the mapping is written
  behind the busy popup, on its background thread. A message gives the OSD
  button and the inputs that Main will ignore, or the error. Then the
  screen closes, in ES's order.
* **When a pad without a configuration is plugged in**, before ES asks for
  one: Main's mapping file is read, else the pad's entry in Main's
  `gamecontrollerdb` files. If it gives every input ES needs, it is applied
  and saved in `es_input.cfg`; else ES's screen opens as usual. Main's
  built-in default is never used: it would be a guess. This runs on the UI
  thread, because the configuration is needed at once.
* **CONTROLLER SETTINGS** shows each pad's mapping and can reset it (MAIN_MISTER
  MAPPINGS). The state is read behind the busy popup before the menu opens.

A pad that neither Main nor its database knows (arcade encoders, home-made
pads) is looked up again at each start, return from a game and plug: 5 to
15 ms with a warm cache, 20 to 60 ms cold on the DE10-Nano (estimated). The
answer is not remembered, because the user may have defined the pad in
Main's OSD during the game.

# Cost

| When | Reads | Writes |
|---|---|---|
| no save, no controller menu | 0 | 0 |
| a pad's configuration is saved | the device, `/proc/bus/input/devices` (2 KB), `device.bin`, one page of `/dev/mem`, `MiSTer.ini` (20 KB), one map (128 bytes) | one 128-byte file |
| CONTROLLER SETTINGS opens | the same, Main's files once for all the pads, and the `gamecontrollerdb` files for a pad without a file | only a confirmed reset deletes files |
| an unconfigured pad is added | the same | `es_input.cfg` when the mapping is used |
| BUTTON/KEY REMAP | `device.bin`, `/dev/mem`, `MiSTer.ini`, two folder listings, one 768-byte map | one 768-byte file, when the user saves |

Conversions allocate a few hundred bytes, and nothing is kept between
calls.

# Quirks and differences

Main quirks kept: a shorter `gamecontrollerdb` GUID matches as a prefix;
`+bN` reads button 0; names after a `-` are taken one position behind in
`map_joystick`; `menuesc` without `menuok` is lost; a short mapping file
leaves the remaining entries at 0.

Differences from Main:

* The special cases of wheels, paddles and spinners, touch guns and Joy-Con
  pairs are not reproduced: those devices are left to Main's OSD.
* Main's buffer overflows on names that are too long are not reproduced.
* The mouse emulation entries of an existing file are kept, where Main's
  own definition clears them: ES has no question for them, so they would be
  lost.
* The old location's file is removed after the new one is written, not
  before, so a failed write keeps the old mapping.

[^main-input]: Main_MiSTer input.cpp (devInput, load_map, save_map, get_unique_mapping, get_map_name, def_mmap, input_cb, mergedevs, device opening)
[^main-input-h]: Main_MiSTer input.h (SYS_BTN_*, SYS_AXIS*, KEY_EMU)
[^main-joymapping]: Main_MiSTer joymapping.cpp (read_buttons, map_joystick)
[^main-gcdb]: Main_MiSTer gamecontroller_db.cpp
[^main-file-io]: Main_MiSTer file_io.cpp (FileLoad, FileSave, FileLoadConfig, FileSaveConfig, make_fullpath)
[^main-menu]: Main_MiSTer menu.cpp (Define joystick buttons, joy_button_map, joy_ana_map)
[^main-str]: Main_MiSTer str_util.cpp (str_hash)
[^main-mra]: Main_MiSTer mra_loader.cpp (buttons names/default)
[^main-advanced]: Main_MiSTer input.cpp at fb7d444c (advancedButtonMap handling: input_advanced_load/save/clear/delete/save_entry/find_match, advanced_convert_jkmap, update_advanced_state)
[^main-advanced-h]: Main_MiSTer input.h at fb7d444c (advancedButtonMap, ADVANCED_MAP_MAX)
[^main-advanced-menu]: Main_MiSTer menu.cpp at fb7d444c (Button/Key remap: MENU_JOYKBDMAP, MENU_ADVANCED_MAP_*)
[^main-advanced-capture]: Main_MiSTer joymapping.cpp at fb7d444c (map_advanced_key, get_jkmap_name, load_map, finish_map_setting)
[^main-autofire]: Main_MiSTer autofire.cpp at fb7d444c (autofire rates and their names)
[^es-inputconfig]: EmulationStation InputConfig.cpp
[^es-guiinputconfig]: EmulationStation GuiInputConfig.cpp
[^sdl]: SDL 2.26.5 Linux joystick driver (button, axis and hat numbering)
