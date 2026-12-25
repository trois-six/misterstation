---
type: Porting Notes
title: "Native platform backend: fbdev, evdev and SDL2 compatibility"
description: How the framebuffer, evdev and desktop-window backends replace SDL2 on a machine without a GPU, and how they keep SDL 2.26.5's keycodes, joystick numbering and GUIDs so that es_input.cfg files keep working.
tags: [backend, sdl2, evdev, fbdev, input, joystick, keyboard, mister, de10-nano]
status: stable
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
---

# Native platform backend

ES gets its window, keyboard and joysticks from SDL2. The DE10-Nano has no
SDL, so `src/core/backend/` provides the same services natively, and the
events it produces use **SDL 2.26.5's numbering**: the version RetroPie
gets from Debian Bookworm.[^debian-sdl] Every keycode, button, axis, hat
index and GUID stored in an `es_input.cfg` written by real ES keeps its
meaning.

This page covers the input, the framebuffer and the development window.
The pixels themselves are drawn by the
[software renderer](software-renderer.md); what changes while the screen
moves is in [motion frames](software-renderer-motion.md); the MiSTer's
menu core is in [the compositor notes](mister-fpga.md).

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
| `src/core/backend/fbdev/pacing.rs`, `fbdev/half_pages.rs` | On MiSTer's menu core: how long each frame stays on the screen, and the half-size frames in the two UI pages |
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
rows as `u16` / `u32` through `bytemuck::pod_align_to_mut`.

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
  keymap, 512 bytes kept per table); then the console keyboard is muted
  (`KDSKBMODE K_OFF`, unless `SDL_INPUT_LINUX_KEEP_KBD` is set) so that
  the keys only reach the evdev readers and no longer type into the
  console (a login prompt), and SDL's emergency cleanup is registered
  (below). When the source stops (a game launched, the exit), the saved
  mode comes back (`SDL_EVDEV_kbd_quit`).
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
  [the console keyboard](mister-fpga.md#the-console-keyboard); on MiSTer MiSTerStation runs under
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
  every joystick found, including those present at startup. ES opens each
  startup pad twice (once in `init`, once on the event) and closes it
  once, so the unplugged pad's record stays until the next game
  launch.[^es-inputmanager] The input manager asks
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
  [core input](core-input.md)). `SYN_DROPPED` resyncs still generate
  events.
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
  files are named and converted from them (see the
  [MiSTer input notes](mister-system-input.md)).

The desktop window forwards both to its evdev joysticks on Linux.

## Framebuffer

### Geometry

`geometry_for` applies `Renderer::createWindow`'s rules:[^es-renderer]

- A window size of 0 means the framebuffer mode (`xres` × `yres`). With
  two UI pages on MiSTer's menu core, the mode has twice the rows and the
  visible size is one page (`compositor::page_mode`).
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
| `Copy32` | XRGB8888 / ARGB8888: a row copy |
| `Swap32` | Red and blue swapped (ABGR / XBGR) |
| `Shift32` | Any other 32 bpp layout with 8-bit channels |
| `Pack16` | RGB565, ARGB1555, and other channels of 8 bits or less |
| `Pack24` | 24 bpp |

When the device has an alpha field, it is set to opaque. Main_MiSTer
configures MiSTer_fb as `8888 1 width height stride`: 8888 with its
red/blue swap flag.[^main-video] Whatever channel offsets the driver then
reports are honored.

### Presenting a frame

- **Only what changed.** The rectangles the software renderer reports as
  changed are converted into the framebuffer with aligned stores, falling
  back to byte writes if the mapping is unaligned. Rows are `line_length`
  bytes apart, and the visible area starts at `xoffset` / `yoffset`. The
  visible area is cleared to black at start-up. The framebuffer is
  write-combined memory: writing it runs at 760 MB/s on the DE10-Nano
  with the NEON copy (500 MB/s with `copy_from_slice`), reading it back
  at 60 MB/s, so nothing ever reads it.
- **VSync.** `config.vsync` waits on `FBIO_WAITFORVSYNC` before copying.
  If the driver rejects the call, a warning is logged once and vsync is
  turned off. `EINTR` leaves it on (the MiSTer's `SIGUSR1` and `SIGTERM`
  handlers have no `SA_RESTART`), and so do `EBUSY` and `EAGAIN`, which
  the Raspberry Pi's DRM framebuffer returns while another process holds
  the display; that frame is then paced by the timer. MiSTer_fb
  implements the call with its vsync interrupt (50 ms timeout,
  `ETIMEDOUT` without the interrupt, which turns vsync off).[^mister-fb]
- **A wait that does not wait.** The Raspberry Pi's vc4 DRM framebuffer
  accepts `FBIO_WAITFORVSYNC` but returns at once (about 6 µs a call).
  Taken for real waits, animations run at 271-484 frames per second on a
  full core. Each wait is therefore timed (`VsyncWaits`): after 8 waits
  in a row shorter than 200 µs the presents are reported as not synced
  and the main loop's timer paces the frames; one wait that blocks makes
  them synced again.
