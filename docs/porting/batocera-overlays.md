---
type: Porting Notes
title: Batocera window overlays, frame-rate box, frame limit and message box icons
description: How MiSTerStation adds Batocera's on-screen clock, controller activity bar, network and battery indicator, volume box, frame-rate details, FPS limit and message box icons, event-driven and free when unused, with their costs on the DE10-Nano and the differences from Batocera.
tags: [batocera, window, overlays, clock, battery, network, volume, framerate, msgbox]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-02T18:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp, title: "Batocera Window.cpp" }
  - { id: bato-activity, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ControllerActivityComponent.cpp, title: "Batocera ControllerActivityComponent.cpp" }
  - { id: bato-battery, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/BatteryIndicatorComponent.cpp, title: "Batocera BatteryIndicatorComponent.cpp" }
  - { id: bato-volume, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VolumeInfoComponent.cpp, title: "Batocera VolumeInfoComponent.cpp" }
  - { id: bato-msgbox, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiMsgBox.cpp, title: "Batocera GuiMsgBox.cpp" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: bato-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: bato-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp, title: "Batocera Settings.cpp" }
  - { id: es-window, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp, title: "Window.cpp" }
  - { id: es-msgbox, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiMsgBox.cpp, title: "GuiMsgBox.cpp" }
---

# Batocera window overlays, frame-rate box, frame limit and message box icons

Items P1-P5, P7, M11 and M12 of the
[Batocera inventory](/research/batocera/features.md)[^features],
re-implemented from Batocera's behavior, with Batocera's behavior and
defaults[^bato-settings] and no switch back to ES's[^decisions].

## Module mapping

| Batocera | Rust |
|---|---|
| `Window::mClock`, `mControllerActivity`, `mBatteryIndicator`, `mVolumeInfo` and their parts of `init`, `input`, `update`, `render`, `onThemeChanged`, `setHelpPrompts`[^bato-window] | `core::components::window_overlays` (`init`, `on_theme_changed`, `refresh`, `input`, `update`, `render`, `render_top`, `end_frame`), called by `src/core/window_impl.rs` |
| `ControllerActivityComponent`[^bato-activity], `BatteryIndicatorComponent`[^bato-battery] | `core::components::controller_activity_component::ControllerActivityComponent` (`new`, `battery_indicator`) |
| `VolumeInfoComponent`[^bato-volume] | `core::components::volume_info_component` (`VolumeInfoComponent`, `notify_volume_changed`) |
| `Window::update` / `render` frame-rate text (`DrawFramerate`) | `core::components::fps_overlay` (`framerate_text`, `MemoryStats`, `build`, `render`) and `window_impl::update` / `render` |
| `main.cpp` frame limit (`FpsLimit`)[^bato-main] | `fps_overlay::frame_wait`, `window_overlays::end_frame` |
| `GuiMsgBox` icons and accelerator[^bato-msgbox] | `core::guis::gui_msg_box::{GuiMsgBoxIcon, GuiMsgBox::new_with_icon}` |
| UI SETTINGS rows, FRONTEND DEVELOPER OPTIONS FPS LIMIT[^bato-menu] | `app::guis::menu_stubs::{ui_display_rows, video_options_rows}` |
| `VolumeControl` change seen by `VolumeInfoComponent` | `app::volume_control::set_volume` reports the volume read back when it changed |

The window calls the overlay hooks at Batocera's places: `init` at the end
of `Window::init`, `input` before the top GUI's (the bar never consumes an
input), `update` at the start of the frame, `render` after the help
prompts and the frame-rate box, `render_top` (the volume box) after the
`screen` extras, `end_frame` last, `on_theme_changed` from
`Window::onThemeChanged`, and `refresh` from `setHelpPrompts`.

## Settings and defaults

Batocera's defaults[^bato-settings], already in the added-settings table:

