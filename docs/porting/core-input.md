---
type: Porting Notes
title: Core input (InputConfig, InputManager, CECInput)
description: How ES's InputConfig, InputManager and CECInput map to MiSTerStation's Rust modules, with the event-source design, preserved quirks and deliberate differences.
tags: [porting, es-core, input, joystick, keyboard, es_input.cfg, cec]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T19:00:00Z }
sources:
  - { id: es-inputconfig, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputConfig.cpp, title: InputConfig.cpp }
  - { id: es-inputconfig-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputConfig.h, title: InputConfig.h }
  - { id: es-inputmanager, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp, title: InputManager.cpp }
  - { id: es-inputmanager-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.h, title: InputManager.h }
  - { id: es-cecinput, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/CECInput.cpp, title: CECInput.cpp }
  - { id: es-cecinput-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/CECInput.h, title: CECInput.h }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: es-filedata, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.cpp, title: FileData.cpp }
  - { id: es-textedit, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/TextEditComponent.cpp, title: TextEditComponent.cpp }
  - { id: libcec-types, resource: https://github.com/Pulse-Eight/libcec/blob/master/include/cectypes.h, title: libCEC cectypes.h }
  - { id: pugixml-docs, resource: https://pugixml.org/docs/manual.html, title: pugixml manual }
  - { id: backend-native, resource: /porting/backend-native.md, title: Native backend porting notes }
  - { id: core-cec, resource: /porting/core-cec.md, title: CEC input porting notes }
  - { id: es-gui-input-config, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiInputConfig.cpp, title: GuiInputConfig.cpp }
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
  - { id: batocera-input-http, resource: /porting/batocera-input-http.md, title: "Batocera input helpers and HTTP porting notes" }
  - { id: batocera-inputmanager, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputManager.cpp, title: Batocera InputManager.cpp }
  - { id: batocera-inputconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputConfig.cpp, title: Batocera InputConfig.cpp }
  - { id: mister-system-input, resource: /porting/mister-system-input.md, title: "Porting notes: controller mappings shared with Main_MiSTer (src/app/mister/system/input_map)" }
  - { id: batocera-launch, resource: /porting/batocera-launch.md, title: "Batocera file data and launch: languages, game lists, local art, emulators and cores, launch placeholders, startup game" }
  - { id: batocera-input, resource: /porting/batocera-input.md, title: "Batocera input: configuration lookup, automatic pads, players, light guns, controller menu" }
  - { id: perf-baseline, resource: /research/performance-baseline.md, title: "Performance baseline (wave 6, phase A)" }
---

# Core input: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md).
Every function is ported in ES's order with ES's comments and log
messages; quirks are kept and marked `// ES quirk:` in the code.

## Files

| ES | Rust |
|---|---|
| `es-core/src/InputConfig.{h,cpp}`[^es-inputconfig][^es-inputconfig-h] | `src/core/input_config.rs` |
| `es-core/src/InputManager.{h,cpp}`[^es-inputmanager][^es-inputmanager-h] | `src/core/input_manager.rs`, tests in `src/core/input_manager/tests.rs` |
| `es-core/src/CECInput.{h,cpp}`[^es-cecinput][^es-cecinput-h] | `src/core/cec_input.rs` |

## InputConfig

| ES | Rust |
|---|---|
| `DEVICE_KEYBOARD`, `DEVICE_CEC`, `enum InputType` | same constants, `InputType::{Axis, Button, Hat, Key, CecButton, Count}` |
| `struct Input` (+ `getHatDir`, `getCECButtonName`, `string()`) | `Input` (`Copy`), `get_hat_dir`, `get_cec_button_name`, `string` |
| `inputTypeToString` / `stringToInputType` | `input_type_to_string` / `string_to_input_type` |
| `InputConfig*` | `&InputConfig`, owned as `Rc<InputConfig>` |
| `mNameMap` (`std::map`) | `RefCell<BTreeMap<String, Input>>`: same byte-wise name order |
| `mVendorId` / `mProductId` | `Cell<u16>` |
| `clear`, `mapInput`, `unmapInput`, `isConfigured` | same names, `&self` |
| `getInputByName(name, Input*)` → `bool` | `get_input_by_name(name)` → `Option<Input>` |
| `isMappedTo`, `isMappedLike`, `getMappedTo` | same names |
| `loadFromXML(pugi::xml_node&)` / `writeToXML(pugi::xml_node&)` | `load_from_xml(&Element)` / `write_to_xml(&mut Element)` (`core::utils::xml_writer`) |

Mutating methods take `&self`: GUIs keep `Rc<InputConfig>` clones
(`GuiInputConfig` edits its target config across events) while the input
manager owns the same configs. No `RefCell` borrow escapes a method.

Matching rules, as ES:[^es-inputconfig]

* Names are lower-cased (ASCII) when mapped and looked up.
* `isMappedTo`: the mapping must be configured, of the same type and id.
  A hat matches when the value is 0 (centered) or shares a direction bit;
  an axis when the value is 0 (released) or has the same sign; anything
  else always matches.
* `isMappedLike`: `left`, `right`, `up` and `down` also match
  `leftanalog<dir>` and `rightanalog<dir>`; `leftshoulder` and
  `rightshoulder` also match `pageup` and `pagedown`. The name itself is
  compared as is (not lower-cased).
* `getMappedTo`: same rules, plus the device must match; names come in
  map (byte) order.
* `loadFromXML` clears the map first, skips inputs of an unknown type
  (error log), warns on value 0, and reads `id` / `value` with pugixml's
  `as_int` (hex and saturation included). It does not read `vendorId` /
  `productId`.
* `writeToXML` writes `type`, `deviceName`, `vendorId` and `productId`
  (joysticks, only when both are non-zero), `deviceGUID`, then one
  `<input name type id value />` per configured mapping. The keyboard and
  CEC always get `deviceName="Keyboard"` / `"CEC"`.

`Input::string()` gives `Button 3`, `Axis 1+` / `Axis 1-` (0 counts as
`-`), `Hat 0 up` (priority up, down, left, right, else `neutral?`),
`Key <SDL_GetKeyName>` (`keycodes::get_key_name`), `CEC-Button <name>`.

## InputManager

### Singleton and re-entrancy

The state (`mJoysticks`, `mInputConfigs`, `mKeyboardInputConfig`,
`mCECInputConfig`, `mPrevAxisValues`, plus the SDL state below) is a
thread-local `RefCell` behind module functions. Each function borrows it
for bookkeeping only; `parse_event` clones the target `Rc<InputConfig>`
and releases the borrow before calling `window::input` /
`window::text_input`. GUIs may therefore call back into the module while
handling an input (`write_device_config`, `get_num_joysticks`,
`get_mod_state`, ...).

### Public API

| ES | Rust (`input_manager::`) |
|---|---|
| `init()` | `init(events: Box<dyn EventSource>)` |
| `deinit()` | `deinit() -> Option<Box<dyn EventSource>>` |
| `parseEvent(ev, window)` | `parse_event(&Event) -> bool` |
| `writeDeviceConfig(config)` | `write_device_config(&InputConfig)` |
| `doOnFinish()` | `do_on_finish()` |
| `getConfigPath()` / `getTemporaryConfigPath()` | `get_config_path()` / `get_temporary_config_path()` |
| `getNumJoysticks()` | `get_num_joysticks() -> i32` |
| `getAxisCountByDevice(id)` / `getButtonCountByDevice(id)` | `get_axis_count_by_device(i32)` / `get_button_count_by_device(i32)` |
| `getNumConfiguredDevices()` | `get_num_configured_devices() -> i32` |
| `getDeviceGUIDString(id)` | `get_device_guid_string(i32) -> String` |
| `getInputConfigByDevice(id)` | `get_input_config_by_device(i32) -> Option<Rc<InputConfig>>` |
| `loadDefaultKBConfig()` (private, never called) | `load_default_kb_config()` (public so it is not dead code) |
| `DEADZONE` | `DEADZONE` (23000) |
| `SDL_PollEvent` / `SDL_WaitEventTimeout` (main loop)[^es-main] | `poll_event()` / `wait_event_timeout(timeout_ms)` |
| `SDL_PushEvent` | `push_event(Event)` |
| `SDL_GetModState` (`Window::input`) | `get_mod_state() -> u16` |
| `SDL_StartTextInput` / `SDL_StopTextInput` (`TextEditComponent`)[^es-textedit] / `SDL_IsTextInputActive` | `start_text_input()` / `stop_text_input()` / `is_text_input_active()` |

### Event source lifecycle

ES initializes and quits SDL's joystick subsystem itself. Here the
platform layer creates the `EventSource` (`backend::create`) and hands it
to `init`:

* `init(events)`: deinit first if initialized (the old source is shut down
  and dropped), take the source, open every joystick it reports, create
  and load the keyboard config, `cec_input::init()`, create and load the
  CEC config.
* `deinit()`: close every joystick, drop the configs, `cec_input::deinit()`,
  call `EventSource::shutdown()` (`SDL_JoystickEventState(SDL_DISABLE)` +
  `SDL_QuitSubSystem(SDL_INIT_JOYSTICK)`) and return the source.
* Game launch (`FileData::launchGame`[^es-filedata]): `deinit()`, drop the
  returned source, run the game, create a new platform source, `init(it)`.
* Main loop: `poll_event` / `wait_event_timeout` pass through to the
  source after returning any pushed event; each event goes to
  `parse_event`, and `Event::Quit` stops the loop as in ES.

The `BackgroundJoystickInput` and HIDAPI hints are the platform layer's
job (see the open follow-ups).

### parseEvent

| Event | Behavior[^es-inputmanager] | Returns |
|---|---|---|
| `JoyAxisMotion` | input only when `\|value\| > 23000` changes compared to the previous value of that axis; normalized to -1 / 0 / 1 | whether an input was sent |
| `JoyButtonDown` / `Up` | button input, value 1 / 0 | `true` |
| `JoyHatMotion` | hat input with the SDL hat bits, every change | `true` |
| `KeyDown` | backspace types `"\b"` when text input is active (also on repeats); repeats stop there; F4 pushes `Quit`; otherwise key input, value 1 | `true` for an input, `false` for repeat / F4 |
| `KeyUp` | key input, value 0 | `true` |
| `TextInput` | `window::text_input` | `false` |
| `JoyDeviceAdded` | open by device index, new config, load it, zeroed axis values; nothing when that device is open already (see ES bugs fixed) | `true` |
| `JoyDeviceRemoved` | drop axis values and config, close by instance id | `false` |
| `Quit` | nothing | `false` |

### es_input.cfg

* `loadInputConfig`: find the `inputConfig` whose `deviceGUID` matches,
  else the first whose `deviceName` matches.
* `writeDeviceConfig`: load the file; if it holds
  `<inputAction type="onfinish">`, write the config alone into
  `es_temporaryinput.cfg`. Otherwise remove the entry with the same GUID,
  then the one with the same name, and append the config at the end of
  `<inputList>` (creating it when missing). Save with pugixml's format,
  fire `config-changed` and `controls-changed`, run `doOnFinish`, reload
  the config from `es_input.cfg`. ES quirk: when the file fails to parse,
  the error is logged and the part pugixml parsed before the error is
  kept and saved with the new config[^pugixml-docs]; the pugixml port
  (`core::utils::pugixml`) keeps the same partial tree.
* `doOnFinish`: run each `<command>` of the `onfinish` action through
  `platform::run_system_command` (`system()`), with the same stdout
  banners and log lines as ES; a non-zero status only warns.

## CECInput

`cec_input` ports both of ES's builds:[^es-cecinput] by default (and on
MiSTer) the one without `HAVE_LIBCEC`, where `init` / `deinit` only
create and drop the empty singleton and no CEC event is produced (the
alert and opcode names, which only libCEC's callbacks ask for, are
compiled with `cec` only); with
the `cec` feature the libCEC one, which opens the first CEC adapter and
pushes `Event::CecButtonDown` / `Event::CecButtonUp` from libCEC's key
press callback. The libCEC FFI, the build, the callbacks and the tests
are described in [the CEC notes](/porting/core-cec.md)[^core-cec].

`get_key_code_string` carries libCEC's full `cec_user_control_code`
table (`Select` = 0x00 ... `AN-Channels-List` = 0x96)[^libcec-types] in
every build, verified against libCEC 8.1.7's `cectypes.h`: an
`es_input.cfg` written by a libCEC-enabled ES on a Raspberry Pi may hold
`cec-button` entries, and `Input::string()` must name them like ES does
(ES without libCEC would call them all `Unknown`).

`parse_event` turns the two CEC events into `Input(DEVICE_CEC,
TYPE_CEC_BUTTON, code, pressed)` for the CEC config in every build, like
ES's unconditional `SDL_USER_CECBUTTONDOWN` / `UP` test; libCEC's
threads push them with `push_event_from_any_thread`.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `writeDeviceConfig` (`InputManager.cpp:344-360`[^es-inputmanager]) | an `es_input.cfg` that does not parse (a stray `&`, a truncated tail) is still merged and saved: every `<inputConfig>` after the error is lost, without a word, when a pad is configured | the file is copied to `es_input.cfg.bak` first (logged); the save itself is as in ES. A failed save is logged too (ES is silent) |
| `loadInputConfig` (`InputManager.cpp:313-317`[^es-inputmanager]) | SDL 2.26 stores a CRC16 of the device name in GUID bytes 2-3 and renamed many pads: an `es_input.cfg` written with an older SDL matches neither the GUID nor the name, so a configured pad shows as unconfigured (Batocera study, A8[^batocera]) | a third, last-resort lookup compares the GUIDs with hex characters 4-7 ignored on both sides (`guid_eq_ignoring_crc`) |
| `filterTrigger` (`GuiInputConfig.cpp:352-355`[^es-gui-input-config]) | the BigBen GUID (written without CRC) never matches with SDL 2.26 or later, the Anbernic one (with a CRC) only with them | the same CRC-less comparison |
| `GuiInputConfig::mSkipAxis` | left uninitialized (undefined behavior) | starts `false` |
| unknown device ids | `std::map::operator[]` inserts null entries; null configs reach GUIs; unknown joysticks crash | `-1` counts (`SDL_JoystickNumAxes(NULL)`), `None` config, events of unknown joysticks or axes are ignored |
| `SDL_JoystickOpen` failure | `assert(joy)`: a release build dereferences null | the add is skipped |
| `parseEvent`, `SDL_JOYDEVICEADDED` (`InputManager.cpp`[^es-inputmanager]) | every joystick present at startup also sends a "device added" event (SDL queues one per joystick it finds when the subsystem starts, see [the native backend notes](/porting/backend-native.md)[^backend-native]), and ES opens it a second time: `SDL_JoystickOpen` takes a second reference that removal never releases (`removeJoystickByJoystickID` closes once), so an unplugged startup pad stays open until the next game launch (with the native backend, its joystick record and a `poll` slot), and the second open replaces the configuration with a fresh one and zeroes the previous axis values (a held axis is reported again) | `EventSource::joystick_instance_id` (`SDL_JoystickGetDeviceInstanceID`) tells whether that device is open already; then the event changes nothing (no reopen, no configuration lookup, no players recomputation, no gun scan) and still returns `true` like ES |
| `addJoystickByDeviceIndex` (`SDL_JoystickOpen` with joystick events on) | the state a joystick is in when it is opened becomes input: SDL reports its held buttons and off-center axes as presses at the first update, so a button held during start-up, or a GPIO input wired to nothing that always reads "pressed" (seen on a Batocera cabinet's `GPIO Controller` pads: START held opened the main menu at every start, other buttons moved the carousel), acts once; Batocera does not react to them | the SDL backend opens the joystick and reads its state with joystick events off (`SDL_JoystickEventState`, `SDL_JoystickUpdate`), and the evdev backend (MiSTer, fbdev) reads it into a discarded queue (`Joystick::absorb_state_at_open`; it reported it as input until the 2026-11-09 review, H6): that state is the rest state, only later changes are input |
| `parseEvent`, `SDL_JOYAXISMOTION` (`InputManager.cpp:219-237`[^es-inputmanager]) | an axis going from beyond +23000 straight to beyond -23000 (or the reverse) between two events never crosses the dead zone boundary, so no input is reported: the new direction is lost and the old one stays pressed for the GUIs (Batocera has the same test, on the value minus the resting value[^batocera-inputmanager]) | the release of the old direction (value 0) then the press of the new one are reported, in that order, as if the axis had gone through the dead zone; the test is on the value minus the resting value, as before, with no allocation |

## Quirks preserved

* `isMappedTo` ignores the device; only `getMappedTo` compares it.
* Releasing F4 is a keyboard input (only the press is turned into quit).
* A backspace repeat types `"\b"` even though repeats are no input.
* `getButtonCountByDevice(DEVICE_CEC)` is always 0, even with libCEC:
  ES tests `HAVE_CECLIB`, which is never defined (nothing calls it).
* `loadFromXML` does not read `vendorId` / `productId`.
* `loadDefaultKBConfig` exists but nothing calls it.

## Deliberate differences

| Area | ES | Here | Why |
|---|---|---|---|
| Pushed events | `SDL_PushEvent` appends to SDL's queue | pushed events are returned before the source's queued events | The source has no push; the main loop drains the queue in the same iteration either way |
| `platform::quit_es` | pushes `SDL_QUIT` | still recorded in `platform` (main loop polls `take_pushed_quit_event`) | Not routed through `poll_event`, to keep that flag's consumers unchanged |
| Text input state | SDL's video subsystem | tracked here, starts enabled, survives `deinit` / `init`; a new source is told when it is off | `EventSource` has no getter |
| Axis previous value | stored after `Window::input` | stored before dispatch | Same result; avoids writing into state a GUI may have re-initialized (game launch) |
| CEC events | `SDL_USER_CECBUTTONDOWN` / `UP` registered user events, pushed from libCEC's threads | fixed `Event::CecButtonDown` / `CecButtonUp`, queued by `push_event_from_any_thread` (a mutex-protected queue polled after this thread's pushed events); `wait_event_timeout` waits in 10 ms slices while libCEC is open | Thread-local input state, no wake-up in `EventSource`; see [the CEC notes](/porting/core-cec.md)[^core-cec] |

## Batocera additions

The long-press helper (`src/core/multi_state_input.rs`) and the
on-screen keyboard that replaces the text entry popup are described in
[their own notes](/porting/batocera-input-http.md)[^batocera-input-http].
Batocera's input names, the configuration lookup and system file, pads
configured from GameController mappings, controller toasts, players and
`FirstJoystickOnly`, trigger resting values, wheels, light guns and the
CONTROLLER SETTINGS menu are in
[the Batocera input notes](/porting/batocera-input.md)[^batocera-input];
they change `loadInputConfig` (lookup order), `parseEvent` (axis offsets,
toasts, gun rescans) and the player path (the USB / Bluetooth parent).

* **Confirm and cancel buttons** (I1): `input_config::button_ok()` /
  `button_back()` are Batocera's `BUTTON_OK` / `BUTTON_BACK`: `"a"` /
  `"b"` (ES), on a Batocera installation `"b"` / `"a"` (Batocera's
  convention, owner's decision), swapped when the `InvertButtons`
  setting is on (default off)[^batocera-inputconfig]. Batocera recomputes
  them when the setting changes (`AssignActionButtons`); here each call
  reads the setting (one map lookup and an atomic load), only for inputs
  that may concern the caller. Every screen uses them, as Batocera's,
  for its input checks and help prompts (ES's literal `"a"` / `"b"`
  replaced), so `InvertButtons` swaps ES's own screens too; the default
  keyboard configuration maps Return and Escape to them. See the
  [installation notes](/porting/batocera-installation.md).
* **Device index and path**: `InputManager` keeps, per open joystick, the
  SDL device index and the device path (`EventSource::joystick_path`,
  `SDL_JoystickPathForIndex`; else Batocera's `<index on 4 digits>@<guid>`)
  [^batocera-inputmanager]. `configured_joysticks()` lists the configured
  joysticks (index, GUID, name, path, buttons, hats, axes, config), and
  `init` registers it as `file_data::controllers`' provider for
  `%CONTROLLERSCONFIG%` ([launch notes](/porting/batocera-launch.md)[^batocera-launch]).
  Cost: one small string per joystick; the list is built only when a
  launch command asks for it.
* **Pads defined in Main_MiSTer** (feature `mister-system`, MiSTer with
  the system menus on): when a joystick without ES configuration is
  added, `input_manager::mister_map::read_main_mapping` reads Main's
  mapping file of the device (`EventSource::joystick_device`: event node
  and capabilities, evdev only) and, when it is a file (not a
  `gamecontrollerdb` entry nor Main's default) giving every input ES
  requires, uses it and saves it to `es_input.cfg` with
  `writeDeviceConfig` (after `init` for the joysticks present at
  startup). Otherwise the pad stays unconfigured, as in ES. Outside MiSTer
  mode: one setting lookup per unconfigured pad. Details in
  [the MiSTer input notes](/porting/mister-system-input.md)[^mister-system-input].
* **`GuiInputConfig` in MiSTer mode**: OK also writes Main's system
  mapping of the joystick (`mister_map::save_main_mapping`) and, once the
  screen is closed, a message box gives the OSD button and the ignored
  inputs grouped by reason. Keyboards and CEC are not converted.

## Performance (wave 6)

Measured with the wave 6 harness ([performance baseline](/research/performance-baseline.md)[^perf-baseline],
group H); the lookups give the same configurations in the same order.

* **`es_input.cfg` parsed once** (`input_manager::input_files`).
  Batocera's lookup (`loadInputConfig`: user file exactly, system file
  exactly, user file approximately, system file approximately) parsed the
  file again for each try: three parses at start-up on the fixture home
  (keyboard, then CEC exactly and approximately), up to four more per pad
  (twice for the pads present at start-up, which also send "device
  added"), and again at every hotplug. Each file is now parsed once and
  its `<inputConfig>` entries (the children of the first `<inputList>`,
  in file order, what `doc.child("inputList").children("inputConfig")`
  gave) kept in a thread-local list; they are copied straight out of the
  parsed pugixml document (`Element::from_dom`), without first copying
  the whole file into an owned `Document`. `tryLoadInputConfig` searches them
  with the unchanged matching code (`find_input_config`); a parse error
  is kept as its description and logged at each lookup, as before.
  * Freshness: one `stat` per lookup (device, inode, size, modification
    and change times) replaces the open, `statx`, read and close of each
    parse, so a file edited by another program is read again at the next
    lookup, as ES did; the kept files are also forgotten when
    MiSTerStation writes the configuration (`writeDeviceConfig`) and
    after the `onfinish` commands. Only an edit by another program within
    the file system's timestamp granularity that keeps the exact size
    would go unseen (exFAT: 10 ms).
  * Bounds: two files at most (the user's and the system-wide one), and
    only files up to 256 KB are kept (a larger one is parsed for each
    lookup, as before). A typical file (keyboard and a few pads, 3-6 KB)
    keeps 10-25 KB of heap (elements and attribute strings; whitespace
    text is not kept by the parser) for the session: RAM for the 4-8
    parses saved per start-up and per game return, and every hotplug.
  * Measured (`startup`, fixture home): `es_input.cfg` opens 3 -> 1,
    reads 3 -> 1 (2,373 -> 791 bytes), `statx` 5 -> 6 (the freshness
    checks); `input_manager::init` 668 k -> 476 k instructions (callgrind).
    DE10-Nano: about 0.3 ms at start-up and after each game on the
    fixture (one 0.8 KB file); with a real file of a few pads (5 KB) and
    two pads present, 6-8 parses fewer, 2-5 ms; 1-2 ms per hotplug
    (estimates at 600 M instructions/s).
* **No allocation per axis event**: Batocera's resting values of the
  axes (`mJoysticksInitialValues`, keyed `<axis>@<GUID>`) are kept per
  GUID as a list indexed by axis, so `parseEvent` looks an axis up
  without formatting the key (one `String` allocation per axis motion
  before: hundreds per second while a stick or trigger moves). The values
  are the same: a GUID's axes are always added from 0, so the axes not
  seen yet are those past the end of its list.
* **The duplicate "device added" event of a startup pad** does nothing
  (see ES bugs fixed): before, it opened the pad again, looked its
  configuration up again, recomputed the players and ran
  `gun_manager::rescan` (a listing of `/sys/class/input` and one udev
  database read per event node) right after `gun_manager::init` had
  scanned. Saved per pad present at start-up and after each game: one
  open, one configuration lookup, one players computation, one gun scan
  (about 0.2-1 ms on the DE10-Nano, estimated).
* **Typed text without allocation**: `Event::TextInput` carries an
  `InputText` (31 bytes of UTF-8 inline, SDL's
  `SDL_TEXTINPUTEVENT_TEXT_SIZE`); the evdev and desktop sources
  allocated a `String` per typed character (SDL's own source still gets
  one from the `sdl2` crate).
* **Players for the controller activity bar**: `copy_last_known_players`
  copies the players' joysticks into the caller's array (no `Vec`
  clone), and `players_generation` changes whenever they change, so the
  bar follows them with one thread-local read per frame instead of a
  copied list once a second ([overlay notes](/porting/batocera-overlays.md)).
* Left as it is: `window_input` reads the `FirstJoystickOnly` setting
  per joystick input (group D's settings lookup).

## Verification

* `cargo test`: `input_config` (string forms, type strings, name case,
  `isMappedTo` / `isMappedLike` / `getMappedTo` rules, XML load and write),
  `cec_input` (singleton, name tables; more with `--features cec`, see
  [the CEC notes](/porting/core-cec.md)[^core-cec]), and `input_manager` through a
  fake `EventSource` and a recording GUI on the window stack: init and
  device queries, GUID-then-name lookup, axis dead-zone transitions, hats,
  buttons, keys and repeats, backspace and text input state, F4 quit,
  device add / remove including the startup pad's duplicate "device
  added" event (opened once, no gun scan), the default
  keyboard config written byte for byte, merging into an ES-written
  `es_input.cfg` (keyboard + Xbox 360 pad) byte for byte, and `onfinish`
  commands run through the shell, and CEC events pushed from another
  thread turned into `CEC-Button` inputs; the players' controllers
  (index, path fallback, configured only, removal), Main_MiSTer's
  mappings read at startup and on hotplug, ignored when missing,
  incomplete or outside MiSTer mode, and written for a configured pad
  (fake `/media/fat` tree, `mister_map::set_test_env`); `InvertButtons`
  for the confirm / cancel helpers.
* `cargo clippy --all-targets -- -D warnings`, `cargo build
  --no-default-features`, and the armv7 musl release build pass.

[^es-inputconfig]: InputConfig.cpp
[^es-inputconfig-h]: InputConfig.h
[^es-inputmanager]: InputManager.cpp
[^es-inputmanager-h]: InputManager.h
[^es-cecinput]: CECInput.cpp
[^es-cecinput-h]: CECInput.h
[^es-main]: main.cpp
[^es-filedata]: FileData.cpp
[^es-textedit]: TextEditComponent.cpp
[^libcec-types]: libCEC cectypes.h
[^pugixml-docs]: pugixml manual
[^backend-native]: Native backend porting notes
[^core-cec]: CEC input porting notes
[^es-gui-input-config]: GuiInputConfig.cpp
[^batocera]: What MiSTerStation could take from Batocera's EmulationStation fork
[^batocera-input-http]: Batocera input helpers and HTTP porting notes
[^batocera-inputmanager]: Batocera InputManager.cpp
[^batocera-inputconfig]: Batocera InputConfig.cpp
[^mister-system-input]: Porting notes: controller mappings shared with Main_MiSTer (src/app/mister/system/input_map)
[^batocera-launch]: Batocera file data and launch: languages, game lists, local art, emulators and cores, launch placeholders, startup game
[^batocera-input]: Batocera input: configuration lookup, automatic pads, players, light guns, controller menu
[^perf-baseline]: Performance baseline (wave 6, phase A)
