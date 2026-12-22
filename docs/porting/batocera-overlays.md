---
type: Porting Notes
title: Batocera window overlays, frame-rate box, frame limit and message box icons
description: How MiSTerStation adds Batocera's on-screen clock, controller activity bar, network and battery indicator, volume box, frame-rate details, FPS limit and message box icons, event-driven and free when unused, with their costs on the DE10-Nano and the differences from Batocera.
tags: [batocera, window, overlays, clock, battery, network, volume, framerate, msgbox]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T17:07:25Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp, title: "Batocera Window.cpp" }
  - { id: bato43-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/Window.cpp, title: "Batocera 43.1 Window.cpp (init, update, render, onThemeChanged)" }
  - { id: bato43-mk, resource: https://github.com/batocera-linux/batocera.linux/blob/batocera-43.1/package/batocera/emulationstation/batocera-emulationstation/batocera-emulationstation.mk, title: "batocera-emulationstation.mk of Batocera 43.1 (ES 2c29a330e)" }
  - { id: bato-activity, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ControllerActivityComponent.cpp, title: "Batocera ControllerActivityComponent.cpp" }
  - { id: bato-battery, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/BatteryIndicatorComponent.cpp, title: "Batocera BatteryIndicatorComponent.cpp" }
  - { id: bato-volume, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VolumeInfoComponent.cpp, title: "Batocera VolumeInfoComponent.cpp" }
  - { id: bato-msgbox, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiMsgBox.cpp, title: "Batocera GuiMsgBox.cpp" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: bato-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: bato-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp, title: "Batocera Settings.cpp" }
  - { id: es-window, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp, title: "Window.cpp" }
  - { id: es-msgbox, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiMsgBox.cpp, title: "GuiMsgBox.cpp" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera window overlays, frame-rate box, frame limit and message box icons

Items P1-P5, P7, M11 and M12 of the
[Batocera inventory](../research/batocera/features.md)[^features],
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
| `VolumeControl` change seen by `VolumeInfoComponent` | `app::volume_control::set_volume` reports the volume read back when it changed; `volume_control::watch_changes` the changes made outside |
| `BatteryIndicatorComponent`'s watcher thread (network, battery) | netlink sockets of `system_status::events`, watched through `core::wait_fds` |
| (none: Batocera polls) | `core::wait_fds`: descriptors the main loop's wait watches |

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
| `BrightnessPopup` | true | brightness box (only with a backlight; upstream 7f5010e5) |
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
  small screen with a `batocera` menu theme: RetroPie themes keep ES's
  menu sizes, see `menu_theme::full_screen_menus`).
* Lean: the text changes once a minute and the main loop is woken at the
  next minute (`power_saver::wake_in`); Batocera rebuilds it every second.
* Checked against Batocera 43.1 (ES 2c29a330e[^bato43-mk], no clock
  patch): its clock code[^bato43-window] is the one above. The Raspberry
  Pi 4 build of the cabinet (`/usr/bin/emulationstation`, disassembled)
  has `DrawClock` true in its initialized data, the same `update`
  (`time`, `localtime`, `tm_year > 100`, 1 s), `render` (`DrawClock`,
  `mClock`, the menu rule) and `onThemeChanged` (0.94, 0.9965, 0.05, the
  `system` `helpsystem` fallback); the cabinet's `es_settings.cfg` and
  `batocera.conf` do not set it, and no NeoGeo file has a `screen` view.
  A build of that commit run with the NeoGeo theme and the cabinet's
  `es_settings.cfg` draws the clock in `00000088` at the bottom right of
  the system and game list views, as here: the port keeps it.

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
* Lean: the players are looked up when they change: each frame compares
  `input_manager::players_generation` (changed whenever the players'
  joysticks are recomputed differently: hotplug, a new assignment) and
  `gun_manager::gun_count` with what the bar shows, two thread-local
  reads, and copies the players into an array
  (`copy_last_known_players`) only then, without allocating. An input of
  a controller the bar does not show looks them up at once when they
  changed since the last frame.
* Battery levels (`ShowControllerBattery`; none while a pad charges,
  as Batocera, see the [input notes](batocera-input.md)): read when a controller
  appears, then when the kernel reports a `power_supply` change: the
  uevent socket of the device battery (see below; one socket shared by
  both), opened only while a shown controller reports a level or
  charges (a Bluetooth pad; wired pads have none, so no socket; kept
  while a pad charges, so unplugging the charger shows its level at
  once, review W2-9), closed when none
  does or the option is turned off. As some drivers do not report each
  level change, the levels are also read on the minute tick seen by
  frames that run anyway. Without netlink, on the minute tick, which then
  wakes the loop.
* The layout and text caches are rebuilt only when something changed, a
  frame only picks colors. Batocera reads the players and rebuilds the
  level texts every frame. Turning a lit item off asks for one frame
  150 ms later (`wake_in`), no timer.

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
* Lean, event-driven: the states are read when the kernel reports a
  change, through `system_status` (one small `/proc` and `/sys` read each,
  no SD card access). Batocera's watcher thread polls both every 5 seconds
  and forks `batocera-planemode`.
  * Network (`ShowNetworkIndicator`): a `NETLINK_ROUTE` socket in the link,
    IPv4 address and IPv4 route groups, opened at the first reading.
    `/proc/net/route` is read again when a default route is added or
    removed, an address changes, or a link changes (up, down, carrier);
    the wireless extension events Wi-Fi drivers send around scans
    (`RTM_NEWLINK` carrying `IFLA_WIRELESS`) and routes with a destination
    are read and dropped without waking the loop.
  * Battery (`ShowBattery`, only when one was found at the first reading):
    a `NETLINK_KOBJECT_UEVENT` socket in the kernel's group; a uevent of a
    `power_supply` device (level, status, charger plugged in or out) reads
    the battery again. Other devices' uevents (hotplug) are dropped. As
    some drivers do not report every level change (UPower polls for the
    same reason), the level is also read on the minute tick seen by frames
    that run anyway (the clock's, an input's); the loop is not woken for
    it.
  * The sockets are watched by the main loop's wait (see
    [watched descriptors](#watched-descriptors)); the indicator is updated
    at the start of the next frame.
  * Fallback: when a socket cannot be opened (netlink unavailable, as in
    some containers) or fails, that state is read on the minute tick,
    which then wakes the loop (the previous behavior); `init` (after a
    game) tries the socket again.
  * Without a battery at the first reading, the battery is not read again
    (and no socket is opened) until the next theme change, window init or
    the option turned on (a device's battery does not appear while it
    runs); a uevent finding the battery gone stops the battery following the
    uevent socket (closed when nothing else follows it).
  * Turning an indicator off, or the battery indicator dropped, closes its
    socket.
* No plane mode on the targets: `planemodeIcon` is read, never shown.

## Volume box (P5)

* A menu-styled box at `(0.02 w, 0.04 h)`: a vertical bar (the text color
  at half opacity) filled to the volume (the small text color), a speaker
  icon (Font Awesome `volume-up`, `volume-off` when muted, 1.3 times the
  text size; upstream 7f5010e5[^upstream], the box taller by its height)
  and the percentage or `X` when muted below it. Shown 2.65 s, then fading and
  shrinking over 250 ms; the power saver is held (`hold`) only while it
  shows.
* Lean: `volume_control::set_volume` reads the volume before and after
  and, when it changed, calls `volume_info_component::notify_volume_changed`
  (an atomic store, plus a wake of the main loop for other threads). The
  window takes it at its next frame. Batocera reads the mixer every 40 ms
  on the UI thread. Changes made before the first frame after
  `Window::init` are not shown (the volume restored at startup, a change
  during a game), as Batocera's first reading.
* Changes made outside MiSTerStation (another program on ALSA, Main_MiSTer's
  volume keys on a MiSTer) are shown too, as Batocera does: while
  `VolumePopup` is on, `window_overlays::refresh` calls
  `volume_control::watch_changes(true)` (`false` when it is turned off),
  which watches the ALSA mixer's control events, or on a MiSTer
  `Volume.dat` with inotify, in the main loop's wait (`core::wait_fds`).
  The change is reported at the start of the next frame. On a MiSTer it
  shows when Main saves the file, about one second after the key press
  (see [the audio notes](core-audio.md)). Turning the option on
  creates the volume control (the mixer opened, or `Volume.dat` read).
* The box is built on the first change shown and rebuilt after a theme
  change (Batocera makes a new one there).

## Brightness box (upstream 7f5010e5)

* Batocera's `BrightnessInfoComponent`[^upstream] (with the volume box,
  its `LevelInfoComponent`; here `volume_info_component::LevelInfoComponent`
  with `LevelKind::Brightness`): a menu-styled box across the top center
  (`0.24 w` wide, `0.42 w` on a small screen, at `0.04 h`), a sun icon
  (Font Awesome `sun-o`) at the left, the percentage at the right and a
  horizontal bar between them, as thick as the volume bar; shown 2.65 s
  after the backlight changes, then fading and shrinking towards its top
  center over 250 ms. `BrightnessPopup` (default on, SHOW OVERLAY WHEN
  BRIGHTNESS CHANGES after the BRIGHTNESS rows of SYSTEM SETTINGS, when
  there is a backlight).
* The backlight is the first of `/sys/class/backlight` (name order) whose
  `max_brightness` is above 0, looked up once per run
  (`system_status::first_backlight`); its level is `brightness * 100 /
  max`, rounded; 0 (a screen turned off) hides the box. The first reading
  after a window init is not shown.
* Lean: Batocera reads the backlight every 40 ms on the UI thread; here
  the kernel's uevent for the backlight device (sent for every brightness
  set through sysfs, by MiSTerStation's own BRIGHTNESS rows or by
  `batocera-brightness`, and for the firmware's hotkeys) is watched on
  the shared uevent socket (`events::uevent_filter`) in the main loop's wait,
  only while `BrightnessPopup` is on and there is a backlight: nothing
  opened, read or drawn otherwise (no backlight on a MiSTer or most
  desktops). It shares the uevent socket of the battery indicator (see
  "Watched descriptors"): on a device with a battery and a backlight, the
  idle process holds no more descriptors than without the box. One small
  sysfs read per reported backlight change. Without the
  reports (a socket that cannot be opened) the box never shows: no
  polling.

## Watched descriptors

`core::wait_fds` (not an ES file) lets an overlay's event source end the
main loop's wait for events, with no timer:

* `wait_fds::watch(fd, filter, on_ready)` registers a descriptor (owned
  by the returned `Watch`; dropping it unregisters and closes it), on the
  UI thread (thread-local registry, like the window);
  `wait_fds::watch_priority` polls it for `POLLPRI` instead of `POLLIN`
  (`/proc/self/mounts`, always readable, flags a mount change with
  `POLLPRI`: the MiSTer [game drives](mister-game-drives.md)).
* Native backends (evdev: the framebuffer, and the desktop window on
  Linux, whose 5 ms polling slices poll evdev): the evdev pump adds the
  watched descriptors to its `poll(2)` set after the refresh descriptor
  (`add_to_poll_set`) and hands the results to `take_poll_results`, which
  runs the readable descriptors' filters and makes the backend report
  `Event::Other` when one accepted something. No thread.
* SDL: `SDL_WaitEventTimeout` cannot wait on a descriptor and SDL2 has no
  way to add one, so a helper thread is the only way there. It is started
  with the first watch when a backend registered a refresh hook (SDL's
  `SDL_PushEvent`), blocks in `poll(2)` on the descriptors and an
  `eventfd`, runs the filters and wakes the loop with
  `power_saver::push_refresh_event`; it ends with the last watch.
* A filter (`fn(BorrowedFd) -> Seen`) drains its descriptor where the
  poll ran and returns `Nothing`, `Changed` or `Failed`. An accepted
  descriptor is left out of the polls until `wait_fds::dispatch` (at the
  start of each frame, from `Window::update`; the overlays' update calls
  it too) has run its owner's callback, so a readable descriptor never makes a wait
  spin; a failed one (also `POLLHUP` / `POLLNVAL`) is never polled again
  and its owner is told once.
* Cost: with nothing watched, one empty-list test per evdev poll and per
  frame; per descriptor, a `pollfd` per wait and the filter's reads when
  it is readable. Nothing is allocated per wait.
* The kernel's uevents are one socket for every overlay that follows
  them (`Overlays::uevents`): the device battery, the controllers'
  batteries and the brightness box. It is opened when the first of them
  needs it (`follow_uevents`; each then follows it as
  `StatusSource::Shared`) and closed when none does (`release_uevents`).
  Its filter (`events::uevent_filter`) reads each datagram once and notes
  its kind (`power_supply`, `backlight`; a lost one counts as both); the
  callback (`on_uevent`) reads the batteries again only for a
  `power_supply` change and the backlight only for a backlight change. A
  failed socket puts the batteries on the minute tick and leaves the
  brightness box hidden, as before; the next follower after all of them
  stopped tries again.

## Web images

A finished download of a `WebImageComponent` (theme previews,
RetroAchievements badges) ends the main loop's wait: the request is made
with `HttpReqOptions::wake_ui_when_done`, whose thread pushes a refresh
event once the result is sent, so the image replaces the busy animation
at once instead of at the next input or power-saver timeout.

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
* `B` presses the last button when none is named OK or NO (ES: nothing[^es-msgbox]);
  `GuiMsgBox::set_back_button` names another (the MiSTer game drive
  boxes, whose last button is YES).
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
| Controller bar | up to 16 quads per frame; two thread-local reads per frame (players generation, gun count), a players copy (no allocation) when they change; with a pad reporting a level: the uevent socket (shared with the device battery), per `power_supply` report one wake-up and one sysfs read per pad, the levels also read on the minute tick of running frames | nothing (no socket) |
| Network and battery | two icons and a text per frame; one netlink socket each (the battery's only with a battery), a `pollfd` each per wait; per change report: one wake-up, one `/proc/net/route` or `power_supply` read; the battery level also read once a minute while frames run; without netlink, both read once a minute (one wake-up) | nothing (no socket) |
| Volume box | one atomic store per volume change; one descriptor watched (the mixer's events, or inotify on `Volume.dat`'s folder on a MiSTer), per outside change: one wake-up, one `ELEM_READ` or a one-byte `Volume.dat` read; while shown (2.9 s): frames held, ~6 draw calls | an atomic store per change; nothing watched |
| Frame-rate box | a texture walk and two text caches every 250 ms | nothing (as ES) |
| FPS limit | a tick read per frame, one sleep | nothing |
| Message box icon | one 64 px SVG rasterized per box | n/a |

With Batocera's defaults, a static screen wakes once a minute for the
clock, and otherwise only when the network, the battery or the volume
changes; Batocera wakes every 40 ms for the volume alone and every second
for the clock. On the DE10-Nano (no battery), the defaults cost two
descriptors (the route socket, the inotify watch) and nothing per frame.

## Deviations from Batocera

| Batocera | MiSTerStation | Why |
|---|---|---|
| Volume polled every 40 ms | reported by `set_volume`, outside changes by the mixer's events or `Volume.dat`'s inotify watch | budget, event-driven |
| Clock rebuilt every second | once a minute, woken at the minute | budget |
| Watcher thread: battery and network every 5 s | read when netlink reports a change (once a minute without netlink) | budget, no thread |
| Players and texts read per frame | layout cached, players looked up when their generation changes | no per-frame allocation |
| Pad battery levels read per frame | read on `power_supply` uevents (and the minute tick of running frames) | budget, event-driven |
| Icon quad bottom at `sz.y` | at `top + sz.y` | Batocera bug fixed (an icon shorter than the bar was squashed) |
| Gun items lit per gun | all gun items lit by any gun button | the guns' buttons reach the window as mouse inputs |
| Message text padding 1.5 % w | the icon column's padding | same layout without TextComponent padding |
| SYSTEM / NETWORK / SOUND SETTINGS rows | in UI SETTINGS | those menus are not this feature's |

## Deferred

* Nothing for the overlays of this page.

## Verification

* `window_overlays`: Batocera's defaults, all off (no state, nothing
  drawn, volume changes ignored), the clock text and place and its
  full-screen-menu rule, the RetroPie help color lent to the clock, the
  volume box (not on the first frame, shown, faded, dropped with the
  setting), the frame limit wait, the indicators following their
  settings, the indicators following their change reports (fake `eventfd`
  sources: a report read at the next frame, a failed one falling back to
  the minute tick, the battery's closed when it is gone, everything
  closed with the options), the controller bar following the players'
  generation and its battery levels following the `power_supply` reports
  (opened only with a level shown, closed without one or with the
  option off), the UI SETTINGS and OTHER SETTINGS rows.
* `system_status`: the netlink messages that change the indicators
  (default routes, addresses, links but not wireless extension events,
  `power_supply` uevents), the sockets opening without events.
* `wait_fds`: a polling backend's wait ended by an accepted descriptor
  only, the descriptor left out until its callback ran, a failure told
  once, unregistering; the helper thread when the backend cannot poll
  (wake-ups through the refresh hook, polled again after the callback,
  ended with the last watch).
* `web_image_component`: the end of a download ends the main loop's wait.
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
[^bato43-window]: Batocera 43.1 Window.cpp (init, update, render, onThemeChanged)
[^bato43-mk]: batocera-emulationstation.mk of Batocera 43.1 (ES 2c29a330e)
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
[^upstream]: Batocera upstream review, December 2026
