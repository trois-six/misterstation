---
type: Porting Notes
title: Core GUIs (message box, text edit popup, device detection, input configuration)
description: "The core's four screens: message box, text popup, device detection and button mapping, and how they close and call back."
tags: [porting, es-core, guis, input, es_input.cfg]
status: draft
sources:
  - { id: es-msgbox, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiMsgBox.cpp, title: GuiMsgBox.cpp }
  - { id: es-textedit-popup, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiTextEditPopup.cpp, title: GuiTextEditPopup.cpp }
  - { id: es-detect, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiDetectDevice.cpp, title: GuiDetectDevice.cpp }
  - { id: es-inputconfig-gui, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiInputConfig.cpp, title: GuiInputConfig.cpp }
  - { id: es-gui-component, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/GuiComponent.cpp, title: GuiComponent.cpp }
---

# Core screens

The four screens of ES's core, built on
[the lists and menus](core-components-lists.md) and
[the input layer](core-input.md):

| ES | Rust (`core::guis::`) | Use |
|---|---|---|
| `GuiMsgBox` | `gui_msg_box` | a message with one to three buttons |
| `GuiTextEditPopup` | `gui_text_edit_popup` | typing a text |
| `GuiDetectDevice` | `gui_detect_device` | "hold a button on your device" |
| `GuiInputConfig` | `gui_input_config` | mapping a device's buttons |

`GuiMsgBox::yes_no` is the common question. Waiting screens
(`app::guis::gui_loading`) and notifications come from Batocera, see
[notifications](batocera-notifications.md).

# Closing and callbacks

ES's screens delete themselves[^es-gui-component] and call back into
objects that are still handling an input. In Rust those objects are
borrowed, hence these rules:

* `delete this` is `window::remove_gui(id)`: the screen leaves the stack at
  once and is freed after the current event. Buttons keep the screen's
  number, not the screen.
* The order stays ES's: a message box closes, then calls its function[^es-msgbox];
   the text popup calls, then closes[^es-textedit-popup].
* What `GuiInputConfig`'s rows change is in a shared state of its own. Calls
  to a list or a grid still in use wait for the end of the input
  (`window::defer`), before any other event.
* `GuiDetectDevice` opens the next screen and closes itself in one step, so
  the screen below sees what it sees in ES[^es-detect].

# Deliberate difference

Buttons too wide for the screen are stacked in a column, as in Batocera; ES
lets them overflow the box.

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `GuiMsgBox`[^es-msgbox] | the second of three buttons has the third's help text | its own |
| `GuiMsgBox::input` | crashes on a keyboard without a configuration when no button is OK or NO | nothing happens |
| `GuiInputConfig::update` | holding a direction does not scroll the list, unlike every other | it does |
| `GuiInputConfig::mSkipAxis` | uninitialized | `false` |

# Quirks kept

* With a keyboard not configured yet, Return, Escape and Space answer a
  message box.
* `GuiInputConfig`[^es-inputconfig-gui] always says "ALREADY TAKEN" for an
  error; its "HOLD FOR nS TO SKIP" countdown never shows; its busy animation
  is never drawn; when one row is configured again the current mappings are
  not shown.
* Answering YES to the hotkey question without a Select button saves nothing.
* The triggers of PlayStation and Anbernic pads, which send an axis and a
  button, are filtered on Linux.
* In `GuiDetectDevice` each input pauses the power saver; Escape leaves
  without calling the function given.

[^es-gui-component]: GuiComponent.cpp[^es-msgbox]:
 GuiMsgBox.cpp[^es-textedit-popup]:
 GuiTextEditPopup.cpp[^es-detect]:
 GuiDetectDevice.cpp[^es-inputconfig-gui]:
 GuiInputConfig.cpp
