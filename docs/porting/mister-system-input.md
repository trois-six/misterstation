---
type: Porting Notes
title: "Porting notes: controller mappings shared with Main_MiSTer (src/app/mister/system/input_map)"
description: Main_MiSTer's controller mapping files (binary layout, names, device ids, how Main loads them and decides a pad is configured), how MiSTerStation converts ES input configurations to and from them so a pad configured in either place works in both, and the advanced button maps of Main's Button/Key remap it edits.
tags: [porting, mister, system, input, controllers, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-29T20:00:00Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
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

`src/app/mister/system/input_map/` is not an ES file. It implements the
owner's decision that controllers are configured in MiSTerStation, which
also writes Main_MiSTer's mapping files[^decisions], so the user never
defines a pad in Main's OSD; and the reverse, so a pad already defined in
Main's OSD works in MiSTerStation without going through ES's input
configuration screen.

Everything here is re-implemented from Main_MiSTer's observable behavior
and file formats (Main_MiSTer is GPL-3.0; no code was copied). It is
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
| `tests.rs` | characterization tests, fixtures in `tests/fixtures/mister-system/input/` |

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
the current Main, a pad therefore always has a system mapping: "configured"
only means "has a file" (the "You need to define this joystick in Menu
core first" message of the per-core define appears unreachable now). `effective_system_map`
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
  in a broken line, is dropped whole (Main keeps its first bytes, which
  match nothing either; the port panicked on the slice before the
  2026-11-09 review, L4). SDL names map to entries with **`a` / `b` and `x` / `y`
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
files the user made in Main's OSD override it; `MapFiles::device_files`
lists them and `delete_map` removes them (a "reset" with confirmation, as
the study proposed[^study]): CONTROLLERS > a pad > PER-CORE MAPPINGS
deletes one core's (`delete_map(core_map_name(core, id, modded))`, both
names and locations, as Main's `delete_map(get_map_name(dev, 0))`) or
every core's. For arcade games, the `.mra` gives the names, so
`default_core_map` shows what each button will do: CONTROLLERS > a pad >
ARCADE GAME BUTTONS runs it on a system mapping whose entries are their
own index, which gives the system button each game button follows. A
per-core file written from it is still for a later menu that would let
the user change the buttons.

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
   its OSD combo ([MiSTer notes](mister.md), "Leaving a core with the
   pad").

`Conversion::skipped` lists the configured ES inputs left out, with a
`SkipReason`: `NotOnDevice`, `KeyboardCode`, `Diagonal`, `NotJoystick`,
`AlreadyMapped`, `NeverFires`, `NoSlot` (triggers and thumb buttons have
no entry in Main's system mapping; a stick on buttons; a fifth stick
axis). The menu shows them so the user knows what Main will ignore.

The characterization test `an_xbox_es_config_gives_main_s_default_mapping`
checks that a full ES configuration of an Xbox 360 pad gives exactly
Main's `def_mmap`, and the round trip back.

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

Main bugs not copied (marked "Main bug" in the code):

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

# Hookup

* **Backend**: `EventSource::joystick_device(id) -> Option<(PathBuf,
  DeviceCaps)>` gives an open joystick's event node and the capabilities
  read when it appeared (evdev source and the desktop window's evdev
  joysticks; `None` with SDL, whose devices are not evdev-described).
* **Glue**: `src/core/input_manager/mister_map.rs` (`MainEnv`):
  `MainEnv::active()` is `Some` only when `mister::system::enabled()`
  (MiSTer mode); the identity is
  `DeviceIdentity::read(node, /proc/bus/input/devices)`. What names a
  device's files is read once per operation into an
  `input_map::MainLookup` (`MainEnv::lookup`): Main's root
  (`main_root_dir`, `device.bin`), its `MapFiles`, and
  `controller_unique_mapping` of the INI Main reads
  (`ini::main_config`: `MiSTer.ini`, or the alternative `read_altcfg`
  reports, parsed in the menu context). SYSTEM SETTINGS > CONTROLLERS
  (`controllers::MainFiles`) uses the same `MainLookup` and
  `ini::main_config`, and both resets the same `input_map::delete_files`.
* **Saving** (`GuiInputConfig`'s OK): after ES writes `es_input.cfg`,
  `mister_map::save_job` prepares the write on the GUI thread without
  I/O (MiSTer mode, the device's node and capabilities, a copy of the
  inputs the conversion reads: `convert::conversion_snapshot`), and the
  busy popup (`GuiLoading`, "PLEASE WAIT") runs `SaveJob::run` on its
  shared background thread: it loads the existing system mapping,
  converts with `system_map_from_es`, writes it with `MapFiles::save_map`.
  Then the screen's callback runs, the screen closes (ES's order), and a
  message box shows the OSD button (`Saved::osd_label`) and the skipped
  inputs grouped by `SkipReason` (ES's "no hotkey" marker, a keyboard key
  0, is not listed). An I/O error is shown instead. The callback running
  after the write, the controller menus reopened by it read the new
  file.
* **Unconfigured pad** (`InputManager` when a joystick without ES
  configuration is added, before `GuiDetectDevice` asks for one):
  `read_main_mapping` loads the system mapping **file** first, and
  without one, Batocera's automatic configuration (I4): the entry of
  Main's `gamecontrollerdb` files for the pad
  (`MainEnv::read_gamecontrollerdb`, which reads Main's two
  `linux/gamecontrollerdb*.txt` files in full); the built-in default is
  never used. When the `ReadBack` is complete (`is_complete()`) it is
  applied and saved in `es_input.cfg` (`writeDeviceConfig`, deferred to
  the end of `InputManager::init` for the pads present at startup);
  otherwise ES's screen as usual. It stays on the GUI thread (the
  configuration is needed at once); Main's root and INI are read once
  per pad. Cost: a pad whose mapping is complete is read once, then
  has its ES configuration. A pad without a complete mapping (no Main
  file, and a `gamecontrollerdb` entry missing or incomplete: arcade
  encoders, DIY pads) is read again at each `InputManager::init`
  (start-up, each return from a game or from Main's OSD, each hotplug):
  `device.bin`, a page of `/dev/mem`, `MiSTer.ini`,
  `/proc/bus/input/devices` and both `gamecontrollerdb` files, about
  5-15 ms with a warm page cache and 20-60 ms cold on the DE10-Nano
  (estimated, to measure). The answer is not kept for the session:
  Main_MiSTer writes the pad's mapping file when its buttons are defined
  in its OSD, during a game, and the return from that game must find it;
  a key on the files' dates would need the INI read to know their
  paths, most of the cost.
* **Tests**: `mister_map::set_test_env` replaces the live system with a
  fake tree (`Roots::under`) and a fixed identity; the input manager and
  `GuiInputConfig` tests run the whole flow on it. The jobs carry the
  environment they were prepared with, so they run on the background
  thread with the test's fake tree.
* Done in the controller menu (`gui_controllers_settings.rs`, MAIN_MISTER
  MAPPINGS): each pad's mapping source and files, read behind the busy
  popup before the menu opens (`mister_map::status_query`, then
  `StatusQuery::run`: Main's root and INI once for all the pads), and
  their reset after confirmation, behind the busy popup too.

# Cost

| State | Threads | fds | Reads | Writes |
|---|---|---|---|---|
| Feature off | not compiled | | | |
| No save, no controller menu | 0 | 0 | 0 | 0 |
| Saving a pad configuration | the busy popup's shared thread while it writes (none on the GUI thread) | 1 transient | the device's `ioctl`s, `/proc/bus/input/devices` (about 2 KB), `device.bin`, `/dev/mem` (one page), `MiSTer.ini` (about 20 KB), one map (128 B) | one 128-byte file + temporary, directory `fsync` |
| CONTROLLER SETTINGS opening (MiSTer mode, pads connected) | the busy popup's shared thread while it reads | 1 transient per pad | per pad: the `ioctl`s, `/proc/bus/input/devices`, two directory listings, the `gamecontrollerdb` files when no mapping file; `device.bin`, `/dev/mem` and `MiSTer.ini` once | only a confirmed reset deletes files (same thread) |
| Unconfigured pad added | 0 (GUI thread) | 1 transient | the device's `ioctl`s, `/proc/bus/input/devices`, `device.bin`, `/dev/mem` and `MiSTer.ini` once, up to two map files (128 B); only for a pad without ES configuration | `es_input.cfg` when the mapping is used |
| BUTTON/KEY REMAP | the busy popup's shared thread while it reads or writes | 1 transient | `device.bin`, `/dev/mem` and the INI once (autofire rates), two directory listings (core names), one 768-byte map (or the 2 KB jk map) | one 768-byte file + temporary, directory `fsync`, only when the user saves; or the file removed |
| Outside MiSTer mode (feature on) | 0 | 0 | one setting lookup per save or unconfigured pad | 0 |

Conversions allocate a few hundred bytes (SDL numbering of one device,
the skip list); nothing is kept between calls.

# Deviations and kept quirks

* Main quirks kept: a shorter `gamecontrollerdb` GUID matches as a
  prefix; `+bN` reads button 0; names after a `-` are taken one position
  behind in `map_joystick`; `menuesc` without `menuok` is lost; a short
  mapping file keeps the remaining entries at 0.
* Not reproduced: the special cases of wheels (`QUIRK_WHEEL` clears the
  stick entries), paddles / spinners, touch guns and Joy-Con pairs; Main's
  buffer overflows on over-long names; the `bcdDevice` version lookup
  (the caller passes the version).
* MiSTerStation choices (ES has no equivalent): the OSD button policy
  above; mouse emulation entries kept from the existing file (Main's
  define clears them); the legacy file removed after, not before, the
  write.

# To validate on the DE10-Nano

* Advanced maps: a remap made in Main's OSD (SNES: a pad button to a key,
  L+R to two keys, a button to two core buttons with autofire) compared
  byte for byte with the same remaps made in BUTTON/KEY REMAP; a remap
  made here used in the core after it starts (keys typed, core buttons
  pressed, autofire), shown and editable in Main's OSD "Advanced" list;
  a jk map converted and saved; CLEAR ALL then the core without remaps.

* Byte-for-byte: define a pad in Main's OSD, configure the same pad with
  the same buttons in MiSTerStation, compare the two `input_<id>_v3.map`
  (Xbox 360, DS4, 8BitDo SN30 Pro in X-input and D-input, a DragonRise
  generic pad, an analog-d-pad SNES clone).
* The ids: `idstr` and `unique_hash` against Main's log line
  `opened N(..): /dev/input/eventN (vvvv:pppp:hash)` for USB and Bluetooth
  pads, an Arduino-based adapter and a DS4; with
  `controller_unique_mapping=1`.
* That SDL's numbering in the evdev backend matches what Main's
  `gamecontrollerdb` numbering assumes on the real kernel (hats, triggers).
* A mapping written while Main runs is used after a core launch and after
  reconnecting the pad; Main's OSD opens with the chosen OSD button or
  combo.
* Read-back of a Main-defined pad: ES's screen is skipped and navigation
  works.
* The `gamecontrollerdb` files of the real MiSTer Linux release (path,
  size, read time).

[^study]: Native MiSTer Linux system integration
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^main-input]: Main_MiSTer input.cpp (devInput, load_map, save_map, get_unique_mapping, get_map_name, def_mmap, input_cb, mergedevs, device opening)
[^main-input-h]: Main_MiSTer input.h (SYS_BTN_*, SYS_AXIS*, KEY_EMU)
[^main-joymapping]: Main_MiSTer joymapping.cpp (read_buttons, map_joystick)
[^main-gcdb]: Main_MiSTer gamecontroller_db.cpp
[^main-file-io]: Main_MiSTer file_io.cpp (FileLoad, FileSave, FileLoadConfig, FileSaveConfig, make_fullpath)
[^main-menu]: Main_MiSTer menu.cpp (Define joystick buttons, joy_button_map, joy_ana_map)
[^main-str]: Main_MiSTer str_util.cpp (str_hash)
[^main-mra]: Main_MiSTer mra_loader.cpp (buttons names/default)
[^main-advanced]: Main_MiSTer input.cpp at fb7d444c (advancedButtonMap handling)
[^main-advanced-h]: Main_MiSTer input.h at fb7d444c (advancedButtonMap, ADVANCED_MAP_MAX)
[^main-advanced-menu]: Main_MiSTer menu.cpp at fb7d444c (Button/Key remap)
[^main-advanced-capture]: Main_MiSTer joymapping.cpp at fb7d444c (map_advanced_key, get_jkmap_name, load_map)
[^main-autofire]: Main_MiSTer autofire.cpp at fb7d444c (autofire rates and their names)
[^es-inputconfig]: EmulationStation InputConfig.cpp
[^es-guiinputconfig]: EmulationStation GuiInputConfig.cpp
[^sdl]: SDL 2.26.5 Linux joystick driver (button, axis and hat numbering)
