---
type: Porting Notes
title: Batocera event scripts
description: How MiSTerStation adds Batocera's event scripts on top of ES's (Batocera's event names and arguments, single scripts, the run-time script folder, background execution with logs), with a script listing kept by inotify so that events without scripts cost one lookup, and the call sites the views and the startup code fire.
tags: [batocera, scripting, events, inotify, performance]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-02T12:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-scripting, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Scripting.cpp, title: "Batocera Scripting.cpp" }
  - { id: bato-platform, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/Platform.cpp, title: "Batocera Platform.cpp (ProcessStartInfo)" }
  - { id: bato-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: bato-system-view, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp" }
  - { id: bato-screensaver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemScreenSaver.cpp, title: "Batocera SystemScreenSaver.cpp" }
  - { id: bato-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: es-scripting, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Scripting.cpp, title: "Scripting.cpp" }
---

# Batocera event scripts

Features X1-X4 of the
[Batocera inventory](/research/batocera/features.md)[^features],
re-implemented from Batocera's behavior on top of the port of ES's
`Scripting` (`src/core/scripting.rs`, see
[the core utilities notes](/porting/core-utils.md)). Owner's decision:
Batocera's event names are fired too, so existing Batocera scripts work;
Batocera's behavior by default, with no switch[^decisions].

## Module mapping

| Batocera | Rust (`core::scripting`) |
|---|---|
| `Scripting::fireEvent(name, a1, a2, a3)` | `fire_event(name, &[a1, ...])` (ES's four arguments kept) |
| `executeScript` (Linux: `ProcessStartInfo` with `waitForExit = (event == "quit")`) | the command building of `Registry::command`, a `/bin/sh -c exec ...` child (background) or `platform::run_system_command` (waited) |
| `FileData::setSelectedGame` (its event) | `fire_game_selected(system, path, name)` |
| `fireEvent("system-selected", name)` | `fire_system_selected(name)` |
| `_supportedExtensions` | `SINGLE_SCRIPT_EXTENSIONS` |
| `exitScriptingEngine`, the script queue thread, `-wait` / `-nowait` names | not ported: Windows only in Batocera |

## Script folders and order (X4)

For an event `name`, in this order[^bato-scripting][^es-scripting]:

1. the executable files of `name/` in each script folder, folders in ES's
   order: `<exe dir>/scripts`, `~/.emulationstation/scripts`, then
   Batocera's run-time folder `/var/run/emulationstation/scripts`; each
   folder's files sorted by name; arguments: the event's;
2. Batocera's single scripts: the files directly in a script folder whose
   extension (lowercased) is one of `.exe .cmd .bat .ps1 .sh .py`, run
   with the event name as first argument, then the event's arguments.
   Every event reaches them.

* Each folder is used once. ES bug fixed: with the binary in
  `~/.emulationstation`, ES listed the same folder twice and ran its
  scripts twice (Batocera de-duplicates the folders too).
* ES's executable test (regular file with an `x` bit) applies to both
  kinds; Batocera does not test single scripts (a non-executable one fails
  in the shell). A non-executable file is reported once per listing
  (`... is not executable. Review file permissions.`), not at every event
  like ES.
* Batocera reads its ES folder from `Paths`; the port keeps ES's
  `<exe dir>` and `~/.emulationstation` (the same folders unless an
  `emulationstation.ini` moved them, which only Batocera's Windows builds
  do).

## Background execution and logs (X3)

Batocera on Linux starts every script without waiting (a double `fork`),
except for `quit`, its output going to `es_script_stdout.log` (the first
300 lines) and `es_script_stderr.log` in the log folder[^bato-platform].
ES waits for every script through `system()` and stops the event at the
first failure[^es-scripting].

The port:

* Background events (all but the six below): each script is started as
  `/bin/sh -c 'exec "<script>" "<args>"... >>"<log>/es_script_stdout.log"
  2>>"<log>/es_script_stderr.log"'` (one `posix_spawn`, the shell replaced
  by the script), never waited for. Every script runs (a failure is not
  known). The children are reaped without waiting at the following events
  (`try_wait`); in between they are zombies (a process table entry).
* Waited events: `sleep` (ES uses its status to keep or stop the
  screensaver), `game-start` and `game-end` (the game starts after the
  first and the UI returns after the second: scripts prepare and restore
  the system around the game, as on ES; the UI is down meanwhile, so
  nothing stalls), `quit`, `reboot`, `shutdown` (Batocera waits for
  `quit`; MiSTerStation exits or the system goes down right after, which
  would kill a background script). These run through `system()` as in
  ES, with the same redirections; the first failing script ends the event
  and its status is returned.
  Deviation from Batocera: it does not wait for `game-start`, `game-end`,
  `sleep`, `reboot` and `shutdown`. A Batocera script that never returns
  on those events (a foreground daemon) would hold the launch; scripts
  that put their work in the background (`&`) behave the same.
* The logs are emptied once per event that runs scripts, and the scripts
  append to them: they hold the output of the last such event.
  Batocera bug fixed: each Batocera script truncates both logs when it
  starts, so scripts of the same event, running together, erased each
  other's output. The 300-line cap of the standard output is not kept
  (it costs one more process, `head`, per script); a log only grows
  while one event's scripts write to it.
* Quoting: ES's fix is kept for both kinds (path and arguments in double
  quotes, `\ " $ `` ` `` escaped). Batocera deletes the `"` of the
  arguments and quotes only those with a space; here scripts receive
  their arguments verbatim.
* ES's empty-argument rule (an empty argument hides the following ones)
  applies to both; Batocera's three-argument limit is not applied (ES's
  events have four).

