---
type: Porting Notes
title: "Batocera window overlays, frame-rate box, frame limit and message box icons"
description: "The clock, controller bar, network and battery icons, volume and brightness boxes, frame-rate box and message box icons, and how they wait for changes instead of polling."
tags: [batocera, window, overlays, clock, battery, network, volume, framerate, msgbox]
status: draft
sources:
  - { id: bato-settings, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp", title: "Batocera Settings.cpp" }
  - { id: bato-window, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp", title: "Batocera Window.cpp" }
  - { id: bato-activity, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ControllerActivityComponent.cpp", title: "Batocera ControllerActivityComponent.cpp" }
  - { id: bato-battery, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/BatteryIndicatorComponent.cpp", title: "Batocera BatteryIndicatorComponent.cpp" }
  - { id: bato-volume, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VolumeInfoComponent.cpp", title: "Batocera VolumeInfoComponent.cpp" }
  - { id: bato-main, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp", title: "Batocera main.cpp" }
  - { id: bato-msgbox, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiMsgBox.cpp", title: "Batocera GuiMsgBox.cpp" }
  - { id: bato-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp" }
  - { id: bato43-window, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/Window.cpp", title: "Batocera 43.1 Window.cpp (init, update, render, onThemeChanged)" }
  - { id: es-window, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp", title: "Window.cpp" }
  - { id: es-msgbox, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiMsgBox.cpp", title: "GuiMsgBox.cpp" }
---

# Batocera window overlays, frame-rate box, frame limit and message box icons

The things Batocera draws over the screens, re-implemented from its behavior
and with its defaults[^bato-settings]. Batocera reads the players, the mixer
and the backlight all the time; here each overlay waits to be told of a
change, so a still screen stays still.

## Module mapping

| Batocera | Rust |
|---|---|
| the overlays' parts of `Window`[^bato-window] | `core::components::window_overlays`, called by `src/core/window_impl.rs` |
| `ControllerActivityComponent`[^bato-activity], `BatteryIndicatorComponent`[^bato-battery] | `controller_activity_component` |
| `VolumeInfoComponent`[^bato-volume], `BrightnessInfoComponent` | `volume_info_component::LevelInfoComponent` |
| frame-rate text, `FpsLimit`[^bato-main] | `fps_overlay` |
| `GuiMsgBox` icons[^bato-msgbox] | `core::guis::gui_msg_box` (`new_with_icon`) |
| menu rows[^bato-menu] | `app::guis::menu_stubs` |
| the watcher thread | netlink sockets of `system_status::events`, watched through `core::wait_fds` |

The window calls them at Batocera's places: the bar before the GUIs' input
(it never consumes one), the overlays after the help prompts, the volume and
brightness boxes last.

## Settings and defaults

| Setting | Default | Overlay |
|---|---|---|
| `DrawClock` | true | clock |
| `ClockMode12` | false | `%I:%M %p` instead of `%H:%M` |
| `ShowControllerActivity`, `ShowControllerBattery` | true | controller bar, only with a controller or a gun |
| `ShowNetworkIndicator` | true | network icon while connected |
| `ShowBattery` | `text` | battery icon and percentage, only with a battery |
| `VolumePopup` | true | volume box |
| `BrightnessPopup` | true | brightness box, only with a backlight |
| `FpsLimit` | 0 | no limit |
| `DrawFramerate` | false | frame-rate box |

The settings are read when the window starts, on a theme change and each
time a GUI opens or closes, never per frame. With every overlay off, one
flag is tested twice per frame and the screens are ES's.

## Clock

* At the bottom right, in the small font. A theme without a `screen` view
  gives it the color and font of its system view's help bar, RetroPie themes
  included[^bato43-window]; a `batocera` theme styles it with
  `<view name="screen"><text name="clock">`.
* It shows nothing before the year 2001, so a board without a real-time
  clock or a network shows no wrong time.
* It hides under full-screen menus.
* The loop is woken once a minute to change it; Batocera builds the text
  every second.

## Controller activity bar

* Bottom left: one item per player (a square, a disc for a wheel, or the
  theme's picture), its battery level when the driver gives one, then one
  item per light gun. The theme's `controllerActivity` element of the
  `screen` view styles it. Hidden under a menu on a small screen.
* A button lights the item for 150 ms, the hotkey in another color. The
  guns' buttons arrive as mouse buttons, so any gun lights all the guns.
* The layout is kept until the players change
  (`input_manager::players_generation`).
* Battery levels are read when a pad appears, then when the kernel reports a
  `power_supply` change. Some drivers do not report each change, so they are
  also read once a minute by a frame that runs anyway. A pad that charges
  shows no level, as in Batocera.

## Network and battery indicator

* Top right: the network icon while there is a default route, then the
  battery icon and its percentage. The theme's `batteryIndicator` element
  styles it. Hidden under full-screen menus.
* **Network**: `/proc/net/route` is read again when a netlink socket reports
  a route, an address or a link change. The reports of Wi-Fi scans are
  dropped without waking the loop.
* **Battery**: read on the kernel's `power_supply` reports. Without a
  battery at the start, nothing is opened or read again until a theme change
  or the option is turned on.
* When netlink is not available, as in some containers, both are read once
  a minute.
* Plane mode is never shown.

## Volume box

* A vertical bar with a speaker and the percentage, or `X` when muted, shown
  2.65 s after a change, then faded in 250 ms.
* `volume_control::set_volume` reports its own changes. Those made outside
  come from the ALSA mixer's events or, on a MiSTer, from inotify on
  Main_MiSTer's `Volume.dat`. Main writes this file about a second after the
  key press, and the box shows then ([audio](core-audio.md)). Batocera reads
  the mixer every 40 ms.
* The volume restored at start or changed during a game is not shown.

## Brightness box

A horizontal bar at the top center, shown as the volume box is, when the
backlight changes: from the BRIGHTNESS rows, `batocera-brightness` or a
laptop's keys. The backlight is the first of `/sys/class/backlight`; the
kernel reports each change. A MiSTer has none, so nothing is opened there.
Without the kernel's reports the box never shows.

## Watched descriptors

`core::wait_fds` lets a socket or an inotify watch end the main loop's wait,
with no timer:

* `wait_fds::watch(fd, filter, on_ready)` registers a descriptor; dropping
  the returned `Watch` closes it. `watch_priority` waits for `POLLPRI`, as
  `/proc/self/mounts` needs ([game drives](mister-game-drives.md)).
* The native backends add the descriptors to their own `poll(2)`: no
  thread.
* SDL cannot wait on a descriptor. There a helper thread blocks in
  `poll(2)` and pushes a refresh event; it exists only while something is
  watched.
* A filter empties its descriptor where the poll ran and says whether it
  matters. A descriptor that does is left out of the polls until
  `wait_fds::dispatch`, at the start of the next frame, has run its owner's
  callback, so the wait never spins. A failed one is dropped and its owner
  told once.
* The kernel's uevents use one socket for the battery, the pads' batteries
  and the backlight, opened by the first that needs it and closed after the
  last.

A finished download of a picture from the web ends the wait the same way
(`HttpReqOptions::wake_ui_when_done`), so the picture replaces the busy
animation at once.

## Frame-rate box and frame limit

* SHOW FRAMERATE shows frames per second and frame time, font memory,
  texture memory, cached texture memory, known textures, `MaxVRAM` and the
  loader's queue, every 250 ms (ES: 500 ms[^es-window]). "Cached Tex RAM"
  is the baked effect variants; in Batocera it is decoded pictures.
* FPS LIMIT (OTHER SETTINGS: NO, 25 to 144) waits before the buffers are
  swapped.

## Message box

* An icon at the left of the text: information, question, warning or error,
  given by the caller or guessed from the text and buttons. Not on small
  screens. Without an icon the box keeps ES's layout.
* `B` presses the last button when none is OK or NO (ES does
  nothing[^es-msgbox]); `GuiMsgBox::set_back_button` names another, for a box
  whose last button is YES.
* A text taller than the screen makes the box fill it.

## Menu rows

UI SETTINGS: SHOW CLOCK, SHOW CLOCK IN 12-HOUR FORMAT, SHOW BATTERY STATUS
(only with a battery), SHOW NETWORK INDICATOR, SHOW OVERLAY WHEN VOLUME
CHANGES. Batocera spreads these over its SYSTEM, NETWORK and SOUND settings,
and so do the menus of a Batocera installation.
The bar's rows are in CONTROLLER SETTINGS, the brightness box's in SYSTEM
SETTINGS.

## Costs

With the defaults a still screen wakes once a minute for the clock, else
only when the network, the battery or the volume changes. On a DE10-Nano
that is two watched descriptors and nothing per frame.

| Overlay | When on |
|---|---|
| Clock | one text and one wake-up per minute |
| Controller bar | up to 16 quads and two reads of a counter per frame |
| Network and battery | one socket each, one small `/proc` or `/sys` read per change |
| Volume box | one descriptor; about six draws per frame while shown |
| Frame-rate box | a walk over the textures and two texts every 250 ms |

## Batocera bug fixed

An icon shorter than its bar was squashed: its bottom was placed without
its top offset.

[^bato-settings]: Batocera Settings.cpp
[^bato-window]: Batocera Window.cpp
[^bato-activity]: Batocera ControllerActivityComponent.cpp
[^bato-battery]: Batocera BatteryIndicatorComponent.cpp
[^bato-volume]: Batocera VolumeInfoComponent.cpp
[^bato-main]: Batocera main.cpp
[^bato-msgbox]: Batocera GuiMsgBox.cpp
[^bato-menu]: Batocera GuiMenu.cpp
[^bato43-window]: Batocera 43.1 Window.cpp (init, update, render, onThemeChanged)
[^es-window]: Window.cpp
[^es-msgbox]: GuiMsgBox.cpp
