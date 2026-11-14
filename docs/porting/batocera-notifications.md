---
type: Porting Notes
title: Batocera notifications, busy popup, UI-thread queue and splash screens
description: How MiSTerStation adds Batocera's stacked toasts, async progress cards, GuiLoading busy popup, post-to-UI-thread queue with its main-loop wake-up, and themable loading and launch splash screens, with their costs and the differences from Batocera.
tags: [batocera, window, notifications, power-saver, splash, guis]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-14T12:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp, title: "Batocera Window.cpp" }
  - { id: bato-info-popup, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiInfoPopup.cpp, title: "Batocera GuiInfoPopup.cpp" }
  - { id: bato-async, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/AsyncNotificationComponent.cpp, title: "Batocera AsyncNotificationComponent.cpp" }
  - { id: bato-loading, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiLoading.h, title: "Batocera GuiLoading.h" }
  - { id: bato-power-saver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/PowerSaver.cpp, title: "Batocera PowerSaver.cpp" }
  - { id: bato-splash, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Splash.cpp, title: "Batocera Splash.cpp" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: es-window, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp, title: "Window.cpp" }
---

# Batocera notifications, busy popup, UI-thread queue and splash screens

Features A5, A6, A7, A8, A16 and the mechanism of P8 of the
[Batocera inventory](../research/batocera/features.md)[^features],
re-implemented from Batocera's behavior with Batocera's behavior by default
and RetroPie themes rendering as in ES[^decisions].

## Module mapping

