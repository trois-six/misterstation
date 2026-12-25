---
type: Porting Notes
title: Batocera event scripts
description: "How user scripts run on ES's and Batocera's events: their folders, order, arguments and logs, which events wait for them, and their cost."
tags: [batocera, scripting, events, inotify]
status: draft
sources:
  - { id: bato-scripting, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Scripting.cpp, title: "Batocera Scripting.cpp" }
  - { id: bato-platform, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/Platform.cpp, title: "Batocera Platform.cpp (ProcessStartInfo)" }
  - { id: bato-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: bato-system-view, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp" }
  - { id: bato-screensaver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemScreenSaver.cpp, title: "Batocera SystemScreenSaver.cpp" }
  - { id: bato-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: es-scripting, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Scripting.cpp, title: "Scripting.cpp" }
---

# Batocera event scripts

Users can put scripts in folders named after an event; MiSTerStation runs them when
the event happens. It fires ES's events and Batocera's, so the scripts of both work.
The code is `src/core/scripting.rs`, on top of ES's `Scripting` ([core utilities
notes](core-utils.md)).

| Batocera | Rust (`core::scripting`) |
|---|---|
| `Scripting::fireEvent` | `fire_event(name, &[...])` |
| `executeScript` | a `/bin/sh -c exec ...` child in the background, or `platform::run_system_command` when waited for |
| `FileData::setSelectedGame`'s event | `fire_game_selected(system, path, name)` |
| `fireEvent("system-selected", name)` | `fire_system_selected(name)` |
| the script queue thread, `-wait` / `-nowait` names | not there: Windows only in Batocera |

## Script folders and order

For an event, in this order[^bato-scripting][^es-scripting]:

1. the executable files of the folder `<event>/` in `<exe dir>/scripts`,
   `~/.emulationstation/scripts`, then `/var/run/emulationstation/scripts`, sorted by
   name in each; they get the event's arguments;
2. Batocera's single scripts: the files directly in those folders whose extension is
   `.sh`, `.py`, `.exe`, `.cmd`, `.bat` or `.ps1`. Every event runs them, with its name
   as the first argument.

* ES bug fixed: with the binary in `~/.emulationstation`, that folder was used twice
  and its scripts ran twice.
* A file without the executable bit is skipped and reported once in the log.

## Background execution and logs

ES waits for every script and stops at the first failure[^es-scripting]. Batocera
starts them in the background, except for `quit`[^bato-platform]. Here:

* **In the background**: every event but the six below. The scripts are never waited
  for.
* **Waited for**: `sleep` (its status keeps or stops ES's screensaver), `game-start`
  and `game-end` (scripts prepare the system before the game and restore it after),
  `quit`, `reboot` and `shutdown` (the program or the system ends right after, which
  would kill a background script). The first script that fails ends the event, as in
  ES. A script that never returns on one of these events holds the launch or the exit:
  it must put its work in the background (`&`).
* **Logs**: `es_script_stdout.log` and `es_script_stderr.log` in the log folder hold
  the output of the last event that ran scripts. Batocera bug fixed: each script
  emptied them, so scripts of one event erased each other's output.
* **Arguments** reach the scripts verbatim: they are quoted for the shell, where
  Batocera deletes their `"`. ES quirk kept: an empty argument hides the ones after it.

## Events

ES's events keep their names, arguments and moments. Batocera adds:

| Event | Arguments | When |
|---|---|---|
| `start` | | at startup, before the systems load[^bato-main] |
| `game-selected` | system (the game's own, not the collection), path, name | the cursor stops on a game, its list is shown, the screensaver shows a game or ends on a game list, `POST /launch`[^bato-filedata][^bato-screensaver] |
| `system-selected` | system | the carousel stops on a system, the system view is entered, the screensaver ends there[^bato-system-view] |
| `screensaver-start` | `ScreenSaverBehavior` | ES's event, with the behavior added |
| `update-gamelists` | | before UPDATE GAMELISTS reloads the lists |
| `theme-changed` | new, old theme | ES's event |

* ES's `game-select`, `system-select` and `screensaver-game-select` run in the
  background too; ES waits for them at every input event of a game list.
* A `-selected` event identical to the last event that ran scripts runs nothing, as in
  Batocera's Windows build: coming back from a game does not announce it again.
* A view announces its game only while it is shown.

## Listing and change watch

ES and Batocera list the folders at every event. Here they are listed once and kept,
and one inotify descriptor watches them, or their nearest existing parent when they
are missing. It is read at each event, without a thread or a timer; a change rebuilds
the list. Where inotify is not available, the folders are listed at every event, as in
ES.

## Cost

| Situation | Cost |
|---|---|
| No script for an event (the usual case) | one `read` of the descriptor and one lookup, no allocation |
| A background script | one process, 5 to 15 ms of CPU on the DE10-Nano beside the UI; Batocera starts four |
| A script waited for | as in ES |

[^bato-scripting]: Batocera Scripting.cpp
[^es-scripting]: Scripting.cpp
[^bato-platform]: Batocera Platform.cpp (ProcessStartInfo)
[^bato-main]: Batocera main.cpp
[^bato-filedata]: Batocera FileData.cpp
[^bato-screensaver]: Batocera SystemScreenSaver.cpp
[^bato-system-view]: Batocera SystemView.cpp
