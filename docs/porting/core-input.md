---
type: Porting Notes
title: Core input (InputConfig, InputManager, CECInput)
description: "How key presses, pads and remote controls become the inputs the screens receive, and how es_input.cfg is read and written."
tags: [porting, es-core, input, joystick, keyboard, es_input.cfg, cec]
status: draft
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
  - { id: es-gui-input-config, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiInputConfig.cpp, title: GuiInputConfig.cpp }
  - { id: batocera-inputconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputConfig.cpp, title: Batocera InputConfig.cpp }
---

# Core input

How key presses, pads and remote controls become the inputs the screens
receive, and how `es_input.cfg` is read and written.

| ES | Rust |
|---|---|
| `InputConfig` | `src/core/input_config.rs` |
| `InputManager` | `src/core/input_manager.rs` |
| `CECInput` | `src/core/cec_input.rs`, see the [CEC notes](core-cec.md) |

What Batocera adds to them has its own pages: names, automatic pads,
players, wheels and light guns in [Batocera input](batocera-input.md), long
presses and the on-screen keyboard in
[input helpers](batocera-input-http.md).

# InputConfig

One configuration per device: a name (`a`, `up`, `start`...) for each
input[^es-inputconfig]. ES's matching rules:

* Names are compared in lower case.
* `isMappedTo`: same type and number. A hat matches when it is centered or
  shares a direction, an axis when it is released or has the same sign.
* `isMappedLike`: `left`, `right`, `up` and `down` also match the two analog
  sticks; `leftshoulder` and `rightshoulder` also match `pageup` and
  `pagedown`.
* `getMappedTo` also compares the device, and gives the names in alphabetical
  order.

**Confirm and cancel.** `button_ok()` and `button_back()` replace ES's
literal `a` and `b` in every screen and help bar. They are `a` and `b`, or
`b` and `a` on a Batocera installation, whose pads are configured that way,
and `InvertButtons` swaps them[^batocera-inputconfig].

# InputManager

ES starts and stops SDL's joystick subsystem itself. Here the platform layer
gives an `EventSource` to `init`, and `deinit` gives it back; around a game
the source is dropped and a new one made, so the game has the devices for
itself. The state is borrowed only for bookkeeping, never while a screen
handles an input, so screens can call back into the manager.

| Event | Result[^es-inputmanager] |
|---|---|
| axis | an input when it crosses 23000 either way, as -1, 0 or 1 |
| button, hat | an input at each change |
| key pressed | an input; a repeat only types a backspace; F4 quits |
| text | sent to the text field |
| device added | opened and its configuration looked up |
| device removed | closed |

## `es_input.cfg`

* A device's configuration is looked up by its identifier (GUID), then by its
  name. Batocera's order, with a system-wide file, is in
  [Batocera input](batocera-input.md).
* Saving replaces the entry of the same device and keeps the others, in
  pugixml's format. If the file has an `onfinish` action, the new
  configuration also goes alone to `es_temporaryinput.cfg` and the action's
  commands run.
* Each file is parsed once and kept while its size and dates do not change,
  because each device takes several lookups. An edit by another program is
  seen at the next lookup. Files above 256 KB are not kept.

## On a MiSTer

* A pad without a configuration takes the one Main_MiSTer has for it, when
  that file gives every input ES needs, and it is saved to `es_input.cfg`.
* Configuring a pad here also writes Main's mapping.

Details: [controllers shared with Main](mister-system-input.md).

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `writeDeviceConfig` | a file that does not parse loses every entry after the error when a pad is configured | copied to `es_input.cfg.bak` first |
| `loadInputConfig` | newer SDL versions put a checksum of the name in the GUID and renamed many pads: configured pads are no longer recognized | a last lookup ignores that part |
| `filterTrigger`[^es-gui-input-config] | the special cases for two pads work with some SDL versions only | same comparison |
| `mSkipAxis` | uninitialized | `false` |
| unknown devices | null configurations reach the screens | ignored |
| a joystick that does not open | null pointer in a release build | skipped |
| device added | pads present at the start are opened twice, and stay open after they are unplugged | the second event does nothing |
| a pad is opened | a button held at that moment, or an input wired to nothing, acts as a press: the menu opens at each start | the state at opening is the rest state |
| axis | going from one side straight to the other is not seen | the release, then the new direction |

# Quirks kept

* `isMappedTo` does not look at the device.
* Releasing F4 is an ordinary key input.
* `vendorId` and `productId` are written, never read.
* A file that does not parse is saved with what was read before the error.
* The CEC device always reports 0 buttons.

# Deliberate differences

* Events pushed by the program come before those of the devices; both are
  drained in the same loop.
* An axis's previous value is stored before the screens handle the event: a
  game launched by it may have restarted the manager.
* Moving an axis and typing allocate nothing.

[^es-inputconfig]: InputConfig.cpp[^batocera-inputconfig]:
 Batocera InputConfig.cpp[^es-inputmanager]:
 InputManager.cpp[^es-gui-input-config]:
 GuiInputConfig.cpp
