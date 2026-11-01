---
type: Porting Notes
title: "Batocera system view and view controller (N5-N9, F7, C12, D19, E3, I5, M6, M7, M16, V2, V3)"
description: "How Batocera's system view navigation, quick search, transitions, startup system, lazy gamelist views, view choice, launch effects, UPDATE GAMELISTS reload, F5 reload, unconfigured pad and right-stick volume are re-implemented in the system view, the view controller and the UI mode controller, with their costs on the DE10-Nano and the differences from ES and Batocera."
tags: [porting, batocera, views, system-view, view-controller, transitions, navigation]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T21:30:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: b-vc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: "Batocera ViewController.cpp" }
  - { id: b-sv, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp" }
  - { id: b-ui, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/UIModeController.cpp, title: "Batocera UIModeController.cpp" }
  - { id: b-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp, title: "Batocera Settings.cpp" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: b-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGamelistOptions.cpp, title: "Batocera GuiGamelistOptions.cpp" }
  - { id: es-vc, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/ViewController.cpp, title: "RetroPie ViewController.cpp" }
  - { id: es-sv, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/SystemView.cpp, title: "RetroPie SystemView.cpp" }
  - { id: es-ui, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/UIModeController.cpp, title: "RetroPie UIModeController.cpp" }
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue and splash screens" }
  - { id: launch, resource: /porting/batocera-launch.md, title: "Batocera file data and launch" }
---

# Batocera system view and view controller

Wave 2b of the Batocera inventory[^features]: the system view's
navigation and quick search, the view controller's transitions, start,
gamelist views, launch and reloads. Re-implemented from Batocera's
behavior[^b-vc][^b-sv], Batocera's behavior by default with no switch to
ES's[^decisions], on top of the ES port[^es-vc][^es-sv]. A RetroPie theme
keeps ES's rendering of the system view and of each transition style.

## Files

| File | Content |
|---|---|
| `src/app/views/view_controller.rs` | transitions, start, lazy views, view choice, launch, reloads, F5, unconfigured pad, right stick |
| `src/app/views/system_view.rs` | system view transitions, N5 navigation and side bar, F7 quick search, media preload |
| `src/app/views/ui_mode_controller.rs` | ES bug fixed in `is_ui_mode_full`, per-frame check without a copy |
| `src/core/settings.rs` | `TransitionStyle` and `StartupSystem` defaults |

## What Batocera does by default

| Setting | ES | Batocera (MiSTerStation) |
|---|---|---|
| `TransitionStyle` | `fade` | `auto` |
| `GameTransitionStyle` | (none) | `auto` |
| `StartupSystem` | `""` | `lastsystem` |
| `StartupOnGameList` | (none) | `false` |
| `PreloadUI` | (none: ES always preloads) | `false` |
| `RightStickVolume` | (none) | `true` |
| `DefaultGridSize`, `<system>.defaultView`, `<system>.gridSize` | (none) | `""` |

The two ES keys whose default changes are in
`settings::BATOCERA_DEFAULTED_KEYS`: the reference test compares the rest
of the settings logic with ES's defaults and records these as documented
deviations (`tests/es_reference_settings.rs`).

## Transitions (M6, M7)

* View transitions (`view_transition_style`)[^b-vc]: `TransitionStyle`;
  `auto` or empty is the theme's `<theme defaultTransition>` when set
  (Batocera dialect only), else `slide`; `fade & slide` is `slide`; the
  `instant` power saver forces `instant`. Each style then plays ES's
  animation unchanged.
* System view (`system_view_transition_style`)[^b-sv]: `auto` is the
  theme's system view transition (`<view name="system"
  extraTransition>`, else the carousel's `<defaultTransition>`) when it is
  `instant`, `fade`, `slide` or `fade & slide`, else `slide`. ES's system
  view has no `fade & slide`: it plays ES's fade. The `instant` power
  saver stops the carousel from moving (Batocera).
* Game launch (`game_transition_style`): `GameTransitionStyle`, `auto`
  following `TransitionStyle`, whose `auto` is `fast slide`. Durations
  (out, back): `fade` 800/800, `fast fade` 400/800, `slide` 1500/600,
  `fast slide` 750/600, `instant` 10/10, with ES's fade and zoom
  animations.
* With a RetroPie theme and `auto`, everything slides: that is Batocera's
  default behavior, rendered by ES's slide.

## Launch (E3, E13 wiring)

* E3: before the effect, `FileData::is_extension_compatible()` (one string
  compare per launch); a file the emulator or core cannot read asks
  "WARNING: THE EMULATOR/CORE CURRENTLY SET DOES NOT SUPPORT THIS GAME'S
  FILE FORMAT. DO YOU WANT TO LAUNCH IT ANYWAY?" (YES launches without the
  check).
* The launch splash: `game.show_launch_splash()` before the effect; while
  the input is locked for the launch, the fade draws
  `window::render_splash_screen(fade, false)` instead of black (black with
  `HideWindow`); `window::close_splash_screen()` at the end of the return
  effect[^notifications][^launch].
* `window::stop_notification_popups()` next to ES's `stop_info_popup()`.

## Start and last system (C12)

* `go_to_start`: `StartupSystem` `lastsystem` reads `LastSystem`; a found
  system (not shown inside a group) opens in the system view, or its
  gamelist with `StartupOnGameList`; else the first visible system, the
  same way. ES opened the requested system's gamelist and the first
  system's view.
* `save_state()` (Batocera's `ViewController::saveState`): with
  `lastsystem`, the system shown (the system view's cursor, or the
  gamelist's system) goes to `LastSystem`, and the settings are saved
  only when it changed. Batocera calls it at exit; MiSTerStation also
  calls it at each launch, since a MiSTer is usually switched off while a
  core runs.
* A missing explicit `StartupSystem` is still cleared (ES); `lastsystem`
  is kept.

## Lazy gamelist views (M16)

* `preload()` makes every view only with `PreloadUI` (skipping the systems
  the system view does not show); otherwise it only resets every system's
  filters (the kid / kiosk filters the system view's visibility depends
  on, which ES set while preloading). A view is made when first shown.
* `reload_all` reloads every system's theme and filters (what ES did for
  its preloaded views) but makes again only the gamelist shown (with its
  cursor and first visible row); with `PreloadUI`, every view made before.
* ES's slide rollover placed the view after the last one using the number
  of views (one per system once preloaded): it now uses the number of
  systems, the same value.
* `render`: without a transition only the current view is drawn
  (Batocera); the others are off screen (at most touching its edges), so
  the pixels are ES's. During a transition ES's clipping loop runs.
* `find_game_list_view(system)`: the view if made (Batocera's
  `getGameListView(system, false)`), for callers that only notify a view.

## View choice (V2, V3)

`choose_game_list_view(system)`[^b-vc][^b-options]:

1. `GamelistViewStyle`; with a Batocera theme, a view the theme lacks is
   `automatic` (a RetroPie theme gets the view asked for, as in ES).
2. The system's own style (`<system>.defaultView`) wins when the theme has
   that view; its grid size is `<system>.gridSize`, else `DefaultGridSize`
   unless the system style differs from the global one.
3. `automatic` is the theme's `defaultView` when it has that view.
4. A custom view is made from its base view (`custom_view` names it).
5. `detailed` with another `defaultView` falls back to the media
   heuristic; `grid` / `video` need the view in a Batocera theme.
6. ES's heuristic otherwise: video view when a game has a video and the
   theme a video view, detailed when a game has a thumbnail, else basic
   (stopping at the first thumbnail when the theme has no video view).

`system_view_mode`, `system_grid_size_override` and
`set_system_view_mode` read and write the per-system settings (the
gamelist options menu stores them; `automatic` and a zero size are stored
empty). With a RetroPie theme the choice equals ES's unless a per-system
style is set.

## System view navigation (N5) and quick search (F7)

* L2 / R2 (`lefttrigger` / `righttrigger`): one system back / on.
* With `QuickSystemSelect` (ES's default: on), down / up on a horizontal
  carousel (right / left on a vertical one), and L1 / R1 (`leftshoulder` /
  `rightshoulder`, ES's `pagedown` / `pageup`): the first system of the
  next / previous manufacturer when `SortSystems` is `manufacturer`, of
  the next / previous hardware type for `hardware` / `hardware-year`
  (only when `es_systems.cfg` has system metadata), else ten systems.
* B: with system metadata and `SortSystems` `alpha`, `manufacturer` /
  `subgroup`, `hardware` / `hardware-year` or `releaseDate`, a side bar
  (a `GuiSettings` without buttons on the left, a third to a half of the
  screen wide, full height) lists the groups (GO TO LETTER /
  MANUFACTURER / HARDWARE / DECADE), each with its systems as description,
  the current one selected; choosing one moves to its first system and
  closes the bar. Without metadata B does nothing (ES).
* Y: a quick search (`GuiTextEditPopup`: the on-screen keyboard with
  `UseOSK`) filtering the "all games" collection by the text, then opening
  its gamelist; when that collection is off, a random system. A long press
  (500 ms) picks a random system; the press wakes the main loop once after
  the hold time (`power_saver::wake_in`), nothing runs while Y is up.
* ES's X (random system), A, Ctrl-R and Select (screensaver) are kept;
  Batocera's Select quick access menu is not taken (ES's screensaver
  control stays, inventory section 28).
* The help bar keeps ES's prompts (the new buttons are not listed) so the
  system view renders as in ES.

## Controller input (N7, N9, I5)

* I5: a button or hat of a device without configuration (or any key of an
  unconfigured keyboard) opens the input configuration
  (`GuiDetectDevice`, not first run).
* N7: F5 unloads and reloads the resources, then reloads the themes and
  views (`reload_all(true)`), after the current event.
* N9: with `RightStickVolume`, right stick up / down (`rightanalogup` /
  `rightanalogdown`) changes the system volume by 5 % (clamped, stored as
  `audio.volume`); the stick no longer moves the cursor. On a MiSTer the
  volume is Main_MiSTer's master volume. L3 / R3 (next song) waits for the
  music service (wave 3).
* ES's passkey listening is kept in the controller (Batocera only listens
  in its unlock popup): with ES's `DisableKidStartMenu` the Kid mode has
  no menu to unlock from.

## Reloads (D19, F5, boot)

* `reload_all_games(update_gamelists)` (UPDATE GAMELISTS): after the
  current event, `file_system_util::reset_exists_cache()` and the listing
  cache, then (with `update_gamelists`) `gamelist::UpdateGamelists::begin()`
  held over the whole reload; every GUI closed, the controller, the
  collection manager and the systems rebuilt (`SystemData::load_config`),
  then the same system and view (system view or gamelist) shown without a
  transition.
* `reload_all` installs the theme environment again
  (`es_main::install_theme_environment()`: screen, language and settings
  may have changed) and parses the theme files once for all systems
  (`theme_data::FileCacheScope`).
* `on_boot_report(report)` (feature `mister-system`): when the MiSTer boot
  tasks mounted network shares (`BootReport::shares_mounted()`), the game
  lists are reloaded the same way (without the gamelist update).

## Navigation into groups and the collections bundle (N8)

`go_to_system_view` selects a system shown inside its group through the
group system, and a collection that is not in the system list through the
custom collections bundle. Reopening a collection folder inside the bundle
from `go_to_game_list` needs a "move to folder" on the gamelist views
(see Integration).

## Batocera bugs fixed

* `_moveCursorInRange`: a backward jump of ten could leave the range on
  lists shorter than ten (only forward jumps were guarded); jumps of the
  list's size or more do nothing either way.

## ES bugs fixed

* `isUIModeFull` was also true with `ForceKid` (Batocera's fix).
* `reloadAll` in the system view returned to the system the view was
  opened on, not the one under the cursor, and moved the camera to the
  first system's place (a spurious transition); it now keeps the system
  under the cursor and its place (Batocera's `getSelectedSystem`).

## Differences from ES

* Defaults above; lazy views; start in the system view; launch splash;
  the right stick changes the volume; F5 reloads; an unconfigured pad
  opens the configuration; B, Y, L1/R1, L2/R2 and up/down act in the
  system view.
* `monitor_ui_mode` compares the setting in place instead of copying it
  every frame.

## Cost on the DE10-Nano (estimates)

| Feature | When used | When unused |
|---|---|---|
| Lazy views | startup: no gamelist view built (ES: one per system, about 50-150 ms and 0.2-1 MB per system with media); a view is built on first entry | n/a |
| `reload_all` | one view made again instead of all | n/a |
| Render of the current view only | saves the system view's and neighbors' draw calls per frame | n/a |
| Transition resolution | three settings reads per transition | nothing per frame |
| N5 fast moves / side bar | one metadata lookup per system per press (a few µs); the side bar is a menu of tens of rows | one bool test per input |
| F7 quick search | the "all games" gamelist rebuilt with the filter (like opening it) | a `MultiStateInput` (two fields); one `wake_in` per Y press |
| E3 | one string compare per launch | n/a |
| C12 `save_state` | one settings save per launch when the system changed | one settings read |
| N9 volume | one mixer write (or one `MiSTer_cmd` line) per stick push | two input tests per input |
| I5 | one GUI | one bool test per input |
| D19 / boot reload | a full system load (as startup) | nothing |
| Media listings (V14) | one background `readdir` per media folder of a newly focused system | nothing |

## Integration (other modules)

Done in the [integration pass](/porting/batocera-integration.md): `save_state` at exit, `on_boot_report`,
UPDATE GAMELISTS and START ON SYSTEM in the main menu, the per-system
view style, `custom_view` (`set_theme_name`), the collection manager
notifying only the views made, SELECT's QUICK ACCESS. Left:
`grid_size` needs `ImageGridComponent::set_grid_size_override`
(core); the `gamecarousel` view. The list below is kept as written.

* `es_main` (exit): call `view_controller::save_state()` before the
  systems are deleted (Batocera saves `LastSystem` at exit).
* `es_main` (MiSTer boot job): when the boot tasks' `BootReport` arrives,
  call `view_controller::on_boot_report(&report)`.
* Main menu (UPDATE GAMELISTS): `view_controller::reload_all_games(true)`;
  START ON SYSTEM gains `lastsystem` ("LAST SYSTEM") and START ON
  GAMELIST (`StartupOnGameList`); TRANSITION STYLE gains `auto` and
  `fade & slide`; GAME LAUNCH TRANSITION (`GameTransitionStyle`: `auto`,
  `fade`, `fast fade`, `slide`, `fast slide`, `instant`); PRELOAD UI
  ELEMENTS ON BOOT (`PreloadUI`).
* Gamelist options (V2): `set_system_view_mode(system, style, grid)`,
  then save the settings and `reload_game_list_view_for(system, false)`.
* Gamelist views: `choose_game_list_view(...).custom_view` (theme view
  name) and `.grid_size` need a way to reach the views
  (`set_theme_name`, a grid size override); N8's bundle needs a
  `move_to_folder` on the view.
* Collection manager: notify views only if made
  (`find_game_list_view`), not create them.
* Game carousel view (V1): the `gamecarousel` choice falls back to the
  media heuristic until the view type exists.

## Tests

`view_controller.rs` and `system_view.rs` tests: transition resolution
(view, system view, launch), fast launch effects and the splash, E3
warning, last system start and save, group / collection redirects, grid
sizes and per-system styles, the view choice with Batocera and RetroPie
themes, unconfigured pads, the right stick, F5, lazy views and
`reload_all`, the slide rollover with lazy views, UPDATE GAMELISTS, L2/R2,
fast moves with and without metadata, the side bar, Y quick search and
random; `ui_mode_controller.rs`: `ForceKid` is not full.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^b-vc]: Batocera ViewController.cpp
[^b-sv]: Batocera SystemView.cpp
[^b-options]: Batocera GuiGamelistOptions.cpp
[^es-vc]: RetroPie ViewController.cpp
[^es-sv]: RetroPie SystemView.cpp
[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^launch]: Batocera file data and launch
