---
type: Porting Notes
title: Core GUIs (message box, text edit popup, device detection, input configuration)
description: How ES's GuiMsgBox, GuiTextEditPopup, GuiDetectDevice and GuiInputConfig map to MiSTerStation's Rust modules, with the ownership design, preserved quirks and deliberate differences.
tags: [porting, es-core, guis, input, es_input.cfg]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:16:56Z }
sources:
  - { id: es-msgbox, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiMsgBox.cpp, title: GuiMsgBox.cpp }
  - { id: es-textedit-popup, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiTextEditPopup.cpp, title: GuiTextEditPopup.cpp }
  - { id: es-detect, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiDetectDevice.cpp, title: GuiDetectDevice.cpp }
  - { id: es-inputconfig-gui, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiInputConfig.cpp, title: GuiInputConfig.cpp }
  - { id: es-gui-component, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/GuiComponent.cpp, title: GuiComponent.cpp }
  - { id: core-input, resource: /porting/core-input.md, title: Core input porting notes }
  - { id: core-lists, resource: /porting/core-components-lists.md, title: Lists, grids, menus and editors porting notes }
  - { id: batocera-notifications, resource: /porting/batocera-notifications.md, title: Batocera notifications, busy popup, UI-thread queue and splash screens }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Core GUIs: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md),
building on [the input layer](core-input.md) and
[the lists, grids and menus](core-components-lists.md). Every
function of each ES file is ported in ES's order with ES's comments;
quirks are kept and marked `// ES quirk:` in the code.

## Module mapping

| ES | Rust |
|---|---|
| `guis/GuiMsgBox` | `core::guis::gui_msg_box` (`GuiMsgBox`, `MsgBoxFunc`) |
| `guis/GuiTextEditPopup` | `core::guis::gui_text_edit_popup` (`GuiTextEditPopup`, `OkCallback`) |
| `guis/GuiDetectDevice` | `core::guis::gui_detect_device` (`GuiDetectDevice`, `DoneCallback`) |
| `guis/GuiInputConfig` | `core::guis::gui_input_config` (`GuiInputConfig`, `OkCallback`) |

## Public API

Each constructor returns the GUI by value; push it with
`window::push_gui(gui_component::make(gui))`. Callbacks are
`Rc<dyn Fn...>` (ES's `std::function`, copied around); ES's `nullptr` is
`None`.

| ES | Rust |
|---|---|
| `GuiMsgBox(window, text)` | `GuiMsgBox::new(text)` (one "OK" button, no callback) |
| `GuiMsgBox(window, text, name1, func1, name2, func2, name3, func3)` | `GuiMsgBox::new_ex(text, name1, func1, name2, func2, name3, func3)`; an empty `name2` / `name3` means no such button |
| `GuiMsgBox(window, text, "YES", func, "NO", nullptr)` (the frequent question) | `GuiMsgBox::yes_no(text, func)` |
| `GuiTextEditPopup(window, title, initValue, okCallback, multiLine)` | `GuiTextEditPopup::new(title, init_value, ok_callback, multi_line)` (`ok_callback: Rc<dyn Fn(&str)>`) |
| same, with `acceptBtnText` | `GuiTextEditPopup::new_ex(..., accept_btn_text)` |
| `GuiDetectDevice(window, firstRun, doneCallback)` | `GuiDetectDevice::new(first_run, done_callback)` |
| `GuiInputConfig(window, target, reconfigureAll, okCallback)` | `GuiInputConfig::new(target: Rc<InputConfig>, reconfigure_all, ok_callback)` |

Accessors used by tests and callers: `GuiMsgBox::{buttons, msg}`,
`GuiTextEditPopup::{text, is_multi_line}`,
`GuiDetectDevice::{device_info, device_held}`,
`GuiInputConfig::{list, mappings, subtitle2, grid}`.

## Ownership and re-entrancy

* `delete this` (`~GuiComponent` calls `Window::removeGui`[^es-gui-component]) is `window::remove_gui(id)`; the GUI's close hook
  (`window::set_close_hook`: what its ES destructor does) runs at once,
  the GUI leaves the stack and is dropped after the current event. Button callbacks capture
  the GUI's `ComponentId` (known at construction), not the GUI.
* `GuiMsgBox::deleteMeAndCall` keeps ES's order: the box leaves the stack,
  then the callback runs (it sees the stack without the box)[^es-msgbox].
  `GuiTextEditPopup`'s OK runs the callback first, then closes, like
  ES[^es-textedit-popup].
* `GuiInputConfig`'s lambdas capture `this` and run while the GUI, its grid
  and its list are being dispatched to. The members they touch
  (`mGrid`, `mSubtitle2`, `mList`, `mMappings`, `mTargetConfig` and the
  configuring/holding flags) live in a private `State` behind an `Rc`,
  reached from the closures through a `Weak` (no cycle through the list's
  rows). Flags are `Cell`s.
* Calls ES makes from those lambdas on objects already borrowed up the
  stack go through `window::defer` and run right after the current input,
  before any other event: `mList->stopScrolling()` and `rowDone()` (which
  moves the list's and the grid's cursors) from the row input handler,
  `mList->getCursorId()` in the cursor-changed callback, and the `pushGui`
  of the hotkey question from the OK button (`Window::pushGui` calls
  `topWindow(false)` on the GUI being dispatched to). `rowDone()` from
  `update()` (hold to skip) runs directly.
* `GuiDetectDevice::update` builds the `GuiInputConfig` at once (it logs
  and clears the target like ES), then defers "`pushGui` then
  `delete this`" as one step, so the GUI below sees the same
  `topWindow` calls as in ES.
* `mHoldingConfig` (ES keeps the `InputConfig*` it received) is the input
  manager's `Rc<InputConfig>` for the device
  (`getInputConfigByDevice`), which is what `Window::input` hands out;
  identity checks compare pointers like ES.

## ES bugs fixed

| ES | Symptom | Fix |
|---|---|---|
| `GuiMsgBox` constructor (`GuiMsgBox.cpp:23`) | the second button gets `name3` as help text: with three buttons its help prompt names the third button's action[^es-msgbox] | `name2`; with two buttons the prompt is unchanged (ES's empty help text fell back to the button text, the help bar upper-cases both) |
| `GuiMsgBox::input`, unconfigured-keyboard case | calls `mAcceleratorFunc` unchecked, throwing `std::bad_function_call` (crash) when no button is OK / NO | nothing happens (the input is still consumed) |
| `GuiInputConfig::update` | doesn't call `GuiComponent::update`: the list never auto-scrolls while a direction is held, unlike every other list (ES even stops that scrolling when a row starts configuring) | `GuiComponent::update` is called first |

