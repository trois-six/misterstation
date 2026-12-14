---
type: Porting Notes
title: "Native platform backend: fbdev, evdev and SDL2 compatibility"
description: How the framebuffer, evdev and desktop-window backends replace SDL2 while producing SDL 2.26.5's keycodes, joystick numbering and GUIDs so es_input.cfg files keep working.
tags: [backend, sdl2, evdev, fbdev, input, joystick, keyboard, mister, de10-nano]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-14T18:00:00Z }
sources:
  - id: es-inputmanager
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp
    title: EmulationStation InputManager.cpp
  - id: es-inputconfig
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputConfig.h
    title: EmulationStation InputConfig.h
  - id: es-renderer
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp
    title: EmulationStation Renderer.cpp
  - id: es-renderer-gl21
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GL21.cpp
    title: EmulationStation Renderer_GL21.cpp
  - id: es-main
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp
    title: EmulationStation main.cpp
  - id: es-image-component
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageComponent.cpp
    title: EmulationStation ImageComponent.cpp
  - id: sdl-sysjoystick
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/joystick/linux/SDL_sysjoystick.c
    title: SDL 2.26.5 Linux joystick driver
  - id: sdl-sysjoystick-h
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/joystick/linux/SDL_sysjoystick_c.h
    title: SDL 2.26.5 struct joystick_hwdata
  - id: sdl-sysjoystick-230
    resource: https://github.com/libsdl-org/SDL/blob/release-2.30.0/src/joystick/linux/SDL_sysjoystick.c
    title: SDL 2.30.0 Linux joystick driver
  - id: sdl-joystick
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/joystick/SDL_joystick.c
    title: SDL 2.26.5 SDL_joystick.c
  - id: sdl-controller-type
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/joystick/controller_type.c
    title: SDL 2.26.5 controller_type.c
  - id: sdl-gamecontroller
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/joystick/SDL_gamecontroller.c
    title: SDL 2.26.5 SDL_gamecontroller.c
  - id: sdl-crc16
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/stdlib/SDL_crc16.c
    title: SDL 2.26.5 SDL_crc16.c
  - id: sdl-guid
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/SDL_guid.c
    title: SDL 2.26.5 SDL_guid.c
  - id: sdl-evdev
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/core/linux/SDL_evdev.c
    title: SDL 2.26.5 SDL_evdev.c
  - id: sdl-evdev-caps
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/core/linux/SDL_evdev_capabilities.c
    title: SDL 2.26.5 SDL_evdev_capabilities.c
  - id: sdl-evdev-kbd
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/core/linux/SDL_evdev_kbd.c
    title: SDL 2.26.5 SDL_evdev_kbd.c
  - id: sdl-keyboard
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/events/SDL_keyboard.c
    title: SDL 2.26.5 SDL_keyboard.c
  - id: sdl-scancodes-linux
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/src/events/scancodes_linux.h
    title: SDL 2.26.5 scancodes_linux.h
  - id: sdl-keycode-h
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/include/SDL_keycode.h
    title: SDL 2.26.5 SDL_keycode.h
  - id: sdl-scancode-h
    resource: https://github.com/libsdl-org/SDL/blob/release-2.26.5/include/SDL_scancode.h
    title: SDL 2.26.5 SDL_scancode.h
  - id: main-video
    resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/video.cpp
    title: Main_MiSTer video.cpp
  - id: main-input
    resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp
    title: Main_MiSTer input.cpp
  - id: debian-sdl
    resource: https://packages.debian.org/bookworm/libsdl2-2.0-0
    title: Debian Bookworm libsdl2-2.0-0 package (2.26.5)
  - id: mister-fb
    resource: https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c
    title: MiSTer_fb.c, the MiSTer framebuffer driver
  - id: linux-modedb
    resource: https://github.com/torvalds/linux/blob/master/drivers/video/fbdev/core/modedb.c
    title: Linux fbdev modedb.c (fb_var_to_videomode)
  - id: es-reference
    resource: /es-reference.md
    title: Reference comparison (theme sweep, MiSTer pass)
  - id: es-ilist
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/IList.h
    title: EmulationStation IList.h
  - id: es-detailed-view
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/DetailedGameListView.cpp
    title: EmulationStation DetailedGameListView.cpp
---

# Native platform backend

ES gets its window, keyboard and joysticks from SDL2. The DE10-Nano has no
SDL, so `src/core/backend/` provides the same services natively, and the
events it produces use **SDL 2.26.5's numbering**: the version RetroPie
gets from Debian Bookworm.[^debian-sdl] Every keycode, button, axis, hat
index and GUID stored in an `es_input.cfg` written by real ES keeps its
meaning.

## Files

| File | Role |
|---|---|
| `src/core/backend/keycodes.rs` | `SDLK_*` and `SDL_SCANCODE_*` values, the default (US) keymap, `SDL_GetKeyName`, the evdev `KEY_*` to scancode table, the keyboard and modifier state of `SDL_SendKeyboardKey`, US-layout text for `SDL_TEXTINPUT` |
| `src/core/backend/evdev.rs` | `EvdevEventSource`: keyboards and joysticks read from `/dev/input/event*`, hotplug, SDL event queue |
| `src/core/backend/evdev_kbd.rs` | The text of `SDL_TEXTINPUT` from the console's keymap: SDL's `SDL_EVDEV_kbd_keycode` (`SDL_evdev_kbd.c`) |
| `src/core/backend/evdev_kbd/tests.rs` | Characterization tests on a fake French console keymap |
| `src/core/backend/console_kbd.rs` | The console keyboard's mode saved, muted (`K_OFF`) and given back, and SDL's emergency cleanup on fatal signals (`SDL_evdev_kbd.c`); MiSTer's marker for the next start after a kill |
| `src/core/backend/console_kbd/tests.rs` | The mute's order, record, marker and recovery against a fake tty |
| `src/core/backend/evdev/sdl_tables.rs` | SDL's `arrControllers` table (`GuessControllerName` / `GuessControllerType`) and the `SDL_ShouldIgnoreJoystick` block lists, generated from SDL 2.26.5 |
| `src/core/backend/evdev/tests.rs` | Characterization tests for the evdev source |
| `src/core/backend/fbdev.rs` | `/dev/fb0` display: `Blitter` (pixel conversion, dirty rectangle, ES placement and rotation), console graphics mode, platform creation |
| `src/core/backend/desktop_window.rs` | Development window (feature `desktop`, `minifb`) |

The tables in `keycodes.rs` and `sdl_tables.rs` are generated from the SDL
sources and must not be edited by hand. Each value is SDL's own.

The backends hold no `unsafe` code: the kernel interfaces go through
`core::sys` (see "Unsafe policy" in [architecture](../ARCHITECTURE.md)).
`core::sys::input` has the one `struct input_event` and a function per
`EVIOCG*` request, `core::sys::kd` the console requests (`KDGKB*`,
`TIOCLINUX`, `KDGETMODE` / `KDSETMODE`), `core::sys::inotify` the
`/dev/input` watch, `core::sys::poll` the wait on every descriptor, and
devices are opened with std (close-on-exec). The framebuffer's mode
requests and `FBIO_WAITFORVSYNC` are in `core::sys::fb` (with
`fb_fix_screeninfo`'s padding spelled out: 68 bytes on ARMv7, 80 on
64-bit targets), its memory is a `core::sys::mmap::DeviceMap` whose
visible area is a checked sub-slice, and the row conversions view the
rows as `u16` / `u32` through `bytemuck::pod_align_to_mut`. The requests,
their order and the error handling are the same as before.

## API mapping

| SDL / ES | Rust |
|---|---|
| `SDL_PollEvent` / `SDL_WaitEventTimeout` | `EventSource::poll_event` / `wait_event_timeout` (`poll(2)` on all device descriptors and the inotify descriptor) |
| `SDL_NumJoysticks`, `SDL_JoystickOpen`, `SDL_JoystickClose` | `num_joysticks`, `open_joystick(device_index)`, `close_joystick(instance_id)` |
| `SDL_JoystickGetDeviceInstanceID` | `joystick_instance_id(device_index)` |
| `SDL_JoystickName`, `SDL_JoystickGetGUIDString`, `SDL_JoystickNum*`, `SDL_JoystickGetVendor/Product` | fields of `JoystickInfo` |
| `SDL_JoystickGetAxis` | `joystick_axis` |
| `SDL_GetModState` | `mod_state` (full `KMOD_*` set in `keycodes::kmod`) |
| `SDL_StartTextInput` / `SDL_StopTextInput` | `set_text_input` |
| `SDL_TextInputEvent::text` (32 bytes with the NUL) | `InputText` (31 bytes of UTF-8 inline: no allocation per typed character) |
| `SDL_GetKeyName` | `keycodes::get_key_name` |
| `SDL_CreateJoystickName`, `SDL_CreateJoystickGUID`, `SDL_crc16`, `SDL_GUIDToString` | `evdev::create_joystick_name`, `create_joystick_guid`, `crc16`, `guid_to_string` |
| `SDL_EVDEV_GuessDeviceClass` | `evdev::guess_device_class` |
| `ConfigJoystick`, `AxisCorrect`, `HandleHat`, `PollAllValues` | `JoyConfig::new`, `AxisCorrect::apply`, `Joystick::handle_event` / `poll_all_values` |
| `Renderer::createWindow` geometry | `fbdev::geometry_for` |

## Keyboard

What SDL 2.26.5 does on the console (KMSDRM), where RetroPie's ES runs:

- **Translation.** An evdev `KEY_*` code goes through
  `linux_scancode_table`[^sdl-scancodes-linux] to a scancode, then through
  SDL's default keymap[^sdl-keyboard] to a keycode. There is no layout:
  `KEY_Q` is always `SDLK_q`. `KEY_102ND` has a scancode but no keycode,
  so SDL reports keycode 0, and this port does the same. `BTN_*` codes and
  other codes outside the table produce no key events.
- **Key state.** `KeyboardState::send_key` is a port of
  `SDL_SendKeyboardKeyInternal`.[^sdl-keyboard] A press of a key that is
  already down is a repeat; this covers evdev value 2 (autorepeat), as
  SDL_evdev sends values 1 and 2 as presses.[^sdl-evdev] A release of a
  key that is not down is dropped. Modifier bits are set and cleared per
  key. Caps Lock, Num Lock and Scroll Lock toggle on key down. The state
  is shared by all keyboards, like SDL's global keyboard.
- **Devices.** SDL's evdev layer reads devices whose class has KEYBOARD
  and not JOYSTICK.[^sdl-evdev] Devices are never grabbed.
- **Key names.** `get_key_name` ports `SDL_GetKeyName`.[^sdl-keyboard]
  Scancode-masked keys get the scancode name. Six control keys get
  explicit names. Letters are upper-cased. Other keys are the keycode
  encoded with `SDL_UCS4ToUTF8`. `SDLK_UNKNOWN` gives `""`. ES shows these
  names in the input configuration UI.[^es-inputconfig]

### Text input

SDL's evdev text comes from the kernel console keymap, read through the
tty (`/dev/tty`), and so does this port's (`evdev_kbd`, a port of
`SDL_EVDEV_kbd_keycode`)[^sdl-evdev-kbd]: a German or French console
layout types German or French text, with AltGr, dead keys (composed
through the console's accent table), Caps Lock on letters only, Num Lock
for the keypad and the Alt / AltGr numeric entry. Every key event goes
through it, text input on or off (the modifiers are keys of the keymap);
`SDL_SendKeyboardText`'s filter then drops text starting with a control
character, and nothing is sent while text input is off. Key codes stay
the default keymap's (see the keyboard section above).

- **SDL's order** (`SDL_EVDEV_kbd_init`)[^sdl-evdev-kbd]: when the
  event source starts with keyboards, the console is opened and its
  modifier state, LED state and accent table (`KDGKBDIACR`) read; its
  keyboard mode is saved (`KDGKBMODE`), set to `K_UNICODE` (in any other
  mode the kernel reports the keys of a keymap loaded in Unicode as
  holes), and every table read (256 `KDGKBENT` probes, then 256 entries
  per table that exists: about 1,300 calls with the kernel's default
  keymap, 512 bytes kept per table; a few milliseconds per start on the
  DE10-Nano, estimated); then the console keyboard is muted
  (`KDSKBMODE K_OFF`, unless `SDL_INPUT_LINUX_KEEP_KBD` is set) so that
  the keys only reach the evdev readers and no longer type into the
  console (a login prompt), and SDL's emergency cleanup is registered
  (below). When the source stops (a game launched, the exit), the saved
  mode comes back (`SDL_EVDEV_kbd_quit`). This replaces the earlier lazy
  reads (a table at the first key needing it, the mode left as it was):
  the owner's decision of 2026-11-21, SDL being the model for the
  console keyboard.
- **Emergency cleanup** (`kbd_register_emerg_cleanup`,
  `kbd_cleanup_signal_action`): unless `SDL_NO_SIGNAL_HANDLERS` is true,
  a handler on SDL's fatal signals (`SIGHUP`, `SIGQUIT`, `SIGILL`,
  `SIGABRT`, `SIGFPE`, `SIGSEGV`, `SIGPIPE`, `SIGBUS`, `SIGSYS`; `SIGHUP`
  and `SIGPIPE` only when nothing handles them yet: Rust ignores
  `SIGPIPE`) puts the previous action back, sets the saved mode
  (`KDSKBMODE` only, async-signal-safe) and raises the signal again for
  that action, flags kept (the action it replaced, `SA_ONSTACK`
  included). Added to SDL's: the handler opens the tty again rather than
  using the kept descriptor (a getty respawn hangs that one up, `EIO`),
  without allocating; it also covers `SIGINT` when nothing handles it
  (SDL's `SDL_QuitInit` makes `SIGINT` a quit event, the native backends
  do not); the signal is delivered as the handler returns, where SDL
  unblocks it to deliver it inside `raise` (same outcome, without a
  `sigprocmask` wrapper); the handlers stay installed after a quit (SDL
  removes them), only chaining while nothing is muted. SDL's
  `KDSKBMUTE` does not exist in this SDL (2.26) nor in Linux's
  `linux/kd.h`: not used.
- **LEDs** (`KDSETLED`): set as SDL sets them, at each Caps Lock, Num
  Lock or CapsShift change (the LEDs then show the flags SDL tracks;
  the kernel stops driving them for that console until something sets
  them back, as with SDL).
- **Not a console** (`KDGKBMODE` fails: no controlling terminal, a
  pseudo-terminal, `/dev/tty` missing): SDL falls back to its built-in
  copy of the kernel's default US tables; this port to the equivalent
  US map described below. Under a desktop session SDL uses the window
  system's text instead (the SDL backend, and the desktop window's own
  text input).