- **Frame pacing.** A present that waited for the vertical blank is
  reported (`Surface::synced`, `Swap::Synced`), and the main loop starts
  the next frame at once, like ES after its swap. Frames that present
  nothing or present without waiting are paced by the main loop (see
  [the main loop's frame pacing](app-main.md)) at the mode's refresh rate
  (`refresh_rate`: `pixclock` and the margins, as the kernel's
  `fb_var_to_videomode`[^linux-modedb]), or 60 Hz when the driver gives
  no pixel clock, as MiSTer_fb.[^mister-fb]

### Two pages on MiSTer's menu core

With one page the screen is written while it is scanned out, so every
frame has to wait for the blank. When the framebuffer owner doubled the
rows of `MiSTer_fb`'s mode, the backend maps both pages, clears both and
hands the compositor their physical base (`compositor::use_pages`). Then,
for each frame (`PageFlip`):

1. the frame goes to the page the core does not show, after a wait only
   if the core still reads it;
2. what is copied is this frame's rectangles and the previous frame's,
   merged so that no pixel is copied twice, or the whole frame when that
   page was never written or is two frames behind;
3. the compositor shows that page in the table written at the end of the
   frame, held until its slot on a steady multiple of the refresh period
   (`fbdev/pacing.rs`).

Frames go to page 0 with the usual wait while Main does not show the
framebuffer (its OSD) and when the core applies no table within three
blanks. `VSync` off, a layout other than `Copy32` or a failed mapping
keep one page, logged, and the backend declines page 1
(`fb_pages::decline_pages`). The page rules, the pacing rule and the
measures are in the
[compositor notes](mister-fpga.md#two-ui-pages).

### Console

The tty (`/dev/tty`, `/dev/tty0` or `/dev/console`, the first that
accepts `KDGETMODE`) is switched to `KD_GRAPHICS` and the cursor is hidden
with `ESC[?25l`. Both are restored on drop. A killed process can't restore
them.

With a screen owner (MiSTer's `FbOwner`), the backend takes the console
only while the owner holds none (`takes_console`) and gives it back only
while the owner still holds none (`gives_console_back`). Two owners would
be dangerous: the second one, restoring the mode it saw when it opened,
could set `KD_TEXT` while two pages are on, which crashes the kernel.

Input devices are not grabbed. Main_MiSTer ungrabs its own inputs
(`input_switch(0)`) when the Linux framebuffer is
shown.[^main-video][^main-input]

### Kernel structures

The kernel ABI structures (`input_event`, `input_absinfo`,
`fb_var_screeninfo`, `fb_fix_screeninfo`) are defined locally with native
`long`s, and compile-time assertions check their sizes for each target:
musl armv7's 64-bit `time_t` would make `libc::input_event` the wrong size
for the kernel.

## Desktop window

`desktop_window::create` opens a `minifb` window for development. The size
comes from the config, or is 1280×720 when it is 0; screen offset and
rotation use the same `Blitter`.

- Window keys map to SDL scancodes, then go through `KeyboardState` like
  evdev keys, so keycodes, repeat flags and modifiers are SDL's.
- `SDL_TEXTINPUT` comes from the OS text input (the window's layout), with
  SDL's unprintable-character filter.
- Closing the window sends `Quit` once.
- The frame is shown 1:1 (`ScaleMode::Center`). minifb's default,
  `Stretch`, resamples the whole frame on every present even at the
  window's own size: 9.4 M instructions at 1280x720 instead of 1.9 M,
  which would hide the renderer's share when measuring on a PC.
- On Linux, joysticks come from an `EvdevEventSource` without keyboards.
- Input is gathered after every window update, both on present and on
  poll. `wait_event_timeout` polls every 5 ms, because the window has no
  descriptor to wait on, and never sleeps past its timeout. minifb does
  not report a refresh rate: the main loop assumes 60 Hz.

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
## What the tests check

- Keycodes against SDL's tables, `SDL_GetKeyName`'s strings, modifiers and
  repeats, and the text typed with the US map and with a fake French
  console keymap (AltGr, dead keys, Caps Lock, Num Lock, a missing table).
- The console mute's order, its record, and the recovery after a kill,
  against a fake tty.
- Device classes, names and GUIDs (the Xbox 360 pad's is SDL 2.26's), the
  button, axis and hat numbers, the hidden-axes quirk, axis scaling,
  initial values, `SYN_DROPPED`, removal and re-centering.
- Every pixel format, dirty rectangles with padded lines, unaligned
  memory, all four rotations against ES's clip mapping, and the refresh
  rate of framebuffer modes.

[^debian-sdl]: Debian Bookworm libsdl2-2.0-0 package (2.26.5)
[^es-inputmanager]: EmulationStation InputManager.cpp
[^es-inputconfig]: EmulationStation InputConfig.h
[^es-renderer]: EmulationStation Renderer.cpp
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