## ES quirks kept

* `GuiMsgBox`: the "unconfigured keyboard" special case accepts RETURN,
  ESCAPE and SPACE presses without checking the input type.
* `GuiInputConfig::error` ignores its message and always shows
  "ALREADY TAKEN"[^es-inputconfig-gui].
* `GuiDetectDevice::update` doesn't call `GuiComponent::update`: its
  children (texts, no list) never update.
* `GuiInputConfig`'s "HOLD FOR nS TO SKIP" countdown never shows: with a
  1000 ms hold the only second boundary is reached when the row is
  skipped.
* `GuiInputConfig`: the `BusyComponent` is created and sized but never
  added as a child (never drawn).
* `GuiInputConfig`: when reconfiguring a single row, the rows don't show
  the current mappings ("-NOT DEFINED-" everywhere).
* Hotkey question, YES without a Select mapping: ES maps a
  default-constructed (unconfigured) `Input`, which `writeToXML` skips and
  the reload drops.
* `filterTrigger` is Linux-only (`#[cfg(target_os = "linux")]` for ES's
  `#if defined(__linux__)`), with ES's PlayStation / Anbernic matching and
  the one-shot `mSkipAxis` drop of the next axis 2/5 event after a trigger.
* `GuiDetectDevice`: every input pauses the power saver; only cancel, the
  first-run skip and the pick resume it. ESC cancels without calling the
  done callback[^es-detect].

## Batocera additions

Detailed in [the Batocera notifications notes](batocera-notifications.md)[^batocera-notifications]:

* `app::guis::gui_loading::GuiLoading<T>` (Batocera's `GuiLoading.h`):
  the "please wait" popup running a call on the shared background worker
  (`run_in_background`, one thread while jobs are queued) and handing its
  result to a callback on the UI thread; the call updates the text through
  `GuiLoadingHandler::set_text`.
* `GuiInfoPopup::new_notification`: Batocera's stacked toast, shown by
  `window::display_notification_message` from any thread.
* `GuiMsgBox`: buttons whose widths add up to more than the screen width
  less four horizontal paddings are stacked in one column, all as wide
  as the widest (`menu_component::make_vertical_button_grid`, Batocera's
  `makeVerticalButtonGrid`), and the box is never narrower than its
  buttons (upstream 96f54613[^upstream]; ES let them overflow the box).
  Test `buttons_that_do_not_fit_are_stacked`.

## Deliberate differences

* `mSkipAxis` is uninitialized in ES; it starts `false`.
* `GuiDetectDevice`: the fade color `(unsigned char)(t * 255)` goes
  through `i32` then `u8` (wrapping like ES's targets) for the
  out-of-range value of the last frame, which ES's GUI never shows.

## Verification

Characterization tests drive each GUI through `window::input` /
`window::update` / `window::text_input` with input manager configs backed
by a fake event source and a temporary home folder:

* message box: button order and callbacks after removal, B accelerator
  rules, the unconfigured-keyboard keys, sizing, help prompts;
* text edit popup: editing, OK with the edited value, CANCEL and B, layout,
  single/multi-line cursor, help prompts;
* device detection: device count text, hold timer and fade color, other
  devices ignored while holding, first-run skip with the done callback,
  ESC cancel, opening `GuiInputConfig`;
* input configuration: a full mapping of an Xbox 360 pad producing ES's
  `es_input.cfg` byte for byte, "ALREADY TAKEN", single-row
  reconfiguration, hold to skip, the hotkey question (YES / NO / missing
  Select), the trigger filters, layout and titles.

`cargo fmt --check`, `cargo build`, `cargo build --no-default-features`,
`cargo test`, `cargo clippy --all-targets -- -D warnings`, the armv7 musl
`cargo zigbuild` and `scripts/test-arm.sh` pass.

[^es-msgbox]: GuiMsgBox.cpp
[^es-textedit-popup]: GuiTextEditPopup.cpp
[^es-inputconfig-gui]: GuiInputConfig.cpp
[^es-detect]: GuiDetectDevice.cpp
[^es-gui-component]: GuiComponent.cpp
[^batocera-notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^upstream]: Batocera upstream review, December 2026