- **Differences from SDL**: with a screen owner managing the console
  (MiSTer), the saved mode comes back right after the tables are read:
  the owner mutes the VT it draws over for as long as it holds it (see
  `docs/porting/mister-fpga.md`; on MiSTer MiSTerStation runs under
  `setsid`, without a controlling terminal, so this path only matters
  for a run started from a shell on the console). A table whose read
  fails counts as missing (SDL drops every table for its built-in US
  ones). Out of range table values (an index past SDL's arrays) are
  ignored where SDL reads past them.

Without a console, the kernel's default US map:

- Letters follow Shift XOR Caps Lock, like `KT_LETTER`.
- Digits and punctuation use the shifted symbol when Shift is held.
- Keypad keys type only when Num Lock is on (`KT_PAD`). KP Enter types
  `\r`, which SDL drops.
- Text is sent on presses and repeats, after the `KeyDown` event.
- Ctrl and Alt combinations type nothing: the console's control and meta
  maps only yield characters that `SDL_SendKeyboardText` drops.

Text input starts **enabled**, because `SDL_VideoInit` calls
`SDL_StartTextInput` when there is no screen keyboard. This matters for
ES's `SDLK_BACKSPACE && SDL_IsTextInputActive()` test.[^es-inputmanager]
The port of `InputManager` tracks the same initial state, since
`EventSource` has no getter for it.

## Joysticks

ES disables SDL's HIDAPI drivers, so SDL always uses the Linux evdev
driver.[^es-inputmanager] This port reproduces that driver.

### Enumeration and identity

- **Order and indices.** The initial scan of `/dev/input` keeps `eventN`
  nodes. Nodes that have a `jsM` sibling in sysfs come first, sorted by
  `M`. The others follow, sorted by `N` (`sort_entries`).[^sdl-sysjoystick]
- **Instance ids** start at 0 and are process-wide. They keep increasing
  when the source is recreated, like SDL's static counter across ES's
  `SDL_QuitSubSystem` before a game launch.[^sdl-joystick]
- **Added events.** A `JoyDeviceAdded { device_index }` is queued for
  every joystick found, including those present at startup, so ES opened
  each startup pad twice: once in `init`, once on the event, and closed
  it once on removal. Opening is reference counted like
  `SDL_JoystickOpen`, so the second open returns the same instance, and
  the extra reference kept the unplugged pad's record until the next
  game launch.[^es-inputmanager] The input manager now asks
  `joystick_instance_id` (`SDL_JoystickGetDeviceInstanceID`) first and
  leaves an open pad alone (an ES bug fixed, see
  [the input notes](core-input.md)); the SDL backend answers
  with SDL's call, the desktop window through its evdev source.
- **Classification.** SDL's `JSIOCGNAME` probe fails on event nodes, so
  SDL takes the `EVIOCGID` path. That path filters devices with
  `SDL_EVDEV_GuessDeviceClass(...) & JOYSTICK`.[^sdl-sysjoystick][^sdl-evdev-caps]
  `identify_joystick` then applies `FixupDeviceInfoForMapping` (Xbox
  Elite 2 firmware, Atari VCS) and `SDL_ShouldIgnoreJoystick`: the vendor
  and product block list, ROG Chakram mice, and the " Motion Sensors",
  Nintendo " IMU" and Wii extension names.[^sdl-joystick][^sdl-gamecontroller]
- **Name.** `SDL_CreateJoystickName` with the kernel name as product
  name.[^sdl-joystick] SDL's own name from `arrControllers` takes
  precedence, so a wired Xbox 360 pad is `Xbox 360 Controller`, not
  `Microsoft X-Box 360 pad`.[^sdl-controller-type] The name is then
  cleaned up:
  - trailing spaces are trimmed and repeated spaces collapsed;
  - manufacturer prefixes are replaced (`HORI CO.,LTD.` becomes `HORI`);
  - a repeated leading word is dropped (`Razer Razer Raiju` becomes
    `Razer Raiju`, `HORI HORIPAD S` becomes `HORIPAD S`);
  - an empty kernel name falls back to the controller type (`PS3
    Controller`), then to `0xVVVV/0xPPPP`, then to `Controller`.
- **GUID.** `SDL_CreateJoystickGUID`, SDL 2.26 form. These are
  little-endian 16-bit words:
  1. bus type;
  2. CRC16 of the **final** name;[^sdl-crc16]
  3. vendor, then a zero word;
  4. product, then a zero word;
  5. version;
  6. a zero driver signature and data byte.

  Without a vendor or product, bytes 4 to 15 hold the name.[^sdl-joystick]
  The string form is lowercase hex.[^sdl-guid] The wired Xbox 360 pad
  gives `030003f05e0400008e02000014010000`, and the DragonRise "Generic USB
  Joystick" gives `03002061790000000600000010010000`. `SDL_JoystickGetVendor`
  and `SDL_JoystickGetProduct` are decoded from the GUID, as SDL does.

### Numbering

`JoyConfig::new` ports `ConfigJoystick`.[^sdl-sysjoystick]

- **Buttons:** key codes `BTN_JOYSTICK` (0x120) up to `KEY_MAX`, then 0 to
  0x11F, in code order.
- **Hats:** each `ABS_HAT{n}X/Y` pair that `GuessIfAxesAreDigitalHat`
  accepts. A pair is digital if both axes span -1..1, or if neither has
  fuzz, flat or resolution.
- **Axes:** every other ABS code below `ABS_MAX`, in code order. The
  SDL 2.26 quirk described next can hide some of them.

#### SDL 2.26 quirk: hidden axes

SDL 2.26's "skip digital hats" test reads `has_hat[(code - ABS_HAT0X) / 2]`
for **every** ABS code. For codes outside the hat range this reads
neighboring fields of `struct joystick_hwdata`.[^sdl-sysjoystick-h] All
those fields are 4 bytes wide, so the layout is identical on armhf and
x86-64. SDL 2.30 fixed it.[^sdl-sysjoystick-230] The fields read are:

| Index | Field read | Value at that point |
|---|---|---|
| -8 to -5 | `abs_correct[62].scale`, `fresh`, `recovering_from_dropped`, `m_bSteamController` | always 0 |
| -4 to -1 | `hats_indices[0..4]` | index of each hat |
| 4 to 23 | `hat_correct[0..4]` fields | dead-zone flag and ranges of each hat |

`JoyConfig::sdl226_has_hat_lookup` reproduces this exactly, because it
changes axis numbers:

- With a digital hat 0, codes 0x18 to 0x21 (`ABS_PRESSURE` to
  `ABS_VOLUME`) are not axes.
- With digital hats 0 and 1, `ABS_GAS` and `ABS_BRAKE` disappear.

### Values

- **Axes.** `AxisCorrect` maps raw values with SDL's float formula:
  `floor((v - min) * 65535 / (max - min) - 32768 + 0.5)`, clamped. When
  `min == max` the raw value is kept, clamped.[^sdl-sysjoystick] Axis dead
  zones are off, as `SDL_LINUX_JOYSTICK_DEADZONES` is unset.
- **Initial-state filtering** ports `SDL_PrivateJoystickAxis`:[^sdl-joystick]
  - The first value of an axis is its initial value and sends no event.
  - Motion is reported only once it differs from that value by more than
    `32767 / 80`. The initial value is sent just before the first motion.
  - An axis first seen at ±32767 is re-initialized when a small value
    follows; this is the case of triggers resting at their minimum.
  - Pads with exactly 2 axes, the HuiJia adapter and the 8Bitdo Zero are
    "centered at zero".
- **Hats.** `HandleHat` keeps the 1/3-of-range dead zones and widens the
  range as larger values are seen. Hat dead zones are on by default.
  Positions are SDL's `SDL_HAT_*` bit combinations.
- **Buttons.** Value 2 (autorepeat) is an invalid state and is dropped.
  Duplicates are dropped too.
- **Open.** The current state is read (`PollAllValues`) when a joystick is
  opened, into a discarded queue (`absorb_state_at_open`): held buttons,
  hats and off-center axes are the rest state, as the SDL backend reads
  it with joystick events off (ES bug fixed, see
  [core input](core-input.md); they generated events until the
  2026-11-09 review, H6). `SYN_DROPPED` resyncs still generate events.
- **`SYN_DROPPED`.** Events are ignored until the next `SYN_REPORT`, then
  the state is re-read.
- **`joystick_axis`** returns SDL's tracked value: the last reported
  value, or the initial value.

### Hotplug and removal

- `/dev/input` is watched with inotify for `IN_CREATE`, `IN_DELETE`,
  `IN_MOVE` and `IN_ATTRIB`. Without inotify, SDL's 3-second
  rescan-on-mtime fallback is used; like SDL, that fallback only adds
  devices.[^sdl-sysjoystick]
- A read error of `ENODEV` marks a joystick gone. It is removed at the
  next detection pass (`HandlePendingRemovals`).
- On removal, an open joystick is first re-centered: axis back to its
  zero value, button releases, hats centered. Then `JoyDeviceRemoved {
  which: instance_id }` is queued.[^sdl-joystick]
- Queued `JoyDeviceAdded` events are fixed up: the removed index is
  dropped and larger indices are decremented. SDL 2.26 computes that index
  from the list of *open* joysticks, newest first, and this port keeps the
  quirk.

### Device paths and capabilities

Two `EventSource` calls ES does not make (default: `None`):

- `joystick_path(device_index)`: SDL 2.24's `SDL_JoystickPathForIndex`,
  which Batocera's `InputManager` keeps as the device path of the
  players' assignment (`%CONTROLLERSCONFIG%`). The evdev source answers
  with the joylist entry's node, SDL with `SDL_JoystickPathForIndex`.
- `joystick_device(id)`: the event node and the `DeviceCaps` of an open
  joystick, read when the device appeared (a copy, about 1.7 KB, made
  only when asked). Only the evdev source answers: Main_MiSTer's mapping
  files are named and converted from them (see the MiSTer input notes,
  `docs/porting/mister-system-input.md`).

The desktop window forwards both to its evdev joysticks on Linux.

## Framebuffer

### Geometry

`geometry_for` applies `Renderer::createWindow`'s rules:[^es-renderer]

- A window size of 0 means the framebuffer mode (`xres` × `yres`); with
  two UI pages on MiSTer's menu core, the mode has twice the rows and the
  visible size is one page (`compositor::page_mode`, see "Display
  behavior").
- A screen size of 0 means the window size.
- An out-of-range `ScreenRotate` is kept, like ES: `renderer::swap_buffers`
  then hands the backend an empty frame, so the screen stays black (ES
  sets no viewport or projection for it). The placement treats it as 0.

The ES window occupies the top-left of the framebuffer; there is no mode
switch. The software renderer draws a frame of `ScreenWidth` ×
`ScreenHeight` pixels.

### Placement and rotation

`Blitter::screen_to_window` uses the rectangle mapping of
`Renderer::pushClipRect`, which matches ES's viewport and projection for
each `ScreenRotate`:[^es-renderer]

| `ScreenRotate` | Rotation | Window rectangle of screen rectangle `(x, y, w, h)` |
|---|---|---|
| 0 | none | `(ox + x, oy + y, w, h)` |
| 1 | 90° clockwise | `(W - oy - y - h, ox + x, h, w)` |
| 2 | 180° | `(W - ox - x - w, H - oy - y - h, w, h)` |
| 3 | 270° | `(oy + y, H - ox - x - w, h, w)` |

Rotation is applied at present time. Each destination row is a strided
gather from the frame into a reusable row buffer, followed by one row
conversion. Rotation 0 converts straight from the frame. There is no
per-frame allocation.

### Pixel formats

The layout comes from `fb_var_screeninfo` bitfields. The converter is
chosen once per device, and its inner loop does not branch on the format:

| Converter | Used for |
|---|---|
| `Copy32` | XRGB8888 / ARGB8888: a row `memcpy` |
| `Swap32` | Red and blue swapped (ABGR / XBGR) |
| `Shift32` | Any other 32 bpp layout with 8-bit channels |
| `Pack16` | RGB565, ARGB1555, and other channels of 8 bits or less |
| `Pack24` | 24 bpp |

When the device has an alpha field, it is set to opaque. Main_MiSTer
configures MiSTer_fb as `8888 1 width height stride`: 8888 with its
red/blue swap flag.[^main-video] Whatever channel offsets the driver then
reports are honored.

### Display behavior

- **Dirty rectangle.** Only the rectangle the software renderer reports
  as changed is written. Frame rows are converted into the framebuffer
  with aligned stores, falling back to byte writes if the mapping is
  unaligned. Rows are `line_length` bytes apart, and the visible area
  starts at `xoffset` / `yoffset`. The visible area is cleared to black at
  start-up.
- **VSync.** `config.vsync` waits on `FBIO_WAITFORVSYNC` before copying.
  If the driver rejects the call, a warning is logged once and vsync is
  turned off; a wait cut short by a signal (`EINTR`: the MiSTer's
  `SIGUSR1` and `SIGTERM` handlers have no `SA_RESTART`) leaves it on,
  and so do `EBUSY` and `EAGAIN`, which the Raspberry Pi's DRM
  framebuffer returns while another process holds `/dev/dri/card1` (a
  port bug fixed: they turned vsync off for the session); that frame is
  then paced by the timer.
  MiSTer_fb implements the call with its vsync interrupt (50 ms timeout,
  `ETIMEDOUT` without the interrupt, which turns vsync off)[^mister-fb].
  There is no double buffering, except on MiSTer's menu core (below).
- **Two pages on MiSTer's menu core** (P1080-1). When the framebuffer
  owner doubled the rows of `MiSTer_fb`'s mode, the backend maps both
  pages (all of `smem_len`, write-combined), clears both, and hands the
  compositor their physical base (`compositor::use_pages`). Each present
  goes to the page the core does not show (`PageFlip`): it waits for a
  blank only while the core still reads that page (its applied sequence
  has not reached the table that moved the UI off it), copies this
  frame's rectangles and the previous frame's (merged by the renderer's
  `DirtyRects`: no pixel copied twice; the whole frame into a page never
  written or two frames behind), and asks the compositor to show that
  page in the table written at the end of the frame (held until its slot
  on a steady multiple of the refresh period, P1080-5's pacing,
  `fbdev/pacing.rs`). Such a present is synced. While Main does not show the framebuffer (the status block's
  state bit 1, its OSD and maybe its menu background over page 1), and
  when the core applies no table within three blanks, frames go to page
  0 with the usual wait. VSync off, a layout the explicit UI layer cannot
  read (not `Copy32`), or a failed 16.6 MB mapping (then one page is
  mapped) keep one page, logged; the backend then declines page 1
  (`fb_pages::decline_pages`: Main's mode back before page 0 is drawn).
  Design, kernel rules and board measurements: the
  [compositor notes](mister-fpga.md), "Two UI pages".
- **A wait that does not wait.** The Raspberry Pi's vc4 DRM framebuffer
  accepts `FBIO_WAITFORVSYNC` but returns at once (about 6 µs a call):
  the presents counted as synced, the pacing timer was skipped, and
  animations ran at 271-484 frames per second on a full core (a port bug
  fixed, found on the Raspberry Pi OS board). Each wait is timed
  (`VsyncWaits`): after 8 waits in a row shorter than 200 µs the
  presents are reported as not synced, so the main loop's pacing timer
  paces the frames; one wait that blocks makes them synced again.
  MiSTer_fb's waits block (a frame ending within 200 µs of the blank 8
  times in a row does not happen; if it did, the timer would pace the
  frames until the next blocking wait). Cost on the DE10-Nano (estimated,
  to be measured): two `clock_gettime` reads through the vDSO per
  presented frame, well under a microsecond.
- **Frame pacing.** A present that waited for the vertical blank is
  reported (`Surface::synced`, `Swap::Synced`): the main loop starts the
  next frame at once, like ES after its swap. Frames that present nothing
  (a static screen) or present without waiting are paced by the main loop
  (see [the main loop's frame pacing](app-main.md)), at the
  mode's refresh rate (`refresh_rate`: `pixclock` and the margins, as the
  kernel's `fb_var_to_videomode`[^linux-modedb]), or 60 Hz when the driver
  gives no pixel clock (MiSTer_fb[^mister-fb]).
- **Console.** With a screen owner (MiSTer's `FbOwner`), the backend
  takes the console only while the owner holds none (`takes_console`)
  and gives it back only while the owner still holds none
  (`gives_console_back`): the owner holds it in `KD_GRAPHICS`, and a
  second writer restoring, when the display closes, the mode it saw when
  it opened could set `KD_TEXT` while the owner has two pages on (a
  kernel oops), or `KD_GRAPHICS` on the VT of Main's Scripts. Otherwise the tty (`/dev/tty`, `/dev/tty0` or `/dev/console`, the
  first that accepts `KDGETMODE`) is switched to `KD_GRAPHICS` and the
  cursor is hidden with `ESC[?25l`. Both are restored on drop. A killed
  process can't restore them.
- **Input on MiSTer.** Devices are not grabbed. Main_MiSTer ungrabs its
  inputs (`input_switch(0)`) when the Linux framebuffer is shown.[^main-video][^main-input]
- **ABI checks.** The kernel ABI structures (`input_event`, `input_absinfo`,
  `fb_var_screeninfo`, `fb_fix_screeninfo`) are defined locally with
  native `long`s. Compile-time assertions check their sizes for each
  target. musl armv7's 64-bit `time_t` would make `libc::input_event` the
  wrong size for the kernel.

### Display list and dirty area

The software renderer (`src/core/renderer/software.rs`) only repaints
what changed between two frames; how it finds that out costs nothing in
memory traffic on a static screen:

- **One vertex arena per frame.** `renderer::record` transforms a draw
  call's vertices straight into the frame's `DisplayList` arena; the
  command (`ListCmd`) keeps a `VertexSpan` of it. The renderer owns two
  lists, the one being recorded and the previous frame's, hands both to
  `Backend::render_list` and swaps them at every `swap_buffers`: the
  emptied old list records the next frame with its capacity. Once the
  arenas cover a screen, recording, comparing and drawing a frame
  allocates nothing (before: one `Vec<Vertex>` per draw call, the command
  vector regrown every frame, and every command cloned into the
  backend's copy of the previous frame).
- **Degenerate vertices.** A command with a vertex at an infinite or
  NaN position is dropped, as GL clipping discards it, and the bounds are
  clamped to the scissor box before their conversion to integers. Until
  2026-11-08 a theme carousel with `maxLogoCount` 0 (epicnoir: ES divides
  the logo spacing by zero) put its text logos at infinity: the integer
  bounds overflowed (a panic in debug builds), and the wrapped area,
  presented by the SDL backend, panicked out of range (found by the theme
  sweep; test `degenerate_vertices_are_dropped_or_bounded_by_the_screen`).
- **Comparison in place.** Two commands are equal exactly as
  `DrawCmd`'s `==` says (same primitive, blend, clip, texture object and
  version, and vertex slices equal bit for bit: see "Runtime pass" below),
  read from both arenas without copying. The changed area is a few rectangles (see "Dirty
  rectangles" below), never more than the
  union of the bounds of the commands outside the common prefix and
  suffix of the two lists, the single dirty area of the first version
  (test `diff_rects_cover_the_changed_commands_inside_the_old_diff`).
- **Memory.** Two arenas of 20 bytes per vertex and two command vectors
  of 56 bytes per command (52 on ARMv7), sized by the largest recent
  frame (vector growth doubles: up to twice that). The busiest profiled
  screen (metadata editor with the on-screen keyboard) records 8,300
  vertices and up to 164 commands: at most about 700 KB for both lists,
  where the copy of the previous frame they replace held about 200 KB
  and each frame allocated and freed the rest. Measured peak heap: +0.1 %
  to +1.9 % (+16 to +424 KB), RSS unchanged within noise. A list's
  capacity follows the frames down once it is above 16 Ki vertices
  (320 KB) or 1 Ki commands and more than four times what a frame used,
  so one very long text does not pin its memory. The previous frame's
  textures stay referenced until the next frame, as with the copy before.

Measured with the wave 6 harness (`scripts/profile-screens.sh`, labels
before and after, callgrind on the PC): allocations per main loop
iteration, and instructions per iteration spent recording, comparing and
allocating/copying the display list (`renderer::record`, the backend's
diff, `malloc`/`free`/`memcpy`):

| Scenario / phase | Allocations (KB) per iteration | Display-list instructions per iteration |
|---|---|---|
| `idle` / idle (system view) | 39 (22.0) -> 0 | 44.5 k -> 35.7 k |
| `menu` / menu-idle | 96 (63.2) -> 0 | 118.6 k -> 89.8 k |
| `gamelist-detailed` / list-idle | 106 (228.2) -> 0 | 375.6 k -> 304.5 k |
| `gamelist-detailed` / list-hold | 106 (327.7) -> 3.2 (10.8) | 762.5 k -> 525.2 k |
| `metadata-editor` / editor-idle | 199 (311.3) -> 0 | 515.3 k -> 414.8 k |
| `metadata-editor` / text-entry | 344 (291.5) -> 8.4 (2.5) | 534.3 k -> 385.6 k |

The allocator and copy work (10-136 k instructions per iteration on the
PC's glibc) is gone; recording and comparing cost what they did. On the
DE10-Nano (600 M instructions per second, musl's slower allocator) that is
about 0.02-0.25 ms per frame, 0.1-1.5 % of a core at 60 frames per
second, and 2,300-20,000 fewer allocations per second, which no longer
fragment the heap. Screen comparisons, reference tests and screenshots
are unchanged (screenshots of two runs differ only where an animation is
caught at another moment, as between two runs of the same build).

Comparing the vertices as memory words instead of `f32`s was first left
out, to keep `f32`'s `==` exactly; the runtime pass does it, the owner
having decided to compare bit for bit (see "Runtime pass (phase B)"
below).

### Dirty rectangles

ES's `ImageComponent::fadeIn` fades an image in over 15 frames (255 / 15
of opacity per frame, "1/4 second if running at 60 frames per second")
when its texture was not loaded yet when first drawn[^es-image-component]. A
menu's row arrows and help icons load that way the first time a menu
shows them, so about 250 ms of frames follow a menu opening, with or
without a Batocera theme. ES redraws the whole screen every frame anyway;
here, the arrows at the right edge of the menu and an icon of the help
bar at the bottom left changed in each of those frames, and the single
dirty box spanning them covered the menu and the help bar: about 500,000
pixels drawn over again, about 49 M instructions per frame (1.2-1.6 M
pixels of draw-command area per frame with the background and the
overlay). The fade itself is ES's and is kept with its timing.

`software::diff_rects` now compares, past the common prefix and suffix,
the commands pair by pair (the `i`-th of each list's rest; a command one
list has beyond the other's end is a change), and each pair that differs
adds the bounds of both commands to a `DirtyRects`: at most eight
rectangles, on the stack, that never overlap (a rectangle overlapping or
adjacent to another, whose bounding box is no larger than both, is
merged; past eight, the two whose bounding box adds the least area are).
Consecutive changes that touch (the glyphs of a text) are gathered
before. Each rectangle is cleared (with the opaque-layer rule below) and
the list replayed over it; a pixel no changed command covers is drawn by
the same commands in the same order in both frames, so it is unchanged.
The frame is presented once: `Surface::present_rects` gets the
rectangles and their bounding box; windows present the box (the pixels
between the rectangles are the same), the framebuffer waits for the
vertical blank once and copies only the rectangles.

A partial repaint must give the pixels of a full one. `software::rect`
stepped the texel column from the first pixel drawn, so a quad cut on its
left by the clip (a dirty rectangle through a scaled image) could pick
another texel column than when drawn whole, by 16.16 rounding: `u` now
steps from the quad's own first column whatever the clip. Quads not cut
on their left (every full-screen frame of the comparisons with ES) draw
exactly as before; the RetroPie screen comparisons stay at 2,988, 3,379
and 6,038 pixels. Tests: `repainting_an_area_gives_the_whole_frame_there`
(3,000 random lists, a random area repainted over garbage, compared with
the whole list drawn over black), `repainting_the_dirty_rectangles_gives_the_whole_frame`
(3,000 frames, each changing, moving, adding or removing a few commands
of the previous one), `dirty_rects_stay_disjoint_and_bounded`.

Measured with the wave 6 harness (labels `leftovers-before` /
`leftovers-after`, callgrind on the PC, frame log for the pixels):

| Scenario / phase | Before | After |
|---|---|---|
| `menu` / settle (main menu opening and its fade) | 1,138 M instructions; rect loops 664 M | 570 M; 81 M |
| `menu` / open-scraper (fade frames after the opening) | 18.0 M pixels drawn in 15 frames | 0.18 M |
| `menu` / whole walk (12 phases) | 6,938 M instructions | 4,992 M (-28 %) |
| `menus-batocera` / main-menu (carbon, menu blur) | 870 M instructions; 23.9 M pixels drawn in the 15 fade frames | 455 M; 0.15 M |
| `menus-batocera` / submenu, option-popup, msgbox, text-entry | 2,156 / 2,839 / 2,485 / 3,598 M instructions | 960 / 1,806 / 1,621 / 1,985 M |
| `menus-batocera` / whole scenario | 14,062 M instructions | 8,617 M (-39 %) |

The other phases gain too: a cursor move that changed the selected row
and the help bar, or a text field and its menu's buttons, repainted
everything between them. DE10-Nano estimate (600 M instructions per
second): a fade frame after a menu opening drops from about 49 M
instructions (80 ms: the fade ran at about 12 frames per second, 1.2 s of
CPU per opening) to under 1 M (about 1 ms: the 15 frames take their
250 ms), and the framebuffer copies two small rectangles instead of
about 400,000 pixels (1.6 MB) per frame. Cost: a list walk per extra
rectangle (8 at most, a few thousand instructions), no memory. Harness
screenshots are identical to the previous build's, except the `menu`
shots taken while the system view's info bar animation is frozen under
the menu, which differ the same way between two runs of the previous
build.

### Pixel loops

Every pixel ES draws goes through `software::rect` (axis-aligned quads)
or `software::triangle` (rotated ones). The general loop of `rect`
(`rect_general`) decides everything per pixel: the color (a float
interpolation between the corners unless they are equal), the texel
(16.16 stepping, then a clamp or, for tiled textures, a `rem_euclid`:
an integer division, a library call on the Cortex-A9, which has no
divide instruction), the texture kind, the modulation (four `mul255`)
and the blend (a match on both blend factors). It stays as written, and
is the reference the specialized loops are tested against.

`rect_spans` takes the quads that make up nearly every frame and hoists
all of that out of the pixel loop:

| Quad | Pixel loop |
|---|---|
| Solid rectangle, `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` | alpha 0: nothing; 255: row `fill`; else one branch-free `mix` per pixel (the carousel band, the menu dim) |
| Solid rectangle of 1,024 pixels or more, other blend factors (the menus' selected row: `ONE_MINUS_DST_COLOR, ZERO` then `ONE, ONE`) | three 256-entry tables filled with the general `blend` (each output channel depends only on the same destination channel) |
| RGBA texture, flat color, source-over | texels as they are (white), alpha scaled (white with an opacity), or `mul255_channel` of each byte by the color's (any other color: carbon's tinted `CenterFade` and `BottomBar`), eight texels at a time; then `over_span` |
| Alpha texture (glyphs), flat color, source-over | the color with the texel's alpha (scaled when the color has an opacity); then `over`, per pixel |
| Alpha texture filtered with `GL_LINEAR` (Batocera's glyphs at sub-pixel positions or scaled) | the RGBA `GL_LINEAR` structure below on bytes: the two texel rows filtered along the row (gathered, then interpolated in one vectorized pass), kept from one pixel row to the next, then one vectorized pass between them; then `over`, per pixel |
| RGBA texture minified between one and two texels per pixel (`GL_LINEAR`, see below), flat color, source-over | the two texel columns and the weight of each pixel column once per quad; per pixel row its two texel rows filtered along the row into two row buffers (kept for the next pixel row when it blends the same rows or starts at the lower one: texels gathered, then interpolated byte-wise in one vectorized pass), then one vectorized pass interpolating between them and applying the tint; then `over` |
| Vertical gradient (`gradientType`: top corners alike, bottom corners alike) | each row is flat: bands of rows of the same color drawn as flat quads by the rows above (`gradient_spans`, see "Rotated quads and gradients") |
| Horizontal gradient, source-over, untextured or over one texel | the row of sources computed once, blended over every row (`gradient_spans`) |
| Horizontal gradient, source-over, over an RGBA texture | the nearest and `GL_LINEAR` loops above with a tint per pixel column (`gradient::columns`, see "Flat layers, column gradients and appended commands") |
| Anything else (four different corners, horizontal gradients over alpha textures, textured quads with other blend factors) | `rect_general` |

Shared by all of them:

- **Texel columns once per quad.** The texel column of each pixel is
  the same on every row; `Columns` computes them once per quad (clamp or
  `rem_euclid` included) into a buffer kept by the backend (a screen
  row of `u32`: 5 KB at 1280 pixels), and a row only computes its texel
  row. When the columns are consecutive (a texture drawn at its size),
  the row reads a slice of texels directly.
- **Two channels per multiplication.** `over` skips alpha 0, stores
  alpha 255 and otherwise blends `0x00RR00BB` and `0x00AA00GG` pairs
  with `mul255x2` (two multiplications per pixel and side instead of
  six): each 16-bit lane holds at most `255 * 255 + 128`, so no lane
  carries into the other, and the source-over sum of a channel is at
  most 255.
- **Eight image pixels per step.** The RGBA spans blend through
  `over_span`: chunks of eight sources, taken without a test per pixel
  (`Sources`: a run of texels, texels gathered by column, or a filtered
  row's bytes), a transparent chunk skipped, an opaque one copied, any
  other blended by `mix(d, s, s >> 24)` without a branch per pixel, which
  LLVM vectorizes (NEON on the Cortex-A9). `mix` by the source's own
  alpha is `over` for every alpha. Glyph spans stay per pixel: their
  texels are mostly 0 or 255 in runs shorter than a chunk, where the
  chunks cost more.
- **No per-pixel dispatch.** The texture kind, the tint and the blend
  are matched once per quad (or row); the loops are monomorphized per
  case.

Pixels are **bit-identical** to the general loop, which the tests prove:
`mul255x2` against `mul255` for every channel and factor,
`over`/`mix` against `blend` for every alpha, the tint and blend tables
against `modulate`/`blend`, and
`specialized_spans_draw_what_the_general_loop_draws` draws 4,000 random
quads (fractional and inverted edges, clipping, flat and gradient
colors, opaque, binary and partial alpha, RGBA and alpha textures,
clamped and tiled, nearest and mip-mapped, drawn at their size or
scaled, every blend factor pair) both ways over random frames and
compares every pixel (a deliberately wrong table entry fails it).
On whole screens, a build forced onto the general loop and the normal
build render the fixture home's system view, game list and main menu
(`tools/es-reference/run-misterstation-headless.sh`, twice each)
identical to the pixel; the screen comparisons and the strict reference
tests are unchanged.

Memory: the column buffer (5 KB; for a `GL_LINEAR` quad as wide as the
screen 10 KB, plus four screen rows of 5 KB: the weights, the two
filtered texel rows and a scratch row, and a fifth for a tinted quad's
color factors) and, per quad, at most 1 KB of tables on the stack. No
other state.

### Runtime pass (phase B)

The runtime review of 2026-11-09 (drawn frames bound by the per-pixel
blend, static frames by the display list) led to these changes, each
bit-identical (the random-quad tests comparing the spans with the
general loop, and a hash of every benchmark frame, identical before and
after each change on x86 and under qemu-arm):

| Change | What |
|---|---|
| Vectorized source-over | `over_span`: the RGBA spans blend eight pixels per step (see "Pixel loops") |
| Batocera's filtered glyphs | the alpha `GL_LINEAR` path takes the structure of the RGBA one: rows filtered over contiguous bytes, held, interpolated in one vectorized pass |
| Display list | `record` transforms and bounds a command's vertices in one pass with plain comparisons and one finiteness sum; commands and lists compare their vertices bit for bit, four at a time (owner's decision: `-0.0` and `0.0` differ, which at most repaints an area with the same pixels) |
| No library calls for rounding | `math::floor`, `math::ceil` (and `math::round` through them) and `math::to_i64` give the library's results for every input without `floorf`/`ceilf` and `__aeabi_f2lz` calls on ARMv7 (VFPv3 has no rounding instruction, 32-bit ARM no float to 64-bit integer conversion) |
| Tint and gather | a tinted image's texels are modulated bytewise eight at a time (`mul255_channel`) instead of a table lookup per channel; tiled or scaled rows gather their texels without a bounds check per texel (the columns are wrapped once per quad) |
| Chunked sources | `over_span` takes its sources a chunk at a time (`Sources`) instead of one iterator step, with its end test, per pixel |

Measured on `bench_spans` (one frame of each scene at 1280x720, spans
only; instructions, x86 callgrind / armv7 qemu-arm count) and
`bench_static_frame` (the four scenes recorded with a translation and
compared again, nothing to repaint):

| Scene | Before | After | Change |
|---|---|---|---|
| system view (tiled background, tinted fade, three logos minified by 1.28, text) | 71.40 / 60.68 M | 44.23 / 35.50 M | -38 % / -41 % |
| game list (fiber background, 18 rows of glyphs) | 13.42 / 14.36 M | 11.92 / 11.68 M | -11 % / -19 % |
| Batocera game list (the same rows filtered at sub-pixel positions) | 41.76 / 34.79 M | 29.63 / 25.53 M | -29 % / -27 % |
| game grid (12 images minified by 1.67) | 29.00 / 27.27 M | 22.69 / 20.14 M | -22 % / -26 % |
| static frame (record and compare, 5,000 vertices) | 488.1 / 714.2 k | 348.9 / 496.8 k | -29 % / -30 % |

DE10-Nano estimate (600 M instructions per second, the qemu counts): a
full carousel frame at 1280x720 from about 100 ms to 60 ms, a Batocera
list scroll frame's text about a quarter cheaper; at 640x360 (a quarter
of the pixels), a carousel frame from about 25 to 15 ms. Memory: none
(the chunk is eight `u32`s on the stack; the alpha rows reuse the
`GL_LINEAR` row buffers, plus a screen row of weights).

The per-commit figures are in the commit messages and in the
[performance baseline](../research/performance-baseline.md) (phase B,
group `runtime`).

### Texture filtering

ES creates its image textures with `GL_TEXTURE_MIN_FILTER` `GL_LINEAR`
(font atlases `GL_NEAREST`) and `GL_TEXTURE_MAG_FILTER` `GL_NEAREST`,
without mipmaps[^es-renderer-gl21]. GL uses the minification filter
where the footprint (texels per pixel, the larger of the two axes) is
above 1. The software renderer follows it by footprint:

| Footprint | ES (GL) | Software renderer |
|---|---|---|
| up to 1 (drawn at its size or larger) | `GL_NEAREST` | nearest texel (16.16 stepping) |
| above 1, below 2 | `GL_LINEAR` on the base level | `GL_LINEAR` on the base level, as llvmpipe filters 8-bit textures: the coordinate at the pixel center times the size and 256, truncated, minus 128 (half a texel); the integer part and the next texel, clamped or wrapped; an 8-bit weight; `a + floor((b - a) * w / 256)` per channel along the row, then between the rows |
| 2 and above | `GL_LINEAR` on the base level | nearest texel of the box-filtered mip level `floor(log2(footprint))` (smoother; `OptimizeVRAM` relies on these levels) |

With Batocera's rendering (`batocera` themes), draws marked `smooth`
(the textures Batocera creates `linear`) take the `GL_LINEAR` row below
two texels per pixel, magnification included, and font atlases at any
footprint (alpha bytes, same arithmetic); a quad whose pixel centers
fall on texel centers keeps the nearest loops (bit for bit); see the
[theme rendering notes](batocera-theme-rendering.md),
"Batocera's rendering".

Rotated quads (`triangle`) sample the nearest texel of the level their
footprint picks (`smooth` draws: `GL_LINEAR` below two texels per
pixel, font atlases at any footprint). Before the middle row was added, the carousel's side
logos (386 texels over 320 pixels), carbon's header bar (196 rows over
115) and the help bar background (58 over 47) were drawn sharper than
in ES; they are now identical to the reference screenshots (see the
screen comparisons in [the reference playbook](../es-reference.md)).
`minified_quads_filter_like_gl_linear` checks the filter against exact
GL weights (within 2 levels: the weights have 8 bits),
`lerp_texel_is_llvmpipe_lerp_per_channel` the packed interpolation
against the per-channel formula, `lerp_channel_is_lerp_texel_per_channel`
and `mul255_channel_is_mul255` the byte-wise interpolation and tint of
the spans against `lerp_texel` and `mul255` (every channel pair), and the
random-quad tests the spans against the general loop (bit for bit):
`specialized_spans_draw_what_the_general_loop_draws` and
`linear_spans_draw_what_the_general_loop_draws`, 3,000 quads minified
between one and two texels per pixel (clamped and tiled, flipped, offset,
one axis on texel centers, clipped, white, with an opacity or tinted).

Cost: only quads with a footprint between 1 and 2 pay it, at their own
pixels: per pixel one interpolation between the filtered rows and, for
the about 1.7 texel rows a pixel row advances at a footprint of 1.7, as
many interpolations along a row (each four multiplications, two texel
reads). Measured with the wave 6 harness (callgrind, labels before and
after, rasterizer instructions per drawn pixel as above):

| Scenario / phase | Instructions per drawn pixel |
|---|---|
| `system-scroll` / steps, hold (side logos at 1.2, the selected one between 1 and 1.2 while it moves) | 29.7 -> 35.5, 29.9 -> 35.9 |
| `gamelist-detailed` / list-steps (text; its images are magnified) | 14.9 -> 15.0 |
| `gamelist-grid` / list-steps, list-hold, list-pages (320x240 images in tiles of about 190x140: every tile) | 40.0 -> 69.2, 42.6 -> 67.6, 38.0 -> 62.2 |

DE10-Nano estimate (600 M instructions per second): a grid scrolling
frame (about 300,000 pixels drawn) goes from about 13 M to 20 M
instructions (21 to 34 ms), a carousel scrolling frame (about 1.7 M
pixels drawn) from about 51 M to 61 M (85 to 102 ms). This is the price
of drawing minified images as ES does; sampling the nearest texel again
would bring it back, with the side logos, the grid tiles and the header
bars harder-edged than ES's. A first version reading the four texels
per pixel cost 6 to 7 % more on the grid's holds and pages; fusing the row filtering into the pixel
loop was slower than the separate passes (`bench_spans`, which now has a
grid of minified game images).

**Vectorized filtering.** Most of that price is won back without
changing a pixel. Both interpolations run over contiguous bytes, one
channel per lane, which LLVM vectorizes for NEON on the DE10-Nano and
SSE2 on the PC (no intrinsics: the code is portable and the same on
every target):

- `lerp_channel` is `lerp_texel`'s per-channel formula written as
  `(a * 256 + (b - a) * w) >> 8` in wrapping 16-bit arithmetic: the
  exact sum `a * (256 - w) + b * w` lies between 0 and 65,280, so the
  wrapped result is the same number (NEON: `vmull.u8`, `vsubhn`, 16
  channels per iteration);
- along a row, the texels of the two taps are gathered into two buffers
  (the taps are read without bounds checks, `unsafe` with a `SAFETY`
  argument: they are `Sampler::taps` columns, wrapped or clamped to the
  texture's width), then interpolated by the per-column weights, stored
  once per channel, in one pass;
- between the rows, one pass interpolates and applies the flat color
  (`mul255_channel`, `mul255` in 16 bits), with the color repeated per
  texel in a row buffer so that no lane needs shuffling; then `over`;
- the row buffers are sized once per quad instead of cleared and filled
  per texel row.

The unchecked reads are measured: with bounds checks the grid's
`bench_spans` frame costs 32.3 M instructions instead of 28.6 M. They
sit behind `CheckedCols` (2026-11-18): a quad's columns are checked
once against the texture's width (one vectorized pass), each texel
row's length once, and the gather in between has no check per texel,
in one `unsafe` block instead of five. The NEON kernels take slices
(their lengths asserted once per row) instead of raw pointers. Both
measured with qemu-arm instruction counts of one `bench_spans` frame
(the frames' hashes unchanged): system view 20.83 M -> 20.81 M, game
list 11.20 M -> 10.95 M, Batocera list 26.33 M -> 25.34 M, grid 19.73 M
-> 19.73 M.
Measured with callgrind on the PC (rasterizer `Ir`: the `software::`
functions' own cost, inlined code included, per pixel drawn), before
and after, two runs each:

| Scenario / phase | Instructions per drawn pixel |
|---|---|
| `gamelist-grid` / list-steps, list-hold, list-pages | 68.1-68.5 -> 48.5-48.8, 74.1-76.0 -> 46.8-51.3, 64.8-65.1 -> 44.2-46.5 |
| `system-scroll` / steps, hold | 17.0 -> 17.1-17.3, 16.1-16.5 -> 16.4-17.2 (unchanged: carbon's SVG logos are rasterized at their drawn size, no quad there is minified between one and two texels per pixel) |
| `bench_spans` (1280x720 frames, instructions per frame) | system view with 512x256 logos at 400x200: 83.4 M -> 70.4 M (nearest texel: 63.8 M); game grid: 48.0 M -> 28.6 M (nearest: 22.1 M) |

On the Cortex-A9 the gain is larger than on the PC, whose SSE2 has no
byte multiplication. Per pixel column filtered along a row: 28 ARM
instructions before (two checked reads, four multiplications), 8 for
the gather (`ldrd` of both taps, two loads, two stores) and 13 NEON
instructions per four columns after; between the rows and tinted, about
30 instructions per pixel before (packed interpolation, four table
lookups), 25 NEON instructions per four pixels after. A grid tile pixel
(1.7 rows filtered per pixel row) drops from about 77 to about 25
instructions before `over` (counted in the generated loops).
qemu-arm cannot show it: it emulates `vmovl`, `vsubhn` and `vmull`
through helper calls, and the armv7 `bench_spans` under qemu runs the
grid in 27 ms instead of 18 ms (best of four interleaved runs; a
standalone loop of the same instruction count, byte-wise against packed
32-bit NEON multiplications, also runs 2x slower there); real board
timings remain to be taken.

DE10-Nano estimate (600 M instructions per second, from the PC counts):
a grid scrolling frame (about 300,000 pixels drawn) goes from about
20 M to 14.6 M instructions (34 to 24 ms; 20 ms with the nearest
texel), a carousel frame with minified PNG logos from about 61 M to 54 M
(102 to 90 ms). Memory: three more screen rows (the weights, the
scratch row and the color factors: 15 KB at 1280 pixels), allocated on
the first minified quad and kept by the backend.

Measured with the wave 6 harness (callgrind on the PC, labels before and
after): rasterizer instructions (`software::rect`, `draw` and what they
inline) per pixel drawn (the commands' bounds clipped to the dirty area,
summed over the layers), which does not depend on how many frames of an
animation a run catches:

| Scenario / phase | Instructions per drawn pixel |
|---|---|
| `system-scroll` / steps, hold | 78.8 -> 12.4, 75.5 -> 11.8 |
| `gamelist-basic` / list-steps, list-hold | 58.5 -> 13.6, 78.7 -> 28.2 |
| `gamelist-detailed` / list-steps, list-hold | 76.5 -> 17.4, 68.5 -> 35.1 |
| `gamelist-grid` / list-steps, list-hold, list-pages | 112.0 -> 42.5, 109.0 -> 40.8, 109.5 -> 39.0 |
| `menu` / open-* (eight menus), close | 115-123 -> 29-35, 76.9 -> 9.6 |

The grid stays the most expensive: its tiles are tinted textures with
partial alpha, which take the table tint and a full blend on every
pixel. x86 counts understate the gain on the A9, where each tiled texel
was a call to the integer division routine: the `bench_spans` test
(`cargo test --release bench_spans -- --ignored --nocapture`), built
for `armv7-unknown-linux-musleabihf` and run under qemu-arm, draws a
synthetic 1280x720 carbon system view (tiled background, tinted center
fade, carousel band, logos, text, bottom bar) in 331 ms with the general
loop and 30 ms with the spans (11x), and a game list over the tiled
background in 127 ms and 14 ms (9x); on the PC the same frames run
4.6x and 9.4x faster.

DE10-Nano estimate (600 M instructions per second): a full-screen
carousel frame, 215 M instructions before (360 ms, 3 frames per second),
drops to about 25-35 M (40-60 ms: 15-25 frames per second, the copy to
the framebuffer excluded); game list scrolling frames, 67-87 M before
(7-9 frames per second), drop to 20-35 M (20-30 frames per second); a
full-screen menu opening frame, 180-350 M before, drops to 50-100 M.

### Clear under an opaque layer

The dirty area is cleared to black before its commands are replayed,
except where the first command drawing there writes opaque pixels
(`software::layer`): a single axis-aligned quad blended with
`SRC_ALPHA, ONE_MINUS_SRC_ALPHA`, with opaque vertex colors and no
texture or an opaque one. Every pixel it draws is then the source
itself (`blend` and `over` store an alpha of 255 as is, `modulate` of
two alphas of 255 is 255), whatever was under it, so only the rest of
the dirty area (`fill_around`: up to four bands) is cleared. Commands
before it that draw no pixel there (the adjacent systems' backgrounds of
the system view, off screen or outside their clip; computed with
`rect`'s own spans) are skipped over. Carbon's tiled background (an
opaque 32x32 PNG) is the first layer of every view: a static or
scrolling game list or a menu opening never clears anything, the
carousel clears what the current system's background leaves.

`Texture` knows whether all its texels are opaque (`is_opaque`): computed
while the texels are converted at creation (one AND per texel, folded
into the copy) or scanned for `from_argb`; an update keeps it only while
the new texels are opaque too (a texture created empty stays "not
opaque"); alpha textures never are. Frames are bit-identical:
`skipping_the_clear_under_an_opaque_layer_changes_no_pixel` renders
3,000 random frames (backgrounds covering the screen or not, opaque or
not, off-screen layers first, random layers over them, forced full
repaints and partial dirty areas) over the previous frame's pixels and
compares each with the same list drawn over black.

Measured with the wave 6 harness (labels `WP1-before` / `WP1-after`,
`cleared_px` of the `perf-stats` frame log over the frames presented):

| Scenario / phase | Pixels cleared / presented |
|---|---|
| `system-scroll` / settle (system view, info bar redraws) | 100 % -> 0 % |
| `system-scroll` / steps, hold (carousel moving: the current system's background covers part of the screen) | 100 % -> 39 %, 100 % -> 86 % |
| `gamelist-detailed` / list-steps, list-hold, list-pages | 100 % -> 0 % |
| `gamelist-detailed` / list-back (slide to the system view) | 100 % -> 25 % |
| `gamelist-grid` / list phases | 100 % -> 100 % (carbon draws the grid's tiles before any opaque layer) |

The clear is a vectorized fill, under 0.2 % of a frame's instructions
on the PC; on the DE10-Nano it is memory bandwidth: 4 bytes written per
pixel, about 2-3 ms for a full screen at the Cortex-A9's 1.2-1.5 GB/s of
store bandwidth, so about 1 ms per game list scrolling frame (280,000
pixels) and up to 2 ms per carousel frame.

Not done:

- **`triangle`** (rotated images, carousel logos with `logoRotation`):
  unchanged then (none of the profiled screens drew one); done since,
  see "Rotated quads and gradients".
- **NEON intrinsics.** Done since, as assembly kernels: see "NEON
  kernels, deferred clears, bands and the helper thread".

### NEON kernels, deferred clears, bands and the helper thread

Measured on the DE10-Nano itself (dual Cortex-A9 at 800 MHz, MiSTer
Linux, menu core, `/dev/fb0` at 32 bpp), with a synthetic home (carbon,
five systems, 3,588 games with box art) and the `perf-stats` build's
timers (`MISTERSTATION_PERF_TIMERS`, see
[the FPGA study](../research/mister-fpga-acceleration.md) for the full
tables). Where a 1920x1080 carbon carousel frame went before (150 ms;
one frame's commands logged with `MISTERSTATION_PERF_DUMP`): the 32x32
tiled background 24 ms, the center fade (a 32x32 texture stretched over
1920x542, tinted) 53 ms, the logos (`GL_LINEAR`, minified) 17 ms, the
translucent carousel band 8 ms; on average per frame, the clear 6 ms
and the copy to the framebuffer 17 ms. LLVM vectorized the loops only
where bytes are contiguous; the blends of whole pixels were scalar.

- **NEON kernels** (`software/simd.rs`): `over` (texels blended over a
  row), `over_const` (a flat color), `tint` (texels modulated by a
  color) and `copy_pixels` (the copy into the write-combined
  framebuffer, 760 MB/s against 500 for `copy_from_slice`). 32-bit ARM
  NEON intrinsics are unstable in Rust, so they are `asm!` blocks,
  built with `cfg(neon_asm)`, which `.cargo/config.toml` sets for the
  armv7 targets next to `target-cpu=cortex-a9`; elsewhere the scalar
  twins run. `target-cpu=cortex-a9` alone turns NEON on (the asm
  kernels and LLVM's integer vectorization): the former
  `-C target-feature=+neon`, which rustc now warns is an unstable
  feature name that "will become a hard error", was dropped on
  2026-11-16 after checking that it changes no code (see
  [the NEON flag check](#neon-without-target-feature)). Each is bit for
  bit its scalar twin: `mul255` is exact with `vmull.u8`, `vrshr.u16`
  and `vraddhn.u16`; the tests compare them on random rows and run on
  ARM under `scripts/test-arm.sh`.
- **Nearest RGBA loop** (`rect_spans`): texel runs (a texture drawn at
  its size) and tiled runs are blended or, opaque, copied as slices; a
  scaled texture's row is gathered and tinted once and kept for the
  following pixel rows that sample the same texel row (a magnified
  texture); tiled columns are wrapped incrementally (one division per
  quad instead of one per column). The `GL_LINEAR` loop's rows go
  through the same `over`.
- **Deferred clears** (`Pending`): a pixel of the dirty area is cleared
  only before the first command that may read it, or at the end if no
  command draws it. Where the first command drawing a pixel is opaque
  (`layer`), it is never cleared, also when several opaque layers
  share the area (the two systems' backgrounds of a carousel scroll):
  1.2-1.3 M of the 2.07 M pixels of a 1080p carousel frame were cleared
  (59-65 %), 1 % now.
- **Prepare pass**: the mip levels a frame samples are built before it
  is drawn (`prepare`, the same quads and footprints as drawing), so
  that drawing only reads the textures.
- **Bands and the helper thread**: repaints of at least 32 K pixels are
  drawn in bands of 48 K pixels (25 rows at 1920), every command over a
  band before the next band, by the main thread and one helper thread
  taking bands in turn. The helper is started by the first such repaint
  and sleeps on a condition variable between frames: no thread before,
  no wakeup while the screen is still. A part of a dirty area repaints
  exactly what the whole area does (quads sample from their own first
  pixel), so the bands change no pixel;
  `bands_and_the_helper_thread_draw_the_whole_repaint` compares bands
  of 1, 7, 25 and 720 rows, on one and two threads, with the full
  rasterization of the benchmark scenes. Smaller bands keep more in the
  cache but replay each quad's set-up per band: 60 ms of CPU per 1080p
  carousel frame with 12 K-pixel bands, 55 with 24 K, 52 with 48 K.
  The helper's memory: its stack (256 KB reserved) and its own texel
  columns (a few screen rows).

Measured, carbon carousel, ms between presented frames (frames per
second):

| Build | 640x360 | 960x540 | 1920x1080 |
|---|---|---|---|
| Before | 16.8 (42) | 50 (20) | 150 (6.5) |
| NEON kernels, nearest loops | | | 117 (8.1) |
| + deferred clears, NEON framebuffer copy | | | 83 (11.6) |
| + prepare pass, bands, helper thread | 16.7 (59.5) | 16.7 (56) | 66.7 (14.6) |

Not changed: the `GL_LINEAR` logos (20 ms of CPU per 1080p carousel
frame over both threads) and the copy to the framebuffer (13 ms: the
write-combined memory takes 760 MB/s from one core and less from two).

#### NEON without target-feature

rustc 1.100 warns that `-C target-feature=+neon` names an unstable
feature on 32-bit ARM and "will become a hard error". The stable
alternatives were checked on 2026-11-16: `#[target_feature(enable =
"neon")]` is unstable on 32-bit ARM as well (E0658), and the
`thumbv7neon-unknown-linux-musleabihf` target is tier 3 (no prebuilt
standard library, nightly `build-std`, and Thumb code). But
`-C target-cpu=cortex-a9` alone now enables NEON: LLVM emits
`.fpu neon-fp16` and vectorizes as with `+neon`, and `asm!` accepts the
`q` registers. The flag was dropped; `cfg(neon_asm)` moved to
`.cargo/config.toml`. The armv7 test binary (`--profile profiling`,
`mister-linux-update,music`) built from the same source with the old and
the new flags:

| Check | Old flags (`+neon`) | New flags (`target-cpu` only) |
|---|---|---|
| `.text`, `.rodata` | 0x169addc, 0x197378 bytes | the same |
| Functions, disassembly compared (addresses and literal pools aside) | 27,253 | 27,253, all identical (two local copies of `decode_error_kind` swap their numbered names) |
| `bench_spans` system view, game list, Batocera list, grid (qemu-arm, ARM instructions per frame) | 20.82 M, 11.31 M, 25.55 M, 19.72 M | 20.83 M, 11.32 M, 25.54 M, 19.71 M |
| `bench_static_frame`, `bench_triangles` | 491.1 k, 103.51 M | 493.2 k, 103.51 M |
| rustc warnings "unstable feature specified" | 14 | 0 |

The qemu counts of two builds of identical code differ by up to 0.5 %
(run-to-run: allocation addresses and the random hash seeds). The worktrees
of `.claude/worktrees/` sit inside the main checkout, whose
`.cargo/config.toml` cargo merges too: a comparison there must set the
flags with `RUSTFLAGS`, which replaces every configuration file's.

### Memory traffic: opaque videos, alpha runs, flat texels, hidden layers, layer cache

The owner's cabinet theme (NeoGeo, Batocera dialect) lagged at
1920x1080 on its home: the system view plays the system's video in a
914x674 box. The commands of one frame (`MISTERSTATION_PERF_DUMP` on the
DE10-Nano) show where its 40-55 ms of drawing (both threads, the video
decoder sharing the cores) went, over the box only:

| Layer, in drawing order | Time per frame (both threads) |
|---|---|
| clear of the box (the video texture was not known opaque) | 4.9 ms |
| the video, 640x480 magnified to 914x674 (nearest), blended | 22-33 ms |
| the view's foreground, 1080x608 magnified over the screen, a transparent window where the video shows, blended | 19-25 ms |
| the text under the video | 1 ms |

The box is 2.4 MB of frame: on the DE10-Nano one pass over it (a
`memcpy` of its rows) takes 5.9 ms, and a second thread barely helps
(the two cores share the memory bus). Every pixel went through the NEON
blend twice (read the frame, blend, write it) although the video is
opaque and the foreground transparent over it. Five changes, each bit for
bit:

- **Opaque video pictures.** A texture created empty stayed "opacity
  unknown" whatever its updates. An update that rewrites every texel
  now decides alone (`Texture::covers`; for the textures a GPU holds as
  well): opaque when all the new texels are. A video picture (alpha 255
  from swscale) makes its texture opaque: the box is no longer cleared
  under it (the opaque-layer rule) and its rows are copied, not blended.
  Test `whole_updates_decide_the_opacity`.
- **Alpha runs** (`AlphaRuns`, `run_spans`): the second frame that draws
  an RGBA texture unchanged (neither opaque nor released; rasterizations
  outside a frame's prepare pass, such as the video key's second pass or
  a glow baking, never build them, so a texture updated on every frame
  never pays for them) records, per
  texel row, its runs of 8-texel groups that are all transparent, all
  opaque, or mixed (built from the texels once; dropped with the mip
  levels when they change; at most one run per 16 texels on average, else
  none: a sixteenth of the texels' memory at most, counted in `MaxVRAM`
  with the texture). Texels that do not qualify are remembered with
  their version and not scanned again until they change (before the
  2026-11-16 performance review, PERF-4, every frame drawing them
  scanned and allocated again: about 4 scans and 24 allocations per
  carbon carousel frame). The nearest loop of a clamped texture's base level
  maps a texel row's runs to pixel spans (the columns are monotonic: two
  binary searches per run): a transparent span is neither gathered nor
  touched (`mix` by 0 is the destination), an opaque one is copied when
  the color is opaque (`mix` by 255 is the source), the rest blended.
  Testing each chunk's alphas inside the NEON blend instead was measured
  and left out: moving the alphas from NEON to core registers costs more
  than it saves on translucent rows (`bench_over` on the DE10-Nano:
  3.3 / 5.2 / 10.2 ns per pixel for transparent, opaque and translucent
  chunks against 7.8 for the plain blend). Tests
  `alpha_runs_draw_what_the_general_loop_draws` (3,000 quads over
  textures of random runs, scaled, flipped, clipped, tinted, against the
  general loop) and `alpha_runs_wait_for_a_second_frame`.
  The motion frames' nearest loop (`moving_rows`: the quads that move at
  the ladder's Nearest, Axis and HalfNearest rungs) uses them too: each
  row gathers, tints and blends only the columns from the first to the
  last whose texel is not transparent (`visible`, then a binary search
  over the columns' texels, which are in order). art-book-next's system
  arts are parallelograms in 454x1080 pictures, a quarter of each texel
  row transparent at its ends; at HalfNearest its held carousel draws
  them with this loop. Test
  `moving_rows_skip_transparent_row_ends_as_without_runs`.
- **Flat texels** (`uniform_texel`): a clamped RGBA quad whose texels
  are all the same where it samples (at most 4,096 of them: a 1x1 texture
  stretched over the screen, a nine-patch's middle) is a solid color: the
  tinted texel, filled when opaque, else `over_const` (`mix` by its
  alpha, as `over`); `GL_LINEAR` between equal texels gives that texel
  (`lerp_channel(a, a, w)` is `a`). NeoGeo's game list starts with a 1x1
  texture over the whole screen; its menus with a 48x48 nine-patch
  stretched over 1126x812 pixels with `GL_LINEAR` (49 ms per frame
  before). A tiled (`GL_REPEAT`) texture of at most 4,096 texels, all
  the same, is one too, wherever it wraps: art-book-next draws its
  16x16 white `space.png` tiled and tinted to its background color
  over the whole screen and under its help bar, which the `GL_LINEAR`
  loop drew texel group by texel group (each group of eight pixels
  wrapping inside its 16-texel window, filtered one by one): on the
  board 70 ms of a 1080p repaint (38 ns per pixel, both threads) and
  20 to 26 ms of each half-size frame of its held carousel (42 to 53 ns
  per pixel), a fill now. Test
  `uniform_texels_draw_what_the_general_loop_draws` (a third of its
  quads tiled, over up to six tiles).
- **Hidden layers** (`covering`): in each band's piece of a dirty
  rectangle, the commands before the last one that writes every pixel
  there opaque (`Layer::Opaque` over the whole piece) are not drawn: that
  one overwrites them (the deferred clear already skipped the clear).
  Covered by the frame tests below (`layer_cache_draws_the_whole_frame`
  draws opaque layers over others, with and without the cache).
- **Layer cache** (`software/layer_cache.rs`, below).

Measured on the DE10-Nano, first the box alone (`bench_neogeo_home`: its
commands rebuilt, no decoder; the same frame hash in every case):

| Box of the NeoGeo home | One thread | Two threads | Video layer | Foreground layer |
|---|---|---|---|---|
| Before | 31.7 ms | 29.2 ms | 13.5 ms | 12.8 ms |
| Video known opaque | 23.7 ms | 23.0 ms | 7.0 ms | 12.9 ms |
| + alpha runs | 12.6 ms | 12.8 ms | 7.0 ms | 1.5 ms |

(the text under the video 2.1 ms; a `memcpy` of the box's rows 6.0 ms:
the video layer is now one pass over the box). Then the whole program,
FFmpeg build with `perf-stats`, the same scenario before and after on the
owner's cabinet home (NeoGeo, a system video playing on the home) and on
the reference fixture home with carbon; "ms" is the median time between
presented frames, CPU the process's (both cores: 200 %), "main" the
main thread's CPU per presented frame:

| Screen | 640x360 | 960x540 | 1920x1080 |
|---|---|---|---|
| NeoGeo home, video playing | 24 fps both; main 4.7 -> 4.6 ms | 24 fps both; main 11.4 -> 10.7 ms, CPU 113 -> 110 % | 50 -> 39.8 ms (19.8 -> 24.1 fps); main 27.3 -> 15.8 ms; CPU 147 -> 113 % (cores 76/73 -> 57/58 %) |
| NeoGeo carousel, held key | 33.3 ms both; CPU 88 -> 87 % | 33.3 ms both; CPU 136 -> 131 % | 50 -> 33.4 ms (17.5 -> 26.7 fps); main 29.7 -> 18.1 ms; CPU 151 -> 135 % |
| NeoGeo game list, video playing | 33.3 ms both; CPU 58 -> 54 % | 33.3 ms both; CPU 70 -> 57 % | 33.4 -> 33.3 ms; main 27.3 -> 15.5 ms; CPU 149 -> 94 % |
| NeoGeo main menu opening | main 13.2 -> 6.5 ms per frame (49.5 -> 60 fps) | main 19.1 -> 16.9 ms (33 -> 46 fps) | main 28.3 -> 24.1 ms (24 -> 28 fps) |
| carbon carousel, held key | 16.7 ms both | 16.7 ms both (44 -> 49 fps) | 66.8 -> 66.7 ms (13.3 -> 14.0 fps); main 55.2 -> 53.5 ms |
| carbon carousel, steps | 16.7 ms both | 16.7 ms both | 66.7 -> 50.2 ms |

Peak RSS: unchanged on NeoGeo (99.6 -> 100.3 MB at 1080p, 80.0 -> 79.2
at 960x540, 62.6 -> 62.7 at 640x360); on carbon at 1080p 24.5 -> 31.6 MB
(the layer cache's 8 MB buffer, freed after the animation). The carbon
carousel's layers all move with the systems: no change but the hidden
layers; its 66.7 ms (four refresh periods) are 43 ms of nearest loops
(the tiled background and the stretched center fade), 18 ms of
`GL_LINEAR` logos over both threads, and the copy to the framebuffer
(13 ms).

Band heights, NeoGeo and carbon at 1080p (`MISTERSTATION_PERF_BAND_PIXELS`,
a `perf-stats` knob removed on 2026-12-14 once the default was kept;
main thread CPU per frame on a held carousel key): 12 K pixels (6 rows)
21.0 and 59.6 ms, the default 48 K (25 rows) 18.1 and 53.5 ms, 192 K
(100 rows) 17.4 and 52.3 ms. Smaller bands cost their set-up again;
larger ones gain about 1 ms, within the runs' spread: the default stays.

#### Layer cache

While something moves over a still picture (a list scrolling over a
theme's background, a menu opening over a view, a carousel moving over a
static background), every frame repaints the moving area and draws the
layers under the moving element again, the same pixels each time. The
cache keeps what the first `len` commands of the display list draw over
black, in a frame-sized buffer, in up to eight rectangles; a later frame
whose first `len` commands are the same copies those pixels and draws the
rest of the list over them.

- **Same pixels.** A pixel's value after the first `len` commands
  depends only on them; the repaint itself saves it when it reaches
  command `len` (the pixels no command drew yet cleared first, as they
  would be). The cache is valid while every frame's common prefix with
  the previous one (`diff_rects`, which compares commands bit for bit,
  texture object and version included, as the dirty rectangles already
  rely on) is at least `len`; a shorter prefix or a forced repaint drops
  it. By induction its `len` commands are those it was saved from.
- **Pieces.** A dirty rectangle is cut into the parts the cache holds
  (copied) and the rest (drawn and saved on the way), at most 32 pieces
  per frame; overlapping copies are harmless (each repaints its pixels
  from the cache). A rectangle moving along an axis grows one cached
  rectangle (exact unions are merged).
- **Only where it pays.** A cache starts on the second frame in a row
  (up to three still frames between: a 24 or 30 frames per second video)
  that repaints an area where the commands the two frames kept draw
  more than about one plain layer (a scaled or filtered image counts
  twice), and enough of them: at least 40 K pixels of one plain layer
  (`MIN_WORK`, the area times its layers: 32 K pixels under 1.25 layers,
  the rule's floor before 2026-12-12, or a smaller area under more or
  filtered layers). Before, an area under 32 K pixels was always drawn:
  Alekfull-ARTFLIX's system view pulses a 180x89 logo and turns a play
  button (11,000 pixels) over two filtered full-screen pictures (four
  layers' worth), drawn again 30 times a second; their layers are now
  copied (on the DE10-Nano the pixels drawn a frame 137,000 -> 87,000
  and fan.py's work 15 -> 5.5 to 8.5 ms at the median, the [motion frame
  study's tenth
  round](../research/main-thread-motion-frame.md)). A cursor or a few
  glyphs over a background (a few thousand pixels) are still drawn.
  Once 128 K pixels were copied, the
  copies are timed against the saves (the time the bands spent drawing
  the layers they saved): if copying is not faster (a read of memory the
  CPU no longer has in its caches), the cache is dropped and not tried
  again until the layers under the animation change. The buffer is
  freed after four frames that neither copy from it nor save into it
  *and* two seconds (`KEEP`) since the last that did (a frame that saves
  uses it: an animation whose repaints come a few frames apart, such as a
  box shown every third frame, saves on one and copies on the next;
  counting the saves as idle freed the buffer in between and allocated it
  again, zeroed, at the next save: test `animated_frames_allocate_nothing`,
  the alloc guard). The two seconds are for the steps of a list: at ES's
  slow scroll tiers (a step every 500 ms, then every 114 ms) the main loop
  renders more than four still frames between two steps, so each step
  freed the buffer and the next one made it again, and the layers under
  the list were drawn and saved again instead of copied. The first touch
  of a frame-sized buffer is what costs: the armv7 build's libc is zig's,
  whose `calloc` is `malloc` and a `memset` of the whole block (the
  allocator serves blocks this large from `mmap`, unmapped at `free`), so
  `vec![0; pixels]` takes 2,000 page faults at 1080p, 40-65 ms of the main
  thread on the DE10-Nano (the 2026-11-21 board runs, game list scrolling:
  the frames that allocate the 8.3 MB block had 40-48 ms of main-thread
  time outside the pixel loops on carbon, carbon-2021, carbon-batocera,
  art-book-next and Alekfull-ARTFLIX, 64 ms on knulli, against 0-4 ms for
  the other frames). Kept, the buffer and the layers it holds (valid by
  the rule above while every frame shares the first `len` commands) serve
  the next step; the memory peak is the same (the buffer already existed
  during the animation), the buffer stays resident two seconds longer
  (the main loop renders at least every 250 ms, so the check runs
  without a timer). `--debug` logs each
  cache's start, rejection and release (`Layer cache: ...`). On the
  NeoGeo cabinet at 1080p: the main menu opening cached the 10 layers of
  the view under it (0.93 M pixels saved, 3.27 M copied); a single
  background layer under a game list was dropped by the timing (a copy
  at 21 ns per pixel against 7.4 to draw it).
- **Commands an opaque background hides** (`Backend::hidden_head`,
  `DisplayList::drop_head`). knulli's detailed game list draws the
  selected game's details (labels, rating stars: 17 commands) *before*
  its opaque full-screen background, which hides them (as in ES: the
  theme's `zIndex` order). They change with every game, so a row change
  shared a prefix of two commands with the frame before: the layer cache
  could never hold the background stack under the list and the fading
  image (6.3 M pixel-layers per row on the board, 117 ms), and the
  details' bounds made the dirty area larger than what changes. Before
  the software renderer draws a frame, `swap_buffers` now drops the
  commands before the last one that writes every pixel of the screen
  with a value independent of what is under it (`covering` over the
  screen, the test `repaint` already used to start its replay there):
  nothing they draw can show, so the frame's pixels are the same, and
  the list kept as the previous frame's is the one drawn. Not when the
  video key is one of them (the key's command stays where the compositor
  looks for it). GPU backends keep the list as recorded (the default
  `hidden_head` is 0). Cost: one walk of the commands per frame from the
  end, a rectangle comparison each (the `layer` test only for commands
  covering the screen), and a move of the list's head in place when
  something is dropped (no allocation). Test
  `layers_hidden_under_an_opaque_background_leave_the_cache_its_prefix`
  (knulli's detailed view: four games, the image fading in; every frame
  against the list as recorded drawn whole; the cache copies), bench
  `bench_knulli_row` (knulli's detailed view at 1080p rebuilt from the
  theme sweep's frames: 17 hidden details, the 11 background layers, the
  list, the game's image; the frame of a row change, one thread): 28.09 M
  ARMv7 instructions before, 22.57 M after (one instruction per
  translation block, as for `bench_half_frame`); x86 3.8 to 2.4 ms per
  frame over the row change and the image's fade. In the theme sweep's
  run at 1080p each row change now copies the 11 layers from the cache
  (`Copy(11)`; before, a common prefix of 2 and every layer drawn). Not
  changed: knulli's basic list moved by
  a held key repaints one frame every five to six frames (ES's key
  repeat), more than the cache's animation gap, so no cache starts there
  (165 K pixels per row at 1080p).
- **Memory, free when unused.** One buffer of the frame's size at most
  (8 MB at 1920x1080, 2 MB at 960x540, 0.9 MB at 640x360), allocated by
  the first frame that saves into it, freed after four rendered frames
  that did not copy from it (the frames the main loop still renders after
  an animation stops) or when its layers change. Not a texture: not
  counted in `MaxVRAM`, bounded by the screen instead.
- Tests: `layer_cache_draws_the_whole_frame` (400 frames for each band
  height of 1, 3, 7, 16, the default and the screen, on one and two
  threads: layers moving, fading, appearing, rotated, clipped; the layers
  under them changing color or texels; forced repaints; each frame
  compared with the whole list drawn over black), the same with the
  cache's own choices (`layer_cache_choices_change_no_pixel`), and
  `layer_cache_is_freed_when_idle`.

#### Bands copied to the hidden page as they are drawn (S1, 2026-11-30)

Bands keep each band's rows in the L2 cache from one layer to the next
(48 K pixels, 25 rows at 1920: the two threads' bands fit in the 512
KB). With one framebuffer page, copying a band as soon as it was drawn
would have shown in the refresh being scanned (a frame drawn in more
than a refresh tears at a moving line), so the copy stayed after the
frame. MiSTer's two UI pages removed that reason: the page written is
not the one shown. So (`renderer::software::stream`; S1 of a performance
study, not published, approved by the owner):

- **The band copy.** Before a frame is drawn, the surface is asked for
  the hidden page (`Surface::band_page`). The fbdev surface gives it
  only when the core already left it (`PageFlip::ready`: the status
  block's last table applied, no wait), the frame is copied as is
  (`Blitter::plain_origin`: 32 bits passed through, no rotation, no
  screen effect, the screen inside the window) and Main shows the
  framebuffer; with it come the rectangles the page needs
  (`PageFlip::plan`: this frame's and the previous one's). Each band is
  then copied into the page by the thread that drew it, right after
  drawing it (`stream::copy_band`, the NEON `copy_pixels`), its rows still
  in the L2 cache; the rows of the plan outside the dirty area are bands
  too, copied from the frame as they are. The frame is shown at its end
  as before (`band_page_done`: the table, the pacing). A page not free
  yet (a frame published less than a refresh after the previous one: a
  fast frame), a frame with a video key (its second pass changes the
  frame after the bands), screen effects, the official menu and the
  other surfaces keep the copy after the frame.
- **Streamed frames.** A frame repainting the whole screen right after
  another one did (`Streams::may_stream`; a view's first frame alone
  still goes into the frame) does not write the frame: each thread
  draws its bands into a band buffer of its own (the band's 192 KB, both
  in the L2 cache) and copies it into the page, then reuses it. The
  frame is then stale (`frame_is_prev`); a still frame leaves it so (the
  page holds the picture), the first frame that changes less than the
  whole screen repaints it whole (the path that follows the half-size
  frames), a capture draws it again first. The layer cache keeps the real
  common prefix of a stale frame (its pixels hold what the first
  commands draw, whatever the frame holds): it keeps working through the
  streamed frames, and after a half-size motion. Frames the half-size
  path takes (P1080-6) stay half-size: streamed frames are the
  whole-screen frames drawn at the full size.
- **The last layer fused into the copy.** When a streamed frame's list
  ends, over a band's rows, with one translucent layer of one color per
  row across the whole width and nothing over it (ES's view and launch
  fades, the `fade` carousel style outside its logos, the screensaver's
  dim; `stream::fuse_candidate`, `band_layer`), the band is drawn without
  it (`repaint` up to it) and the layer is applied to each row on its way to the
  page (`flat::apply_row`: the flat layers' own kernels on a row in the
  L1 cache). When the layer cache holds exactly what is under the layer
  over the whole band, nothing is drawn: each row goes from the cache
  through the layer into the page (`fused_from_cache`). Those copies are
  not timed as the cache's copies: reading the cache's rows is the read
  the page needs anyway. No new NEON kernel: a fused blend-and-store
  kernel would only save the row's pass in the L1 cache, unmeasured on
  the board.
- **M9 (does the layer cache hold the view under ES's fade?)**: yes,
  checked on the PC with carbon's system view at 1280x720 (the benchmark
  scene) under a black rectangle whose alpha changes every frame
  (`the_layer_cache_holds_the_view_under_a_fade`): the cache saves the
  view on the fade's third frame (its second frame with the same view)
  by its own area and cost rules, and from then on every streamed band
  goes from the cache through the fade to the page. A view that moves
  under the fade (a video, an animated element over the whole screen)
  shortens the cached prefix to the layers under it; the bands then draw
  the rest and fuse only the fade.
- **Same pixels.** `bands_copied_as_drawn_give_the_frame` replays random
  screens (backgrounds, turned and clipped layers, layers moving and
  fading, forced repaints, captures, fades over still and moving views,
  the layer cache forced on half of the runs) through the fbdev page flip
  (`PageFlip`) with bands of 1 to 57 rows on one and two threads, the
  core leaving the page before two frames in three: after every frame
  the page shown holds the whole list drawn over black, and nothing
  outside the screen is written. `whole_frames_in_a_row_are_streamed`
  checks the rule (the first whole frame into the frame, still frames,
  the whole repaint after, the buffers freed).
- **Memory, free when unused.** The band copy: none (a call to the
  surface per drawn frame, `None` without the two pages). Streamed
  frames: the two band buffers (2 x 192 KB at 1920x1080, one block from
  the pool, see below), made by the first streamed frame, freed four
  frames after the last.

Costs and gains (the board figures are the study's estimates, to measure
with the M2 probe below):

| | Today (measured on the board) | With S1 (estimated) |
|---|---|---|
| Copy of a 1080p frame into the page | 13 ms, main thread, from RAM (760 MB/s) | shared by the two threads, from the L2 (956 MB/s for one): 4.3 to 8.6 ms less on the frame's critical path |
| A whole-screen 1080p frame's own DDR traffic | about 25 MB (eviction, read, page store) | 8.3 MB (page store) |
| A fade frame over a still view (stage A's page off) | layer cache copy, fade pass, copy: about 29 to 40 ms | one pass cache to page: about 15 to 18 ms |

Measured on the PC (`bench_fade_frames`, ES's fade over carbon's system
view at 1280x720, the test profile, two threads; the PC's caches hold a
whole frame, so this shows the work saved, not the board's memory
traffic): 4.17 ms a frame with the copy after the frame, 3.32 ms with the
bands copied as drawn and the frames streamed (20 % less); 1,083 of the
1,121 fused bands went from the layer cache through the fade to the page.

M2 decides it: `examples/probe_band_copy.rs` (see "Board probes").

#### Large buffers from the kernel, populated ahead (S4, 2026-11-30)

The frame that made the layer cache's 8.3 MB took 2,025 page faults and
zig's `calloc` writing the block again: 40 to 65 ms of the main thread
(measured on the board), the first frame of every list hold, menu or
motion after a pause. So (`renderer::software::blocks`; the same study's
S4, approved by the owner):

- **From the kernel.** The layer cache, the half-size frame and the
  streamed frames' band buffers are `blocks::Buffer`s: from 256 KB, an
  anonymous mapping of their own (`sys::mmap::AnonMap`, zeroed by the
  kernel, written by nobody else); a `Vec` below.
- **Kept.** A buffer dropped gives its mapping to a pool of the main
  thread, which the next buffer of the same size takes with its pages
  present: the layer cache freed after an animation is made again
  without a fault. At most four blocks and two 1080p frames (16.6 MB),
  counted in `MaxVRAM` (`get_total_mem_usage`) and emptied first when the
  textures need the room (as the resident SVG rasters), unmapped ten
  seconds after their last use (checked on the frames the main loop
  renders, at least every 250 ms: no timer) and when a game starts
  (`window::deinit`).
- **Populated ahead.** When a frame repaints at least half of the screen
  (a view or a menu entered, a motion's first frame) and neither the
  layer cache nor the pool holds a frame-sized block, the helper thread
  maps one and makes its pages present between two jobs
  (`madvise(MADV_POPULATE_WRITE)`, Linux 5.14; on an older kernel the
  pages come at their first touch) and hands it back to the main
  thread's pool. A job given meanwhile waits for the block (about the
  time of a frame's copy, once per view entered).
- **Unsafe.** One `unsafe` block more in `sys/mmap.rs` (the `madvise`
  call: neither std nor rustix has a safe form, rustix's `madvise` is an
  `unsafe fn` too); the anonymous mapping reuses the file mappings'
  `mmap` block, and the slices of the mappings come from one shared
  block each (`Mapping::bytes`, `bytes_mut`).
- **Not done.** The texture blocks: texels are `Vec<u32>` in
  `renderer::Pixels`, made by the decoders and the image utilities in
  some twenty files; giving a texture evicted by `MaxVRAM` to the next
  one loaded means a texel storage of its own (a follow-up). The box
  cache's averages are many small blocks of varied sizes: not pooled.

| | Today | With S4 |
|---|---|---|
| First frame of a list hold or a menu (layer cache made) | 40 to 65 ms of main thread outside the pixel loops (measured on the board) | the faults on the helper, between frames: about 8 to 12 ms of the helper (estimated, M4); none when a block is pooled |
| `calloc` writing a fresh 8.3 MB block | part of the above | none |
| Memory | the cache's 8.3 MB during and 2 s after an animation | the same, plus up to 16.6 MB of free blocks for 10 s, counted in `MaxVRAM` |

Measured on the PC: in `bench_fade_frames` the frame that makes the
layer cache (the fade's third) takes 0 or 1 minor fault, the block having
been populated by the helper after the first frame (the band buffers'
first streamed frame takes their 96 faults: not populated ahead, 2 to 3
ms on the board by the measured rate). `probe_page_faults` on the PC (8.3
MB, release build): calloc then write 1.03 ms (glibc reuses its heap: no
fault), a fresh mapping written 0.93 ms (492 faults, transparent huge
pages), populated ahead 0.28 ms then written 0.17 ms with no fault,
populated on another thread 1.62 ms (thread start included), a reused
block 0.23 ms. The PC has neither zig's `calloc` nor the A9's fault cost:
the board's figures decide.

M4 decides it: `examples/probe_page_faults.rs` (see "Board probes").

On the board (2026-12-05, `/proc/<pid>/smaps`, 1920x1080): the first
frame after the start repaints the whole screen, so a frame-sized block
is populated then and unmapped about ten seconds later. carbon's RSS is
38.5 MB for the first 12 s, 28.7 MB after; a measure of the still
screen taken 5 s after the start (the campaigns' "RSS idle") counts the
block, 8 MB more than before S4 (27.6 MB on 2026-11-25). The same block
comes back for ten seconds after each view or menu entered; it is part
of every peak (VmHWM) that follows such a repaint.

#### Board probes (S1 and S4)

Two examples of the crate, built for the DE10-Nano with the renderer's
own kernels and run there by hand (MiSTerStation stopped):

```sh
CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
  --target armv7-unknown-linux-musleabihf --no-default-features \
  --example probe_band_copy --example probe_page_faults
# copy target/armv7-unknown-linux-musleabihf/release/examples/probe_* to the board
./probe_band_copy        # M2: writes test patterns into /dev/fb0's visible page
./probe_page_faults      # M4: memory only
```

`probe_band_copy` (M2) times, for the framebuffer's visible page at
1920x1080 32 bpp: today's copy of a whole frame from RAM by one thread
and by two, then 192 KB bands drawn and copied right away by one and by
two threads (the copy time is the difference with the bands drawn
alone). `probe_page_faults` (M4) times writing a fresh 8.3 MB buffer
made by `calloc`, by `mmap`, by `mmap` populated ahead (on this thread
and on another) and reused, with the faults the writing thread takes,
and the `munmap` of a written block. Their figures go in the tables
above.

### Rotated quads and gradients

The theme sweep's MiSTer pass[^es-reference] found two Batocera themes
spending most of their frames in the two loops the earlier passes left
alone, both measured on the PC with the `perf-stats` timers and one
frame's commands (`MISTERSTATION_PERF_DUMP`):

- **Hypermax-Plus-PixN's system view** redraws the whole screen every
  frame: its storyboards animate forever (`Animation-on.xml`: the
  wallpaper's scale, the character's scale and rotation, the logos'
  scale and position, the arrows), as Batocera's ES does on its GPU. Per
  frame: the wallpaper scaled over the screen (nearest), two overlays,
  the system's character (416x720) turned by up to -5.5 degrees, the
  carousel wheel's ten translucent logos (`logoRotation`, `GL_LINEAR`),
  a transparent rotated rectangle and the rotated "12 GAMES AVAILABLE"
  text: 4.3 M pixels, three quarters of the time in `triangle`, which
  tested every pixel of each triangle's bounding box (twice the quad's
  pixels), and computed per pixel the four color channels, the texture
  coordinates, the sample, the modulation and the blend factors' match.
- **knulli** puts three full-screen gradients over every view
  (`colorMask`, `colorTop`, `colorBottom`: `white.png` with
  `gradientType="vertical"`): corner colors that differ sent them to
  `rect_general`, 2.7 M pixels per full repaint (every screen change)
  and the list's rows under them when it scrolls.

Both now take loops that give the same pixels, bit for bit
(`software/triangle.rs`, `gradient_spans`):

- **Rotated quads** (`triangle::draw`; `triangle::general`, the former
  loop unchanged, stays the reference and the prepare pass):
  - *Row spans.* `RowBounds` writes the exact barycentric weights as
    linear functions of the pixel center (`f64`) and bounds, over the
    triangle's box, how far the reference's `f32` weights fall from them
    (the products' magnitudes times a few `f32` roundings, the area's own
    error, four times over). A row visits only the pixels whose exact
    weights are above minus that margin (plus a pixel each side): any
    other has an `f32` weight below 0, which the reference rejects.
    Inside the span, the pixels whose exact weights all exceed the margin
    are inside for sure and skip the test; the others run the
    reference's own test.
  - *Per triangle, not per pixel.* The weights of a row share its
    constants (`RowWeights`: the same operations in the same order); a
    flat gray (white: every image) interpolates each distinct channel
    value once, 0 staying 0; texture coordinates that are all 0 or 1
    (ES's images) are sums of weights (a product by 0 is a zero, adding a
    zero leaves the sum as it is but for the zero's sign, which the
    integer conversion ignores); coordinates proven within `2^30` use
    the `i32` conversion `math::to_i64` would; a white color leaves the
    texel as it is (`mul255(t, 255)` is `t`); `clamp(0, 255) as u32` is
    `(x as u32).min(255)` for every `f32`; texels stay packed; source-over
    is `over`. The loops are monomorphized per color (gray or any),
    coordinates (units or any) and sampling (nearest, small, `GL_LINEAR`)
    through traits whose methods are `#[inline(always)]`: a closure per
    pixel was not inlined on ARMv7 and reloaded every constant around a
    call per pixel.
  - *Nothing to draw.* A triangle whose vertices are all transparent,
    blended source-over, is skipped (`blend` returns on alpha 0): the
    rotated system info background.
- **Gradients** (`gradient_spans`, from `rect_spans`): a vertical
  gradient's rows are flat (`lerp_col(c, c, t)` is `c`), drawn as flat
  quads by the existing loops, a band per run of rows of the same color
  (1 to 3 rows at 720p); a horizontal gradient blended source-over,
  untextured or over one texel (`uniform_texel`), has the same sources
  on every row: computed once into the texel row, then blended over each
  row with the NEON `over`.

Tests: `rotated_quads_draw_what_the_general_loop_draws` (6,000 quads:
rotated by any angle and by ES's angles, scaled, free strips, slivers,
coordinates far off the screen, every texture kind, filter, color,
alpha and blend pair, against the reference, pixel for pixel),
`gradients_draw_what_the_general_loop_draws` (4,000 vertical and
horizontal gradients over one-color and random textures),
`integer_clamp_is_the_float_clamp`, `tinted_is_modulate`,
`packed_fetches_are_the_fetches`; `bench_triangles` (Hypermax's rotated
layers) prints the same frame hash on x86 and under qemu-arm. Whole
screens of knulli, carbon-batocera, ckau-book and Alekfull-ARTFLIX
(game list, options, main menu, system view; knulli's detailed and grid
lists) are identical between the two builds, except where an animation
is caught at another moment (the same binary differs from itself
there).

Measured (PC, 1280x720, software renderer, `perf-stats` build, medians
per presented frame, base commit against this one):

| Screen | Before | After |
|---|---|---|
| `bench_triangles` (one frame of Hypermax's rotated layers) | 244 M instructions (x86); 363-461 ms under qemu-arm | 124 M; 122 ms (3.0-3.8x) |
| Hypermax-Plus-PixN system view (PixelNostalgia, 2026) | `triangle` 29.8 ms, main thread 28.5 ms | 21.8 ms, 19.7 ms |
| Hypermax-Plus-PixN system view (RGS-MBU, 2025) | `triangle` 31.3 ms, main thread 22.3 ms | 20.7 ms, 16.7 ms |
| knulli screen changes (heaviest frames) | 59-138 ms, `general` 87-255 ms over two threads | 25-34 ms, `general` 0 |
| knulli basic list, Down held | 15.2 ms per frame, main thread 13.0 ms | 5.8 ms, 2.9 ms |

The PC gains less on rotated quads than ARMv7 does: x86 converts a
float to an integer with saturation in several instructions, ARMv7's
`vcvt` in one, and the per-pixel float work left is the reference's own
(two weights, the color, the coordinates). DE10-Nano estimate, from the
qemu-arm ratio and the MiSTer pass's timers: Hypermax's system view from
about 550 ms of `triangle` per frame over two threads to 150-180 ms, its
frames from about 190 ms to 70-90 ms at 1280x720 (5 to 11-14 frames per
second); knulli's screen changes, 740 ms of `general` over two threads,
become flat rows (`over_const`): with the other loops' board-to-PC
ratio (about 7), from 360-430 ms to about 120-150 ms, its list scroll
from 70 to about 25-30 ms. To be measured on the board (see the
[follow-ups](follow-ups.md)). Memory: none (the bounds and constants on
the stack; the horizontal gradient's row in the existing texel row
buffer).

### Rotated images: stepped texel coordinates (Hypermax-Plus-PixN, 2026-11-25)

Board data (DE10-Nano, 1080p, the menu core's half-size motion frames):
Hypermax-Plus-PixN's carousel at 5.8 frames per second (162 ms of work
per frame; the loops' sums over the two render threads: `triangle`
193 ms, `image_linear` 115 ms), its still system view rendering 31 to 59
frames in the idle window at 95 % CPU on both cores (every other theme:
no frame, 1 %), its list at 180 ms per frame. Reproduced on the PC with
the theme sweep (`MISTERSTATION_PERF_DUMP=20`, one frame's commands):

- **Why the still screen keeps rendering: it is not still.** The default
  `Animation on` subset (`Animation-on.xml`) gives the system view
  storyboards that `repeat="forever"`: `wallpaper1` scales from 1 to 1.2
  and back in 3.2 s (the whole screen changes with it), `char` scales and
  turns by -5.5 degrees in 0.9 s, `char1`, `logoz`, `logotype2`,
  `systemInfo` and `consoles` scale in 0.2 to 0.8 s, `logotype1` bounces,
  the arrows slide. Batocera's ES redraws the same frames at its refresh
  rate on a GPU; nothing is invalidated needlessly. Nothing cached can
  cover it either: the layer under every moving element, the wallpaper,
  moves itself, so each frame repaints all 1080p of it (and half-size
  frames are drawn since the second one). The frames come as fast as
  they are drawn, hence 95 % CPU; a cheaper frame raises the frame rate
  until the main loop's own pacing, it does not lower the CPU. The
  theme's `Animation off` subset stops it (see the MiSTer guide).
- **What takes the `triangle` path** (one frame at 1280x720: 21.8 ms of
  `triangle` and 7.9 ms of `image` on the PC, the dump's own times): the character (a 416x720 image
  turned by an animated angle, `GL_NEAREST`, two thirds transparent: 6 ms),
  the carousel wheel's logos (ten 238x119 images turned by
  `logoRotation`, 50 % alpha, `GL_LINEAR`: 14 ms), the system's logo
  (359x121, turned by -4 degrees: 1 ms), the "12 GAMES AVAILABLE" text
  (an alpha image and a glyph run, turned by -4 degrees) and a transparent
  rotated rectangle (skipped). The wallpaper and the two full-screen
  overlays (`player.png` half transparent, `fondos/batocera.png` mostly
  translucent) are axis-aligned images: the `image` and `image_linear`
  loops, which at half size filter 3 x 518,400 pixels per frame.
- **Why they cost so much.** Every pixel of a triangle evaluated three
  barycentric weights in `f32`, the texture coordinates from them, the
  four taps of `GL_LINEAR` (clamped or wrapped), the interpolation of the
  three equal vertex colors (a gray `c` becomes `c` or `c - 1` by the
  weights' rounding, one pixel in ten for random weights: even white
  images were multiplied by 254/255 on part of their pixels), the tint
  and the blend.

`software/triangle/affine.rs` takes the textured triangles of one flat
color (every image, rotated or sheared, and rotated text):

- **Same coverage.** The pixels drawn are those of the reference loop:
  the row spans of `RowBounds` and, for the pixels near an edge, the
  reference's own `f32` inside test, top-left ownership included.
- **Stepped coordinates.** The texel coordinates are an affine function of
  the pixel center, computed once per triangle in `f64` from `RowBounds`'
  exact weights; a row starts from the exact value at its first pixel and
  adds a constant step (an `i64` with 32 fraction bits: 2^-33 texel of
  rounding per pixel). The sampled texel is the one at those coordinates:
  `GL_LINEAR`'s 24.8 position (half a texel off) or the texel containing
  them.
- **Flat color is the color.** No interpolation of three equal colors: a
  white opaque color leaves the texel as it is, a white translucent one
  (the unselected logos) only scales its alpha, any other `tinted`.
- **Direct texel reads.** Where a row's taps all stay inside the level
  (checked at the row's ends: the coordinates are monotonic along it), a
  pixel loads its four texels (one for nearest) by index; a pixel whose
  texels are all transparent (the empty part of a sprite's box) is
  skipped before filter, tint and blend: its alpha is 0 and a source-over
  blend of it changes nothing. Alpha textures (text) and rows reaching
  the level's border take the clamped or wrapped fetch.
- **Not taken** (the reference's pixels, bit for bit): gradient colors,
  untextured triangles, a triangle too thin for row bounds, a texture
  coordinate equal at the three vertices (a row or a column of texels:
  on a texel's edge the reference's rounding chooses a neighbor row after
  row), a vertex beyond 4096 pixels, coordinates beyond 2^20 texels.

**Deviation from the reference loop, kept in the pixels.** A sample can
differ by one 1/256 step of its texel coordinates (the reference's `f32`
weights err by a few parts in 2^24 of the coordinate; it also truncates a
negative coordinate toward zero where this floors it), which `GL_LINEAR`
turns into at most three levels of a channel (two filtering steps and the
second one's weight); a nearest sample on a texel's edge, to within
1/1000 texel, picks either neighbor, as the reference's rounding does;
and a white color is white, not 254 on part of the pixels (the
reference's interpolation error). In the test about one pixel in a
hundred of the stepped triangles differs, by three levels at most, 22 in
1,531 quads on a texel's edge. `triangle::draw` of every other triangle
is still the reference's pixels bit for bit. ES's GL gives a flat color
exactly and a texel on an edge to either neighbor, so the stepped pixels
are no further from ES's than the reference loop's.

Tests: `rotated_quads_draw_what_the_general_loop_draws` compares the
draw with the reference loop on 6,000 random quads: bit for bit where
`triangle::draws_exactly`, to within three levels (six for the blend
pairs that multiply the difference) elsewhere, with the texel-edge pixels
checked in `f64` (`on_texel_edge`); `bench_triangles` asserts the same on
Hypermax's rotated layers. Benches: `triangles` (the rotated layers at
1280x720) and `half/hypermax` (`bench_half_hypermax`: the whole system
view as half-size frames at 1080p, textures at their drawn size: the
wallpaper, two overlays, the character, ten logos, the system's logo, text
and the console, on one thread; `BENCH_NO_AFFINE=1` keeps the reference
loop's pixel loop for a count to compare with). ARMv7 instructions per
frame under qemu-arm:

| Bench | Reference loop | Stepped |
|---|---|---|
| `triangles` (Hypermax's rotated layers, 1280x720) | 105.09 M | 45.93 M (-56 %) |
| `half/hypermax` (the system view as a half-size frame, 1080p) | 91.27 M | 55.47 M (-39 %) |

PC (`bench_triangles`, 1280x720, one thread): 17.7 ms to 8.1 ms. Of the
half-size frame's 55.5 M instructions about half (estimated from the `triangles` ratio) are still the rotated
images (the character's and the logos' pixels), the rest the three
full-screen images. Memory: none (the
coefficients and the row's counters on the stack). Free when unused: only
triangles of a rotated or sheared image take it. DE10-Nano estimate, from
the instruction counts: Hypermax's `triangle` loops from about 190 ms of a
half-size frame (sum of the two threads) to 80-90 ms, its carousel frames
from 162 ms to about 110-120 ms, if the loops' cycles per instruction stay
(to be measured on the board). What is left of the frame is the three
full-screen images' filter (`image_linear`, 115 ms: the box and bilinear
loops of the half-size frames), not specific to the theme.

### Idle screens and what a Hypermax frame costs (2026-11-27 review)

The question: which Batocera themes keep the DE10-Nano busy on a screen
where nothing should change, and why. Data: the board's 1080p campaign
(`scalar-none-p1`, the menu core, half-size motion frames, a Sinden
plugged; the sweep home, its games with generated videos), reproduced on
the PC (Xvfb, software renderer, 1920x1080, `MISTERSTATION_PERF_LOG` with
the timers, `MISTERSTATION_PERF_DUMP`; the PC draws full-size frames only,
and its process CPU includes SDL's llvmpipe threads, so its main-thread
time and frame counts are the figures to read). Each finding is tagged
"engine, general" (helps every theme taking the path) or "theme-specific"
(only the theme's files can change it).

**Still system view, board, 5 s with no input** (the other 18 themes of
the "main" run: 4 loop iterations a second at the 250 ms safety frame, 1 %
CPU):

| Theme | frames drawn | loop iterations a second | process CPU | what it is |
|---|---|---|---|---|
| Hypermax-Plus-PixN | 39 (7.7 fps) | 43 | 164 % | storyboards `repeat="forever"` (below): legitimate |
| carbon-batocera | 0 | **61** | 6.4 % | hidden async-pending images: spurious, fixed |
| canvas | 0 | **61** | 3 % | the same: spurious, fixed |
| knulli | 0 | 4 | 3 % | nothing |
| ckau-book, Alekfull-ARTFLIX | 0 / 27 fps | 4 / 27 | 70 % / 120 % | threads other than the main one (system videos, to confirm) and, for ARTFLIX, an animated background: theme-specific |

**Game lists with no input** (the 10 s before the next key; the board):
carbon-batocera 17 fps at 541 K pixels drawn and 157 K presented (127 %
CPU), knulli 20 fps of 800-pixel frames plus 2 to 3 frames a second of
810 K pixels (134 %), Hypermax 5 fps of 2.4 M pixels (154 %). None is a
redraw without a visible change:

* carbon-batocera's grid: Batocera's `animateColor` (`animateColorTime`
  750 ms) pulses the selected tile's color and the tile image's alpha every
  frame, a 448x351 area (the grid views of carbon-batocera and ckau-book).
  Legitimate, as Batocera draws it; theme-specific cost (a time of 0 stops
  it).
* knulli's grid: a 32x25 hidden-game icon whose opacity pulses
  (`repeat="forever"`): an 800-pixel dirty area, 6,400 pixels drawn, about
  0.6 ms a frame. Legitimate and cheap.
* knulli's and Hypermax's video previews: the 810,420 pixels are the video's
  box repainted for each picture (reproduced on the PC with generated
  videos: 30 frames a second of 810 K pixels and a `video-decoder` thread
  at 43 %). The theme gives the video `roundCorners` and `saturation`
  (Hypermax: `rotation` too), which the FPGA video layer cannot apply, so
  the pictures take the texture path. Batocera does the same on its GPU
  with shaders. The decoder threads are the likely rest of the process'
  134 % (the main thread uses 29 % and the frame's pixel loops 27 %; to
  confirm on the board, below). Theme-specific (a video without those
  effects stays on the layer, with no frame at all) and an engine follow-up
  (the layer cache for knulli's list background, ranked 4 in the
  2026-11-21 report).

**Why Hypermax redraws.** `Animation-on.xml` (the default `Animation`
subset) gives its system view 38 storyboards that repeat forever: the
wallpaper scales 1 to 1.2 and back in 3.2 s (the whole screen changes with
it), the character scales and turns, the logos, the arrows and the text
pulse. Batocera's ES animates the same, at the refresh rate on a GPU. Not
spurious; no cheaper redraw keeps its pixels while the wallpaper (the layer
under everything) moves, so every frame repaints the screen, and the frames
come as fast as they are drawn: a cheaper frame raises the frame rate, not
the idle CPU. `Animation off` (the theme's own subset) stops it.

**The frame, element by element** (the 1080p dump of one frame; the
board's half-size frames: 461 K pixels shown, 42 commands, 2.35 M pixels
drawn, five times the pixels shown; `image_linear` 133 ms and `triangle`
105 ms over the two threads, 130 ms a frame). ARMv7 instructions of one
steady half-size frame on one thread under qemu-arm, each layer alone
(`BENCH_ELEMENT=<i>` of `bench_half_hypermax`; every element alone also
holds about 1.1 M instructions of per-frame constant: the whole frame is
43.1 M, the elements' sum 56 M). Pixels at half size:

| Element | tag | pixels | instructions alone | after the chunked loop |
|---|---|---|---|---|
| wallpaper, opaque 1920x1080 scaled 1.0 to 1.2 (moves) | theme | 460 K | 7.45 M | 7.45 M |
| overlay `player.png`, 1920x1080 alpha, 1:1 (static) | theme | 518 K | 5.96 M | 5.96 M |
| overlay `fondos/batocera.png`, the same (static) | theme | 518 K | 5.96 M | 5.96 M |
| boxer, 624x1080 turned -5.5 degrees, nearest | engine | 170 K | 6.94 M | 5.27 M |
| ten carousel logos, 357x178 turned, alpha 0x80, `GL_LINEAR` (static) | engine | 16 K each | 25.6 M (2.4 to 2.8 M each) | 2.2 to 2.4 M each |
| system logo 539x181 turned -4 | engine | 24 K | 1.69 M | 1.54 M |
| turned text, 360x43 | engine | 4 K | 1.48 M | 1.49 M |
| console picture 480x261, 1:1 | | 31 K | 1.16 M | |

The three full-screen layers take 12 to 16 instructions a pixel (NEON
kernels, the box filter). The ten logos take 36 percent of the frame net of
the constant: 16 K pixels each at 160 instructions a pixel gross (about 90
net), ten times a full-screen pixel. Why a turned image costs that:

* The NEON kernels (`filter_windows`, `lerp_tint_over`, the box filter) need
  a texel window per group of pixels, which an axis-aligned quad has (its
  columns are constants of the row). A turned quad's texel position changes
  along both axes at every pixel, so every pixel is scalar: the stepped
  coordinate (an `i64`: shifts and adds in pairs on ARMv7), its 24.8
  conversion, four bounds-checked texel loads, three `lerp_texel` (about 12
  operations each), the alpha tint (`mul255`), the source-over `mix`
  (about 25) and the store: about 100 to 160 instructions.
* The bounding box is 1.3 times the covered pixels (82 K against 63 K at
  1080p for a logo turned 40 degrees); the row spans visit only covered
  pixels, so the box costs nothing per pixel. The per-triangle set-up
  (`RowBounds`, `f64`) repeats for each 25-row band of the repaint: about 3
  percent.
* `GL_LINEAR` plus alpha 0x80 is the full path: no opaque or transparent
  shortcut, but the logos' empty corners.

**Fixed (engine, general).**

1. **Hidden async-pending images no longer ask for frames**
   (`ImageComponent::update`; [frame elision](app-main.md)). A dynamic image
   starts its load at its first draw; one that is not visible is never
   drawn, stays pending, and asked for a frame on every loop. Found with a
   trace of the callers of `frame_elision::request` (a temporary
   `#[track_caller]` counter, not kept): 61 requests a second from this site
   in carbon-batocera's and canvas's system views (selector and cover images
   of a path no frame draws). Measured on the PC (loop iterations a second,
   still system view): carbon-batocera 61.2 to 3.8, canvas 61.4 to 4.0, the
   other themes measured (carbon-2021 to epicnoir, knulli, ckau-book,
   art-book-next: 3.8 to 4.0 before) unchanged, Hypermax unchanged (43: its
   storyboards). The board's main-thread CPU in that view: 34 to about 10 ms
   a second expected. Pixels: none changed (the frames dropped drew
   nothing); an image that becomes visible asks again on its next update.
   Test: `a_hidden_loading_image_asks_for_no_frames`.
2. **Turned images draw their interior in chunks** (`triangle/affine.rs`:
   `Linear` and `Nearest` as `Sources` of `over_span`, the span loop of the
   axis-aligned images). Eight pixels' texels are gathered, then filtered
   and tinted as a block the compiler vectorizes, then blended by the same
   `mix` and copy rules: every pixel is the one the per-pixel loop gave
   (`bench_triangles`' frame hash `19ced869efa627ee` before and after;
   `rotated_quads_draw_what_the_general_loop_draws` against the reference
   loop). Steady half-size frame of `half/hypermax` under qemu-arm: 43.1 M
   to 37.2 M instructions (-14 %); the boxer -24 %, a logo -14 %, the
   system logo -9 %; `bench_triangles` 4.6 to 3.2 ms on the PC. No `unsafe`.
   Themes that turn images: Hypermax (21 files with `logoRotation`, 48
   rotation properties), ckau-book (6 and 71), Alekfull-ARTFLIX (5 and 23),
   carbon-batocera (1 and 15), minimal (2), canvas (1), art-book-next and
   knulli (a few storyboard rotations). (`bench_triangles --ignored` without
   `BENCH_SPANS_ONLY` fails its three-level assertion on the PC, before this
   change as well.)

**Left, ranked** (estimates for the board; none measured):

| # | What | tag | Estimated gain | Themes |
|---|---|---|---|---|
| 1 | (Done, see "Kept sources of turned images" below.) A source cache for turned or filtered quads that do not change while what is under them moves: the ten logos are the same pixels every frame, only the wallpaper moves; keep each quad's filtered and tinted source (before the blend, so the blend's rounding is unchanged) and blend it 1:1 | engine, general | Hypermax's frame -30 % (about 125 to 90 ms: the logos' 25 M instructions become ten 1:1 blends of 16 K pixels) | every wheel carousel over moving content: Hypermax, Alekfull-ARTFLIX, ckau-book (animated system views); canvas, carbon-batocera, minimal only while something under their wheel moves |
| 2 | (Done, see "Kept box averages of still images" below.) The same for the static full-screen overlays of a half-size frame: keep the 2x2 box average of a 1920x1080 image drawn 1:1 (960x540, 2 MB) and blend that 1:1, for a quarter of the texture reads | engine, general | up to -20 % of Hypermax's frame if the board is memory-bound (8 MB read per overlay), -10 % if compute-bound | any theme with full-screen 1080p art under a full-screen motion: Hypermax; the sweep's other themes use 1280x720 art (a footprint of 1.33, not 2) |
| 3 | A rate for ambient animations (no input for a few seconds, nothing the user caused moves): at most N frames a second. **Rejected by the owner on 2026-11-27** (it changes the rendering completely; [decisions](../research/decisions.md)) | engine policy | Hypermax's and ARTFLIX's idle CPU in proportion to the rate (164 % to about 80 % at 4 fps) | themes with `repeat="forever"` storyboards on the system view: Hypermax (38), ckau-book (19), carbon-batocera (21 in its subsets), ARTFLIX (12), canvas (4), knulli (2) |
| 4 | (Already done before this review, see "knulli's game list and the layer cache" below.) The layer cache accepting knulli's list background | engine | knulli list rows 117 to about 20 ms | themes with stacked full-screen gradients |
| 5 | The wallpaper scaled 1.0 to 1.2 at half size: 1.7 to 2.0 texels a pixel, not the exact 2.0 of the box filter, so the general loops (`image_linear`, about 46 ms a layer over the two threads) | engine | nothing safe found: the NEON variants were slower on the board (2026-11-25) | Hypermax |

Theme-specific, with the change that would fix each:

* **Hypermax**: ship `Animation off` as the default (or without the
  wallpaper's `scale` storyboard): the system view then draws nothing, 164 %
  to 1 %; or keep the animations and merge the two full-screen overlays into
  one image (one of three full-screen layers fewer, about -15 % of the
  frame; the blend's rounding makes the pixels differ slightly), or ship the
  wallpaper and overlays at 960x540 for the half-size frames.
* **carbon-batocera, ckau-book** (grid `animateColor`): a time of 0 stops
  the pulse, saving about 60 ms a frame at 17 fps on the grid.
* **knulli, Hypermax, canvas video previews**: drop `roundCorners` and
  `saturation` from `md_video` so that the video stays on the FPGA layer:
  no UI frame per picture (810 K pixels at 3.5 fps removed) and no decode to
  texture.
* **ckau-book, Alekfull-ARTFLIX** system views: 70 % and 120 % of CPU in
  threads other than the main one: lighter or lower-resolution videos.

What the integrator should measure on the board: (1) carbon-batocera and
canvas, still system view: expect 4 loop iterations a second and about 1 %
CPU (before 61 and 6 %, 3 %); (2) Hypermax, still system view and list,
perf-stats timers: `triangle` 105 ms expected near 85 ms over the two
threads, 7.7 fps near 9 (instruction count -14 %, an estimate); (3)
knulli's and carbon-batocera's list idle: per-thread CPU
(`/proc/PID/task/*/stat`) and the compositor descriptor's `video.en`, to
confirm that the decoder threads and the texture path explain the 134 %
(`ls roms/*/media/*.mp4` on the sweep home); (4) Hypermax with `Animation
off`: the CPU floor of the theme; (5) the time to read 8 MB twice in a row,
to tell whether the full-screen layers are memory-bound (ranked 2).

**Measured on the board** (2026-11-27 evening; perf-stats builds of main
before, f3fdf16e, and after, 6d01bce5; the `frun.sh` run of the 1080p
campaign on the sweep home, two passes interleaved, the menu core, a pad
and two Sindens plugged with the driver running; medians of the phase):

| Theme, phase | before (two passes) | after (two passes) |
|---|---|---|
| carbon-batocera, still system view: process CPU | 5.5 %, 5.5 % | 1.8 %, 2.4 % |
| Hypermax, still system view: frames in 5 s | 29, 28 (5.6 fps) | 33, 33 (6.5 fps) |
| Hypermax, still system view: frame | 172, 173 ms | 152, 142 ms |
| Hypermax, still system view: `triangle` (two threads) | 126, 125 ms | 104, 104 ms |
| Hypermax, list held: fps | 8.3, 8.6 | 9.0, 8.8 |

Fix (1) confirmed: carbon-batocera's still view no longer spends CPU on
frames that change nothing. Fix (2) as estimated: `triangle` -17 %, the
still system view +16 % frames a second, at the same process CPU (about
155 %, the frames come as fast as they are drawn). knulli and carbon:
unchanged within the noise (their phases move by up to 20 % between
passes of the same binary). The absolute frame times are higher than the
campaign of 2026-11-25 (one Sinden): with two guns the driver keeps a core
18 to 38 % busy while MiSTerStation sleeps, and the frames share the two
cores with it. Runs: the `hm-*` runs of the board campaign notes (not
published).

### Kept sources of turned images (2026-11-27)

The first item ranked above: Hypermax-Plus-PixN's system view redraws the
whole screen on every frame (its wallpaper scales forever), and the
carousel wheel's ten logos (357x178, turned by `logoRotation`, alpha
0x80, `GL_LINEAR`) are drawn again each time with the same pixels: 36 % of
a half-size frame net of its constant, about 90 instructions per covered
pixel against 12 to 16 for the full-screen layers. Code:
`software/source_cache.rs`, its use in `triangle::draw` (`kept_sources`,
out of line, as `affine_sources` in `triangle/affine.rs`: the stepped
loop's own code is unchanged) and `Texture::id`.

- **What is kept.** For each triangle of a turned image drawn by the
  stepped loop (`affine`, see "Rotated images: stepped texel
  coordinates"), blended source-over, of one flat color, whose box holds
  at least 64 pixels: the source of every pixel of each of its rows
  (filtered and tinted, before the blend) in screen space, with each
  row's span (`[x0, x1)`), its interior (`[i0, i1)`, every pixel inside,
  blended in chunks when the loop takes them in chunks) and its edges
  (blended one by one; a pixel the reference's inside test leaves out
  has a source of 0, which source-over leaves as it is). A frame drawing
  the triangle again blends those sources 1:1 with `over` and
  `over_span`, as the stepped loop blends what it computes: no texel
  read, no filter, no tint, no row bounds.
- **The key.** What the sources depend on, compared bit for bit: the
  three vertices (positions, texture coordinates, color), the triangle's
  box within its clip (`[x0, x1) x [y0, y1)`: it decides the row spans
  and where each row's stepping starts, so a band or a dirty rectangle
  cutting the triangle has its own key), the texture (a number no other
  texture of the process has, `Texture::id`, and its version: an
  address can be reused once a texture is dropped), the sampled level's
  size (the mip level chosen, also by a half-size frame's
  `built_mips`), the filter, the wrapping and the kind of texels. The
  blend (source-over only) and the flat color are checked before.
  Anything else changing (a texture update, a turn, a tint, a clip, a
  half-size frame's halved vertices, another band height) gives another
  key: the triangle is drawn as before.
- **Only what repeats.** A frame remembers the hashes of the keys it drew
  without finding them (256 at most, on the stack); a triangle drawn with
  a key the frame before drew is kept: its sources are computed into the
  cache, then blended from there; the frames after only blend. An
  animated image (Hypermax's boxer, its pulsing system logo and text)
  never repeats and never allocates. A triangle that does not take the
  stepped loop is remembered without sources (drawn as before).
- **Bands and the helper thread.** The slots are behind a mutex held only
  to find, take and give back a slot: the thread drawing a triangle takes
  the slot's buffers out, fills or blends them outside the lock and gives
  them back. A band draws a triangle with its own box, so the two threads
  never want the same slot (one found taken is drawn as before). No
  `unsafe`.
- **Memory.** At most 2 MB of sources and row descriptions (`CAP_BYTES`)
  and 256 triangles; a new triangle only takes the room of those not
  drawn in this frame or the one before (when the images on screen need
  more than the cap, the first ones are kept and the others drawn as
  before, frame after frame: no thrashing); a triangle not drawn for four
  frames gives its slot and buffers to the next one; everything is freed
  by the first frame after four frames in a row without a use (the frames
  the main loop still renders after the animation stops), and nothing is
  allocated before a triangle repeats. Hypermax's half-size frame keeps
  685 KB (63 triangles: the ten logos' two triangles in each 51-row band
  they cross). Not counted under `MaxVRAM`
  (which counts textures): a fixed cap, like the layer cache's frame.
- **Not kept.** Axis-aligned quads (their loops already run at 12 to 16
  instructions a pixel with the NEON kernels), triangles of gradient
  colors or other blends, the reference loop (`BENCH_NO_AFFINE`), the
  offscreen rasterizations (glow baking, the video key's white pass, the
  prepare pass).

**Same pixels, the proofs.** `bench_triangles` prints the frame hash
`19ced869efa627ee` with and without `BENCH_SOURCE_CACHE=1` (from its third
frame every turned layer is blended from the cache), on x86 and under
qemu-arm; `turned_layers_from_kept_sources_are_the_frame_drawn_without`
draws that scene over a background changing every frame, with and without
the cache, four frames, equal bit for bit;
`kept_sources_draw_what_the_stepped_loop_draws` (and its half-size and
two-thread variants) runs two backends, one with the cache switched off,
through 32 frames of a scene with every kind of turned image (filtered and
nearest, white, faded and tinted colors, a tiled texture, alpha texels,
cut by a clip and by the screen's edge) while the wallpaper moves, then
stands still under a small square moving over a logo (partial repaints
cutting it), then moves again, with the logos' texels updated, one turned,
one tinted and one clipped differently along the way: the full-size and
the half-size frames are equal after every frame, with one thread and the
default bands, and with bands of 7 rows drawn by the helper thread;
`bands_and_the_helper_thread_draw_the_whole_repaint` now includes the
rotated scene and draws each case three times with a cache (seen, filled,
blended) against the whole rasterization;
`a_triangle_is_kept_from_its_second_frame`, `unused_sources_are_freed`
and `kept_sources_stay_within_the_cap` (eight 400x300 images at 1280x720,
more than the cap: within it, filled once, every pixel as without the
cache).

**The bench.** `bench_half_hypermax` drew the same list on every frame;
it now cycles through eight moments of the storyboards (the wallpaper
scaling 1.0 to 1.175, the boxer turning and scaling, the system's logo and
the text pulsing; the carousel's logos still), after three warm-up frames
(the full-size one and two half-size ones), so that the insn guard's
`half/hypermax` counts a steady frame of the animation instead of the
first half-size frame (55.5 M in the guard's baseline, its first-frame
costs included).

**Measured** (ARMv7 instructions of one steady half-size frame of
`bench_half_hypermax` on one thread under qemu-arm, insn guard; each
element alone with `BENCH_ELEMENT`, which includes about 1.0 M of per-frame
constant; the bench's frame before the change and after it):

| Element | before | after |
|---|---|---|
| whole frame (`half/hypermax`) | 37,646,708 | 26,562,768 (-29.4 %) |
| 0 wallpaper (moves) | 7,851,791 | 7,853,450 |
| 1, 2 overlays | 5,958,521, 5,958,638 | 5,961,331, 5,961,309 |
| 3 boxer (turns: never kept) | 5,281,758 | 5,296,771 (+0.3 %: a lookup per band) |
| 4 to 13 the carousel's logos (still: kept) | 1,969,186 to 2,422,048, 21.53 M in all | 1,010,244 to 1,063,886, 10.39 M in all |
| 14 system logo (pulses: never kept) | 1,566,547 | 1,572,045 |
| 15 text (pulses: never kept) | 1,527,763 | 1,537,249 |
| 16 console (axis-aligned) | 1,166,099 | 1,168,459 |

A logo now costs its 1:1 blend, 30 to 60 K instructions net of the
constant (2 to 4 a pixel) instead of 1.0 to 1.4 M; the elements that
move pay the lookup that misses (about 500 instructions per triangle and
band); the others are unchanged but for the bench's own line of output
(about 2 K). The other benches (`spans/system view`, `spans/game list`,
`spans/batocera game list`, `spans/game grid`, `video_update/rgba`,
`video_update/argb`; no turned image): 15,083,536 / 11,110,518 /
25,080,999 / 12,410,863 / 1,008,934 / 172,375 before, 15,095,338 /
11,124,991 / 25,103,943 / 12,401,824 / 1,006,158 / 169,335 after (the
run-to-run spread of the qemu counts); `triangles` (Hypermax's turned
layers drawn without a cache) 36,196,292 and 36,198,756. A first version
that also moved the stepped loop's range check into a shared function
cost `triangles` 0.3 % and the boxer 1.3 %: the loop was put back as it
was. The guard's `allocations` test (animated frames allocate nothing)
passes. PC (x86, loaded machine): `bench_triangles` 3.24 ms per frame
without the cache, 1.33 with it (ten frames, the first two filling).

DE10-Nano estimate, if the cycles follow the instructions: Hypermax's
half-size frame from about 130 ms of the two threads' work to about 92 ms
(the review's 7.7 frames a second to about 10.5; its still system view
keeps rendering as fast as it draws, its CPU unchanged). The blend reads
the kept sources in order (685 KB a frame, one pass) where the loop read
four texels a pixel along a turned line: the board may gain more than the
count says; to be measured (`perf-stats`, `triangle` and frame times).

**Themes that benefit**: the turned images that stay still while what is
under or over them moves. Of the sweep's themes that turn images
(`logoRotation` and `rotation`): Hypermax-Plus-PixN (its wheel over the
forever storyboards: every frame), ckau-book and Alekfull-ARTFLIX (turned
images on animated system views), and carbon-batocera, minimal and canvas
while something moves under their wheel (a video, a fade, a storyboard).
Not while the wheel itself scrolls (the logos move: new keys every
frame), nor the images whose own storyboard turns or scales them.

Left uncertain, for the board: the time per frame (the counts above are
instructions); whether the mutex taken twice per kept triangle and band
costs anything when the two threads draw (uncontended: each band its own
slots); the memory at 1080p full-size frames (the logos at four times the
pixels: about 2.7 MB, more than the cap: the first triangles are kept, the
rest drawn as before) and at 1280x720 (about 1.1 MB).

### knulli's game list and the layer cache (2026-11-27 check)

The review's fourth item came from the 2026-11-21 campaign report
("knulli 117 ms, 6.3 M pixel-layers a row, the layer cache rejects its
background"). Checked against the board's frame logs and on the PC
(Xvfb, software renderer, 1920x1080, the sweep home with and without
videos, `--debug` for the cache's log lines), it was already fixed
before the review, and no further change to the cache pays.

**What the 117 ms was.** The list phase's median (Down held 2.5 s on
the game list, the detailed view with the game's video, MiSTer mode)
mixes three kinds of frames. Board frame logs, frames of the list phase
by kind, median frame time and pixels drawn:

| Build (run) | row changes | video pictures | first row change of the burst |
|---|---|---|---|
| c0216bec (2026-11-21, `main`) | 16: 12.4 ms, 503 K drawn | 39: 130.6 ms, **6.26 M** drawn on 810 K shown | 172 ms, 11.0 M drawn |
| f3fdf16e (2026-11-27, `hm-before`, two passes) | 8 and 9: 11.8 and 11.0 ms | 35 and 40: 84 and 80 ms, **810 K** drawn | 226 ms (second pass), 7.5 M drawn |
| 6d01bce5 (2026-11-27, `hm-after`, two passes) | 5 and 9: 7.8 and 10.4 ms, 221 and 317 K drawn | 4 and 39: 91 and 72 ms, **810 K** drawn | 184 and 220 ms, 7.5-8.3 M drawn |

The 117 ms were the video's pictures: each repainted its 810 K-pixel
box with the 7.7 layers under it. Since the 2026-11-23 and 2026-11-25
changes ("Commands an opaque background hides", which keeps the common
prefix past the hidden details, and the buffer kept between the steps
of a list) a picture draws the video alone; the rows already took 11 to
12 ms and take 8 to 10 now, copying the 11 background layers (`Copy(11)`
on the PC: "Layer cache: the first 11 layers", no rejection by the
timing in any run). The video pictures' 72 to 91 ms are the video's own
`GL_LINEAR` scaling (`image_linear`) while the decoder threads share the
cores: theme-specific (`roundCorners` and `saturation` keep the picture
off the FPGA video layer, see "Idle screens" above), not the cache.

**What the cache still refuses, and why it stays so.**

* The first row change of a burst (7.5 to 8.3 M pixels drawn on 1.8 M
  shown, about 200 ms on the board): the cache holds only the rectangles
  repainted before (the video's box); a row change dirties the list and
  the details, which no frame drew since the layers last changed, so they
  are drawn and saved. Holding the whole screen's background would mean
  drawing it whole once (11 layers over 2 M pixels) for a gain on that
  one frame.
* knulli's basic view (no image fading in) stepped one row at a time or
  at ES's 114 ms scroll tier: the repaints come more than
  `ANIMATION_GAP` frames apart, so no cache starts (PC: 0.88 to 1.0 M
  pixels drawn for each 165 K-pixel step, about 0.6 M with the cache's
  copy). Letting the cache start on such steps would save about 0.35 M
  pixel-layers a step, an estimated 4 to 7 ms on the board, against the
  40 to 65 ms the first touch of the 8 MB buffer costs the main thread
  (see "Layer cache"): it pays back only after ten steps or more, and ES's
  fastest tier (a step every frame) already starts the cache. Not done.

Not measured on the board: the basic view's step time (the campaign runs
the automatic view, detailed with videos).

### Kept box averages of still images (2026-11-28)

The second item ranked above. Hypermax-Plus-PixN's half-size frames draw
two still full-screen overlays (`player.png`, `fondos/batocera.png`,
1920x1080 with alpha) at their size: the 2x2 box filter reads their 8 MB
of texels each, on every frame, for the same averages (5.96 M ARMv7
instructions an overlay). Code: `software/box_cache.rs`, its call in
`half_frame` (`half.rs`, before the bands) and in the box filter
(`box_filter::draw`'s `kept`, `kept_row`).

- **What is kept: texture space, not screen space.** For a texture, the
  box filter's value of each pair of texel columns `ox + 2i`, `ox + 2i + 1`
  and rows `oy + 2j`, `oy + 2j + 1` (`average(average(a, b), average(c,
  d))`, the expression of its runs at the weight 128), over the window
  of pairs a quad samples: a quarter of the texels (960x540 for a
  1920x1080 image, 2 MB). `ox`, `oy` is the parity of the pairs: even for
  an image on an even 1080p pixel, odd for one on an odd pixel, the
  pixel counted from the half-size frame's origin: the inside of a
  Sinden border when the display shows the border itself (an image at
  its size on pixel 39 of a 39-pixel border takes the even parity, one on
  pixel 0 the odd one). Inside a Sinden border the UI is scaled into the
  border's inside (the screen margin, below): a full-screen image is no
  longer drawn at its size, never at the weight 128, and keeps no
  averages (test `nothing_is_kept_for_images_shrunk_inside_a_border`).
  Because the averages belong to the
  texture and not to a place on the screen, a band, a dirty rectangle, a
  clip or a tiled texture (carbon's fiber: a 16x16 window read by every
  run of 16 pixels) reads them wherever it cuts the image.
- **Where they are read.** The box filter, for each pixel row at the
  weight 128 (the texel rows `y0`, `y0 + 1`) whose pair has the parity
  and lies in the window: each run of consecutive pairs of the parity in
  the window is copied from the averages, the other columns (an edge
  clamped, a tile's seam, pairs of the other parity) filtered from the
  texels as before; then the row is tinted and blended by the same calls
  as the other rows. A row of one run that is neither tinted nor written
  straight into the frame (an overlay) is blended from the averages
  directly (`over` over 960 sources: no copy; tinted, through the row
  buffer), except where they are transparent: the averages keep each
  row's spans of whole groups of eight transparent averages (alpha 0,
  found once when they are computed: `clear_spans`, at most an eighth of
  their bytes, beside the cap), and the row blends only the rest
  (`AveragesRow::drawn`): a transparent source blended source-over leaves
  the pixel as it is, tinted or not (`over_span` skips it), so the pixels
  are the same. carbon-batocera's `backfade.png` (1920x1080 over its
  system view, its middle transparent: 1,017,275 of its 2,073,600
  texels) is half skipped; Hypermax-Plus-PixN's overlays too (insn guard
  `half/hypermax` 21,348,994 to 20,918,318, -2.0 %). Rows off the weight 128
  (an image a quarter pixel off) and quads the box filter does not take
  are drawn as before.
- **The key.** The texture's `Texture::id` (no other texture of the
  process has it: an address reused after a texture is dropped is
  another id) and version (an update), the sampled level's size (a mip
  level built since), the parity and the window. Looked up per quad and
  band by id, version and level; the parity and the window are checked
  per row and run.
- **Only still images, only what repeats.** Before the bands of a
  half-size frame (`BoxCache::frame`, on the main thread after the
  prepare pass), the halved list's quads that the box filter takes
  (`box_texels`: the same test as `half_frame_box`) and that draw at
  least `MIN_PIXELS` give their window (from the taps of the quad's first
  and last columns and rows: a constant cost per quad; the commands the
  box filter never takes, font atlases among them, and the quads of
  several colors or under the minimum area are skipped before any
  set-up); a window the frame before also drew (64 hashes remembered
  per frame, on the stack) is kept: its
  averages are computed then, and read by this frame's bands and the
  next frames'. The bands and the helper thread only read them: no lock.
  An image that moves by an odd pixel, is partly off the screen and
  moves, or is updated, samples another window or version: nothing kept
  until it holds still for two frames. One window per texture and frame
  (when one texture is drawn twice, the second quad reads what the
  first one's window covers).
- **The minimum: 64x64 half-size pixels** (`MIN_PIXELS`, a 128x128 image
  at 1080p). Below it the box filter costs less than about 25 K
  instructions a frame (6 a pixel) and the averages save a fraction of
  that, near what setting up the quad's window (once per frame) and the
  lookup (per band) cost; it also bounds the textures one frame can
  keep.
- **The cap: 6.2 MB, a fixed cap** (`CAP_BYTES`: three full-screen images
  of a 1080p screen at half size) and 16 textures. Not counted under
  `MaxVRAM`: the averages exist only while the screen moves (like the
  half-size buffer and the layer cache's frame, which are fixed too);
  counting them there would make the texture manager unload textures
  (reloads from the SD card) for a copy freed a few frames after the
  motion. When the images need more, the first ones keep their averages
  and the others are drawn as before, frame after frame (a new window
  only takes the room of averages not drawn this frame or the one
  before: no thrashing). Hypermax's system view keeps its two overlays
  and its console picture: 4.27 MB (4,272,000 bytes; nothing inside a
  Sinden border, where the UI is drawn scaled).
- **Free when unused.** Nothing allocated before an image repeats in two
  half-size frames; averages not drawn for four half-size frames are
  freed, and all of them with the half-size buffer, after four frames at
  the full size (`Motion::full_frame`). Steady frames allocate nothing
  (test `half_size_frames_allocate_nothing`, `perf-stats`, in the guard's
  allocation list).

**Same pixels, the proofs.** The averages are the values `fill_run`
computes at the weight 128, and every row is tinted and blended by the
calls it had: the half-size frames are those drawn without the cache, bit
for bit. `bench_half_hypermax` prints the hash of its last half-size frame
with `BENCH_HASH=1`: `684940fa2c34c474` with and without
`BENCH_NO_BOX_CACHE=1` on x86, `051bbb046194fba0` both ways under qemu-arm
(the NEON kernels; three textures, 4,272,000 bytes kept). The
characterization tests (`box_cache/tests.rs`) run two backends, one with
the cache switched off, through 60 frames of a scene with every kind of
still image the box filter draws (a full-screen overlay with alpha drawn
upside down as ES does, an opaque image of odd size on an odd pixel with
its last column and row clamped, written straight into the frame, a
tinted and faded one of odd size, a tiled 32x32 texture, a clipped image)
over a background changing every frame, with, along the way: the
overlay's texels updated where nothing covers them (its version), the
tinted image dropped and another one made in its place (its id; perhaps
the same address), the opaque image moved by two pixels (same window,
still read), then by one across and one down (the other parity: kept
again), the clip moved within a half-size pixel (same window) and by
nine pixels (another window), a bar moving over still images (partial
repaints of a third of the screen), the motion ending (the averages
freed) and starting again: the full-size and half-size frames are equal
after every frame, with one thread, with bands of 7 rows on the helper
thread, and inside a 5-pixel border (`kept_averages_draw_what_the_box_filter_draws`
and its two variants; at least 11 fills and 30 frames of rows read).
Each test was checked to fail when the averages are wrong by one bit,
when the lookup ignores the version, or when the parity is not checked.
`averages_are_kept_once_repeated_within_the_cap_and_freed` (fourteen
960x540 images: nothing on the first frame, twelve kept within the cap,
filled once, the others drawn as before, freed after four frames
unused) and `small_and_moving_images_are_not_kept`. The existing tests
(`half_frames_are_the_list_drawn_at_half_the_size`, the carousels
against the bilinear filter, `box_filtered_quads_draw_what_the_general_loop_draws`)
pass unchanged.

**Measured** (ARMv7 instructions of one steady half-size frame on one
thread under qemu-arm, insn guard; elements alone with `BENCH_ELEMENT`,
about 1.0 M of per-frame constant included):

| Bench (insn guard key) | before | after |
|---|---|---|
| `half/hypermax` (steady frame) | 26,562,693 | 21,348,486 (-19.6 %) |
| `BENCH_ELEMENT=1`, overlay `player.png` | 5,961,196 | 3,432,127 |
| `BENCH_ELEMENT=2`, overlay `fondos/batocera.png` | 5,961,421 | 3,432,020 |
| `BENCH_ELEMENT=16`, console picture 480x261 | 1,168,582 | 1,027,588 |
| `half/batocera slide` (warmed up: `backfade.png` kept) | 20,226,283 | 17,694,625 (-12.5 %) |
| `half/carousel` (first half-size frame: nothing kept yet) | 12,800,673 | 12,856,493 (+0.44 %) |
| `half/carbon slide` (first frame of the slide: nothing kept yet) | 26,134,379 | 26,274,770 (+0.54 %) |
| `half/art-book slide` (nothing at two texels a pixel) | 8,643,737 | 8,647,177 |
| `spans/system view` | 15,088,836 | 15,077,574 |
| `spans/game list` | 11,127,861 | 11,014,682 |
| `spans/batocera game list` | 25,114,021 | 25,146,046 |
| `spans/game grid` | 12,416,620 | 12,402,412 |

An overlay now costs 2.43 M instructions net of the constant instead of
4.96 M (-51 %): its 518 K pixels blended from the averages (`over`, about
4.7 instructions a pixel) where the box filter read four texels, averaged
them and blended. Counted on one machine, before on af6c3b84 and after on
the change (main's commits between them touch documents and tests only); PC (x86, a loaded machine, 40 frames):
`bench_half_hypermax` 9.5 to 9.9 ms a frame with `BENCH_NO_BOX_CACHE=1`,
7.4 to 7.8 ms without.

What it costs where it does not apply: the frames that keep nothing yet
pay the walk of the halved list (`half/carousel` and `half/carbon slide`
count the first half-size frame of their motion: +0.44 % and +0.54 %);
the frames without half-size frames draw as before (`spans/*`, within
the run-to-run spread). A first version cost `spans/game list` +2.0 %,
`spans/batocera game list` +1.0 %, `half/carousel` +1.5 % and
`half/carbon slide` +2.0 % (the kept rows' branch inside the box
filter's row loop, `half_frame_box` inlined, every column's taps for the
window, the glyphs' quads set up): the kept rows moved to a loop of
their own (`kept_rows`, out of line) and `half_frame_box` out of line,
the window taken from the quad's ends, and the commands and quads the
box filter never takes skipped before any set-up.

DE10-Nano estimate, if the cycles follow the instructions: Hypermax's half-size frame
-19.6 % of its instructions, and 12 MB fewer texel reads a frame (the two
overlays read 2 MB of averages each instead of 8 MB of texels, the console
picture a quarter of its own): from the about 92 ms of two threads' work
estimated after the source cache (see "Kept sources of turned images") to
about 74 ms, more if the overlays were memory-bound; carbon-batocera's
carousel (57.9 ms of work measured on 2026-11-25) about -12 % while it
slides.

**Themes that benefit**: still images drawn at their 1080p size on whole
pixels (the box filter's case) during a full-screen motion that does not
move them. Hypermax-Plus-PixN's system view (two overlays and the
console picture, on every frame: its wallpaper scales forever);
carbon-batocera's `backfade.png` (1920x1080, still) during its
carousel slide (`half/batocera slide`, below); carbon's and
carbon-2021's carbon fiber (32x32 tiled: a 16x16 window, read by every
16-pixel run) on the frames where it keeps the parity of the frame
before (their slide moves it); the sweep's other themes draw 1280x720
full-screen art (a footprint of 1.33, not the box filter's 2): nothing
to keep, and nothing kept.

Left for the board: the time per frame (`perf-stats`, `image_linear`
and the frame times on Hypermax's still system view, before and after),
which tells whether the overlays were memory-bound (the estimate's
upper end) or compute-bound; the first frame that keeps an overlay
pays its 2 MB of fresh pages (about 500 page faults, 10 to 15 ms on the
board by the layer cache's measurements) once per motion.

#### carbon's list phase in the board's before/after runs (2026-11-28 check)

The board's interleaved runs of af6c3b84 ("cache") and c6295625 ("box",
this change), `frun.sh` at 1920x1080 on the menu core, differed on
carbon's list phase in both passes: "cache" presented about 140 frames,
something scrolling about 20 frames a second for 6 s, "box" about 62
frames, 2 s of scrolling. Hypermax and carbon-batocera did not differ.
The change altered no behavior: the two builds were not on the same game
list.

- **The carousel stopped on another system.** `frun.sh` holds Right
  2.5 s on the system view. The carousel uses ES's slow scroll tiers
  (`LIST_SCROLL_STYLE_SLOW`[^es-ilist]): a move at the press, one at
  500 ms, then one every 200 ms, so its 12th move falls at exactly
  2,500 ms of updates. ES's loop parses the events before its update, so
  the updates a hold gets run from the frame before the press to the
  last frame that started before the release: a 2.5 s hold makes the
  12th move or not depending on where the frames fall. The sweep's home
  has seven systems (Arcade, Mega Drive, NES, PlayStation, Super
  Nintendo, All Games, Favorites, checked on the PC): 11 moves end on
  Super Nintendo (12 games), 12 moves on All Games (60). The carousel's
  settled 1080p frame shows it: 4,336,687 pixels drawn in both "cache"
  runs and in the earlier build's run (hm-after), 4,342,363 in both
  "box" runs. The frames are paced on the menu core's refresh and each
  build's frame costs repeat from run to run, so each build fell on the
  same side every time; any change of the frame times can move it.
- **What scrolled was the description.** On Super Nintendo the held Down
  reaches the last game after about 1.6 s (a move every 114 ms) and the
  list stops there (`LIST_PAUSE_AT_END`); that game's description is
  three paragraphs long. On All Games the hold ends on the 19th game,
  whose description overflows its box by about 32 pixels. The "scrolling"
  after the release is the description's auto-scroll (one pixel every
  50 ms: 20 frames a second): 6 s and more for the long one, 1.6 s then
  a 3 s wait and a reset for the short one.
- **The 5 s with nothing moving after the release** are ES's
  `DESCRIPTION_SCROLL_DELAY` (5,000 ms[^es-detailed-view]): the release
  stops the list (`stopScrolling`, a STOPPED cursor event), which updates
  the info panel and resets the description's container. Not the input
  path.
- **On the PC** the box averages are never used (only the menu core
  shows half-size frames), so both builds run the same code there.
  Under Xvfb at 1920x1080 with the software renderer, the board's
  sequence (`frun.sh`'s keys, `xdotool keydown` / `keyup`) on a loaded
  development machine: af6c3b84 landed on All Games, and its list phase
  then showed "box"'s pattern (the hold stepping through the release,
  the description scrolling about 1.6 s, its reset 3 s later). Repeated
  2.5 s holds of the same binary landed on several systems (af6c3b84:
  All Games 3, Super Nintendo 2, Mega Drive, Arcade, Favorites over 8
  runs; c6295625: All Games 5, PlayStation 1 over 6): with frames up to
  1.3 s long under that load the PC cannot show the board's timings, only
  that the system a hold ends on is a matter of time, not of build.
- **Fixed in the harness.** The sweep's MiSTer pass now holds its keys
  2.4 s (`HOLD` in `tools/theme-sweep/theme_sweep.py`): 100 ms from the
  carousel's moves on each side, 11 moves for any frame up to 100 ms
  (test `a_hold_of_2500_ms_on_the_carousel_ends_on_a_frame_race`), and
  76 / 38 ms from the game list's steps. The board campaign's `frun.sh`
  needs the same change; a run that compares builds should also check
  that they entered the same list (the settled carousel frame's
  `drawn_px`, or a capture). The margin holds on the board, whose
  `keyd` writes the press and the release itself; on the loaded PC the
  `xdotool` processes' own delays moved 2.4 s holds across the 12th move
  too (Super Nintendo 4, All Games 3, Arcade 1 over 8 runs).

### `GL_LINEAR` with NEON

The 1080p study (P1080-2) found `GL_LINEAR` the largest single cost
of the heavy themes on the DE10-Nano: 75-125 ns per pixel in their
carousel frames against 14 for the nearest image loop (art-book-next's
seven 454x1080 arts stretched to 502x1080, carbon-batocera's overlays).
`software/linear.rs` draws the same pixels, bit for bit, with NEON on
ARMv7 (`cfg(neon_asm)`); other targets keep the interleaved loop of
`rect_spans`, which LLVM vectorizes there.

- **Windows instead of a gather.** A footprint below two texels per
  pixel (every `GL_LINEAR` quad but the font atlases) never spans more
  than 16 texels over eight pixel columns. Per quad, each group of eight
  columns gets a window (`simd::Window`: the first of 16 texels, both
  taps of each column as offsets in it, the 8-bit weights). Along a
  texel row, the NEON loop loads the 16 texels split into channels
  (`vld4.8`), picks each tap with a table lookup (`vtbl.8`) and
  interpolates as `lerp_channel` (`vshll`, `vmlal`, `vmlsl`, high
  bytes): eight columns in about 30 instructions, instead of two loads
  and two stores per column and the interleaved bytes' passes. Groups
  whose taps don't fit (a tiled texture wrapping inside the group) are
  filtered one by one from their taps; a texture narrower than 16
  texels is read from a padded copy of its row.
- **Planar rows, one pass per pixel row.** The filtered rows are kept
  planar (eight blue bytes, eight green, eight red, eight alpha), as the
  second kernel (`simd::lerp_tint_over`) reads them: the interpolation
  between the rows, the tint and the blend over the frame in one pass,
  the destination preloaded ahead (`pld`), instead of three passes over
  screen-wide buffers (interpolate, copy to pixels, blend) that did not
  fit the 32 KB L1 cache together.
- **Kept set-ups.** The columns' taps (a float computation per column,
  `Quad::u_linear`) are kept for the last eight quads, keyed by what
  they depend on (pixel columns, the terms of `u_linear`, the level's
  width and wrapping): the bands of a repaint draw the same quads again
  (25 rows each at 1920), and so do the next frames while a quad stays.
  A slot being filled has no key, so a fill that unwinds (an overflow
  panic in a debug build; the helper thread catches its bands' panics)
  leaves a slot no quad matches, and windows whose reach no texel row
  satisfies: `filter_windows` then panics rather than reading past the
  row (the reach is also saturated, not wrapped, on 32 bits).
- **Memory:** per drawing thread, the windows of up to eight quads (4
  bytes per pixel column: 61 KB at 1920) and two planar rows (15 KB),
  allocated by the first `GL_LINEAR` quad and kept with the other
  column buffers.

**The same code without the assembly.** `cfg(neon_asm)` is not a
feature: `.cargo/config.toml` sets `--cfg=neon_asm` in the `rustflags` of
`armv7-unknown-linux-musleabihf` (and `-gnueabihf`); `build.rs` only
declares it. Without it every kernel of `simd.rs` is its scalar twin and
`linear::enabled()` is false, so `GL_LINEAR` quads take the interleaved
loop of `rect_spans`, which is the safe version of the whole loop. To
build that on the DE10-Nano, replace the target's flags from the
environment (it replaces the config's, which is not merged):

```sh
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-C target-cpu=cortex-a9 --cfg=libc_unstable_musl_v1_2" \
  CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
  --target armv7-unknown-linux-musleabihf --no-default-features \
  --features mister-linux-update,music,ffmpeg
```

and the default command of the verification list for the asm build.
(The guard's test build adds `-C target-feature=+neon`: not needed
without the assembly.) The benches `bench_half_batocera_slide`,
`bench_half_art_book_slide` and `bench_half_carbon_slide` give the
frame times of both builds; `bench_linear` and `bench_over` the per-quad
and per-kernel ones.

**Exactness.** Each kernel is tested against its scalar twin
(`filter_windows_is_filter_window_scalar`,
`lerp_tint_over_is_lerp_tint_over_scalar`, under qemu-arm with
`scripts/test-arm.sh`), each twin against the interleaved loop's
arithmetic (`filter_window_scalar_is_lerp_texel`,
`lerp_tint_over_scalar_is_lerp_modulate_over`), and the whole loop
against the general loop: `linear_spans_draw_what_the_general_loop_draws`
and `smooth_spans_draw_what_the_general_loop_draws` draw each random quad
with both `GL_LINEAR` loops (the scalar twins off ARM), and
`bands_and_kept_setups_draw_what_the_general_loop_draws` draws twelve
quads band by band, in pieces cut at random columns, twice (kept set-ups,
evicted ones); `each_input_of_the_setups_key_counts` draws pairs of quads
differing by one input of the key only (wrapping, width, `du_dx`, `u0`,
a sub-pixel `x0`), and
`groups_whose_taps_do_not_fit_a_window_draw_what_the_general_loop_draws`
tiled textures of 16 to 20 texels (the groups wrapping inside them
filtered one by one) and footprints of 1.99. The random textures' alphas
are biased to 0 and 255. `a_fill_that_unwinds_leaves_no_reach`,
`a_window_near_the_end_of_the_address_space_reaches_no_row` and
`a_setup_that_unwinds_matches_no_quad` cover the unwinding and
overflow cases above (from the unsafe review of the branch).

**Safe versions first.** Measured on the DE10-Nano before writing the
assembly (a stand-alone copy of the loops, 960x540 quads drawn in bands
of 25 rows, one thread, ns per pixel, every variant's frame checked
equal to the interleaved loop's):

| Case | Interleaved (before) | Safe, chunked | Safe, packed | Safe, planar | NEON |
|---|---|---|---|---|---|
| mag 1.00, opaque | 58.3 | 59.9 | 64.4 | 106.4 | 31.5 |
| mag 1.50, translucent, tinted | 53.9 | 53.7 | 56.2 | 165.2 | 29.2 |
| mag 6.00, opaque | 35.3 | 33.3 | 34.0 | 52.2 | 20.6 |
| min 1.20, opaque | 65.2 | 68.1 | 72.9 | 121.7 | 35.3 |
| min 1.67, translucent, tinted | 89.7 | 92.7 | 99.4 | 235.6 | 47.5 |

"Safe, chunked" filters and blends 64 pixels at a time through
L1-sized buffers (the interleaved arithmetic, the NEON blend);
"packed" interpolates the two taps as `lerp_texel` per column; "planar"
is the planar layout in Rust (LLVM does not vectorize its byte
transposes on ARMv7). None is faster than the interleaved loop: what
costs is the gather (30 ns per column of a filtered texel row in
Rust, 11 with the table lookups) and the separate passes (22 ns per
pixel between the rows, tint and blend, 12.7 in one NEON pass). The
first NEON version, without `pld` nor interleaved instruction chains,
took 45.2 ns per pixel at 1.0: the in-order Cortex-A9 stalls on each
result it waits for.

**Measured** (`bench_linear`, DE10-Nano, 2026-11-20: 960x540 quads
drawn in bands of 25 rows of a 1920-pixel frame through `draw`, one
thread, ns per pixel; "before" is the interleaved loop, still in the
binary for the other targets):

| Case | Opaque, white: before | after | Translucent, tinted: before | after |
|---|---|---|---|---|
| Batocera, magnified 1.0 (sub-pixel offset) | 57.1 | 24.9 (2.3x) | 63.9 | 27.4 (2.3x) |
| Batocera, magnified 1.1 | 55.5 | 23.8 (2.3x) | 62.4 | 26.3 (2.4x) |
| Batocera, magnified 1.5 | 48.6 | 21.4 (2.3x) | 54.9 | 23.8 (2.3x) |
| Batocera, magnified 6 | 35.4 | 15.9 (2.2x) | 40.5 | 18.3 (2.2x) |
| ES, minified 1.2 | 65.1 | 28.8 (2.3x) | 72.1 | 31.2 (2.3x) |
| ES, minified 1.67 | 82.9 | 37.6 (2.2x) | 90.3 | 39.9 (2.3x) |

What remains per pixel: the pass between the rows, tint and blend
(12.7 ns, 15.1 tinted: about the NEON blend's own cost on rows in the
L2 cache), plus 11-15 ns per texel row filtered (one per pixel row at
1.0, 1.7 at 1.67, a sixth at 6). Two threads: not measured here (on
2026-11-20 the core's 1080p scanout took 21-24 % of the memory
bandwidth of two-thread passes on the board). Estimated with the same ratio
(2.3) for the board's 1080p carousel frames (P1080-2 targeted 25-30 ns
per pixel): art-book-next's 1.74 M pixels of `GL_LINEAR` from 214 to
about 95 ms of CPU per frame (both threads), carbon-batocera's from 304
to about 130 ms; to be confirmed by the next board pass at 1080p.

**Preloading in the blends.** The same measurements showed the NEON
blends waiting on the L2 cache: `over` cost 7.8 ns per pixel on a row
in the L1 cache (`bench_over`'s 914 pixels) but 12.6 over a band's rows
(25 rows of 1920 pixels, 192 KB: in the L2 cache, as the bands keep
them), `over_const` 10.4. A `pld` of the destination three iterations
ahead (192 bytes) in their loops, as in the new kernel, brings them to
8.4 and 5.6 ns per pixel (`bench_over`, band rows; the L1 row
unchanged at 7.8): every image, translucent fill and glyph run drawn
by the spans pays the blend. With it, the interleaved `GL_LINEAR` loop
measures 54.4 / 61.7 (magnified 1.0), 45.3 / 52.1 (1.5), 31.8 / 37.3
(6), 62.3 / 69.7 (minified 1.2) and 80.1 / 87.5 ns per pixel (1.67),
the NEON one the same as above (its kernel already preloads): 2.0-2.3x.

**A cache of filtered quads: not done.** The plan's second part kept the
filtered texels of `GL_LINEAR` quads at their drawn size (4 bytes per
pixel), to draw a quad that comes back unchanged (or moved by whole
pixels, ES's rounded positions) with the blend alone. With the loop
above, a hit would save 7-31 ns per pixel (the blend of a kept row
costs 8.4 ns in a band, `bench_over`), but only where repaints draw an
unchanged `GL_LINEAR` quad again, which the frame already avoids:

- a still screen draws nothing (dirty rectangles), and the layers
  under an animation are kept by the layer cache (a list scrolling over
  a Batocera background, a menu opening over a view);
- the large `GL_LINEAR` quads of the heavy carousels move with the
  slide at sub-pixel positions (Batocera's rendering does not round
  them: art-book-next's arts, carbon-batocera's 1280x720 overlay and
  853x480 background are the system's extras), so their phase changes
  every frame and no kept copy matches;
- what is left is a `GL_LINEAR` quad drawn unchanged over something that
  moves under it (an overlay over a playing video or a scrolling
  image), at up to 8.3 MB for a full screen at 1080p (as much as the
  layer cache), built on one thread or with a second synchronization
  between the bands.

Until a measured screen shows such a quad, the memory and the
complexity are not worth it; the 1080p sweep's frame dumps
(`MISTERSTATION_PERF_DUMP`) would show it as the same `ImageLinear`
command repainted frame after frame.

### Flat layers, column gradients and appended commands (1080p)

The 1920x1080 study (plan items P1080-3 and P1080-4) found three kinds
of work a frame did again for nothing; each is now drawn otherwise, with
the same pixels bit for bit.

- **Stacked flat layers** (`software/flat.rs`). knulli's system view
  stacks an opaque color, a gradient color mask over half the screen, a
  translucent color and a transparent one over the whole screen: each a
  read-modify-write pass over up to the whole frame. A command is *flat
  over its rows* when it is a single axis-aligned quad, untextured or
  sampling one texel (`uniform_texel`), whose top corners are alike and
  bottom corners alike: each row blends one constant source, and
  `blend` of a constant source reads only the same channel of the
  destination. `repaint` hands a run of two such commands or more
  (`flat::run`, at most 8, not past the layer cache's save point; the
  commands drawing nothing there are part of it) to `flat::draw`, which
  draws them a row at a time, every layer over a row before the next
  row, so that the row stays in the L1 cache. Over each span of a row
  covered by the same layers: when one of them writes a value that does
  not depend on the pixel (an opaque color blended source-over), the
  span is a fill of that color with the layers above it blended once
  (`blend` on one pixel); otherwise each layer's kernel runs in turn
  (`over_const`), or, where that costs more than a lookup per channel
  (eight source-over layers, or other blend factors) and the
  table is used again on the next rows, a table per channel of the
  stacked `blend`s of the 256 values (the same calls in the same order,
  as `SolidBlend` for one layer). What each layer clears first (the
  pixels no command drew yet) is cleared before the run: a pixel still
  pending was drawn by none of the layers before. Runs under 8 K pixels
  are drawn layer by layer. The probe is cheap when nothing qualifies:
  the candidates' bounds are summed before any quad is set up, and a
  rejected probe tells `repaint` where the next run may start (none
  starts on the commands it already looked at, their layers being a
  part of the rejected run's), so each command is classified once.
- **Textured column gradients** (`software/gradient.rs`). An image with
  `color`, `colorEnd` and ES's `gradientType` `vertical` (ES's names are
  swapped: its "vertical" gradient changes from left to right) over a
  texture of several colors stayed on the general loop
  (carbon-batocera's top bar, `General 334K` per 1080p frame). Each
  pixel column has one color (the row's left and right colors are the
  corners'), so the rows are those of the flat-colored nearest and
  `GL_LINEAR` loops with a tint per column (`mul255_channel` of each
  byte, as `modulate`) instead of one per quad. The `GL_LINEAR` rows use
  the byte-wise loop: the NEON loop ("`GL_LINEAR` with NEON") takes one
  tint per quad in its last pass, and a pass with a tint per column is
  left until a screen shows these bars to matter
  ([follow-ups](follow-ups.md)).
- **Commands appended over the frame** (`software/appended.rs`). When a
  menu, a popup, a message box or the on-screen keyboard opens over a
  view, the list goes from `[view][help]` to `[view][menu][help]`, and
  each dirty rectangle was cleared and the whole list replayed: the
  view's layers under the menu drawn again, before the menu over them
  (the layer cache starts on the second frame). The frame holds the
  previous list drawn; where none of its commands past the prefix shared
  with the new list drew (their bounds within their clip, what the dirty
  rectangles already rely on), it holds what the prefix draws, so the
  new list's other commands are drawn over those pixels without
  clearing (`Base::Over`). `appended::split` gathers the bounds of the
  old commands past the prefix into at most 8 rectangles (stopping when
  they cover every dirty rectangle), and cuts each dirty rectangle into
  the parts outside them (drawn over the frame) and the parts inside
  (replayed, and planned with the layer cache as before): where the old
  help bar or a closing menu drew, the rectangle is replayed. When
  cutting a rectangle around those rectangles takes more than 16 parts,
  it is cut around their bounding box instead (more pixels replayed,
  none drawn over where an old command drew): ES's main menu opening
  over carbon-2021's game list replaced a help bar of 16 icons and
  labels, merged into 8 rectangles side by side, and the whole screen
  was replayed (the board's 7.46 M pixel-layers, 92 ms; the theme
  sweep's frame at 1080p: prefix 19 of 35, `over` empty). Test
  `the_main_menu_opening_over_carbon_is_drawn_over_the_frame` (the real
  frames' rectangles). `bench_carbon_menu` (the opening frame, one
  thread): 57.6 M ARMv7 instructions before, 24.4 M after (one
  instruction per translation block, as for `bench_half_frame`); in the
  theme sweep's run at 1080p the opening now draws four parts over the
  frame and replays only the old help bar's box (1576x39). Parts
  under 4 K pixels are replayed with the rest; nothing is walked when
  the new list has no command past the prefix or the repaint is under
  4 K pixels (a list scroll, a cursor). The frame's alpha byte
  (the video key) is rewritten over the key in every dirty rectangle
  and 255 elsewhere as long as the key keeps its area: a frame whose key
  changes is replayed. All of it rests on the frame holding the previous
  list drawn at full size: `SoftwareBackend::frame_is_prev`, set by every
  frame drawn at full size, is cleared by every half-size motion frame
  shown (P1080-6), and the next frame drawn at full size (the one that
  ends the motion) is then repainted whole, nothing kept or drawn over.
  The motion's own rule and the half-size buffer still see the real
  changes (a stale frame does not turn the next motion frame into a
  whole-screen change). Test:
  `the_full_size_frame_after_a_motion_is_not_drawn_over` (a popup
  appended on the frame that ends a motion).

Tests: `flat_runs_draw_what_the_layers_draw` (4,000 random stacks of
solid colors, gradients and one-color textures, any alpha and blend
factors, clipped, with other layers between them, repainted over random
areas against the layers drawn one after the other; fills, tables and
layers in turn all taken),
`flat_runs_under_the_threshold_are_drawn_layer_by_layer` (the production
threshold on a larger screen: runs taken and given up),
`flat_runs_over_the_frame_keep_what_the_layers_keep` (runs drawn over a
frame of random alpha bytes, as `Base::Over` does under a video key,
against the layers drawn without clearing, alpha byte included),
`gradients_draw_what_the_general_loop_draws` (which asserts it reaches
the column gradients, nearest and `GL_LINEAR`),
`appended_commands_are_drawn_over_the_frame` (600 frames, three band
and thread set-ups, the layer cache forced or not: popups opening over a
view with or without a dimmed screen, closing, moving, fading, their
layers clipped to the screen, the popup or a part of it, the help bar
and a clock above them changing or not, the view changing under them,
forced repaints, every frame against the whole list drawn over black),
`small_repaints_are_not_split` (the same with the production threshold:
parts drawn over the frame and frames too small to split),
`a_frame_drawn_elsewhere_is_not_drawn_over` (`frame_is_prev` cleared,
then a popup appended to a list the frame does not hold),
`appended_commands_keep_the_video_key_alpha` (a popup over a video key,
against a full repaint, the alpha byte included), and the existing
dirty-rectangle and layer cache tests, whose random frames take these
paths too (the thresholds lowered on the test's thread). Each was
checked to fail with the code it covers broken.

Measured with `bench_flat_and_appended` at 1920x1080: ARMv7 instructions
under qemu-arm (one frame, `BENCH_N=1` minus `BENCH_N=0`) and the PC's
time (x86, loaded machine: indicative only). "Before" draws the layers
one after the other (the general loop for the column gradient; the dirty
rectangle replayed for the menu).

| Scene | ARMv7 before | ARMv7 after | PC before | PC after |
|---|---|---|---|---|
| knulli's flat layers (an opaque fill, a gradient mask over half the screen, a translucent and a transparent full-screen color) | 13.2 M | 3.8 M | 16.5 ms | 1.2 ms |
| two translucent full-screen colors over a tiled image | 14.3 M | 14.8 M | 25.3 ms | 21.8 ms |
| four translucent full-screen colors over a tiled image | 23.3 M | 24.3 M | 41.9 ms | 30.9 ms |
| carbon-batocera's top bar, a gradient over a 1280x720 image on 1920x174 (`GL_LINEAR`, then nearest) | 215.9 M | 64.2 M | 24.9 + 12.5 ms | 8.7 + 3.2 ms |
| a menu box with 8 translucent rows opening over carbon's system view (scaled to 1080p) | 18.8 M | 6.4 M | 7.8 ms | 0.35 ms |

On ARMv7 a table lookup per channel costs about 15 instructions per
pixel against 2.2 for the NEON source-over blend, so stacks of
source-over layers are drawn layer by layer, a row at a time: as many
instructions (4 % more, the rows' set-up), the gain being the memory
traffic the instruction counts do not show (the second layer on reads
the row from L1 instead of L2); to be measured on the board in the final
measurement pass (`bench_flat_and_appended`, scenes `two` and `four`):
with no gain there, the runs are limited to stacks that use a fill or a
table, the others drawn layer by layer ([follow-ups](follow-ups.md)).
Tables pay for other blend factors. The opaque fills store eight pixels per store
pair (`fill_pixels`, also the clears of the dirty rectangles: `fill`
stores one pixel at a time on ARMv7, 3.5 instructions per pixel against
1.7).

The draw path allocates nothing per frame:
`animated_frames_allocate_nothing` (feature `perf-stats`, run alone)
renders 60 frames of the benchmark scenes through the renderer, the view
moving and a box appended every third frame, without an allocation (the
allocations per carousel frame the 2026-11-16 review could not
attribute are outside the renderer).

Memory: none on the heap (the runs' layers and 4 tables, 3.5 KB, in each
thread's `Columns`; the split on the stack).

#### Software sweep against the pre-wave build (2026-11-21)

The theme sweep ([reference comparison](../es-reference.md), "Theme
sweep"), MiSTerStation only, software renderer under Xvfb
(`SWEEP_MS_RENDERER=software`, `--jobs 3`, release builds with
`--no-default-features --features perf-stats,sdl,gl`), compared the
1080p wave's tip (`e3a7304`) with the commit before it (`1249955c`):
six full passes of each binary (139 screenshots each), four more of
Hypermax-Plus-PixN, every pair compared pixel for pixel (any difference,
no fuzz). A screen is *noise* when two runs of the same binary differ
there (capture timing: animated backgrounds, carousels, scrolling
descriptions, a selected tile's animation), a *change* when each binary
is stable and they differ.

**Result: no change.** 126 screens are identical in every run of both
binaries. The 13 others are noise, and on each every pixel where an old
and a new run differ also differs between two runs of the same binary
(no difference outside the noise):

| Screen | Old vs old | New vs new | Old vs new | Verdict |
|---|---|---|---|---|
| Alekfull-ARTFLIX system | 1,748-254,186 | 27,824-283,535 | 2,519-277,480 | noise (background animation) |
| Hypermax-Plus-PixN basic: game list, OPTIONS, menu, system | up to 424,863 | up to 435,785 | 0-472,829 | noise (animated full-screen backgrounds; an old and a new OPTIONS run are identical) |
| Hypermax-Plus-PixN grid, video | 5,135-180,388 | 9,651-220,509 | 4,670-214,434 | noise |
| art-book video | 0-6,139 | 0-6,139 | 0-6,139 | noise (the description's scroll; once in twelve runs) |
| carbon-batocera grid | 0-3,275 | 3,246-3,275 | 2,731-3,276 | noise (the selected tile's animation: every run differs from every other) |
| ckau-book system, grid | 0-56,795 | 0-48,254 | 0-56,814 | noise (an old and a new run identical) |
| knulli detailed | 182-195 | 108-194 | 155-195 | noise (a 20x15 animated corner icon) |
| knulli grid | 5,899-5,945 | 5,676-5,945 | 0-5,945 | noise |

The only stable difference of the first three passes was every main
menu's footer, the version text (`V0.1.0-1249955` against
`V0.1.0-E3A7304`, 336 to 2,939 pixels): the next passes were built with
the same `MISTERSTATION_GIT_SHA`. The earlier sweep of the wave that
counted 15 differing screens (against a point of the wave before its
review fixes) also listed art-book's detailed view and retrorama's grid
(416 K pixels): neither differs in any run here, nor in three runs of
`c98ac82` (the appended commands before `1f17c66`), so they were
capture timing too. Off ARM this sweep checks the flat layers, the
column gradients, the appended commands and `frame_is_prev`; the NEON
`GL_LINEAR` loop is ARMv7 only (its tests compare it with the scalar
twins under qemu-arm) and the half-size motion frames run only with the
menu core. Each pass took about 6 minutes (70 runs, three at a time).

### Screen margin: the UI inside a Sinden border (I13)

Batocera shrinks the whole UI into a Sinden light gun's border
(`Renderer::setScreenMargin`: the projection kept, the GL viewport set to
the screen less the margin), see the
[Batocera input notes](batocera-input.md#the-ui-inside-the-border). The
renderer does it when recording (`src/core/renderer/margin.rs`): the
margin's scale and offset are folded into the matrix the vertices are
recorded with, the scissors are Batocera's `screenToviewport` kept inside
the viewport, so the list every backend gets is already in the screen's
pixels.

* **GL, GLES and Vulkan**: nothing of their own. The viewport stays the
  screen's and the projection `0..width` by `0..height`; the vertices
  arrive scaled into the inside and the scissor (`cmd.clip`) is the
  mapped clip rectangle inside the viewport: GL's viewport transform
  (`x * w / W + vx`) is the same product, done on the CPU once per
  `set_matrix` instead of per vertex on the GPU. Rotated screens
  (`ScreenRotate`) rotate the inside as the rest of the frame.
* **Software**: the dirty rectangles, the layer cache, the source cache
  (turned and scaled images), the box cache, the half-size frames (on a
  display that does not show the border; on the menu core's, they are
  drawn from the layout screen, below) and
  the FPGA compositor's video key and background layer take the list as
  any list: their bounds and clips are in pixels. The background layer
  prototype already clipped its layer to the screen inside a
  `FrameBorder`; the bottom image's clip is now that inside itself (the
  intersection changes nothing) and its rectangle the image scaled into
  it, which the layer shows at that place and size. Tests: the source
  and box caches drawing the same frames on and off with the scene
  recorded inside margins (`kept_sources_draw_what_the_stepped_loop_draws_inside_a_screen_margin`,
  `nothing_is_kept_for_images_shrunk_inside_a_border`), the half-size
  frames above, and the renderer's own (`renderer::margin`).
* **Unused**: no margin is no `Viewport` (`None`): `set_matrix`,
  `push_clip_rect` and `pop_clip_rect` test it once, nothing else changes
  and the lists are bit for bit the same (test
  `without_a_margin_the_frames_are_unchanged`). The guard's ARMv7
  instruction counts (2026-11-29, against the baselines): `static_frame`
  492,741 -> 496,488 (+0.8 %, its clip pushes and pops), `half/carousel`
  12,793,805 -> 12,851,731 (+0.5 %), the other `half/` and the `spans/`
  benches equal or lower (`spans/game list` 10,999,746 -> 10,990,489):
  within the guard's 1 % tolerance.
* **Cost with a border**: no allocation; per frame, the matrix product of
  each `set_matrix` (a few multiplications). The pictures are all drawn
  scaled (by 0.959 across and 0.928 down for the default border at
  1080p): a full-screen background or an image at its size is no longer
  a 1:1 copy but a resampled draw, the text resampled too, as Batocera's
  GPU does; the inside has 11 % fewer pixels than the screen. The
  software renderer's hidden head (commands under a full-screen opaque
  one) is not found inside a border (a follow-up). To measure on the
  DE10-Nano with a Sinden (the [Sinden notes](sinden.md)' board steps).

#### Half-size frames inside a margin, from the layout screen

Measured on the board (2026-12-03, carousel held, the same binary with
the border shown and `controllers.guns.bordersmode=hidden`): carbon 14.6
fps (work p50 64 ms) against 19.2 (32 ms), carbon-batocera 7.4 against
9.7, art-book-next 13.9 against 14.9 (bisected to `e8feb1e8`, the UI
shrunk inside the border). The half-size motion frames halved a UI
shrunk by 0.973 x 0.952: no image was drawn at exactly half its size any
more, so none of the fast paths built on whole-pixel halves (the box
filter and its cache, the kept sources, the layer cache) took them, and
the general bilinear loop drew everything (`image_linear` 105 ms summed
over the two threads against 32).

Now the half-size frames inside a margin are drawn from the **layout
screen** and the menu core scales them into the margin's inside:

* **The frame recorded twice** (`renderer::margin::Layout`,
  `DisplayList::layout`): while the backend asks for it
  (`renderer::set_layout_wanted`, which the software renderer sets at each
  frame when the list has a `FrameBorder` and the surface shows the
  border, `Surface::half_border`), each command of a frame inside a margin
  is recorded a second time as the frame without a margin records it: the
  vertices by the matrix set (`user_matrix`), the clip rectangle pushed,
  the bounds by `record`'s own arithmetic (`clipped_bounds`): bit for bit
  the list of the same frame without a margin (test
  `the_layout_is_the_frame_without_a_margin`, ES's rendering and
  Batocera's). What is drawn in the screen's pixels (the border, the
  crosshairs and the pointer at margin 0, `in_screen_pixels`) goes there
  through the inverse of the viewport's mapping (`Viewport::unmap_point`,
  the scissor by `unmap_rect` rounded outwards): the border lands outside
  the layout screen and draws nothing there, a crosshair lands where the
  screen shows it (test
  `draws_in_the_screen_s_pixels_go_back_to_the_layout_screen`). The two
  lists keep one command for each (a command with nothing on the layout
  screen keeps its place with empty bounds), so what the backend drops
  from the frame's head (the hidden commands, the bottom image of the
  background layer) leaves both (`drop_head`), and the video key is the
  same command in both. The layout starts on an empty frame only (the
  window sets the margin before drawing: a margin set after the frame
  started waits for the next frame), never offscreen, and a frame that
  does not end in the margin it started with (the border went away) has
  none.
* **The half-size frame** (`half_source`): with a layout whose margin's
  inside is the border's, the list halved is the layout (no inside: the
  whole layout screen, 960x540, or 960x1080 / 1920x540 at the ladder's
  axis rung), its changes the difference between this frame's layout and
  the previous one's (`diff_rects`, the video key's area), the moving
  quads of the axis rung found in the layouts. The surface gets a
  `HalfPlace` with the border and a `window`, the margin's inside: the
  compositor scales the frame into it (see the
  [compositor notes](mister-fpga.md), "The UI shrunk inside the border"),
  the border's color around it. Every fast path and cache then sees
  exactly the list it sees without a border (test
  `half_size_frames_inside_a_margin_are_the_frames_without_one`: the
  half-size frames, both ways and along the motion's axis, equal to the
  pixel those of the same slide without a margin or a border). The
  motion's rule measures a frame's changes against the margin's inside
  when the frame has a layout (the UI moves there): a slide starts and
  ends its motion on the frames it does without a border (the changes of
  a UI shrunk into an inside of 89 % of the screen measured against the
  whole screen stopped the motion earlier).
* **Unchanged**: the full-size frames (still frames, the native and
  nearest rungs, captures, GL, GLES, Vulkan) draw the frame's list, in
  the screen's pixels as before (the same test checks the frame that ends
  the motion); a border that is not one frame of a color (`big`, `4:3`),
  a surface that cannot show it, or a margin that is not the border's
  inside keep the screen-space half-size frames of before (test
  `a_layout_the_surface_cannot_show_is_left_aside`, and
  `half_size_frames_of_the_ui_shrunk_inside_the_border`, whose lists have
  no layout).
* **Deviation while the screen moves**: the frame halved along one axis
  only (Q1) is 1080 layout rows shown in the inside's 1028 (at the medium
  border), nearest: one row in about 20 is not shown while the motion
  lasts. The motion's frames were never ES's pixels; the still frames are.
  What is drawn over the border (the crosshairs, the pointer) stays cut
  at the window's edge while the screen moves, as before.
* **Camera pages and sprites**: still not used inside a margin
  (`begin_page_group` and `begin_sprite` refuse it: a page or a sprite
  placed on the screen would need the margin's scale in the core's
  background and sprite layers, and the frame drawn over a page at the
  full size would be shrunk while the page is not). A gap: a theme whose
  slides use pages or sprites without a border (carbon's carousel) keeps
  more work with one.
* **Cost**: without a border, or with a display that does not show it,
  one test per recorded command (`s.list.layout.is_some()`) and one
  thread-local write per frame. With one, per command the vertices
  transformed a second time into the layout's arena (two lists of up to
  320 KiB of vertices and 56 KiB of commands, kept from frame to frame,
  freed one frame after the margin goes away), and per half-size frame a
  second diff of the lists. Instruction counts (key `half/carbon slide,
  margin` of the guard: carbon's slide recorded inside a 26-pixel border
  at 1080p, 2026-12-04): 18,993,106 per half-size frame, against
  19,013,819 for `half/carbon slide` without a border in the same run: a
  slide inside the border costs what it costs without one. The board
  measurement is the integrator's.

### Video key (MiSTer compositor)

With MiSTerStation's menu core, the FFmpeg player draws a video's quad
as a key (`renderer::draw_video_key`, black, its vertex alpha) instead of
its picture. When a frame repaints part of the key, the software
renderer draws that part again (`rasterize_area_into`, its buffer reused)
with the key in its vertex color, at the frame's own coordinates (a
`Target` whose rows are indexed by the screen column), so that every
pixel outside the key is the frame's bit for bit, and writes
`255 - (white - black)` in
each pixel's top byte; the color stays the black pass's, the UI
premultiplied by that alpha. `Blitter::passes_alpha` (32 bpp
`XRGB8888`, copied as is) tells the compositor that this byte reaches
the framebuffer. A key that appears, moves, changes color or goes marks
its bounds dirty. Without a key nothing changes: the frame's top byte is
`0xFF` as before. The second pass's buffers are freed after 4 rendered
frames without a key, as the layer cache (`layer_cache::IDLE_FRAMES`). Details in the [compositor notes](mister-fpga.md).

### Half-size motion frames (MiSTer menu core, P1080-6)

**Owner's decision (P1080-6), a deviation from ES's pixels while the
screen moves.** At 1920x1080 on the DE10-Nano a frame repainting the
whole screen costs 4 to 10 million pixel-layers and an 8 MB copy. While
a full-screen animation runs (carousel slides, view transitions, fades),
the software renderer draws the same display list at half the size and
the menu core shows it scaled 2x (nearest, the UI layer's `step` 0x8000:
how the official menu's 960x540 framebuffer is shown on a 1080p output).
Still frames are unchanged, bit for bit. Code:
`src/core/renderer/software/half.rs` (the rule, the halved replay, the
capture), two hooks in `software.rs` (`render_list`, `capture_shown`).

* **The halved replay.** The list is copied with its vertices halved
  (exact in `f32`), its clip rectangles as `[x0 >> 1, x1 >> 1)` each way
  and its bounds rounded outwards, then replayed by the same bands, the
  helper thread and the same pixel loops over a `width / 2` x
  `height / 2` buffer. Half-size pixel (`hx`, `hy`) samples the 1080p
  point (`2hx + 1`, `2hy + 1`), the corner of the four 1080p pixels it
  covers on screen: a solid rectangle on whole pixels covers it exactly
  when it covers the 1080p pixel (`2hx + 1`, `2hy + 1`), so positions and
  clips match the 1080p frame (tests
  `half_frame_pixels_are_where_the_full_frame_has_them`, and, against a
  list halved by hand and the 1080p pixels at the sample points, with
  nearest images, gradients, rotated quads, triangles and the video key:
  `half_frames_match_a_list_halved_by_hand`,
  `the_half_size_video_key_is_the_full_frame_s_at_the_sample_points`).
  Textures are sampled at twice the texels per pixel **without building
  a mip level** (`Target::built_mips`, set for the half frame's prepare
  pass, bands and key pass): the deepest level already built up to the
  one wanted, the base level when none is, filtered bilinearly (an image
  drawn at its 1080p size gives each half-size pixel the 2x2 average of
  the texels under it). Motion frames so added nothing to the textures'
  memory; since 2026-12-05 an image read at 1.8 texels per pixel or more
  takes a half-size copy of its texture for the motion instead (below,
  "Half-size copies of minified images"). Rotated quads
  and triangles keep their own filter (nearest, unless Batocera's
  `linear`). The video key's alpha is computed on the halved frame the
  same way. After the first half-size frame, only the halved dirty
  rectangles are repainted (the buffer holds the previous half-size
  frame); the result is the halved list drawn whole, bit for bit (test
  `half_frames_are_the_list_drawn_at_half_the_size`). The halved list's
  vectors are emptied as they are, not shrunk: no allocation from a
  half-size frame to the next (test
  `the_halved_list_is_not_reallocated_per_frame`).
* **The 2x2 box filter** (`software/box_filter.rs`). On the board the
  half-size frames of carbon's, carbon-2021's, tft's, ComicBook's and
  art-book-next's carousels ran at 15 fps: an image drawn at its 1080p
  size is sampled at two texels per pixel, which overflows the NEON
  loop's 16-texel windows (every group spilled to the scalar taps,
  40 to 100 ns per pixel against 14 for the nearest loop; 66 of 71 ms on
  carbon). There `GL_LINEAR`'s sample point falls on the corner of four
  texels: both weights are 128 (127 to 129 where the float coordinate
  rounds off the corner). A half-size frame's `GL_LINEAR` RGBA quads
  whose footprint is two texels per pixel and whose columns' weights are
  all within two 256ths of 128 are drawn as the floor average of each
  row's two texels, then of the two rows (`(a & b) + ((a ^ b) >> 1)`
  per byte, which is `lerp_texel` at 128), from the texel rows read in
  order: a contiguous loop the compiler vectorizes, then the tint and
  the blend of the other loops. Rows whose weight is further from 128
  interpolate the two row averages exactly; columns that are not pairs
  of consecutive texels (an edge clamped, a tiled texture wrapping) are
  read one by one. Where both weights are 128 the pixels are the
  bilinear filter's, bit for bit; where a weight is 127 to 129 (126 to
  130 taken) they are the exact box average, at most three steps per
  channel from the bilinear sample (the tint and the blend included): motion frames only (the owner's
  decision accepts their pixels, not ES's). Images on quarter pixels or
  scaled keep the other loops. No mip level built, no memory (the taps,
  runs and a row of texels in `Columns`). Still frames never take it
  (`Target::built_mips`, and a full-size `GL_LINEAR` quad's footprint is
  below two). The quads take it before `rect_spans`
  (`half_frame_box`, with `rect_spans`' conditions: flat color, blended
  source-over, RGBA texels, more than one texel), not from its
  `GL_LINEAR` branch: there the call slowed the code of its other loops
  (`spans/game list`, which draws no half-size frame, 2 % more ARMv7
  instructions per frame). Tests `box_filtered_quads_draw_what_the_general_loop_draws`
  (3,000 random images at two texels per pixel on whole, half and
  quarter pixels, clamped and tiled, tinted, clipped: what the general
  loop draws with the weights near 128 taken as 128 where the box loop
  draws, as it is elsewhere; most at 128 exactly; at most three steps
  from the bilinear filter; the weights are snapped by moving the
  general loop's texel coordinates in test builds, not in
  `Sampler::taps`, whose hook cost every linear loop of the test build
  the insn guard counts 3 % on `triangles`) and
  `average_is_lerp_texel_at_half_weight`.
  Measured with `bench_half_frame` (a whole half-size frame of carbon's
  system view at 1080p: a full-screen image, a band, three logos at
  their size, text; one thread): 17.63 M ARMv7 instructions before,
  12.84 M after, of which the images' filter went from 8.7 M to 4.1 M
  (counted by function; the rest is the test surface's copy, the band
  and the glyphs); x86 2.3 to 1.1 ms (a loaded machine). Counted under
  qemu-arm 8.2 with one instruction per translation block
  (`-one-insn-per-tb -d exec,nochain`): this qemu's ordinary log misses
  the executions of most loops (the `insn` guard counted 2.71 M and
  2.77 M for the same frames), see the [development
  guide](../development.md). The board's 40 to 100 ns per pixel came
  from the NEON loop's spilled gathers rather than its instructions; the
  box loop reads two texel rows in order (a `vld2.32` and four-lane
  operations per four pixels on the Cortex-A9): its time is to be
  measured on the DE10-Nano (carbon's carousel, `perf-stats` timers;
  the target is a quarter of the 66 ms the filter took per half-size
  frame).
* **Upside-down images** (2026-11-25). The board run after the box
  filter still showed carbon's and carbon-2021's carousels at 20 fps,
  `image_linear` 62.8 ms per half-size frame (the box filter counts
  under the same timer): the box filter drew none of carbon's quads. Not
  because of fractional positions: with ES's rendering `setMatrix`
  rounds the translations, so carbon's extras slide on whole 1080p
  pixels and the weights are 128. ES draws every image upside down (its
  top row at `v` = 1, or the tile count, its bottom at 0:
  `ImageComponent::updateVertices`[^es-image-component]), so `dv_dy` is
  negative, and the filter's footprint test asked for plus two;
  `bench_half_frame`'s images were drawn upright. Measured on a moving
  carbon carousel (`carbon_carousel`: ES's vertices, the extras of the
  two systems on screen translated by `(i - cam) * 1920` rounded, five
  logos scaled from 1/1.2 to 1 by their distance, eight cameras of a
  slide, all fractional): per half-size frame, 518,400 pixels of carbon
  fiber (32x32 tiled, two texels per pixel) and 48,384 of controller
  overlay (an SVG at its size), all at two texels per pixel upside down
  and on texel corners, none taken (0 of 26 quads over the eight
  frames); the logos (about 50,000 pixels at 2.0 to 2.4 texels per
  pixel: scaled) and the bottom bar (33,600 at 1.66) are not two
  texels per pixel and keep the bilinear loops. The filter now takes
  both vertical directions (each pixel row picks its own two texel
  rows, the box average is the same); mirrored images (`u` right to
  left) keep the other loops, the runs read the texel rows left to
  right. Pixels: the eight frames differ from the bilinear filter in
  9,130 of 4,147,200 pixels, by at most two steps per channel (the
  carbon fiber's float coordinates, `v` from 33.75 down, round one or
  two 256ths off the corners); still and full-size frames are
  unchanged. Snapping image quads to the texel grid, or a 2:1 filter
  with a bilinear phase, was not needed: no quad of carbon's slide is
  off the corners. Fractional positions come only with Batocera's
  rendering (no rounding), and the two such themes measured are not two
  texels per pixel where their time goes: carbon-batocera's carousel
  draws its system backgrounds from 1280x720 JPEGs stretched to cover
  the screen (1.33 texels per half-size pixel) and its logos scaled by
  a `logoScale` of 1.6 (only its static 1920x1080 `backfade.png` is two
  texels per pixel, on whole pixels: the filter now takes it);
  art-book-next's seven 454x1080 strips are drawn about 502 pixels wide
  (1.8 texels per half-size pixel). Neither has a 2x2 average to take.
  Bench `bench_half_carbon_slide` (insn guard key `half/carbon slide`,
  the first frame of the slide, one thread): 53.40 M ARMv7
  instructions before, 26.23 M after (-51 %); `half/carousel` (upright
  images) unchanged, 12.80 M. What is left there: the logos and the
  bottom bar on the bilinear loops, the center fade (magnified), the
  band, the glyphs and the test surface's copy. Tests
  `a_moving_carbon_carousel_takes_the_box_filter` (every quad of the
  carbon fiber and the controller overlays on screen, 26 over the
  slide), `a_moving_carbon_carousel_is_the_bilinear_filter_to_three_steps`,
  and `box_filtered_quads_draw_what_the_general_loop_draws` with half
  of its images upside down. Measured on the DE10-Nano (2026-11-25,
  1080p, menu core's compositor, the same campaign as above, Right held,
  the last 1.3 s): carbon's carousel 20 -> 30 fps (work p50 38.5 ->
  20.2 ms, `image_linear` 62.8 -> 26.6 ms over the two threads, both
  CPUs 80/72 % -> 60/67 %), carbon-2021's 20 -> 30 fps (39.7 -> 21.1
  ms); carbon-batocera 11.1 -> 12.0 fps (work 65.3 -> 57.9 ms, the
  backfade), art-book-next unchanged at 15 fps, knulli at 30 fps,
  Alekfull-ARTFLIX 27 -> 30 fps, Hypermax-Plus-PixN 5.5 -> 5.8 fps
  (its triangles, 193 ms, untouched). A second run of carbon and
  carbon-batocera gave the same carousel (30.0 fps, 20.6 ms); the list,
  menu and transition phases moved within their run-to-run spread (the
  game list's frames per second vary by 2x between runs of the same
  build).
* **Minifying bilinear quads** (2026-11-25). The board's carousels
  after the upside-down box filter: carbon-batocera 12 fps (`image_linear`
  92.5 ms over the two threads), art-book-next 15 fps (74.2 ms), carbon
  30 fps (26.6 ms left). None of them is two texels per pixel both ways:
  carbon-batocera's 1280x720 backgrounds stretched over the screen are
  1.33 texels per half-size pixel, art-book-next's 454x1080 strips drawn
  502 pixels wide 1.8 across and exactly two rows down, carbon's logos 2.0
  to 2.4. They stay on the general `GL_LINEAR` loops, which two benches
  reproduce, modelled from the board's frames (drawn pixels, scales; the
  theme assets are not at hand, the texels are random):
  `bench_half_batocera_slide` (`batocera_carousel`: Batocera's rendering,
  nothing rounded; two opaque 1280x720 backgrounds translated by a
  fractional `(i - cam) * 1920`, the overlay at alpha `0x0C`,
  `backfade.png`, five logos scaled by 1.25) and
  `bench_half_art_book_slide` (`art_book_carousel`: seven opaque
  454x1080 strips at 502 pixels). They warm up with one pass through the
  slide, which drops what the first half-size frames do once (a C library
  byte loop over 2,073,600 bytes, 6.2 M instructions, the half-size
  buffer's allocation it seems, and the textures' alpha runs); the
  surface copies nothing. `half/carbon slide` keeps its first frame.
  Counted per code region under qemu-arm, the instructions went to:
  * **Held rows.** The loops keep the filtered texel rows from one pixel
    row to the next when the next pair starts at the lower one, which is
    ascending texture coordinates. ES draws every image upside down, so
    the pairs step up and none was ever held: a pixel row filtered two
    texel rows where 1.33 are new (carbon-batocera: 2.0 filters a row).
  * art-book-next's rows: two texel rows per pixel row, filtered
    separately, interpolated at the weight 128, then blended.
  * carbon's logos at 2.0 to 2.4 texels per pixel: groups of eight
    columns spill the 16-texel windows, every group filtered by the
    scalar taps (55 instructions a pixel); the box filter's tiled carbon
    fiber (15.8 instructions a pixel).

  **What was kept** (safe code, every pixel the same as before): the rows
  of a quad stepping up the texture are held (`linear.rs`, and the
  interleaved loops of `rect_spans`, RGBA and glyph atlases), tested with
  half of the random quads of `bands_and_kept_setups_draw_what_the_general_loop_draws`
  upside down; the two benches; the comparison tests of both carousels
  with the bilinear filter (`a_moving_art_book_carousel_is_the_bilinear_filter`,
  exact, `a_moving_batocera_carousel_is_the_bilinear_filter_to_three_steps`).

  **`spans/game list` and the held-row arm.** Adding the arm to
  `rect_spans` moved its register allocation: the glyph loop
  (`alpha_span`, inlined) reloaded one more value from the stack, +1.3 to
  +2.3 % on `spans/game list` (11,357,055 to 11,504,729 with the arm,
  11,615,085 without it, 11,602,978 with `alpha_span` out of line: the
  cost follows the function's layout, not the arm). The arm stays, and
  the loop that costs most in that bench is shortened instead:
  `gather_into` fills a row of nearest-sampled texels four columns at a
  time (the texel gather of a scaled or tiled image, 6 ARMv7 instructions
  a pixel, 0.39 M fewer on the game list's 336 K gathered pixels), exact,
  safe code.

  Counts after it, insn guard (qemu-arm, one frame), before the work and
  now: `spans/game list` 11,357,055 to 11,122,542, `spans/system view`
  16,556,480 to 15,090,014, `spans/game grid` 13,523,702 to 12,407,145,
  `spans/batocera game list` 25,481,346 to 25,096,211, `half/hypermax`
  55,466,133 to 55,469,994, `half/carousel` 12,793,805 to 12,795,937,
  `half/carbon slide` 26,228,882 to 26,126,664, `half/batocera slide`
  23,352,374 to 20,226,779, `half/art-book slide` 8,630,328 to 8,641,656
  (the held rows take the batocera backgrounds' filters from 2.0 to 1.33 a
  pixel row; art-book-next's strips step two texel rows a pixel row,
  nothing to hold there: unchanged).

  **What was tried and removed: new NEON assembly.** The first version
  also added assembly kernels: three planes for opaque texels with the
  pixels stored without reading the destination, `vhadd.u8` at the weight
  128, 32-texel windows (`vtbl` then `vtbx`), the rows of an image two
  texel rows per pixel row averaged before the table lookups (weights
  126 to 130 taken as 128: two steps from the bilinear sample) and a NEON
  box filter row loop (`average_rows`). By instruction count under
  qemu-arm they were cheaper (`half/carbon slide` 26,228,882 to 20,908,970,
  `half/batocera slide` 23,352,374 to 15,821,321, `half/art-book slide`
  8,630,328 to 3,630,843, `half/carousel` 12,797,655 to 11,018,561).
  **The DE10-Nano says otherwise** (1080p carousels, gun plugged, work
  p50 per frame, ms; "no NEON": the same code built without
  `--cfg=neon_asm`, every kernel its scalar twin and `linear::enabled()`
  false, see "The same code without the assembly" under "`GL_LINEAR` with
  NEON"):

  | carousel | before | with the new NEON | without NEON |
  |---|---|---|---|
  | carbon | 25.0 | 21.5 | 20.1 |
  | carbon-2021 | 25.2 | 20.9 | 20.1 |
  | carbon-batocera | 70.4 | 61.6 | 63.2 (loops 119.7 / 105.2 / 106.6) |
  | art-book-next | 46.1 | 48.2 | 44.8 (loops ~80 / 77.6 / 74.2) |
  | Hypermax | 150.0 | 145.1 | 129.9 (loops 289 / 263 / 232) |
  | knulli | 21.6 | 21.1 | 20.4 |

  The gains are the algorithmic ones (the held rows); the new assembly is
  not faster than the scalar build on the board, slower on art-book-next
  and Hypermax, and the unsafe policy keeps assembly only where it is
  measured faster on the DE10-Nano. It is gone (`simd.rs` back to 12
  `unsafe` blocks, with the kernels it had): the 3-plane, wide-window and
  averaged-row paths of `linear.rs`, `average_rows`, the 128 weight's
  `vhadd`, and their tests. The instruction counts above do not predict
  the Cortex-A9's time: the NEON loops are held back by something the
  counts do not show (latencies, the write-combined or shared memory),
  which the board has to say.

  **The kernels that were already there and run on these paths**, whose
  value the board build without NEON puts in question (to be measured on
  their own): with `linear::enabled()` (`cfg(neon_asm)`), every
  `GL_LINEAR` RGBA quad of the software renderer goes through
  `simd::filter_windows` (16-texel windows, `vld4.8`, `vtbl.8`, four
  planes) and `simd::lerp_tint_over` (interpolation between the rows, the
  tint and the blend over the frame, white and tinted loops); the box
  filter and the nearest image loops use `simd::over` and `simd::tint`;
  rows reach the frame with `simd::copy_pixels` and
  `simd::copy_to_device`; solid translucent rectangles use
  `simd::over_const`.

  Not done then: prebuilt mip levels for footprints of two and more (a
  half-size frame builds none, and a level costs a third of the texture
  under `MaxVRAM` and box-filters where `GL_LINEAR` of the base level
  does not; done for the motion's frames on 2026-12-05 by the owner's
  decision, "Half-size copies of minified images"). What is left: the tiled carbon fiber's box runs (about 65 K
  runs of 16 pixels a half-size frame, 100 instructions around each: the
  first run of a pixel row copied along the row instead), the translucent
  overlays' blend passes, the 6.2 M-instruction byte loop of the first
  half-size frame (to confirm what it is, and whether the board's
  allocator takes the same path). On art-book-next the board's frame
  draws about 1.69 M pixels in the linear loops (`drawn_px`), the
  bench's 0.52 M: the real theme draws more layers than the seven
  strips the bench models (which ones is not known: a dump of the real
  draw list would say; strips with alpha or a translucent tint would
  also take the blend of the four-plane loops), so the bench understates
  its time; the bench is left as it is until then.
* **The rule** (`Motion::plan`). Half-size frames start on the second
  frame in a row whose dirty area covers at least half of the screen
  (empty frames in between, up to two, are an animation skipping frames,
  not an end; a small change ends the run). The motion ends, and the
  next frame repaints the whole screen at 1080p and presents it whole
  (diffs at 1080p follow), when three frames in a row repaint less than a
  quarter of the screen (it stopped; empty ones show nothing new; three,
  as the layer cache's animation gap: 24 or 30 fps animations on a 60 Hz
  display skip one or two), or when none of the last eight frames
  reached half of it (`SPAN`: an animation of a quarter to a half of the
  screen going on after a slide, a storyboard or a list's held key, is
  drawn at 1080p again after eight frames, as without the slide). A list
  scrolling, a still screen and the first frame of any change stay
  1080p.
* **A held direction** (2026-12-10). While a direction is held, ES's
  scroll tiers step the list on their own (the carousel 500 ms after the
  press, then every 200 ms; the game lists 500 ms, then 114, 32 and 16
  ms). The animation of a step often ended before the next one (always
  in the 500 ms before the first repeat; between later steps once a slow
  frame let the animation jump ahead), the three calm frames ended the
  motion, and the hold paid the 1080p repaint and then the next step's
  1080p first frame: 180 to 870 ms each on the DE10-Nano, the largest
  frames of a hold, and a loop (a 1080p first frame makes the animation
  jump to its end, which ends the motion again). Now an `IList` update
  that leaves the next step to come says so (`renderer::hold_motion`,
  taken by the software renderer's frame, cleared by `swap_buffers`),
  and a calm frame of such an update counts neither as calm nor as small
  (`Motion::plan`'s `held`). The steps' own frames count as before
  (steps that move less than a quarter of the screen end the motion
  after three of them), frames moving a quarter to a half of the screen
  count towards `SPAN` held or not, a release (or a list stopping at its
  end, its velocity back to 0) ends the motion after its three calm
  frames as before, and a held direction never starts a motion. What
  changes on screen: a screen still between two steps of a hold stays
  at half the size until the next step (at most one step delay, 500 ms)
  instead of being repainted at 1080p and left at once. Tests
  `the_pause_between_two_steps_of_a_held_direction_keeps_the_motion`,
  `a_held_list_keeps_the_motion_until_it_is_released`,
  `a_held_direction_holds_the_motion_between_its_steps` (`IList`). The
  menu core's rasterizer draws nothing for the unchanged frames of those
  pauses ([MiSTer notes](mister-fpga.md), "A frame that changes
  nothing"). Board measurements (no 1080p frame inside a hold in 25
  runs, against 16 in 8 of 28 control runs; carbon-batocera's held
  carousel 32.4 -> 41.9 and 42.4 -> 50.4 fps): the [motion frame study](../research/main-thread-motion-frame.md),
  "Sixth round".
* **A full-screen animation that never stops** (a theme's animated
  background, a full-screen storyboard) stays at half the size for as
  long as it runs, its text included: **the owner's decision
  (2026-11-20), no time limit** (test
  `a_full_screen_animation_stays_half_size_while_it_runs`).
* **The 1080p frame always comes.** While the motion is active, each
  frame asks the main loop for the next one (`power_saver::wake_in(0)`
  and `frame_elision::request`). Without it, the power saver's `instant`
  and `enhanced` modes let the loop wait for input until the screensaver
  is due once nothing holds it (a storyboard releases it with the update
  that draws its final state, itself drawn at half the size): the still
  screen kept its half-size frame. Now the calm frames and the 1080p
  repaint come, at most three frames (50 ms at 60 Hz) after the motion
  stops, then the loop waits (test
  `a_motion_ending_in_the_power_saver_s_standby_still_gets_its_1080p_frame`,
  a main loop with the real power saver in `instant`).
* **Only where it can be shown.** `Surface::half_frames` (false by
  default: the desktop window, the Raspberry Pi, the official menu's
  framebuffer) and `Surface::present_half`, which may still decline a
  frame (the frame is then drawn and presented at 1080p, whole). Frames
  with screen effects (Batocera's `screenshader`, applied on 1080p rows)
  and odd screen sizes stay 1080p.
* **The Sinden border stays at the full size.** A light gun that needs
  Batocera's border (`gun_manager::render_borders`) draws it over every
  frame, and it is part of the list: in a half-size frame it would be
  drawn at half the size, 38 pixels thick on the left and top and 40 on
  the right and bottom instead of 39 on all four sides (a half-size
  pixel samples the 1080p point `2h + 1`). When the border is one frame of
  one color on the four sides of the whole screen (the `thin` and `medium`
  sizes, which have no outer black border, at the full width: Batocera's
  default), `render_borders` also tells the renderer
  (`renderer::set_frame_border`, a `FrameBorder` of the list, next to the
  video key) and a surface that can show it (`Surface::half_border`)
  gets the half-size frame **of what lies inside it**: the list is
  translated by the border's corner before it is halved (`halve`'s
  `inside`: vertices, clips, bounds, the dirty rectangles; what lies
  outside, the border's own commands among it, is clipped away), the
  buffer is `(width - left - right) / 2` by `(height - top - bottom) / 2`
  (921x501 for 39 pixels at 1080p: 0.46 million pixels, not 0.52), and
  `present_half` passes the border on. The menu core shows the frame in
  a window shrunk by the border (`half_page_layer`: `dst` the interior,
  `src` half of it, the same 0x8000 step) over the table's
  `bg_color` set to the border's color (the core's ABI, `bg_color`:
  "under every layer"): the border is the core's own background, at the
  full size, sharp, on every frame, and nothing is drawn or copied for it.
  Only where the UI window covers the whole output
  (`compositor::half_border`: a smaller framebuffer would have its black
  bars take the color); the `big` size (a black outer border and a
  colored one), the `4:3` ratio, a surface that cannot and a border
  whose inside has an odd size keep the whole screen halved, the border
  in it at half the resolution. A border that changes (size, color, a
  screen resolution) repaints the whole half-size frame. The full-size
  frames, before and after the motion, draw the border as before: still
  frames are bit for bit the same (the existing tests, and
  `full_size_frames_keep_the_border_and_a_changed_border_repaints`).
  The UI itself is drawn inside the border (Batocera's screen margin,
  below): the half-size frame of the inside holds all of it. What the
  half-size frame no longer shows: whatever is drawn over the border
  after it on the whole screen (the crosshairs, the pointer) is clipped
  at the window's edge while the screen moves. Tests
  `half_size_frames_of_the_ui_shrunk_inside_the_border` (the slide
  recorded inside margins of 4, 5 and 7 pixels: nothing of the UI on
  the border, the half-size frame the halved list), the earlier tests
  `half_size_frames_leave_the_border_to_the_surface` (borders of 4, 5 and
  7 pixels: every pixel of the half-size frame is the full-size frame's
  at the sample points of the inside, with the frame repainted in
  parts), `without_a_surface_for_the_border_the_whole_screen_is_halved`,
  `halving_the_inside_of_a_border_clips_the_border_away`, the
  compositor's `a_half_size_page_inside_a_border_leaves_the_border_to_the_background`
  and `a_half_size_frame_inside_a_border_flips_through_the_table`.
* **Captures are 1080p.** `capture_shown` (Batocera's `fadeShader`, the
  frozen screen behind a menu, screenshots) with a half-size frame on
  display first draws the shown list again over the whole 1080p frame
  (presented to nothing: the display keeps the half-size frame until the
  motion stops).
* **Log.** One debug line when a motion stops (`N frames of motion at
  half the size, then the whole screen`), none per frame.
* **The layer cache and the parts drawn over the frame** are not used by
  half-size frames: they count as frames without a repaint (the cache
  is freed after four of them). Every half-size frame shown clears
  `frame_is_prev`: the 1080p frame that ends the motion is a whole
  repaint, with no prefix kept and nothing appended drawn over the
  frame from before the motion (test
  `the_full_size_frame_after_a_motion_is_not_drawn_over`).
* **Frame pacing (P1080-5).** A half-size frame flips a page like a
  full-size one: its table is held to the same grid
  (`FbSurface::pace`, shared with the full-size present; the wait for
  the core to leave the page is measured by `HalfPages::present` and
  left out of the frame's time).
* **Costs.** Unused (no surface showing half-size frames): one virtual
  call and a branch per frame, nothing allocated (on the menu core the
  surface's answer takes the compositor's lock once per frame). In use:
  the half-size buffer (2 MB at 1920x1080) and the halved list's arena
  (the frame's size in vertices and commands), allocated by the first
  half-size frame, reused by the next ones, and freed after four rendered
  frames without one; the halved list drops its texture references after
  each frame; per frame a copy of the list (vertices and commands) into
  that arena; a quarter of the pixels to draw and to copy. No mip level
  and no texture memory: nothing outlives the motion. One full 1080p
  repaint at the end of each motion. To measure on the DE10-Nano.
* **With a Sinden plugged (board, 2026-11-25, carbon's carousel at
  1080p, Right held 2.5 s).** The half-size frames were never switched off
  by the border: with the gun plugged and its border drawn they were 100 %
  of the held carousel's frames (an earlier run with a gun showed 0 %;
  its log has no "menu core detected" line: the official menu was
  showing, which has no half-size frames; the border is in the list like
  any command and halves with it). What a gun did cost was the
  driver (35 % of a core, see the [Sinden notes](sinden.md)) and the border
  drawn at half the resolution. Gun plugged, before / after (the current
  main, then the idle driver and the border around the half-size frame):
  23.7 -> 30.0 frames per second (no gun: 30.1), pixel loops 42.6 -> 36.8 ms
  (32.2 without a gun), pixels drawn per frame 1,133 k -> 971 k, presented
  518 k -> 461 k (the interior, 921x501), the system view's idle process
  CPU 19 % -> 3.8 % (0.8 % without a gun). Still frames unchanged.

### Frames drawn over the FPGA's background layer (MiSTer menu core, prototype)

**Owner's decisions of 2026-11-27** (the [background layer
study](../research/mister-fpga-background-layer.md), its steps 0 and 1:
the prototype P). While the bottom full-screen image of a frame moves
(Hypermax-Plus-PixN's wallpaper scales 1.0 to 1.2 and back forever), the
menu core's video layer shows it, scaled bilinearly and placed by the
table, and the software renderer draws the frame without it. Code:
`src/core/renderer/software/background.rs` (the choice, the switches,
the capture), the alpha kept by `mix` and `blend` in `software.rs`, the
NEON kernels' and flat tables' Rust twins chosen per frame (`simd.rs`,
`flat.rs`), `Backend::background_head` (called by `swap_buffers` after
the hidden head), `renderer::allow_background_layer` (the window, each
frame), and the compositor's side (`app/mister/compositor/background.rs`,
see the [compositor notes](mister-fpga.md)).

* **One pass, the alpha kept.** Under ES's `SRC_ALPHA,
  ONE_MINUS_SRC_ALPHA` every pixel of the frame is affine in the bottom
  image's value `W`: `P(W) = B + W * k`. The core composes the UI
  (premultiplied) over the layer as `UI + W * (256 - a9) / 256`: the UI
  must hold `B` and `a = 255 * (1 - k)`. The frame is cleared to
  transparent black (`0x00000000`, `Target::clear`) instead of black, and
  `mix_k::<true>` keeps the alpha lane that `mix` computes for free and
  drops, with the source's alpha taken as 255: `a + mul255(d_alpha, 255 -
  a)`, the "over" of the coverages, which is `255 * (1 - k)` (over an
  opaque pixel, 255: the pixel `mix` gives,
  `mix_keeps_the_coverage_and_opaque_pixels`). `blend_k::<true>`'s
  source-over keeps it the same way. What stores opaque pixels regardless
  (the NEON `over`, `over_const` and `lerp_tint_over` kernels, the flat
  runs' tables) takes its Rust twin in such a frame. **A const generic,
  `K`**: every pixel loop under `draw_quads` (and the flat runs) takes
  `<const K: bool>`, and `draw_quads` and the flat runs' entry choose
  `K` from `Target::keep` once per command (set on the frame's bands
  from a thread-local the main thread sets for the frame, as the
  half-size frames' `built_mips`). The NEON kernels have their own
  variant keeping the alpha (below). The frames without the layer run their
  own copy of the loops, the code they ran before (the owner's decision of
  2026-11-28, after a first version with the alpha kept in every frame
  and a runtime flag cost those frames 0.2 to 1.8 % more instructions);
  the copy keeping the alpha exists only in the binary. Frames with a
  blend reading the destination (ES's menu selector) are not drawn this
  way (the choice below).
* **Which image, frame by frame** (`candidate`, `choose`): the bottom
  images of the frame (`parts`): the first command left after the
  hidden head (the last full-screen opaque one), and every later one
  where no command before it drew (`cover`: the pixels it draws, exactly
  for an axis-aligned quad, the renderer's spans; the commands before
  it in one box), that the layer could show (`shape`): a single
  axis-aligned quad, not mirrored, of an opaque RGBA texture, of one
  color on its four vertices (its tint is baked into the layer's
  picture, its alpha becomes the layer's opacity), blended source-over,
  not tiled, or tiled one texel per pixel (below). A part drawing the
  same pixels as an earlier one (the same quad, or the same tiled quad
  moved by whole tiles), beside it (their covers sharing a whole edge),
  joins its group. The layer shows the group covering the most of the
  screen, at least half of it.
  Every command of the frame source-over; no video key (the prototype's
  layer is the video's); no screen effect; the window allowing it (the
  view alone: no menu, no screensaver; `renderer::allow_background_layer`,
  taken by each `swap_buffers`). A light gun's border (`FrameBorder`)
  clips the layer to the screen inside it. The group's commands leave
  the frame: the first command of the frame is dropped
  (`background_head` returns 1), the others are blanked in place
  (`DisplayList::blank`: clip and bounds emptied, so that the commands
  keep their places for the sprites and the layout). Taking a part that
  is not the first command is exact: nothing before it drew where it
  draws, so it is the bottom of its pixels. A capture draws the group's
  commands first, each in its place.
* **Why the board took nothing at first** (2026-12-04, a probe of the
  real theme sets, `probe_a_real_themes_system_view`, ignored, run with
  `MISTERSTATION_PROBE_THEME`: the system view of a theme set on this
  machine at 1920x1080 over a surface with the layer and half-size
  frames, Right held, each frame's choice traced). carbon-batocera's
  default subsets (`systembackground` "consoles") hide `bg.png` and draw
  each system's own 1280x720 picture (`backgroundMachines`, white,
  opaque) translated with its system: two pictures on screen while the
  carousel slides, the left one clipped to the whole screen, the right
  one to its part. The first command was the left system's: under half
  the screen half the time, and the right one never looked at (its
  bounds, a pixel of margin around the vertices, overlapped the left
  one's). Now the larger part is shown. carbon (RetroPie) draws
  `carbon_fiber.png` (32x32) tiled over the screen, one copy per system
  translated with it: refused as tiled until the tiled pictures below.
* **The board's second run** (2026-12-04, stillbg2): no gain, and
  carbon-batocera slower (71.5 to 79.3 ms of work). carbon-batocera's
  held carousel brings a new system's picture every two to four frames
  at its 8 frames a second: each was uploaded (50 to 221 ms on a thread
  beside the two drawing ones, the texels copied first on the UI thread)
  and shown for a frame or none, each switch repainting the screen.
  Now a picture is uploaded only once the layer wanted it `STAY` (6)
  frames in a row (`Surface::show_background`'s `upload`): a moving
  wallpaper, carbon's fiber (one picture for every slide), never a held
  carousel's systems' pictures; nothing is made ahead any more, and the
  upload thread runs at the lowest priority (`setpriority`, nice 19: the
  frames keep both cores). carbon took nothing: with the Sinden guns'
  border shown the frame is drawn inside the screen margin, its tiled
  fiber scaled by 0.97 (not one texel per pixel). The choice now reads
  the frame's layout when it has one (the frame without the margin,
  recorded for the half-size frames: `margin::Layout`, one command for
  each of the frame's), and places the layer's quad inside the margin
  where the frame shows it (`Candidate::inside`: the video layer scales
  it as the core scales the half-size frame). With the border hidden the
  board took nothing either and the probe takes the fiber: to see on the
  board, each motion now logs once why its bottom image stays in the
  frame ("the bottom image stays in the frame: ...", debug), and the
  switch to the layer says the picture's size, whether it is tiled and
  how many parts it has. The probe now runs as the board: camera pages
  wanted, the board's settings, uploads taking two frames, the border's
  margin (`PROBE_BORDER`).
* **The board's third run** (2026-12-04, stillbg3): carbon's fiber
  reached the layer once, late: it waited six frames of a motion, then
  its 1952x1112 upload took 750 ms at nice 19 beside the drawing
  threads, done after the motion. A tiled picture is one picture for
  every system and every frame: it is now uploaded at once, and made
  while the screen rests (`Surface::prepare_background`, at the view's
  first frames and after each motion), so that a motion shows it from
  its first frames that want it. The compositor converts one period of
  the tile's rows (the tile's height, two of them for an odd one) and
  copies the others: the upload is the 3.3 MB of writes (about 35 ms),
  not a conversion of 2.2 M pixels. carbon-batocera's draw loops were
  13 to 18 ms slower than the margin-fix base with no upload and the
  layer never used: the renderer's frame path does nothing else then (a
  scan of the frame's commands, a lock of the compositor's state, no
  repaint), and the base is ten main commits older (5e61c29b against
  18b7556f): an A/B of main alone separates them.
* **Tiled backgrounds** (ES's `<tile>true</tile>`): a repeated texture
  drawn one texel per pixel on whole pixels and whole texels (each pixel
  center samples one texel's center: the picture is the tile repeated,
  whatever the filter) is shown as a picture of the tile repeated
  (`renderer::Tile`: its size, the texel column and row of its first
  pixel, the rows' direction; made by the compositor's upload thread),
  one tile wider and taller than the group's cover, placed on the tiles
  so that it is the same picture wherever the systems slide (1920 is 60
  tiles of 32: the two systems' copies line up and join one group).
  Shown 1:1: no filtering question. A tiled texture drawn at another
  scale stays in the frame (its picture would change with the scale).
* **Color layers** (2026-12-05, knulli): a bottom image of one color (an
  opaque texture whose texels all hold one value, `white.png`, which in
  knulli is `FFF1E8`, tinted by an opaque vertex color) takes with it
  the color layers drawn right after it (`color_stack`, at most four):
  axis-aligned quads inside its pixels, with its clip, blended
  source-over, untextured or of one texel value at their base level
  (under two texels per pixel), of one color or a gradient along one
  axis (top corners alike and bottom ones, or left and right). knulli's
  system view draws four full-screen quads of `white.png` per system:
  `hide` in the base color `121212`, `colorTop` and `colorBottom` (the
  main color `4E97D1` from alpha 0 to `0x13` and back, each half the
  screen) and the smooth `colorMask` (the base color at `0x7F` fading
  across to the main color at 0: the corners `gradientType="vertical"`
  gives). Before this the layer took `hide` alone and the three
  translucent layers stayed in every half-size frame: 960x540 pixels
  blended twice (the board's dump, m33: 12.8 and 13.2 ms for `colorTop`
  and `colorMask` in a held frame, two threads summed, `--debug` on).
  The picture is a `renderer::ColorStack`: the base color, the layers'
  corners from the bottom image's corner (on 1/1024 of a pixel, so that
  a carousel's fractions of a pixel give the same numbers wherever the
  stack is) and their colors and texels; its rows are made from those
  numbers (`ColorStack::row`) the way the renderer draws the layers in a
  full-size frame (`rect_spans`, `gradient_spans`: a row's color, or a
  column's, `lerp_col` at the pixel's center, the texel tinted by it,
  filled or mixed by its alpha): the frame's pixels bit for bit before
  the layer's conversion to 4:2:0. The compositor's upload thread makes
  them, with no texels copied, and the picture is made while the screen
  rests, as a tiled one (every system draws the same stack: one
  picture for the whole held carousel; during a motion a new stack waits
  `STAY` frames as other pictures). The layers leave the frame with
  their bottom image (blanked, the first command dropped) and come back
  for captures (`Bottom` keeps each command with its own texture). Not a
  layer: four different corners, a texture of several texels or
  repeated, minified to its mip levels, another clip, past the bottom
  image, and a quad of nothing (the carousel's transparent rectangle,
  every corner at alpha 0: the same picture whether it follows or not;
  it stays in the frame, where it draws nothing). The two systems of a
  slide each draw their stack at their own place: one picture, shown
  under the larger one; the smaller one's stack stays in the frame (the
  layer is one quad: the two copies side by side would be a picture two
  screens wide, past the layer's 2032 columns). **Some layers off the
  screen**: a command wholly outside the scissor is not recorded (the
  leaving system's top band while it slides up): a stack missing layers
  that the picture of the frame before has, outside what the frame shows
  of it, keeps that picture (`ColorStack::shows_as`). **Copies
  overlapping** (a system drawn over part of the other): only the first
  is a bottom image (nothing drew under it); the later one stays in the
  frame, over the layer. Inside a screen margin the stack is read from
  the frame on the screen (`Candidate::on_screen`: the margin's frame
  draws the layers scaled, not the layout's).
* **Half-size seams** (2026-12-05): under a motion's half-size frames
  the layer's clip goes out to whole half-size pixels (`on_halves`,
  inside the frame around the screen). Where the larger system ends
  between the two pixels of a half-size one (fractions of a pixel while
  the carousel slides) the half-size frame gives that pixel to one
  system: to the one in the layer, the frame left it transparent over
  both its pixels while the layer's clip, the full-size cover, ended
  after the first: one column of nothing under the frame at the seam
  (found by the knulli slide's test, true of every picture); the other
  system, drawn in the frame, hides the layer where it has the pixel.
* **While it moves**: from the second frame in a row that moves it
  (position, size, opacity, compared bit for bit, the same texels) to
  three frames in a row without a move (`RUN`, `CALM`); a new image is
  drawn in the frame until it moved twice. The surface says whether the
  layer can show it now (`Surface::show_background`: the menu core with
  two UI pages, no video playing, the picture uploaded); the frames
  before that draw it themselves.
* **Or under the frames of a motion, still or not** (2026-12-04): while
  the half-size frames' motion is on (`half::Motion::steady`: started, its
  frames drawn at any rung of the quality ladder, not a capture), a
  still bottom image goes to the layer too, from the motion's first
  frame after the one that started it. Those frames repaint most of the
  screen, and with it the image under what moves (carbon-batocera's
  carousel: its tinted background at 1.10, about 2.2 texels per
  half-size pixel through `GL_LINEAR`, over the whole frame). It leaves
  the layer a frame before the motion could end (two calm frames in a
  row, or seven small ones: one more would reach the motion's `CALM` or
  `SPAN`), so the frame that ends the motion, at the full size, draws it
  as before: still frames keep ES's pixels. That switch repaints the
  whole screen, which the motion counts as a large frame (three more
  calm frames before it ends); so that the switch does not come back
  every few frames, the image is not taken again before the next
  motion (`spent`). Every rung, not only the halved ones: the ladder's
  trials of a higher rung would otherwise switch it off and on. Outside
  a motion a still image stays in the frame (today's bandwidth, ES's
  pixels).
* **Switches** (on, off, a capture): the whole screen is repainted (the
  alpha changes everywhere) and the layer cache emptied (what it kept
  was drawn over the other clear). The dropped command leaves the
  display list before `render_list`, so the diff, the layer cache's
  prefix and the half-size frames see a frame without it: a frame where
  only the wallpaper moved repaints nothing (the table moves it).
* **The half-size rule** counts the whole screen as moving while the
  layer shows the image because it moves, or the image moved or changed
  this frame (a carousel's backgrounds sliding, the next system's
  picture: `background_moves` in `half::motion_frame`; a still one under
  a motion does not: the frames' own changes keep or end the motion):
  Hypermax's UI keeps its half-size frames, the wallpaper stays at the
  layer's full resolution.
* **Captures** (a menu's frozen background, a screenshot,
  `capture_shown`) draw the frame again with its bottom image (kept with
  the frame on display) at the full size, not shown; the next frame
  repaints everything.
* **Not kept by this prototype**: a still bottom image outside a motion,
  a translucent bottom image over something else than the clear (only
  the first command is taken), moving full-screen images that are not at
  the bottom (class D, left out by the owner), tiled backgrounds drawn
  at another scale than one texel per pixel, a bottom image whose texels
  have alpha (`backfade.png` when a system has no picture of its own).

**A still background under a motion: the tests**
(`software/background/tests.rs`, 2026-12-04). carbon-batocera's slide
modelled at 96x64 (its tinted image at 1.10 from the corner, one copy per
system clipped to its part, an overlay in each part, the logos sliding,
a bar): the layer takes the image from the frame after the motion
starts to a frame before it could end, with the tint and the union of
the two parts; each half-size frame drawn without it, composed over the
image drawn alone at half the size as the core composes, is within 3
levels of the half-size frame drawn with it; the frame that ends the
motion is the full-size frame bit for bit (the reference renderer's and
`rasterize`'s); without half-size frames nothing is asked of the
surface; a capture during the motion is `rasterize` of the frame bit for
bit (the twin's part drawn by the first command); a menu gives the frame
its image back at once; the twins' cases (beside or not, something drawn
there before it, another tint, texture or position, a vertical slide).
The compositor's tests: the tinted picture's planes are the modulated
texels' (white unchanged, another tint another picture), and a quad at
1.10 cropped at its top samples, at each output pixel, the texel the
frame samples there.

**The sliding carousels' tests** (2026-12-04, after the board's first
run): carbon-batocera with its default subsets modelled (each system's
own picture translated with it and clipped to its part, the static
`backfade.png` with alpha, the logos; `a_sliding_carousels_backgrounds_go_to_the_layer_the_larger_first`):
the layer shows the larger part from the motion's frames on, each
system's picture in turn, the composed
half-size frames within 3 levels, the frame ending the motion exact.
carbon's tiled fiber modelled (an 8x8 repeated tile over the 96x64
screen, one copy per system, the center fade, the band and logos;
`a_tiled_background_sliding_goes_to_the_layer_as_the_tile_repeated`):
both systems' copies in one group, one tiled picture all along (the
screen and a tile more, placed on the tiles), the composed frames within
3 levels, the end frame exact; a capture during it exact; tiling refused
at another scale, off whole pixels or on a texture not repeated. The
choice's cases: the larger part first or not, copies beside it, a part
under something drawn before it. After the second run: a held
carousel's pictures (a new one every three frames, uploads of two
frames) are never uploaded; carbon's fiber is uploaded once, at its
`STAY`th frame, shown two frames later and at once in the next motion;
inside a margin the tiled fiber is chosen from the layout and placed
where the frame shows it. The
compositor's: the tiled picture's luma planes are the tile repeated at
its phase, shown one texel per framebuffer pixel, another phase another
picture.

**Its instruction counts** (the insn guard, ARMv7 under qemu-arm,
2026-12-04): a model of carbon-batocera's view (`bench_half_batocera_static`:
the tinted 1280x720 `bg.png` at 1.10 once per system on screen, clipped
to its part, the controller overlays, five logos, the bottom bars,
Batocera's rendering), a half-size frame of its slide: 10,173,885
instructions with the image (`half/batocera static`), 3,273,474 over the
layer (`half/batocera static, layer`, -68 %): the image's linear
sampling is gone, and the frame no longer repaints the whole screen (the
two parts' clips change at every step, which made the frame dirty
everywhere). `half/hypermax` (its wallpaper moving: the same rule as
before) 21,345,103 and `half/batocera slide` 17,680,152 in the same run,
their baselines within noise. Frames without the layer run the code
they ran (the choice is in `background`, before the frame).

After the board's first run (2026-12-04): carbon-batocera with its
default subsets (`bench_half_batocera_slide`, each system's own picture
sliding, the static `backfade.png`, the logos) 17,680,106 instructions
a half-size frame, 13,052,936 with the larger system's picture in the
layer (`half/batocera slide, layer`, -26 %); carbon (RetroPie,
`bench_half_carbon_slide`, the tiled fiber one copy per system, the
center fade, the bar, the controller, the band, the logos, the text)
19,014,642, 9,408,870 with the fiber in the layer (`half/carbon slide,
layer`, -51 %). The other half-size benches within noise in the same
run.

**Color layers: the tests and counts** (2026-12-05). The picture is the
frame's pixels: 300 random stacks (a bottom image of one texel value,
tinted, at least half the 96x64 screen, one to four layers on quarter
pixels, of one color or a gradient either way, untextured or of one
texel with alpha, smooth or not), each row of `ColorStack::row` against
`rasterize` of the stack, bit for bit
(`a_color_stacks_picture_is_what_the_frame_draws`). The layers that
join and those that stop the run, a bottom image that takes none
(several texels, translucent), at most four. knulli's slide modelled
(`knulli_slide`: each system's four quads at fractions of a pixel, the
entering one clipped from its first pixel, the carousel's transparent
rectangle, a logo): the larger system's stack in the layer from the
motion's frames on, its four commands out of the frame, the composed
half-size frames within 3 levels of the frame drawn with it, one picture
for both systems made at rest (one upload), the frame ending the motion
exact; a vertical slide whose leaving system lost its top band keeps the
picture; copies overlapping, the frame over the layer's picture placed
as the core places it within 3 levels of `rasterize`; a capture exact.
The compositor's: a stack's luma rows are `ColorStack::row`'s, and it is
another picture than its texture's. The probe of the real theme
(`knulli-sweep`, the border shown): a picture of four commands per
system (`runs [4]`), uploaded once, before the first motion.

knulli's slide at 1920x1080 (`bench_half_knulli_slide`: the two systems'
stacks, the transparent rectangle, two logos of 1728 pixels and their
reflections, Batocera's rendering), ARMv7 instructions of a half-size
frame: 7,835,567 with the stacks in the frame (`half/knulli slide`),
5,354,746 with the larger system's in the layer (`half/knulli slide,
layer`, -32 %); the logos and their reflections
(`GL_LINEAR`) are most of what stays. The other half-size benches and
`static_frame` within noise in the same run (`half/carbon slide`
19,014,198, `half/batocera slide` 17,680,743, `half/hypermax`
21,343,726). On the board the layers' blends cost more than their
instructions say (about 25 ns a pixel in the m33 dump, `--debug` on).

**Instruction counts** (ARMv7 under qemu-arm, the insn guard's benches,
measured against the same tree without the change on the same machine).
The first version (the alpha kept in every frame, a runtime flag) cost
the frames without the layer 0.2 to 1.8 % more (`spans/game list` 11.14
to 11.27 M, `triangles` 36.20 to 36.85 M, `half/hypermax` 26.56 to
26.77 M, `half/art-book slide` 8.64 to 8.73 M); with `K` they run their
old code. Against main (c6295625, the half-size box cache, the same
machine, `tools/guard/guard.py insn --only spans/,triangles,half/`):
`spans/system view` 15,075,215 to 15,071,537, `spans/game list`
11,018,617 to 10,993,316, `spans/batocera game list` 25,150,206 to
25,102,394, `spans/game grid` 12,403,300 to 12,386,949, `half/carousel`
12,854,508 to 12,851,819, `half/carbon slide` 26,275,928 to 25,130,420
(-4.4 %: code layout, the frames are the same), `half/batocera slide`
17,692,980 to 17,674,231, `half/art-book slide` 8,647,583 to
8,623,441, `half/hypermax` 21,349,007 to 21,339,066 (the same frame
hash), `triangles` 36,198,792 to 36,199,291: within the guard's noise or
lower.

**The frames over the layer.** Hypermax's half-size frame drawn without
its wallpaper (`BENCH_BACKGROUND=1`, a whole repaint each frame, after
the box cache): with the Rust twins of the NEON kernels, 21.76 M
instructions against 21.34 M for the frame with its wallpaper (the
wallpaper's work comes back as the twins' blends of the two full-screen
overlays); with the NEON kernels' variants keeping the alpha (the
owner's approval of 2026-11-28, after the board campaign below), 14.92 M
(-30 %). The variants (`simd::neon::over`, `over_const`,
`lerp_tint_over` with `K`): the same loop, the alpha byte written as
`a + mul255(d_alpha, 255 - a)` instead of 255 (the destination's alpha
saved in a spare register first: four more instructions per 8 pixels),
inside each kernel's existing `unsafe` block (no new block: the
allow-list count of `simd.rs` stays 12); bit for bit their Rust twins
over destinations of any alpha (`kernels_keeping_the_alpha_are_their_rust_twins`,
run on ARM under qemu-arm). Their time on the DE10-Nano against the
twins is to measure before the merge (the unsafe policy).

**Free when unused.** On every platform but the menu core: one virtual
call per frame (the surface's `background_layer`, false), a
thread-local write per frame and one read per band, one flag tested per
command (`K`'s choice); the pixel loops' code is the old one; nothing
allocated. On the menu core without an
eligible image: the same plus a few comparisons on the first command and
one pass over the commands' blend factors. `mix` costs what it cost
(the same operations, the alpha lane kept instead of masked).

**Two pictures (ABI 1.7).** From the menu core's ABI 1.7 a second picture
layer composes over the first (the [compositor
notes](mister-fpga.md), "Two pictures in two layers"). Under the frames
of a half-size motion the renderer looks, once it has the frame's bottom
image `A` (one picture: one part, not tiled, no colour layers), for a
second large picture, from the display list alone:

* **a cross-fade** (`upper_of`): the command right after `A`, a quad the
  layer could show (axis-aligned, opaque texels, one vertex color,
  source-over, not mirrored), not tiled, over half the screen or more,
  where no command before `A` drew. The core composes `A` then it, as
  the frame does: two source-over blends in that order (the incoming
  picture's slide is its position, its opacity its fade);
* **a slide** (`beside_of`): another bottom image of another texture,
  where nothing was drawn before it, clear of `A`'s pixels, both together
  over half the screen.

When the surface shows both (`Surface::show_pair`: their pictures were
uploaded ahead), both commands leave the frame (the first dropped, the
other blanked), the frame keeps each pixel's alpha, the screen counts as
moving, a capture draws both back first. Switching between one picture
and two repaints the whole frame once (`background_frame`), as switching
the layer on or off. A frame at rest gives the surface its bottom image
(`Surface::picture_at_rest`): the pictures a view named ahead are
uploaded once a frame at rest draws one of them. Elsewhere (another
platform, an older core) the surface says no and nothing changes: the
default `show_pair` is false, `picture_at_rest` empty; the cost per frame
under a half-size motion is the two looks (a few comparisons on the
command after `A`, or one pass over the commands' covers).

Tests (`software/background/tests.rs`): a cross-fade of two systems'
pictures under a translucent fade and moving logos, frame by frame
through the motion, goes to the two layers from its half-size frames on,
the outgoing picture under the incoming one with their opacities; the
half-size frames drawn without them, composed over both pictures drawn
alone, are within 3 levels of the frames drawn with them; the frame that
ends the motion is the full-size frame, exact; a slide of three systems'
pictures goes to the two layers side by side; a picture over another
command, or with alpha, makes no pair.

### Frames over the page of their camera group (MiSTer menu core, stage A)

**Owner's decisions of 2026-11-28** ([decisions](../research/decisions.md),
"FPGA layered composition"; the [layered composition
study](../research/mister-fpga-layered-composition.md), section 9, stage
A). Most full-screen motion in ES is a camera moving over content that
does not change: the carousel's extras (`(i - camOffset) * screen width`),
the slide between the system view and a game list (`MoveCameraAnimation`).
While the camera moves, the menu core's background layer shows that
content as a page and the software renderer draws only what lies above
it. Code: `src/core/renderer/pages.rs` (the camera groups),
`src/core/renderer/software/page.rs` (the page, the frames over it), the
views' groups (`SystemView::extras_page`, `ViewController::views_page`),
`Backend::page_head` (called by `swap_buffers` after the hidden head,
before `background_head`), and the compositor's side
(`app/mister/compositor/page.rs`, see the [compositor
notes](mister-fpga.md), "Camera pages in the background layer").

* **Camera groups, explicit.** A view opens a group around what moves
  with its camera (`renderer::begin_page_group`, `end_page_group`) with a
  `PageSpec`: a key (what the page shows: the systems or views of its two
  screens), its layout (two screens side by side, `Wide`, or stacked,
  `Tall`) and the camera, the screen's corner in the page (a float).
  Only when the backend can show pages (`renderer::pages_wanted`, which
  the backend sets at each frame): otherwise nothing is recorded twice.
  A group inside a group is part of it; only a frame's first group is
  kept. A video key drawn in it leaves it out.
* **Recorded twice.** Each command of the group goes to the frame's list
  exactly as before (the frame's list is the same with and without a
  group: `the_frame_is_recorded_as_without_a_group`) and to the group's
  page-space list: `set_matrix`'s translation moved by the camera
  *before* ES's rounding, so each element is rounded where a still screen
  rounds it (the sum snapped to 1/64 of a pixel first: the camera's
  fraction leaves a few ulps that change from a frame to the next, and an
  element on a half pixel, a centered text, would round up and down;
  `an_element_on_a_half_pixel_rounds_the_same_in_every_frame`), and the
  clips moved with it. A view gives the place its own
  clips move with (`renderer::push_clip_rect_at`: its float corner, and
  the size of a still screen's clip, Batocera cutting its clip at the
  screen's edge); other clips move by the camera in whole pixels (a pixel
  off where a component truncated a fraction: the comparison below allows
  it). ES's `pushClipRect` starts a clip that begins left of (above) the
  one under it at that one's edge with its width (height) kept, so the
  frame draws a system's extras past its right edge while it slides off
  to the left: in the page, such a clip reaches the page's end, which
  gives the same pixels in every window of it. Commands the frame drops
  (off the screen) are kept when they lie in the page: a page holds the
  motion's two screens, not what one frame shows
  (`a_camera_group_is_recorded_where_the_still_screen_draws_it`: every
  frame of a slide records the same page-space commands, bit for bit,
  which are the still screens' at their place in the page).
* **The page** (`page_head`). The page holds the group's first
  page-space commands that are the same in two frames in a row
  (`pages::common_prefix`: textures and versions, colors and texture
  coordinates bit for bit, positions within 1/64 pixel, clips within a
  pixel): from the first that changes (a game's image fading in as it
  loads while the views slide, a text scrolling, a storyboard) the group
  is drawn in software over the page with the rest of the frame. Each
  page-space command knows the frame's command drawing it
  (`PageFrame::pairs`, `frame_head`): the frame drops the commands the
  page holds, and none of the others (a frame command the page drew
  nothing of ends what a page may hold). When the surface can take a
  page (`Surface::page_free`), those commands are drawn over black, a chunk of rows at a
  time (eight bands), by the frame's pixel loops, bands and helper
  thread, and turned into RGB565 with an ordered 4x4 Bayer dither (each
  channel `(c * max + t) / 255`, `t` from 7 to 247: the core's decoded
  levels average to `c` over the matrix, the error is noise that moves
  with the picture); the surface uploads it (`Surface::upload_page`).
  Tests `a_group_whose_content_changes_keeps_a_page_of_what_holds` (a
  translucent image new at every frame: the page holds the background
  under it, within the same tolerance as below) and
  `a_group_whose_first_command_changes_stays_in_software`.
* **Only when it pays** (after the first board campaign, 2026-11-29:
  carbon's 3840x1080 page took 450 to 970 ms to draw and convert on the
  main thread, a stall at the start of every move and of every pair of
  systems a held key passed, for 3 to 4 frames over the page: every
  carousel lost frames). A page is made only when the camera keeps moving
  over its two screens at least twice as long as the page costs before
  it shows (`PageSpec::left_ms`, what is left of the view's animation; 0
  while a key is held: the camera leaves the pair first): its drawing,
  measured on the last page made (a guess of 40 ns a pixel before one),
  and its upload (20 ns a pixel). The RGB565 conversion is done by each
  band's thread right after the band, from tables built at compile time
  (`LUT`: three loads and two ORs a pixel), not after the drawing on one
  thread. Logged at the info level: each page made (its size, commands,
  milliseconds, the motion's time left), shown, left after N frames, and
  uploaded (the compositor); the perf-stats frame log has two more
  columns, `over_page` and `page_build_us`. A page drawn ahead (below)
  does not need this rule: it costs nothing to the motion.
* **Pages drawn ahead** (the owner's decision 9 of 2026-11-29). A still
  frame may carry a group for the page of the view's next move
  (`PageSpec::ahead`, the camera on the page's first or second screen;
  never shown in that frame). When the surface does not hold that page
  (`Surface::page_slots`, `page_held`), once the group's first commands
  held for two frames, the backend draws it in the frames that present
  nothing (`Backend::page_ahead`, after the frame and its table): a
  step of rows worth about 4 ms (`STEP_NS`, from the drawing measured on
  the last page, and the upload's 20 ns a pixel), drawn and converted by
  the bands as above and written to the surface by the main thread
  (`Surface::write_page_rows`, no upload thread), and asks for the next
  frame (`frame_elision::request`, `power_saver::wake_in(0)`) until the
  page is whole. A frame that presented something (an animation on the
  screen) gets no step: the idle time only. A frame without that group
  (the camera moves, a menu opens, another view) or whose group no longer
  starts with the page's commands drops it (`Surface::drop_page`). At
  most four pages are drawn ahead before the camera moves over a page
  again (`AHEAD_PAGES`), so that a page let go again and again is not
  drawn forever. The pages held are told to the views
  (`renderer::set_pages_ahead`, `page_ready`): once those of both moves
  are held, a still screen opens no group, draws nothing more and asks
  for no frame; the pages no view asks for while no group is recorded are
  let go after `IDLE_FRAMES` rendered frames, as before. A move whose
  group no longer starts with its page's commands (the view's content
  changed) lets that page go, to be drawn again at rest. Logged at the
  info level: each page drawn ahead (its size, commands, rows a frame),
  whole (its frames, the idle milliseconds spent, the drawing's), or
  dropped (its row, why).
* **Page clips reach the page's end.** A clip a view places in the page
  (`push_clip_rect_at`) reaches the page's end in page space, as ES's
  clip quirk makes a clip starting left of the screen reach the screen's
  end: a system's clip at rest and the same clip moving (left of the
  screen then) give the same page.
* **The frames over it.** While the frame's group still starts with the
  page's commands, the surface shows the page with the camera rounded to
  whole pixels (`PageLayout::offset`, `Surface::show_page`), the page's
  commands leave the frame, and the rest is drawn over transparent black
  keeping each pixel's alpha (`Target::keep`, the prototype's loops,
  below): the core composes it premultiplied over the page. The diff and
  the dirty rectangles see only the UI: a carousel frame over its page
  repaints the logos' rows.
* **Switches** repaint the whole screen (the alpha changes everywhere)
  and empty the layer cache (`background_frame`, shared with the
  prototype). The motion's last frame has no group: the software's exact
  frame, the whole screen.
* **Only where it can be shown.** The surface (`Surface::page_layer`:
  the menu core with two UI pages, no video playing); the window's
  permission (the view alone: no menu, no screensaver); no screen effect;
  no video key in the frame; every command above the page source-over (a
  destination-reading blend would read a partial sum: every command of
  the frame is asked, the group's included, since a page may hold only
  its first ones;
  `a_blend_reading_the_destination_over_the_page_keeps_the_frames_in_software`);
  the group the frame's first commands (the bottom of the frame). A page
  not ready yet (its upload runs), or whose content changed: the frame is
  drawn in software, bit for bit as without pages
  (`frames_without_a_page_are_the_software_frames_bit_for_bit`).
* **XRGB8888 pages at fractions of a pixel** (the menu core of ABI 1.5,
  stage B; the [compositor notes](mister-fpga.md), "Bilinear camera
  pages"). The surface says which pixels its pages take
  (`Surface::page_format`: `PageFormat::Rgb565` by default,
  `Xrgb8888` on a core of 1.5 with its pages in the cores' DDR3), asked
  for each page made or drawn ahead and kept with it (`Built::format`,
  `Ahead::format`). An XRGB8888 page is the frame's own pixels: the
  bands draw straight into the page (`render_page`) or into the step's
  rows (`page_ahead`, `PageRows::Xrgb8888`), without the RGB565
  conversion (`Bands::rows` with no `out`), drawn over black, opaque.
  `show_page` takes the screen's corner in 16.16: for an XRGB8888 page
  the camera itself (`PageLayout::offset_fx`, clamped to the page), for
  an RGB565 one its nearest whole pixel shifted (`PageLayout::offset`,
  as before); the core then moves the page by fractions of a pixel,
  bilinear. The cost model counts the upload at 10 ns a byte (20 ns a
  pixel in RGB565, 40 in XRGB8888) next to the drawing measured on the
  last page. Checks (`software/page/tests.rs`): the page is the two
  still screens' pixels exactly
  (`the_1_5_page_holds_the_two_still_screens_exactly`); a slide on whole
  camera pixels composes to the software frames within the core's blend
  of the UI (3 levels, mean under 0.5;
  `frames_over_a_1_5_page_compose_to_the_software_frames`); at fractions
  of a pixel, every pixel of a frame over the page is exactly the core's
  bilinear sample between the frames drawn whole at the camera's whole
  pixel and the next one
  (`frames_over_a_1_5_page_interpolate_the_frames_drawn_whole`); the
  sample the PC's simulated layer and the tests use (`page_pixel`) is
  the model's bilinear background layer, pixel for pixel
  (`the_page_pixel_is_the_models_bilinear_background_layer`). Frames
  over an XRGB8888 page allocate nothing either
  (`page_frames_allocate_nothing` runs both formats).
* **Half-size frames** (P1080-6) stay the fallback, as the owner
  decided: a frame over a page is drawn at the full size (it draws a
  tenth of the pixels), the frames without one keep the motion rule
  (`half_size_frames_are_the_fallback_not_the_frames_over_a_page`).
* **Captures** (`capture_shown`) over a page draw the frame again with
  the group's commands, kept from the frame on display in a list reused
  from frame to frame (`a_capture_over_a_page_is_the_whole_frame`).
* **Pixel checks** (`software/page/tests.rs`): a slide on whole camera
  pixels composed by the core's formula (`abi::blend`, premultiplied,
  over the page decoded as the ABI decodes RGB565) is the software frame
  within 11 levels of red and blue and 7 of green (RGB565's step, 8.2 and
  4.0, and 3 levels of the two blends), the mean error under 1.5 levels
  (`frames_over_the_page_compose_to_the_software_frames`); the page is the
  two still screens' pixels in RGB565, pixel for pixel
  (`the_page_holds_the_two_still_screens_in_rgb565`); the dither stays
  within a step and averages to the color. Fractional cameras: each
  element is at most a pixel from where ES's frame draws it (ES rounds
  each element's translation with the camera, the page without it, and
  the layer moves by the camera rounded), the owner's whole-pixel moves.
* **Free when unused**: without a page layer, one call to the surface
  per frame and one thread-local write; the views open no group; per
  `set_matrix`, clip and command recorded, one test of the recorder. With
  pages: per frame in motion a copy of the group's commands in page
  space (a list reused from frame to frame) and its comparison with the
  page's; per page made, the RGB565 page (4 or 8.3 MB at 1080p; the
  XRGB8888 page of ABI 1.5: 8.3 or 16.6 MB, drawn in place, no chunk)
  until the surface uploaded it, a chunk of rows (1.5 MB at 3840 pixels
  a row) while an RGB565 page is drawn, and a copy of its page-space
  commands (they hold the page's textures until four frames without a
  group). Nothing allocated per frame.
* **Instruction counts** (the insn guard's benches, ARMv7 under
  qemu-arm, 2026-11-29, against the baselines of main): `spans/system
  view` 15,065,982 (15,075,215), `spans/game list` 10,977,951, `spans/game
  grid` 12,394,696, `spans/batocera game list` 25,105,903, `half/carousel`
  12,851,888, `half/carbon slide` 25,131,430, `half/batocera slide`
  17,676,516, `half/art-book slide` 8,627,903, `half/hypermax` 21,340,205,
  `triangles` 36,198,517: the same as main within its noise.
  `static_frame` (a frame recorded and found unchanged) 497,698 against
  main's 496,905 built and counted on the same machine (2026-11-30, with
  the pages drawn ahead; +0.16 %: one flag tested per command recorded,
  clip pushed and popped, `State::paging`); on the main of 2026-12-01
  (the bands copied by their thread, the streamed frames), two runs
  each: main 496,875 and 497,183, this branch 495,116 and 501,014 (a
  run of the same binary moves by up to 6 k there): the same within the
  noise, about +0.2 % on average. A first version shared the
  frame's vertex loop with the group's recording, which LLVM then left
  out of line: 586 k (+18 %); `record` keeps the frame's loop as before,
  the group's recording its own copy out of the way (`push_transformed`,
  `record_paged` and `page_clip` cold); `push_clip` has an instance per
  caller (one shared instance of its closure was left out of line:
  1.5 k more).
* **The PC** (feature `perf-stats`): `MISTERSTATION_PERF_PAGES=MS`
  simulates a page layer whose uploads take `MS` milliseconds in the SDL
  backend (`page::simulated`, the frames composed over the page by the
  core's formula); `MISTERSTATION_PERF_PAGE_ABI=5` makes it a core of
  ABI 1.5 (XRGB8888 pages composed bilinear at fractions of a pixel by
  the core's formulas, `page_pixel`;
  `the_simulated_1_5_layer_shows_the_bilinear_page` checks it against
  the model). The display list census writes the page shown (its
  position with its fraction) and the pages made per frame (census v2),
  which `tools/layer-census` `pages` reports; `run --page-abi 5` and
  `pages --page-abi 5` run and report the same with 1.5's pages
  (`runs-pages-1.5`, `pages-1.5.md`: the page's 7,680 bytes a line on
  the second port counted in the DDR3's reads that slow the CPU down,
  no RGB565 conversion in a page's cost).

### Sprites over a page (MiSTer menu core, stage C)

From the menu core's ABI 1.6 the FPGA has a sprite layer between the
page and the UI (the [compositor notes](mister-fpga.md), "The sprite
layer"). The renderer's side:

* **Candidates** (`renderer::sprites`): a view marks an element that
  only moves, grows or fades (`begin_sprite`, `end_sprite`: the
  carousel's logos) when `sprites_wanted` says the backend has a sprite
  layer. Its commands go to the frame as before (the list a frame
  records does not change); the same element drawn at scale 1 and full
  opacity, its corner at the origin, is recorded apart (as
  `record_offscreen` records, appended to a list kept from frame to
  frame), with where its source lies on the screen, its scale and
  opacity (`SpriteSpec`).
* **The frame** (`Backend::sprite_frame`, called by `swap_buffers` after
  `page_head` and `background_head`): the software backend takes out of
  the list the candidates the surface's sprite layer shows (the list
  copied without them into a list kept from frame to frame, swapped
  with the one recorded: `band::cut_frame`) and draws the rest; only in
  a frame drawn over a camera page (it keeps each pixel's alpha, and the
  page holds what lies under the logos), each candidate with its source
  held, nothing left in the frame under it but flat layers covering its
  place, no sprite overlapping it, within 8 sprites a line, 4 palettes and
  64 sprites. The dirty rectangles follow from the list as drawn (a logo
  leaving or coming back repaints its place). A capture draws the list
  as recorded (`sprites_for_capture`), whole.
* **Flat layers under a candidate** (`software/sprite/band.rs`: a
  carousel's translucent band). Untextured axis-aligned quads of one
  colour blended source-over that cover the candidate's place (its
  source rounded out to whole pixels; the pixels the span loops take,
  `span`) are drawn under the element into its source (its commands with
  the colours of the frame's: its opacity), the sprite shown opaque over
  the place, and each layer drawn in the frame as one command per piece
  of its clip rectangle around the places (`pieces`): the same pixel
  loops, the same pixels where the layer stays, transparent black in the
  places. The layers' colour is the source's palette entry 0, exact
  (`quantize_over`). A source holding an opacity is made once it held
  for two frames (a fading logo stays in the frame).
* **Sources made ahead** (`Backend::sprite_ahead`, after `page_ahead`):
  in the frames that present nothing while the view draws a page ahead,
  once that page is drawn, one source a frame for the candidates
  without one (the layers taken after the page's group), then nothing
  until a frame presents something.
* **Instruction counts** (`bench_sprites_carbon_slide`, ARMv7 under
  qemu-arm, one frame of carbon's slide over a camera page at 1080p, the
  extras in the page): 6,864,461 instructions without a sprite layer
  (every logo drawn over the band, key `sprites/carbon slide, none`),
  5,905,818 with it (key `sprites/carbon slide`: the three logos at
  `0x80` in the sprite layer, the band cut around them, the two fading
  ones drawn), 14 % less. The band's pieces change with the logos, so
  the band's rows are repainted at each frame either way; the saving is
  the logos' bilinear sampling. The other benches stay within their
  run-to-run noise (`half/carbon slide` 19.01 M against the baseline's
  18.91 M, +0.5 %; no frame of theirs has a sprite).
* **Sources** (`software/sprite.rs`): drawn once by `rasterize_keep`
  (the pixel loops of the frames over a layer, over transparent black),
  cut to their opaque part, quantized (`sprite/quantize.rs`: an exact
  palette, a median cut to 255 premultiplied colours, or ARGB4444,
  whichever keeps the pixels best; over flat layers, their colour exact
  as entry 0), and handed to the surface
  (`Surface::upload_sprite_source`); one a frame, once its commands held
  for two frames, or ahead at rest.
* **Exactness**: frames without a page (the still frames, the motion's
  last one) draw the logos as before, bit for bit
  (`the_logo_over_a_page_goes_to_the_sprite_layer` compares every such
  frame and a capture of a sprite frame with the software's); the frames
  over the page differ only where the core composes the logos (bilinear
  at fractions of a pixel, palettized colours).
* **Free when unused**: without a sprite layer, per frame one call to
  the surface (`None`) and nothing recorded twice; with it, no
  allocation once warm (`page_frames_allocate_nothing` runs a sprite
  too).

### The quality ladder while the screen moves (Q1, Q2)

**Owner's decision of 2026-11-29** ([decisions](../research/decisions.md),
"Quality while the screen moves"; Q1 and Q2 of a performance study, not
published). A motion frame that the FPGA's pages do not take (parallax,
per-element opacity, a frame over no page) was drawn at 960x540
(P1080-6) as soon as the motion started. The renderer now steps down only
as far as the frames need to fit two refreshes. Code:
`src/core/renderer/software/ladder.rs` (the rungs, the choice),
`half.rs` (the motion's frames at each rung, the halved replay along one
axis, which quads move), `box_filter.rs` (the 2x1 form), `software.rs`
(`moving_quad`, the flags on the bands), `fbdev/pacing.rs`
(`Pacer::take_measured`, `Surface::frame_time`), `fbdev/half_pages.rs`
and the compositor's `half_page_layer` (a page halved along one axis).
Still frames, a list scrolling, the first frame of any change and the
frame that ends a motion are unchanged, bit for bit: the ES reference
tests and the theme sweep do not see the ladder (no surface there shows
motion frames). **A deviation from ES's pixels while the screen moves,
accepted by the owner**, milder than P1080-6's.

| Rung | Frame | What changes |
|---|---|---|
| Native | 1920x1080, the frame's own path | nothing: ES's pixels |
| Nearest (Q2) | 1920x1080, the frame's own path (bands, helper, streamed frames, layer cache) | the `GL_LINEAR` quads that move take the nearest texel of the level their footprint samples |
| Axis (Q1) | 960x1080 (a horizontal motion) or 1920x540 (a vertical one), the halved replay along that axis | Q2, at half the resolution along the motion only; images at two texels per pixel across on texel corners take the 2x1 box filter |
| Half | 960x540, as before | P1080-6's frames, unchanged (2x2 box filter, kept averages) |
| HalfNearest | 960x540 | P1080-6's frames with Q2's nearest texel for the quads that move (owner's decision of 2026-12-05) |

* **HalfNearest** (2026-12-05). The 960x540 frames of carbon's carousel
  inside the Sinden border took 26.5 ms of work and 5 ms of copy on the
  DE10-Nano: three refreshes a frame, 20 frames a second. Drawn with
  the nearest texel for the quads that move (as Q1 and Q2 do), they took
  21 ms: 30 frames a second on two board passes (carbon-2021 26.6 and
  30; art-book-next 58.7 to 51 ms of work; knulli, whose cost is not
  `GL_LINEAR`, unchanged). The ladder steps down to it only when the
  960x540 frames miss the budget (`COST` 20, a fifth under Half's 25) and
  back up as from any rung.

* **Which quads move** (`half::moving_quads`, frames at Nearest and Axis
  only). Past the commands both lists begin and end with, each command
  is paired with the command of the previous frame's list at the same
  place, or one place before or after it (an element that entered or
  left the screen before it), drawing the same texture with as many
  vertices; it moves when a vertex is elsewhere. Its displacements give
  the motion's axis (taken from the first frame of the motion where
  quads move; the columns before that, and for a motion where nothing
  moves, a fade). One flag per command in a vector reused from frame to
  frame, read by the bands from `MotionDraw::moving`. A band with flags
  runs `repaint_n::<true>`, a copy of `repaint` that draws a flagged
  command with `draw_moving`; every other repaint runs the code it ran.
* **Nearest texels** (`draw_moving`, `moving_quad`, `moving_rows`: out of
  line and cold). An image that moves (one axis-aligned quad, a flat
  color blended source-over, RGBA texels) and would be sampled with
  `GL_LINEAR` (`Quad::linear`) takes, at each pixel, the texel the
  general loop samples for a nearest quad (its 16.16 stepping, wrapped or
  clamped), from the level `with_sampler` picks (the base level, or a mip
  level for a footprint of two and more; a frame at Axis builds none, as
  a half-size frame): each column's texel computed once per quad, each
  row gathered, tinted and blended by `simd::tint` and `simd::over`. In a
  frame halved along an axis, an image the box filter takes keeps it (two
  texels averaged: no aliasing, and cheaper than the gathers). Any other
  command (text, gradients, rotated quads and triangles) keeps its
  filter. A loop of its own rather than the span loops: every way of
  reaching those from the motion's path (a test of the flag in `rect`,
  in `repaint`'s loop, a copy of `rect_spans` or of `draw_quads_k`)
  gave a function the frames inline because it had one caller a second
  one, and `spans/game list`, which has no motion frame, took 2.4 to
  2.8 % more ARMv7 instructions each time (10.99 to 11.26 to 11.29 M).
* **Halved along one axis** (`halve`, `half_clip`, `half_bounds` with a
  `Halved`). The vertices, clips and bounds are halved along that axis
  only: a pixel samples the 1080p point `2h + 1` along it and its own
  pixel's center along the other
  (`frames_halved_along_one_axis_sample_the_full_frame`). The half-size
  buffer grows to the largest frame of the motion and keeps it (one 4 MB
  buffer from the block pool for a motion stepping between 960x1080 and
  960x540); a change of shape repaints it whole. The kept 2x2 averages
  (`box_cache`) are for the 960x540 frames only: none is computed for a
  frame halved along one axis.
* **The 2x1 box filter** (`box_filter::candidate_columns`). A frame
  halved along its columns samples an image drawn at its size at two
  texels per pixel across, one down: the same loop as the 2x2 form, the
  columns' weights snapped to 128 as there, each pixel row on one texel
  row (the weight 0: that row's pairs averaged, one row read) or between
  two (interpolated exactly). Without it these quads would take the
  general `GL_LINEAR` loops at two texels per pixel across, whose 16-texel
  windows overflow (40 to 100 ns a pixel on the board, the reason for the
  2x2 form). A frame halved along its rows has no such form: one texel per
  pixel across does not overflow the windows.
* **The choice** (`Ladder`). The pacing's own time of each frame
  (`Pacer::take_measured`: from the last table to the frame's flip, the
  wait for the core left out; nothing after an idle program) and the
  refresh period reach the renderer through `Surface::frame_time`, after
  each presented frame of a motion. The budget is two refreshes with the
  pacing's 10 % margin (30 ms at 60 Hz). A frame's time at one rung gives
  an estimate of the others: 3.5 ms that do not scale with the pixels,
  the rest scaled by the rungs' costs (100, 70, 40 and 25 % of a native
  frame's, estimated from the study). Down after two frames in a row
  over the budget, to the best rung the last one's estimates fit (960x540
  when none does); up one rung after eight frames in a row whose estimate
  one rung up fits, four times longer after a try that comes back down
  within eight frames (up to 128), as the pacing's tries. A motion starts
  at the rung the last one ended at: its first frame measures the wait
  for the key that started it, not its work. Before any motion was
  measured, and on a surface that measures nothing, the motion's frames
  are the 960x540 ones, as before.
* **The end of a motion, captures.** A frame drawn with nearest texels
  is not a still frame (`Motion::degraded`): the frame that ends the
  motion repaints the whole screen, exact (also after streamed frames,
  where an unchanged frame would otherwise leave the page as it is), and
  a capture during the motion (`capture_shown`) draws the shown list
  again at the full size, exact. Test
  `nearest_frames_take_the_nearest_texel_for_what_moves`: the moving
  image is what ES draws for a nearest image, the still one keeps its
  filter, the capture and the frame after the motion are `rasterize`'s.
* **What the core shows.** `Surface::present_half` names the axes halved
  (`Halved`); the compositor's `half_page_layer` reads `src` halved along
  them only, in the same window: 960x1080 at `step_x` 0x8000 and `step_y`
  0x10000, 1920x540 the other way, half of the inside of a Sinden border
  along that axis (`a_page_halved_along_one_axis_is_scaled_along_that_axis_only`).
  `HalfPages` copies any frame up to the framebuffer's size into the
  page's corner, and starts its page state afresh when the frame's size
  changes. The core's scanout of the UI at 960x1080 is 249 MB/s, half
  the native frame's 498 (the study's figure; 132 at 960x540).
* **Log.** The debug line that ends a motion counts its frames at each
  rung.
* **Free when unused.** Without a surface that shows motion frames:
  unchanged (one branch per frame; one `Option` taken at the end of
  each frame; one test of an empty slice per band repainted).
  In use: the ladder's counters; at Nearest and Axis a pass over the
  frame's commands and a flag per command (reused); at Axis a buffer of
  up to 4 MB instead of 2 MB (from the block pool, freed four frames
  after the motion as before). No per-frame allocation (the test
  `half_size_frames_allocate_nothing` runs frames at Nearest and Axis
  too). No new `unsafe` and no NEON kernel: the 2x1 form is the 2x2
  form's safe loop, the nearest rows a safe gather. Code size: a second
  copy of `repaint` (`repaint_n::<true>`) and the cold nearest loop.
* **Instruction counts** (insn guard, ARMv7 under qemu-arm, one thread,
  a whole repaint per frame, the drawing alone: the surface copies
  nothing; 2026-12-02). The motion benches draw the carousel slides of
  `half/batocera slide`, `half/art-book slide` and `half/carbon slide`
  at a forced rung (`BENCH_RUNG`, keys `motion/...`):

  | Slide | Native | Q2 (nearest) | Q1 (960x1080) | 960x540 |
  |---|---|---|---|---|
  | carbon-batocera (Batocera's rendering) | 64.04 M | 61.90 M (97 %) | 29.54 M (46 %) | 17.68 M (28 %) |
  | art-book-next (Batocera's rendering) | 24.02 M | 17.22 M (72 %) | 8.30 M (35 %) | 8.63 M (36 %) |
  | carbon (ES's rendering, whole pixels) | | | 22.92 M | about 12.8 M (19.02 M with the surface's 6.2 M byte copy) |

  The counts understate Q2: they see the instructions, not the time the
  board measured (16 to 40 ns a pixel for `GL_LINEAR` against 10 to 14
  for the nearest loop, the difference being memory and latency more
  than instructions; carbon-batocera's magnified backgrounds take the
  `GL_LINEAR` loops' held rows, few instructions a pixel). The nearest
  loop is also a plain gather of its own (above), not the span loops'
  four-at-a-time gather. carbon-batocera's static stretched overlay
  (alpha `0x0C` over the whole screen) does not move and keeps
  `GL_LINEAR`. art-book-next's strips all move: at Q1 they are nearest
  texels at 1.8 per pixel across, as cheap as the 960x540 frame's
  bilinear strips, so for that theme Q1 costs what 960x540 costs: the
  ladder's estimate (Q1 at 1.6 times the 960x540 frame) only delays the
  step up, the try measures it. ES-rendered themes (carbon, carbon-2021)
  gain nothing from Q2 (their images are on texel centers) and their Q1
  frame is the 2x1 box filter's, about 1.8 times the 960x540 one: on the
  board's 20 ms 960x540 carousel (measured) that is about 33 ms, so the
  ladder keeps them at 960x540.

  The existing benches, before (main, 4f167148) and after, built and
  counted on the same machine:

  | Bench | Before | After |
  |---|---|---|
  | `spans/system view` | 15,068,563 | 15,065,694 |
  | `spans/game list` | 10,980,973 | 10,983,981 |
  | `spans/batocera game list` | 25,111,588 | 25,117,978 |
  | `spans/game grid` | 12,385,530 | 12,393,733 |
  | `half/carousel` | 6,627,534 | 6,631,089 |
  | `half/carbon slide` | 18,906,826 | 19,017,298 (+0.6 %) |
  | `half/batocera slide` | 17,678,844 | 17,680,313 |
  | `half/art-book slide` | 8,630,069 | 8,633,701 |
  | `half/hypermax` | 21,340,113 | 21,343,637 |
  | `static_frame` | 501,477 | 498,717 |
  | `triangles` | 36,200,010 | 36,199,195 |

  `half/carbon slide` (+0.6 %, within the guard's 1 %, the same in four
  builds) is the box filter's row loop with its third arm (one texel
  row, the 2x1 form); the others are within the noise.
* **Against the study** (its figures are estimates; these apply the
  instruction ratios to its frame times, the 3.5 ms fixed part kept;
  Q2's are a floor, see above; the board decides):

  | Theme (carousel, no page) | Study | From the counts |
  |---|---|---|
  | carbon-batocera | Q2 45 to 28 ms (30 fps) | Q2 about 44 ms by instructions (no step); Q1 about 23 ms (30 fps) |
  | art-book-next | Q2 80 to 60 ms, Q1 about 33 ms (borderline) | Q2 about 58 ms; Q1 about 30 ms (30 fps, borderline) |
  | iconic | Q1 38 to 21 ms | Q1 15 to 19 ms (30 fps), if its quads behave as these slides' |
  | Alekfull-ARTFLIX | Q2 62 to 42 ms (20 fps) | Q2 46 to 60 ms; Q1 24 to 31 ms if its per-element animations move whole quads (not measured) |
  | carbon, carbon-2021, knulli | already 30 fps at 960x540 | Q1 about 33 ms: they stay at 960x540 (no gain, no loss) |
  | ckau-book, Hypermax-Plus-PixN | still above | still above (their cost is not filtering) |

  So the ladder's gain is mostly Q1: the themes the study names reach
  30 fps at 960x1080 instead of 960x540; Q2 alone brings a theme to 30
  fps only if the board's time per pixel follows the study's 16 to 40
  against 10 to 14 ns.
* **To measure on the DE10-Nano** (a `perf-stats` build;
  `MISTERSTATION_PERF_RUNG=native|nearest|axis|half|halfnearest` forces every motion
  frame to a rung): the held carousels of carbon-batocera, art-book-next,
  iconic, Alekfull-ARTFLIX and carbon at each rung (work p50 and p90,
  `image_linear`, the frame rate), then without the variable (the rungs
  the ladder picks, from the debug line that ends a motion); the ladder's
  costs (`COST`) and fixed part (`FIXED`) corrected from them; Q2's
  nearest loop against the span loops' (whether its own gather costs on
  the board what it costs in instructions); a vertical carousel at
  1920x540; a Sinden border with a frame halved along the columns;
  `mstctl verify` on a Q1 table.

### Half-size copies of minified images (2026-12-05)

**Owner's decision of 2026-12-05** ([decisions](../research/decisions.md),
"Quality while the screen moves", which it extends; generic, never per
theme). A cross-theme sweep ([theme cost sweep](../research/theme-cost-sweep.md))
found 61 % of the carousel's pixel-loop time
in art a 960x540 frame reads at 1.8 texels per pixel or more: an image
drawn at its size or smaller at 1080p is read at two texels per pixel or
more by a half-size frame, four texel reads and a filter per pixel (the
bilinear filter, or the box filter on texel corners), 40 to 100 ns a
pixel on the DE10-Nano where the `GL_LINEAR` loop's windows overflow.
Code: `src/core/renderer/software/motion_mips.rs` (the rule, the
bound, the copies held), `with_quad` and `with_sampler` (`software.rs`),
the levels' bookkeeping on `Texture` (`renderer/mod.rs`), the motion's
end (`half.rs`). **A deviation from ES's pixels while the screen moves,
accepted by the owner**; still frames and the frame that ends a motion
are exact, bit for bit.

* **The rule.** In a half-size frame of a motion (960x540, or Q1's
  960x1080 and 1920x540: `Target::built_mips`), an axis-aligned image of
  an RGBA texture sampled with `GL_LINEAR` that is read at 1.8 texels
  per pixel or more **along both axes** (the image's own texels, as the
  mip levels count them) samples a 2x2-averaged copy of its texture with
  the nearest texel: its mip level 1, or from four texels per pixel
  along both axes the deeper level of the smaller footprint (no axis
  drawn from fewer than 0.9 texels per pixel). One read per pixel
  instead of four and a filter; the box filter and the kept box averages
  are left to the quads that do not take a copy (Q1's frames, images
  below the threshold, a copy past the bound). Both axes: in a frame
  halved along one axis, an image drawn at its size is read at two
  texels per pixel along that axis and one along the other, and keeps
  the 2x1 box filter (a copy would halve the resolution Q1 keeps). An
  image at its size on whole pixels starting on an odd pixel (counted
  from the half-size frame's origin: the logos of NeoGeo's vertical
  carousel at x = 21) samples the base level on the corners of the
  pairs `2k - 1`, `2k`: the copy is read on the edges between its
  texels, where each row's or column's float coordinate could pick the
  texel on either side (rows read twice or skipped); such a quad is read
  a quarter of a texel further on along that axis
  (`motion_mips::on_edges`): every pixel takes the texel after the edge,
  the image drawn one 1080p pixel off while it moves, as the nearest
  texel is up to half a texel off anywhere (test
  `a_copy_read_on_its_texel_edges_takes_the_texel_after_them`). On an
  even pixel, the copy's texels are the pairs the box filter averaged,
  read at their centers. Turned quads and triangles keep their path (they sample the levels
  built up to theirs, as before). Tests
  `half_size_frames_sample_a_half_size_copy_for_the_motion` (the pixels
  are the copy's texels at the sample points),
  `half_size_copies_are_for_images_minified_by_1_8_or_more`.
* **The threshold: 1.8, from the footprint.** Between 1.8 and 2 texels
  per pixel the copy is drawn at 0.9 to 1 texel per pixel, magnified by
  at most 11 % (a column or row in nine drawn twice); below 1.8 the copy
  would lose more than a tenth of the image's resolution. art-book-next
  qualifies: its system arts (454x1080) are drawn about 500x1188 at
  1080p (`logoSize` 1.1, the screen's height times 1.1), 1.82 texels per
  half-size pixel each way (the bench's 502-pixel strips: 1.81 across, 2
  down).
* **The copies are the mip levels.** The same chain as a full-size
  frame's (`Texture::mip_for`, `downsample`: the premultiplied 2x2
  average), built by the prepare pass of a half-size frame that draws
  the image by the rule (`motion_mips::want`), in a long motion only
  (see "Long motions only" below), read by the bands without a borrow,
  as the levels are. A frame that
  built or dropped a copy is repainted whole (`take_changed` in
  `half_frame`): an image left from an earlier frame is never drawn
  from its texels in one part of the half-size frame and from its copy
  in another. The texture keeps the number of levels
  built and, of them, those a full-size frame sampled
  (`Texture::mip_count`): a full-size frame that samples a level built
  for the motion keeps it as its own (a full-size frame would have built
  the same texels); the others are dropped when the motion ends
  (`motion_mips::free`, from `motion_frame`'s end of the motion,
  `Texture::drop_motion_mips`); a texture updated drops them with its
  texels, as before. The frame that ends a motion builds the levels its
  own footprints need, as any full-size frame: the same texels, so the
  same pixels.
* **Long motions only** (2026-12-07). A copy is paid by the frames that
  read it. The first version built the copies from the motion's second
  half-size frame on, which a carousel tapped once also reaches: on the
  DE10-Nano art-book-next's tapped step built its arts' copies in that
  frame (about 80 ms of building, 52 -> 131 ms), then read them in the
  three or four frames left before the motion ended and freed them
  (about 20 ms saved): 13 % more work per tap (measurements below). The
  copies are now built only by a half-size frame (`motion_mips::builds`)
  that is not the motion's first (as before: a motion of a single large
  change builds none), of a motion that has lasted
  `motion_mips::BUILD_AFTER`, 0.6 s, and that repaints most of the screen
  (half of it or more, the motion's `ENTER`: not the end of an ease-out,
  nor a band moving over still images); the others hold
  (`motion_mips::hold`) and draw from the texels, as before. 0.6 s: past
  one step of ES's animations (the carousel's 500 ms slide, the views'
  slide) with the frames that end it, and past a held key's first repeat
  (500 ms, the lists' and the carousel's scroll tiers); on the board the
  last frame repainting most of the screen of a tapped carousel came at
  most 0.41 s after the motion's start (art-book-next and NeoGeo, 24
  taps), while a held carousel's frames repaint the whole screen from
  then on. Decided from the motion alone (its age, its frames' area),
  never from a view or a theme; the motion's start is taken from the
  system clock (`motion_mips::now`, one `clock_gettime` per half-size
  frame). Test builds run their motions on a clock of their own
  (`motion_mips::set_clock`); without one every motion is a long one, so
  that the pixel tests and the benches drawing a motion's frames in a few
  milliseconds still build the copies from the second half-size frame.
  Tests `half_size_copies_are_built_by_long_motions_only`,
  `a_tapped_motion_builds_no_copy_and_a_held_one_does` (a tap's half-size
  frames, the clock at 66 ms a frame, build none and are bit for bit
  those drawn without copies; held on, the copy is built by the first
  frame past 0.6 s and read), `small_frames_of_a_long_motion_build_no_copy`.
  Alternatives left: a build budget per frame (the tap would still pay
  the build it never amortizes), building on the second render thread
  (both threads draw the half-size frames' bands; the work is the same),
  keeping the copies after the motion (memory held at rest, and the first
  tap still pays).
* **Alpha runs of the copies.** A copy of a texture that is not opaque
  is built with its own alpha runs (`MipLevel::runs`, `AlphaRuns` of its
  texels, at most a sixteenth of its bytes, counted with it), which the
  span loops and the nearest rows read as they read a base level's
  (`alpha_runs`, `level_runs`): a full-screen overlay's transparent
  middle (carbon-batocera's `backfade.png`, Hypermax-Plus-PixN's
  overlays) is skipped as the kept box averages skipped it.
* **Bounded, counted against `MaxVRAM`.** The copies are counted with
  the texture's memory (`Texture::mem_usage`, which `MaxVRAM` limits) and
  the textures' total. At most `motion_mips::MAX_BYTES` (8.3 MB: four
  960x540 copies of 1920x1080 images) at a time: a copy that would go
  past it first drops the copies the frame does not sample, the least
  recently sampled first (a held carousel's systems that left the
  screen); when the frame's own copies fill it, the image is drawn from
  its texels as before (test `half_size_copies_are_bounded`).
* **Building faster.** `downsample` divided each channel of each texel
  of a level by the four texels' alpha sum: three divisions a texel,
  which the Cortex-A9 has no instruction for (a call of about 50
  cycles). It now multiplies by a table of 1,021 reciprocals
  (`div_alpha`, exact for every sum: test
  `alpha_sums_divide_by_their_reciprocal_exactly`), averages four texels
  of one alpha (opaque, transparent, any) two channels at a time
  (`even_average`: the premultiplied average is then the straight one,
  `even_blocks_average_as_the_premultiplied_texels`), and reads the rows
  by pairs of texels without clamping each index. Full-size frames'
  levels are built faster too, with the same texels.
* **For the FPGA's rasterizer** ([study](../research/mister-fpga-rasterizer.md)).
  A copy is a plain `0xAARRGGBB` (RGBA8888) texture of half the texture's
  size (`MipLevel`), built once and never written while it lives; its
  identity is the texture's id (`Texture::id`), its version and the
  level: what a rasterizer uploading the half-size frames' textures can
  key its uploads on, at a quarter of the bytes of the full texture.
* **Free when unused.** A branch per quad drawn (`built_mips`, false
  outside half-size frames); in a half-size frame a few comparisons per
  quad, and the prepare pass's look-up in the list of textures holding
  copies (a few dozen at most). Nothing allocated before a half-size
  frame takes a copy; the list is dropped with the copies.
* **Alpha runs blended from the texel row.** Measuring the copies
  showed the span loops' alpha-runs path gathering each pixel row's
  spans into a row buffer even for an image drawn at its size and
  untinted, whose texels lie in order in the texel row (the copies of
  overlays at one texel per pixel, and every such image of a full-size
  frame): the spans are now copied or blended from the texel row itself,
  the same pixels with a copy less per pixel (`rect_spans`).
* **Instruction counts** (insn guard, ARMv7 under qemu-arm, both
  builds counted on the same machine: main 3ffc8983 and this change;
  the half-size benches draw the motion's frames as the guard's
  baseline describes, some counting the motion's first frames, where the
  copies are built and the frame that builds them is repainted whole):

  | Bench | main | copies |
  |---|---|---|
  | `half/art-book slide` | 8,631,506 | 4,030,106 (-53 %) |
  | `half/knulli slide` | 7,826,293 | 5,863,999 (-25 %) |
  | `half/knulli slide, layer` | 5,352,960 | 3,410,456 (-36 %) |
  | `half/hypermax` | 20,917,839 | 19,427,690 (-7 %) |
  | `half/batocera static` | 10,173,921 | 9,726,608 (-4 %) |
  | `half/batocera static, layer` | 3,273,896 | 2,824,174 (-14 %) |
  | `half/batocera slide` | 17,735,683 | 17,504,337 (-1 %) |
  | `half/batocera slide, layer` | 13,112,279 | 12,875,902 (-2 %) |
  | `half/carbon slide` (its first frames counted) | 19,027,701 | 19,059,271 |
  | `half/carbon slide, layer` | 9,410,744 | 9,431,939 |
  | `half/carbon slide, margin` | 19,008,716 | 19,039,248 |
  | `half/carousel` (the motion's first frame) | 6,643,107 | 6,668,453 |
  | `motion/batocera native` (the runs blended from the row) | 64,039,015 | 56,731,882 (-11 %) |
  | `motion/batocera nearest` | 61,784,411 | 54,585,641 (-12 %) |
  | `mip/1080p level` (new: building a level) | 126,955,524 | 35,281,698 (-72 %) |
  | `spans/game list` | 10,988,569 | 11,032,320 (+0.4 %) |
  | `spans/batocera game list` | 25,274,800 | 25,169,588 |
  | `static_frame` | 495,506 | 498,991 (+0.7 %) |

  The other benches (`spans/*`, `motion/*` at Q1, `sprites/*`,
  `menu/carbon`, `knulli/row`, `triangles`) are within 0.7 %. The first
  version, which built the copies by the motion's first half-size frame,
  counted `half/carousel` at 39.0 M (the level of its 1920x1080 image
  built in the frame counted): hence the copies from the second frame
  on; and before the runs were blended from the row, the copies of
  still overlays at one texel per pixel cost more than the kept box
  averages they replaced (`half/batocera slide` +9 %, `half/hypermax`
  +7 %).
* **On the DE10-Nano** (2026-12-06, `perf-stats` builds of main 3ffc8983
  and of this change before its last rename, the 1.6 menu core, the
  Sinden border shown, the held carousel of the 2026-11-21 harness, the
  last 1.3 s of the hold, two passes each; NeoGeo's vertical carousel
  held with Down). Pixel loops p50 and work p50 (ms), main -> copies:

  | Theme | loops, pass 1 | loops, pass 2 | work, pass 1 | work, pass 2 |
  |---|---|---|---|---|
  | art-book-next | 59.8 -> 45.6 | 54.9 -> 49.9 | 39.9 -> 33.9 | 39.4 -> 38.4 |
  | NeoGeo | 53.2 -> 40.6 | 51.4 -> 40.8 | 36.5 -> 31.8 | 35.0 -> 28.5 |
  | carbon | 24.3 -> 19.0 | 23.5 -> 19.3 | 22.4 -> 20.6 | 22.9 -> 21.0 |
  | carbon-2021 | 23.3 -> 19.4 | 23.3 -> 19.5 | 23.2 -> 21.4 | 21.8 -> 21.6 |
  | knulli | 18.5 -> 18.3 | 18.1 -> 15.1 | 21.2 -> 20.4 | 20.2 -> 20.2 |
  | Alekfull-ARTFLIX | 14.4 -> 11.0 | 12.4 -> 10.1 | 20.8 -> 15.7 | 17.0 -> 16.3 |
  | carbon-batocera | 111.8 -> 99.9 | 108.1 -> 109.9 | 66.6 -> 64.6 | 68.3 -> 70.3 |
  | Hypermax-Plus-PixN | 106.0 -> 124.4 | 131.9 -> 92.2 | 70.9 -> 80.5 | 83.9 -> 56.3 |

  The frame rates stay where the pacing puts them (art-book-next 17 to
  20 fps, NeoGeo 16 to 18, the carbons and knulli 25 to 32, ARTFLIX 23
  to 24, carbon-batocera 11, Hypermax 11 to 13): the gain is work, 4 to
  13 ms a frame where the copies apply. NeoGeo's logos (887x187 and
  888x256 drawn at their size on an odd pixel) and art-book-next's arts
  are the copies' case; NeoGeo's remaining cost is its 1080x608
  background, read at 1.13 texels per half-size pixel with `GL_LINEAR`
  (below the threshold: 30 to 45 ms of its loops, the next lever there).
  ARTFLIX draws no half-size frame in this harness (its motion goes to
  the camera pages); its small gain is the runs blended from the row.
  carbon-batocera's cost is its two 1280x720 pictures upscaled (below the
  threshold), Hypermax's its turned quads (triangles keep their path):
  both within their pass-to-pass spread (Hypermax's rung differs from run
  to run). `VmRSS` / `VmHWM` at the end of the run: within 2 MB of main's
  on every theme (art-book-next 58-59 / 67-68 MB, NeoGeo 70 / 80, carbon
  45-46 / 53-55, Hypermax 150-159 / 170-172), the copies being freed when
  the motion ends.
* **On the DE10-Nano, 2026-12-07** (`perf-stats` builds, the 1.6 menu
  core, CPU only: `mip-main` is main before the copies, `mip-d` main
  9435fe2f with them built from the second half-size frame, `mip-e` the
  long motions' rule). The held carousel of the harness (pass 1, work
  p50 in ms, `mip-main` of 2026-12-06 -> `mip-d` -> `mip-e`):
  art-book-next 39.9 -> 37.0 -> 34.5, NeoGeo 36.5 -> 30.3 -> 29.4,
  carbon 22.4 -> 21.9 -> 22.0 (loops 24.3 -> 21.4 -> 20.3), carbon-2021
  23.2 -> 21.8 -> 22.2 (loops 23.3 -> 20.0 -> 18.2), knulli, ARTFLIX,
  carbon-batocera and Hypermax within their spread; `VmHWM` within 2 MB
  of main's. Held 20 s (the same session, the three builds in turn):

  | Theme | build | fps | work p50 | worst frames (ms) | `VmRSS` / `VmHWM` (MB) |
  |---|---|---|---|---|---|
  | art-book-next | mip-main | 17.3 | 36.4 | 142, 136, 98 | 58 / 69 |
  | art-book-next | mip-d | 19.2 | 31.5 | 192, 153, 148 | 59 / 68 |
  | art-book-next | mip-e | 20.0 | 30.7 | 170, 154, 140 | 59 / 68 |
  | carbon | mip-main | 30.0 | 23.1 | 179, 108, 76 | 43 / 52 |
  | carbon | mip-d | 30.1 | 21.3 | 192, 111, 56 | 46 / 53 |
  | carbon | mip-e | 30.0 | 20.4 | 172, 109, 67 | 46 / 55 |

  (An earlier session: art-book-next 16.0 -> 19.5 fps, 38.4 -> 32.7 ms;
  carbon 21.6 -> 28.1 fps, mip-main -> mip-d.) A carousel tapped 12
  times (one step per key, each motion run to its end; per motion, the
  work of its frames summed, its worst frame, its second half-size
  frame; medians of the 12; two rounds of the three builds in turn, then
  the morning's round of mip-main and mip-d):

  | Theme | build | work per motion | worst frame | second half-size frame | `VmHWM` (MB) |
  |---|---|---|---|---|---|
  | art-book-next | mip-main | 709, 679 (699) | 163, 162 (162) | 56, 55 (52) | 69, 69 (69) |
  | art-book-next | mip-d | 792, 781 (798) | 220, 190 (186) | 220, 173 (143) | 70, 71 (75) |
  | art-book-next | mip-e | 694, 703 | 146, 158 | 58, 52 | 71, 71 |
  | NeoGeo | mip-main | 1063, 1080 (1018) | 275, 257 (287) | 49, 48 (24) | 80, 81 (80) |
  | NeoGeo | mip-d | 966, 1066 (1025) | 273, 257 (291) | 44, 87 (63) | 82, 86 (85) |
  | NeoGeo | mip-e | 982, 1060 | 266, 281 | 36, 56 | 83, 85 |

  art-book-next's tapped steps are back to main's (the copies built from
  the second half-size frame cost +80 to +120 ms in that frame, +12 % a
  motion); NeoGeo's taps have one or two half-size frames and stay
  within their spread (its run's `VmHWM` comes from the whole run, the
  list and menus included). The "frame 7" seen slower with mip-d in the
  medians by frame index was not a copy built again: the motion's late
  whole repaint (a large change after its ease-out, in main too) falls
  on another index when the build frame delays the frames after it; by
  motion, it took 63 ms with main and 53 with the copies (no sign of a
  copy dropped and built again within a motion).
* **Instruction counts of a tap** (insn guard key `half/art-book tap`,
  `bench_half_art_book_tap`: art-book-next's carousel tapped once, ES's
  500 ms slide at 15 frames per second, the motion clock 66 ms a frame,
  every frame of the motion counted as one): 87,046,682 ARMv7
  instructions with the long motions' rule, 87,223,688 with the copies
  built from the second half-size frame (`BENCH_COPIES=long`),
  87,012,980 without copies (`BENCH_COPIES=0`). In instructions the
  build is about paid back by the copies' cheaper frames; the board's
  build is slower than its count (it reads 13.7 MB of texels and writes
  3.4 MB of copies in one frame, memory-bound on the Cortex-A9), which
  only the board measures. The other half-size benches are unchanged
  (`half/art-book slide` 4,031,426, its motion a long one: tests and
  benches without a clock).

## Desktop window

`desktop_window::create` opens a `minifb` window. The size comes from the
config, or is 1280×720 when it is 0; screen offset and rotation use the
same `Blitter`.

- Window keys map to SDL scancodes, then go through `KeyboardState` like
  evdev keys, so keycodes, repeat flags and modifiers are SDL's.
- `SDL_TEXTINPUT` comes from the OS text input (the window's layout), with
  SDL's unprintable-character filter.
- Closing the window sends `Quit` once.
- The frame is shown 1:1 (`ScaleMode::Center`: centered when a window
  manager gives the window another size). minifb's default, `Stretch`,
  resampled the whole frame bilinearly on every present even at the
  window's own size: 9.4 M instructions per present at 1280x720 (1.9 M
  now: minifb's clear and copy, then X11), a cost no DE10-Nano present has
  and which hid the renderer's share in the harness's measurements
  (14-62 % of the phases of the runtime review).
- On Linux, joysticks come from an `EvdevEventSource` without keyboards.
- Input is gathered after every window update, both on present and on
  poll. `wait_event_timeout` polls every 5 ms, because the window has no
  descriptor to wait on, and never sleeps past its timeout (the main
  loop's frame pacing waits there). minifb does not report a refresh
  rate: the main loop assumes 60 Hz.

## Deliberate differences

| Area | Difference |
|---|---|
| X11 or Wayland under ES | SDL there uses the desktop layout's keycodes. This port always uses SDL's default keymap, which is what KMSDRM, RetroPie's normal mode, uses. |
| HIDAPI | Not implemented. ES disables it.[^es-inputmanager] |
| Classic `/dev/input/jsN` joysticks | Not implemented. That needs the `SDL_JOYSTICK_LINUX_CLASSIC` hint, which ES doesn't set. |
| Steam controllers | Not implemented. |
| Rumble | Not implemented. |
| udev enumeration | Desktop SDL classifies hotplugged devices with udev properties. This port always uses `SDL_EVDEV_GuessDeviceClass`, which SDL itself uses for the initial scan. |
| Hints | `SDL_GAMECONTROLLERTYPE`, `SDL_GAMECONTROLLER_IGNORE_DEVICES` and joystick dead-zone hints are not read. ES sets none of them. |
| Background events | `SDL_PrivateJoystickShouldIgnoreEvent` never ignores, as with ES's focused window. |
| Event pumping | Events are pumped only when the queue is empty. Only descriptors that `poll(2)` reports readable are read. |
| `JSIOCGNAME` | Not probed: it always fails on event nodes. |

## Verification

- `cargo test`: 42 backend unit tests (41 without the `desktop` feature).
  - Keycode samples against SDL's tables and `SDL_GetKeyName` strings.
  - Modifier and repeat logic, US text; console keymap text (letters,
    Unicode keys, Shift, AltGr, Caps Lock, dead keys and the accent
    table, Num Lock, Ctrl, a missing table, lazy table reads) on a fake
    French console, and its use by the evdev source.
  - `InputText`: inline, cut at a character boundary.
  - `joystick_instance_id` of the device indexes.
  - Device classes, names and GUIDs. The Xbox 360 GUID
    `030003f05e0400008e02000014010000` matches the CRC form SDL 2.26
    produces.
  - Xbox 360 button, axis and hat numbering matching classic ES configs.
  - The SDL 2.26 hidden-axes quirk.
  - Axis scaling, initial-value filtering, hats, `SYN_DROPPED`,
    removal and re-centering, add-event fix-up.
  - Every pixel format, dirty rectangles with padded lines, unaligned
    memory, and all four rotations against ES's clip mapping, including
    clipping.
  - The refresh rate of framebuffer modes (1080p60, VGA 59.94 Hz, PAL
    50 Hz, interlaced, double scan, no pixel clock).
- Builds for `armv7-unknown-linux-musleabihf` with the struct-size
  assertions.

[^debian-sdl]: Debian Bookworm libsdl2-2.0-0 package (2.26.5)
[^es-inputmanager]: EmulationStation InputManager.cpp
[^es-inputconfig]: EmulationStation InputConfig.h
[^es-renderer]: EmulationStation Renderer.cpp
[^es-renderer-gl21]: EmulationStation Renderer_GL21.cpp
[^es-image-component]: EmulationStation ImageComponent.cpp
[^es-ilist]: EmulationStation IList.h
[^es-detailed-view]: EmulationStation DetailedGameListView.cpp
[^sdl-sysjoystick]: SDL 2.26.5 Linux joystick driver
[^sdl-sysjoystick-h]: SDL 2.26.5 struct joystick_hwdata
[^sdl-sysjoystick-230]: SDL 2.30.0 Linux joystick driver
[^sdl-joystick]: SDL 2.26.5 SDL_joystick.c
[^sdl-controller-type]: SDL 2.26.5 controller_type.c
[^sdl-gamecontroller]: SDL 2.26.5 SDL_gamecontroller.c
[^sdl-crc16]: SDL 2.26.5 SDL_crc16.c
[^sdl-guid]: SDL 2.26.5 SDL_guid.c
[^sdl-evdev]: SDL 2.26.5 SDL_evdev.c
[^sdl-evdev-caps]: SDL 2.26.5 SDL_evdev_capabilities.c
[^sdl-evdev-kbd]: SDL 2.26.5 SDL_evdev_kbd.c
[^sdl-keyboard]: SDL 2.26.5 SDL_keyboard.c
[^sdl-scancodes-linux]: SDL 2.26.5 scancodes_linux.h
[^main-video]: Main_MiSTer video.cpp
[^main-input]: Main_MiSTer input.cpp
[^mister-fb]: MiSTer_fb.c, the MiSTer framebuffer driver
[^linux-modedb]: Linux fbdev modedb.c (fb_var_to_videomode)
[^es-reference]: Reference comparison (theme sweep, MiSTer pass)