| Setting | Default | Overlay |
|---|---|---|
| `DrawClock` | true | clock |
| `ClockMode12` | false | `%I:%M %p` instead of `%H:%M` |
| `ShowControllerActivity`, `ShowControllerBattery` | true, true | controller bar (only with a controller or a gun) |
| `ShowNetworkIndicator` | true | network icon while connected |
| `ShowBattery` | `text` | battery icon and percentage (only with a battery) |
| `VolumePopup` | true | volume box |
| `FpsLimit` | 0 | no frame limit |
| `DrawFramerate` | false (ES) | frame-rate box |

The settings are read by `window_overlays::refresh`, never per frame:
when the window initializes, on a theme change, whenever the help prompts
are set (each GUI pushed or closed, so after every menu), and by the menu
rows. The result is one thread-local flag; with every overlay off it is
false: the window tests it once in `update` and once in `render` and
skips every hook, no state exists, and the window draws exactly ES's
screens.

## Clock (P1)

* Batocera's `mClock`: a right-aligned text in the small font, color
  `0x777777FF`, at `(0.94 w, 0.9965 h - font height)`, `0.05 w` wide. A
  theme without a `screen` view `clock` text lends the clock its system
  view's `helpsystem` `textColor` and font (RetroPie themes included);
  a `batocera` theme can style it with `<view name="screen"><text
  name="clock">`.
* The text is `clock_component::clock_text`: empty before 2001 (a board
  with no real-time clock and no network), as Batocera's `tm_year > 100`.
* Hidden under a menu when menus are full screen (`FullScreenMenu`, or a
  small screen).
* Lean: the text changes once a minute and the main loop is woken at the
  next minute (`power_saver::wake_in`); Batocera rebuilds it every second.

## Controller activity bar (P2)

* Bottom left, `h / 100` per item, `h / 200` apart: one item per player's
  controller (a square, a disc for a wheel, or the theme's `imagePath` /
  `wheelPath` icon), the controller's battery level after it when the
  driver reports one (`ShowControllerBattery`), then one item per light
  gun (`gunPath`).
* A button or hat input of a controller lights it for 150 ms in the
  activity color (`0xFF3675CA`), the hotkey (`hotkeyenable`) in the hotkey
  color; a gun's item is lit while its trigger or second button is held.
  Colors and alignment come from the theme's `screen` view
  `controllerActivity` element.
* Hidden under a menu on small screens.
* Lean: the players are looked up at most once a second while frames run
  (and at once when an unknown controller sends an input), their battery
  levels on the minute tick and when the players change; the layout and
  text caches are rebuilt only when something changed, a frame only picks
  colors. Batocera reads the players and rebuilds the level texts every
  frame. Turning a lit item off asks for one frame 150 ms later
  (`wake_in`), no timer.

## Network and battery indicator (P3, P4)

* Batocera's `BatteryIndicatorComponent`: top right (`0.955 w`,
  `0.0125 h`, `0.033 w` x `0.033 h`; `0.915 w`, 7 % on small screens),
  right-aligned: the network icon (`:/network.svg`) while there is a
  default route (`ShowNetworkIndicator`), then the battery icon
  (`:/battery/{incharge,full,75,50,25,empty}.svg` by level and charge)
  and, with `ShowBattery` = `text`, the percentage. Themes restyle it with
  a `screen` view `batteryIndicator` element (icons, colors, spacing,
  alignment, position, size).
* Hidden under a menu when menus are full screen.
* The icons are drawn for MiSTerStation (white, tinted by the color
  shift), like the message box icons below.