| Batocera | Rust |
|---|---|
| `Window::postToUiThread`, `unregisterPostedFunctions`, `processPostedFunctions` | `window::UiThread::{post, post_for}`, `window::unregister_posted_functions` (`src/core/window.rs`) |
| `Window::displayNotificationMessage`, `processNotificationMessages`, `updateNotificationPopups`, `layoutNotificationPopups`, `stopNotificationPopups` | `UiThread::display_notification_message`, `window::display_notification_message`, `window::stop_notification_popups` (`src/core/window_impl.rs`) |
| `GuiInfoPopup` (Batocera's) | `GuiInfoPopup::new_notification` (`src/app/guis/gui_info_popup.rs`) |
| `Window::createAsyncNotificationComponent`, `renderAsyncNotifications`, `updateAsyncNotifications` | `UiThread::create_async_notification`, `window::create_async_notification_component` |
| `AsyncNotificationComponent` | `core::components::async_notification_component` (`AsyncNotificationComponent`, `AsyncNotificationHandle`) |
| `GuiLoading<T>`, `IGuiLoadingHandler` | `app::guis::gui_loading::{GuiLoading, GuiLoadingHandler, run_in_background}` |
| `PowerSaver::pushRefreshEvent`, `resetRefreshEvent`, counted `pause` / `resume` | `power_saver::{push_refresh_event, take_refresh_event, hold, release}`, plus `wake_in`, `enable_refresh_events`, `refresh_fd`, `set_refresh_hook`, `refresh_pending` |
| `Splash`, `Window::renderSplashScreen`, `setCustomSplashScreen`, `closeSplashScreen`, `getCustomSplashScreenImage` | `core::splash::Splash`, `window::render_loading_screen`, `window::set_custom_splash_screen`, `window::render_splash_screen`, `window::close_splash_screen`, `splash::custom_splash_screen_image` |
| `GuiMenu` `onFinalize` (`reboot` / `exitreboot`) | `window::reboot_required(exit_reboot)` |

## Posting to the UI thread (A8)

Batocera's worker threads hold a `Window*`; here they hold a
`window::UiThread`, taken on the UI thread with `window::ui_thread()` and
cloned into the threads (`Send + Sync`). Its queue (functions, toast
messages, new progress cards) is behind one mutex, like Batocera's
`mNotificationMessagesLock`, plus an atomic "pending" flag.

* Posting pushes under the lock, sets the flag and calls
  `power_saver::push_refresh_event`, which ends the main loop's wait for
  events. As in Batocera, nothing is pushed while the power saver is off
  or held (the loop is not waiting then); pushes are coalesced until the
  UI thread takes them.
* The wake goes through an `eventfd` (Linux), created by the first
  `ui_thread()` on the UI thread, which the fbdev/evdev backend polls with
  its devices, and through a hook a backend that cannot poll a descriptor
  registers (SDL: `SDL_PushEvent`, thread-safe). Either ends the wait with
  `Event::Other`, which the main loop treats like any SDL event. No
  polling, no timer.
* `window::update` first reads the flag (one atomic load); only when set
  does it take the lock, drain the descriptor and run the functions in
  order, then accept the toasts and cards.
* Port bug fixed: the frame took the refresh event's flag, then drained
  the descriptor. A push landing between the two set the flag again and
  signalled the descriptor, and the drain took that wake-up: the event
  stayed pending without a wake-up, every later push was coalesced into
  it, and the main loop slept through the posted work until an input or
  its timeout. The descriptor is now signalled again after the drain when
  the flag is set (one atomic load more per taken event). Functions posted for a
  component (`post_for`) are dropped by `unregister_posted_functions`.
* Posted functions must be `Send`: Batocera's closures capturing
  `FileData*` become closures carrying a path or an id, resolved on the UI
  thread.

## Stacked toasts (A5)

* `display_notification_message(message, duration)` works from any thread;
  a duration of 0 or less is the `audio.display_titles_time` setting in
  seconds (10 s when not within 3 to 120). One toast is created per update, as in Batocera, but in the
  order they were posted (Batocera pops the newest first).
* Toasts stack at the top center from 2 % of the screen height, spaced by
  that margin; a toast fading out slides the ones below it up with a cubic
  ease (`layoutNotificationPopups`)[^bato-window].
* A toast has the layout of ES's popup (mini font, 90 % / 20 % caps,
  padding, `:/frame.png`), the text color of Batocera's default menu theme
  (0x777777FF; ES's popup uses 0x444444FF), and fades in and out in 250 ms
  with `easeOutCubic`, its scale following its opacity[^bato-info-popup].
* Toasts and cards are drawn after the GUIs and before the screensaver,
  not while it runs.
* Icons are private-use glyphs of the icon font inside the message
  (U+F011 power for "REBOOT REQUIRED"); they render once the icon font of
  T4 is in the font fallback chain.
* ES's single popup: every ES caller of `setInfoPopup` shows a toast, so
  the window has no popup slot (`setInfoPopup`, `stopInfoPopup` and
  `Window::InfoPopup` are not ported); `GuiInfoPopup::new` (ES's popup)
  is only built by the tests.

## Progress cards (A6)

* `create_async_notification(action_line)` returns an
  `AsyncNotificationHandle` (`update_title`, `update_text(text, action)`,
  `update_percent`, `close`), usable from any thread; the card itself is
  created by the UI thread at its next update (fonts and textures).
* Layout as Batocera: width of "TEXT FOR SIZE CALCULATION TEST" in the
  small font plus 1 % padding, two or three lines, top right at 99 % / 2 %,
  opacity 200, slide in from the right and fade in over 500 ms, slide up
  and fade out over 500 ms when closed, a bar of a tenth of a line under
  the last line in the text color[^bato-async].
* Lean differences: a handle update that changes nothing does not wake the
  UI; texts are applied in `update` only when changed (Batocera locks the
  card's mutex and compares its texts every frame); dropping every clone
  of the handle closes the card (Batocera leaves a forgotten card on
  screen); the frame carries the opacity in its colors (ES's
  `NinePatchComponent` ignores opacity).

## Power saver use

Batocera pauses the power saver from the first toast or card to the last.
Here `window` holds it (`power_saver::hold`, Batocera's counted pause)
only while a toast or a card animates (fade or slide). When every toast is
static, the hold is released and `power_saver::wake_in` makes the next
wait end when the first one starts fading out, so a 10 s toast costs about
30 frames instead of 600 when the power saver is enabled. A card redraws
when its task updates it (one wake per change). ES's uncounted
`pause` / `resume` keep their behavior; `get_state` is also false while
something holds the power saver[^bato-power-saver].

## Busy popup (A7)

`GuiLoading::new(title, func, callback)` covers the screen with the busy
animation and `title`, fading it in over 250 ms, ignores input, runs
`func(&handler)` in the background (`handler.set_text` updates the text
from the background thread), then removes itself and runs
`callback(result)` on the UI thread right after the update that saw the
result[^bato-loading].

* Shared worker: `run_in_background(job)` queues jobs for one thread
  (`es-worker`), started when a job is queued and ended when the queue is
  empty; Batocera starts a thread per popup.
* A panicking call is logged, closes the popup and skips the callback
  (Batocera would crash).
* The label is the `BusyComponent`'s own text component, found in its
  children (RetroPie's `BusyComponent` has no `setText`).
* Batocera's `setTag("GuiLoading")` is not ported (RetroPie components
  have no tags).

## Splash screens (A16)

* `window::render_loading_screen(text, percent, opacity)` keeps ES's
  signature and callers. At the first call of a loading sequence it
  decides once: Batocera's splash on a Batocera installation (Batocera
  always shows it, with MiSTerStation's picture here), when the selected
  theme set has a `splash.xml` or when the `AlternateSplashScreen`
  setting (`--splash-image`) names an existing picture; otherwise ES's
  loading screen, pixel for pixel. Port bug fixed: the cabinet's reloads
  (UPDATE GAMELISTS, `/reloadgames`) showed ES's loading screen and its
  "Favorites" step.
* The steps of the systems' loading (`SystemData::load_config`) are
  Batocera's on a Batocera installation: the name of the system being
  loaded at `index / (systemCount + 2)` (ES: `+ 1`), redrawn every 50 ms
  while the threads load (ES: 10 ms), then `Collections` (translated) at
  `systemCount / (systemCount + 1)` where ES shows `Favorites` at 100 %
  (integer division); a reload starts with `Loading...` translated
  (Batocera's `_("Loading...")`). The choice and the splash are dropped at the main loop's next
  frame (`window::render`), Batocera's `closeSplashScreen` after loading.
* Without a theme file, Batocera's built-in layout: picture covering the
  screen, white medium text centered at 78 %, bar at the bottom (half the
  width, 3.6 % high) with a red gradient (0xDF1010 to 0x4F0000) on a grey
  one[^bato-splash].
* With a `splash.xml` (`<view name="splash">`): `background` image
  (path, then every other property), `label` text, `splash`
  `backgroundColor`, `progressbar` / `progressbar:active` images (pos,
  size, color, colorEnd, path), and extras drawn below the picture
  (z-index under 5), between picture and bar (5 to 10) or on top (10 and
  more). The Batocera theme dialect accepts the `splash` view and the
  `splash` element type.
* Launch splash: `set_custom_splash_screen(image, text)` (the game's
  picture or the default one, the game's name at 83.5 %, the picture boxed
  in 71 % x 55 % around 50 % / 42 %, `gamesplash.xml` theming),
  `render_splash_screen(opacity, swap)` during the launch fade,
  `close_splash_screen()` after it. Nothing is shown with `HideWindow`.
* The default picture is the loading screen's `:/splash.svg`,
  MiSTerStation's logo (Batocera's `:/logo.png`, Batocera's logo, is not
  bundled).
* Not rendered (RetroPie's components lack them): the text glow, rounded
  corners, linear smoothing, `{game:...}` bindings; Batocera's
  `SDL_GL_SetSwapInterval(0)` during the splash.

## Reboot required (P8)

`window::reboot_required(exit_reboot)`: with `ExitOnRebootRequired`
(`--exit-on-reboot-required`) and a change flagged `exitreboot`, quits
ES (`platform::quit_es(Quit)`); otherwise shows the toast
"\u{F011}  REBOOT REQUIRED TO APPLY THE NEW CONFIGURATION"[^bato-menu].
The menus call it when they close.

## Cost

| Feature | Unused | In use |
|---|---|---|
| UI-thread queue | nothing allocated; one atomic load per update | one `Arc` + mutex per UI thread, one `eventfd`; one write per burst of posts, one read when taken |
| Toasts | an empty-list check per update and render | one text cache, one nine-patch per toast; frames only during fades (250 ms each) and slides |
| Cards | an empty-list check per update and render | three text caches and a nine-patch per card; one atomic load per card and frame; a redraw per change |
| Busy popup | no thread | one worker thread while jobs are queued (2 MiB virtual stack, a few KiB resident), the busy animation |
| Loading screen | ES's | RetroPie: one theme set lookup and one `stat` per loading sequence, then ES's drawing; themed: the theme file parsed once per sequence and its picture texture until the first frame |
| Launch splash | nothing | the game picture's texture until closed |
| Window state | about 100 bytes (empty lists, a boxed splash slot) | |

## Verification

Unit tests cover the power saver's counted holds, wake deadlines and
coalesced refresh events (descriptor readable once, hook called once,
nothing pushed while off or held); posted functions running on the UI
thread in order and being unregistered; toasts created one per update,
stacked, sliding up on fade-out, holding the power saver only while
animating and asking for a wake at the fade-out; toast alpha, scale and
fade-out values; cards' layout, update coalescing, slide in / out, bar
geometry, closing on handle drop, and not being drawn over the
screensaver; `GuiLoading` running on the worker, updating its text,
calling back on the UI thread, surviving a panic, fading in, and the
worker stopping when idle; the splash choice (RetroPie theme, theme
`splash.xml`, alternate picture), the built-in and launch layouts, ES's
loading screen unchanged and closed by the main loop; the reboot-required
toast and quit.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bato-window]: Batocera Window.cpp
[^bato-info-popup]: Batocera GuiInfoPopup.cpp
[^bato-async]: Batocera AsyncNotificationComponent.cpp
[^bato-loading]: Batocera GuiLoading.h
[^bato-power-saver]: Batocera PowerSaver.cpp
[^bato-splash]: Batocera Splash.cpp
[^bato-menu]: Batocera GuiMenu.cpp