## Events (X1, X2)

ES's events keep their names, arguments and call sites. Batocera's are
fired as well:

| Event | Arguments | When (Batocera) | Port call site |
|---|---|---|---|
| `start` | | at startup, after the "Loading system config..." splash, before the systems load (`main.cpp:583`[^bato-main]) | `es_main.rs`, see below |
| `game-selected` | system (the game's own, not the collection), path, name | the game list's cursor stopped on a game (not while scrolling), the list is shown, the screensaver shows a game, the screensaver ends on a game list (`FileData.cpp:1853`[^bato-filedata], `SystemScreenSaver.cpp`[^bato-screensaver]) | game list views, screensaver, see below |
| `system-selected` | system | the carousel stopped on a system (after moving), the system view is entered, the screensaver ends on the system view (`SystemView.cpp:757`[^bato-system-view]) | `system_view.rs`, `view_controller.rs`, screensaver |
| `screensaver-start` | `ScreenSaverBehavior` | ES's event, with the behavior added (`SystemScreenSaver.cpp:104`[^bato-screensaver]) | `window_impl.rs` |
| `update-gamelists` | | before UPDATE GAMELISTS reloads the lists | already fired (`gui_menu.rs`) |
| `theme-changed` | new, old theme | ES's event (same arguments) | already fired |

ES's `game-select`, `system-select` and `screensaver-game-select` stay
(with their `input`, `requestedsystem`, `gotostart`, `randomvideo`,
`slideshow` reasons), now in the background: ES forked and waited for
them on every input event of a game list.

Consecutive identical `-selected` events run their scripts once (Batocera
does it on Windows): the cursor coming back to the same game after a game
or a screensaver run announces it only if another event ran scripts in
between. The last event that ran scripts is remembered (one `String`).

## Listing and change watch

ES stats two folders at every event (`exists`, then lists them); Batocera
lists three folders for every event, and forks for every cursor stop when
scripts exist (features.md, "too heavy"[^features]).

The port lists the folders once, at the first event (in practice
`start`), and keeps `event name -> scripts` (only events with at least
one executable script) and the single scripts:

* One inotify descriptor (non-blocking, close-on-exec) watches each
  script folder and each event folder for files added, removed, renamed
  or made (non-)executable (`IN_CREATE`, `IN_DELETE`, `IN_MOVED_*`,
  `IN_ATTRIB`, `IN_*_SELF`). A missing script folder is waited for on its
  nearest existing parent, filtered by the next path component (an
  unrelated file in `~/.emulationstation` or `/var/run` does not count).
* At each event, the descriptor is drained with one non-blocking `read`
  (`EAGAIN` when nothing changed); a relevant change, a queue overflow or
  a removed watch rebuilds the listing (a new descriptor, the old one
  closed). No thread, no timer, nothing in the main loop.
* If inotify is unavailable (or a watch cannot be added), the folders are
  listed at every event, like ES (logged once per listing).
* The listing is also rebuilt when the home or binary folder changes.

## Menu

Batocera has no menu entry for scripts; the `scripting_rows` hook of
`menu_stubs.rs` stays empty.

## Call sites to add (files of other areas)

All calls are `crate::core::scripting::*`. A tested patch of these call
sites is handed to the integrator with this wave.

* `src/app/es_main.rs`, startup: `scripting::fire_event("start", &[]);`
  right before `install_theme_environment();` (after the "Loading system
  config..." splash, before `load_system_config_file`).
* `src/core/window_impl.rs`, `start_screen_saver`: the
  `screensaver-start` event gets the behavior,
  `scripting::fire_event("screensaver-start", &[&settings::get_string("ScreenSaverBehavior")]);`.
* `src/app/views/system_view.rs`, `on_cursor_changed(state)`: after the
  "no need to animate transition" early return, `if state ==
  CursorState::Stopped { scripting::fire_system_selected(self.get_selected().get_name()); }`.
* `src/app/views/view_controller.rs`, `go_to_system_view`: after the
  state is set to `SystemSelect`,
  `scripting::fire_system_selected(system.get_name());`.
* Game list views (Batocera's `setSelectedGame`), with
  `fire_game_selected(f.get_source_file_data().get_system().get_name(), f.get_path(), &f.get_name())`
  for the selected file `f`:
  * `basic_game_list_view.rs`, `cursor_changed_hook`: when the flag was
    raised and `basic_selected_file()` is `Some` (not scrolling); and a
    new `on_show` of `BasicGameListView` (children's `on_show`, then the
    cursor's event: Batocera's `BasicGameListView::onShow`, for the basic
    view only);
  * `detailed_game_list_view.rs`, `video_game_list_view.rs`,
    `grid_game_list_view.rs`, `update_info_panel`: when the file is
    `Some` and the list or grid is not scrolling (Batocera's
    `DetailedContainer::updateControls` with a file; Batocera's file is
    null while scrolling, the port's panel file is not with some
    settings).
* `src/app/system_screen_saver.rs`: after each
  `screensaver-game-select` event, `fire_game_selected(&system_name,
  game.get_path(), &game.get_name())` (the path, where ES's slideshow
  event gives the file name); in `stop_screen_saver`, when the screensaver
  really ends (`!to_resume` and the state was not `Inactive`),
  `window::defer(announce_selection)`: a new free function announcing the
  cursor of the current game list (`fire_game_selected`) or the current
  system on the system view (`fire_system_selected`), from
  `view_controller::get().get_state()` (deferred: the views may be
  borrowed up the stack; it runs after ES's `screensaver-stop`, in
  Batocera's order).
* Batocera fires `setSelectedGame` only while the view is shown
  (`mShowing`); the port's views have no such flag, so a list rebuilt
  while hidden (reload of all game lists) announces its cursor too. Rare,
  and harmless for scripts that track the selection; a `showing` test can
  be added when the views get one.

## Cost

| Situation | Cost |
|---|---|
| No script folder (default) | first event: 3 `stat`s, 3 parent watches; then per event one `read` (`EAGAIN`) and one hash lookup, no allocation |
| Script folders, event without scripts | same (the lookup misses) |
| Event with scripts, background | 2 log truncations (`open`), one `posix_spawn` per script (the child's 5-15 ms of CPU on the DE10-Nano run beside the UI), a few `String`s |
| Event with scripts, waited | as ES: `system()` per script |
| Folder change | one rebuild at the next event (`readdir` of the folders, a few `stat`s) |
| Memory | the listing (paths), one inotify descriptor, the unreaped children |

Batocera, for comparison: three folder listings per event, then per
script a `sh` with a `head` pipeline and a `read` subshell (four
processes) after a double `fork`.

## Verification

Unit tests in `src/core/scripting.rs`: order, arguments and the
first-failure stop (waited events), verbatim quoting, background events
not waiting and writing the logs, the waited-event list, single scripts
with the event name first, the folders used once with the run-time
folder, the listing following folder changes (created, made executable,
removed), a missing folder watched on its parent, identical selections
run once, events without scripts touching nothing.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bato-scripting]: Batocera Scripting.cpp
[^bato-platform]: Batocera Platform.cpp (ProcessStartInfo)
[^bato-filedata]: Batocera FileData.cpp
[^bato-system-view]: Batocera SystemView.cpp
[^bato-screensaver]: Batocera SystemScreenSaver.cpp
[^bato-main]: Batocera main.cpp
[^es-scripting]: Scripting.cpp