* Lean: the states are read on the minute tick (the same wake-up as the
  clock), through `system_status` (one small `/proc` and `/sys` read each,
  no SD card access). Without a battery at the first reading, the battery
  is not read again until the next theme change, window init or the
  option turned on (a device's battery does not appear while it runs).
  Batocera's watcher thread polls both every 5 seconds and forks
  `batocera-planemode`.
* No plane mode on the targets: `planemodeIcon` is read, never shown.

## Volume box (P5)

* A menu-styled box at `(0.02 w, 0.04 h)`: a vertical bar (the text color
  at half opacity) filled to the volume (the small text color), the
  percentage or `X` when muted below it. Shown 2.65 s, then fading and
  shrinking over 250 ms; the power saver is held (`hold`) only while it
  shows.
* Lean: `volume_control::set_volume` reads the volume before and after
  and, when it changed, calls `volume_info_component::notify_volume_changed`
  (an atomic store, plus a wake of the main loop for other threads). The
  window takes it at its next frame. Batocera reads the mixer every 40 ms
  on the UI thread. Changes made before the first frame after
  `Window::init` are not shown (the volume restored at startup, a change
  during a game), as Batocera's first reading.
* The box is built on the first change shown and rebuilt after a theme
  change (Batocera makes a new one there).

## Frame-rate box (M12) and frame limit (M11)

* SHOW FRAMERATE (ES's `DrawFramerate`) shows Batocera's text: frames per
  second and frame time, then font memory, texture memory, cached texture
  memory, known textures (MiB), `MaxVRAM` and the loader queue, in the
  mini font, rebuilt every 250 ms (ES: 500 ms[^es-window]; the window's average frame
  time follows), drawn with a one-pixel shadow inside a translucent framed
  box (fill `0x00000080`, border `0xFFFFFF30`, 2 px, corner 3). "Cached
  Tex RAM" is the baked effect variants the software renderer keeps
  (Batocera: decoded images kept in RAM). The font, the shadow and the
  box exist only while the setting is on.
* FPS LIMIT (OTHER SETTINGS, video options: NO, 25, 30, 50, 60, 75, 90,
  100, 120, 144; a value set by hand stays selectable): after a frame is
  drawn, before the buffers are swapped, the loop waits
  `(1000 + limit / 2) / limit` ms minus the frame's time (waits of 100 ms
  or more are skipped, as Batocera). Measured from the start of
  `Window::update` (Batocera: just before it).

## Message box (P7)

* An icon left of the text: information, question, warning or error,
  chosen by the caller (`GuiMsgBox::new_with_icon`) or automatically (a
  `?` in the text or YES first: question; OK alone: information; OK and
  another button: question; otherwise none). Two letter heights of the
  menu text font, tinted with the menu text color. Not on small screens.
* With an icon, the text is left-aligned in its own column and the box is
  wide enough for both; without one, the box keeps ES's layout exactly.
  As in Batocera, the two-column grid of a box with an icon also lists
  left/right in the help prompts.
* `B` presses the last button when none is named OK or NO (ES: nothing[^es-msgbox]).
* The frame, text font and colors come from the menu theme (ES's values
  for every RetroPie theme).
* A text taller than the screen makes the box fill the screen.

## Menu rows

UI SETTINGS (`ui_display_rows`): SHOW CLOCK, SHOW CLOCK IN 12-HOUR FORMAT,
SHOW BATTERY STATUS (NO / ICON / ICON AND TEXT, only when a battery is
present), SHOW NETWORK INDICATOR, SHOW OVERLAY WHEN VOLUME CHANGES.
Batocera keeps the 12-hour clock in SYSTEM SETTINGS, the network
indicator in NETWORK SETTINGS and the volume switch in SOUND SETTINGS,
menus the port does not have (or that belong to other features); they are
gathered here. OTHER SETTINGS, video options (`video_options_rows`): FPS
LIMIT. SHOW CONTROLLER ACTIVITY and its battery level are in CONTROLLER
SETTINGS (input feature). Every row applies at once when the menu closes.

## Cost on the DE10-Nano (estimates)

| Overlay | When on | When off |
|---|---|---|
| Any | the flag tested twice per frame (`update`, `render`) | the same two tests, nothing else |
| Clock | one text rebuild and one wake-up per minute; one text quad per frame | nothing |
| Controller bar | up to 16 quads per frame; one players lookup per second while frames run (a small `Vec`), battery levels once a minute (one sysfs read per pad) | nothing |
| Network and battery | two icons and a text per frame; `/proc/net/route` and a `power_supply` read once a minute | nothing |
| Volume box | one atomic store per volume change; while shown (2.9 s): frames held, ~6 draw calls | an atomic store per change |
| Frame-rate box | a texture walk and two text caches every 250 ms | nothing (as ES) |
| FPS limit | a tick read per frame, one sleep | nothing |
| Message box icon | one 64 px SVG rasterized per box | n/a |

With Batocera's defaults, a static screen wakes once a minute (the clock
and the indicators share the wake-up); Batocera wakes every 40 ms for the
volume alone and every second for the clock.

## Deviations from Batocera

| Batocera | MiSTerStation | Why |
|---|---|---|
| Volume polled every 40 ms | reported by `set_volume` | budget; changes made outside MiSTerStation are not seen (see below) |
| Clock rebuilt every second | once a minute, woken at the minute | budget |
| Watcher thread: battery and network every 5 s | read once a minute on the clock's wake-up | budget, no thread |
| Players and texts read per frame | layout cached, players once a second | no per-frame allocation |
| Icon quad bottom at `sz.y` | at `top + sz.y` | Batocera bug fixed (an icon shorter than the bar was squashed) |
| Gun items lit per gun | all gun items lit by any gun button | the guns' buttons reach the window as mouse inputs |
| Translated YES / OK in the automatic icon | English strings | the port has no translations yet |
| Message text padding 1.5 % w | the icon column's padding | same layout without TextComponent padding |
| SYSTEM / NETWORK / SOUND SETTINGS rows | in UI SETTINGS | those menus are not this feature's |

## Deferred

* Volume changes made outside MiSTerStation (another program, Main_MiSTer's
  own volume keys) are not shown: that needs the ALSA control's event
  descriptor (`SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS`) in the main loop's wait
  (`input_manager`, not this feature's files) and, on MiSTer, a watch on
  `Volume.dat`.
* Battery and network changes are seen within a minute; netlink
  (`NETLINK_ROUTE`, `power_supply` uevents) in the main loop's wait would
  show them at once, with the same integration.
* `input_manager::last_known_players_device_indexes` and
  `gun_manager::guns` return clones; non-allocating accessors would let the
  bar follow the players every frame like Batocera.

## Verification

* `window_overlays`: Batocera's defaults, all off (no state, nothing
  drawn, volume changes ignored), the clock text and place and its
  full-screen-menu rule, the RetroPie help color lent to the clock, the
  volume box (not on the first frame, shown, faded, dropped with the
  setting), the frame limit wait, the indicators following their
  settings, the UI SETTINGS and OTHER SETTINGS rows.
* `controller_activity_component`: default place and size, inputs lighting
  a controller (hotkey color, timeout), the layout with levels and guns,
  the battery indicator (network then battery, icon by level and charge,
  settings), a theme restyling the bar.
* `volume_info_component`: labels, notifications, showing, fading,
  releasing the power saver, the bar's height.
* `fps_overlay`: the text, the frame limit arithmetic, the box drawn and
  released. `window_impl`: the box follows `DrawFramerate`.
* `gui_msg_box`: the automatic icons, the bundled icon files, the icon
  layout, the full-screen box, B pressing the last button; the ES layout
  without an icon.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bato-window]: Batocera Window.cpp
[^bato-activity]: Batocera ControllerActivityComponent.cpp
[^bato-battery]: Batocera BatteryIndicatorComponent.cpp
[^bato-volume]: Batocera VolumeInfoComponent.cpp
[^bato-msgbox]: Batocera GuiMsgBox.cpp
[^bato-menu]: Batocera GuiMenu.cpp
[^bato-main]: Batocera main.cpp
[^bato-settings]: Batocera Settings.cpp
[^es-window]: Window.cpp
[^es-msgbox]: GuiMsgBox.cpp
