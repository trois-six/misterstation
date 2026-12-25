---
type: Porting Notes
title: "Batocera's features in the application"
description: "What connects Batocera's features in the application: startup and exit, menu entries, theme bindings in the views, collections, and the launches refused on a MiSTer."
tags: [batocera, menus, views, collections, startup, launch, theme, bindings, mister]
status: draft
sources:
  - { id: views, resource: /porting/batocera-views.md, title: "Batocera system view and view controller" }
  - { id: gamelist, resource: /porting/batocera-gamelist.md, title: "Batocera game list views" }
  - { id: menus, resource: /porting/app-guis-menu.md, title: "Main menu porting notes" }
  - { id: emulator-menus, resource: /porting/batocera-emulator-menus.md, title: "Batocera emulator and option menus" }
  - { id: rendering, resource: /porting/batocera-theme-rendering.md, title: "Rendering of Batocera theme extensions" }
  - { id: update, resource: /porting/mister-system-update.md, title: "Native MiSTer updater" }
  - { id: b-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: b-collections, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/CollectionSystemManager.cpp, title: "Batocera CollectionSystemManager.cpp" }
  - { id: b-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGamelistOptions.cpp, title: "Batocera GuiGamelistOptions.cpp" }
  - { id: b-coll-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: "Batocera GuiCollectionSystemsOptions.cpp" }
  - { id: b-sv, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp" }
  - { id: b-vc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: "Batocera ViewController.cpp" }
  - { id: b-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp, title: "EmulationStation Settings.cpp" }
---

# Batocera's features in the application

Batocera's features have a page each ([views](batocera-views.md)[^views],
[game lists](batocera-gamelist.md)[^gamelist], [main
menu](app-guis-menu.md)[^menus], [option
menus](batocera-emulator-menus.md)[^emulator-menus], [theme
rendering](batocera-theme-rendering.md)[^rendering]). This one describes what
connects them: the startup and the exit, the entries they add to the menus, the
views' updates, and what can refuse a launch on a MiSTer. Each is free until it
is used.

# Startup and exit (`es_main.rs`)

| Step | What | Cost |
|---|---|---|
| MiSTer boot tasks | with the system menus on, `persist::start_boot_tasks` runs on a thread before the systems load; the game lists are reloaded when network shares were mounted | one setting read; a thread on the first start since boot only |
| LOG LEVEL | applied right after the log opens[^b-main]; `--debug` wins | none |
| VSYNC | `VSync` takes `SavedVSync` unless `--vsync` is given | one setting read |
| Volume | the last volume set in the menus is restored | the mixer is opened only when there is one |
| UI theme | the first system's theme gives the menus their look, again after each reload[^b-vc] | one pointer |
| Last system | saved at exit, before the systems are deleted[^b-main] | a write only when it changed |

# VSYNC

ES never saves `VSync`, which is its `--vsync` option[^es-settings]; Batocera
saves it. To keep `es_settings.cfg` ES's, the VSYNC row stores its value under
another key, `SavedVSync`, saved only when off.

# Menus

| Entry | Behavior |
|---|---|
| UPDATE GAMELISTS | in OTHER SETTINGS and GAME SETTINGS > TOOLS; in the collection settings only without a GAME SETTINGS menu, Batocera's rule[^b-coll-options] |
| START ON SYSTEM, START ON GAMELIST | RESTORE LAST SELECTED is added to ES's choices |
| GAME SETTINGS (main menu) | shown when an options catalog (`es_features.cfg`) exists[^b-menu] |
| EMULATOR SETTINGS (main menu) | shown when a system has several emulators or cores |
| ADVANCED GAME OPTIONS, ADVANCED SYSTEM OPTIONS | in the game's and the list's menus, when there are options |
| LAUNCH THIS GAME AT STARTUP | in the game's options |
| GAMELIST VIEW STYLE, VIEW CUSTOMIZATION | in the list's options; the first when the theme has more than two views. A new style forgets the theme's customization of the view[^b-options] |
| EDIT DYNAMIC COLLECTION FILTERS | leaving the editor fills this collection again, without reloading the others |

A dynamic collection created from a typed name opens its filter
editor[^b-coll-options].

# Views

* Holding the confirm button (or X with `GameOptionsAtNorth`) opens the game's
  menu; the help bar says "game options (hold)".
* SELECT in the system view opens QUICK ACCESS, where ES launches the
  screensaver.
* **Theme bindings**: a view collects the theme elements bound to the game or the
  system once, when a Batocera theme is applied, and updates only those when the
  cursor moves.
* **System view extras**[^b-sv]: with a Batocera theme, only the extras of the
  selected system are shown and updated at each frame, so their storyboards
  start when the system is reached. ES never updates its static extras.
* A theme's custom view is drawn by the view it is based on
  (`IGameListView::set_theme_name`).

# Collections and reference data

* `toggle_game_in_collection_named` adds or removes a game from the favorites or
  from a named collection, whatever collection is being edited, with a
  toast[^b-collections].
* The views of the collections are made when they are shown, where ES makes them
  all when the systems are updated.
* `FileData::arcade_rom_flags` looks the arcade databases up once per game and
  keeps the answer (vertical screen, light gun, wheel, trackball...) in one byte,
  without growing the structure. Batocera bug fixed: for a collection's entry it
  looked under the collection's name.
* `FileData::has_cheevos`: a RetroAchievements id on a system that supports
  them[^b-filedata].

# Launches refused on a MiSTer

* While an update runs, launching a game shows "AN UPDATE IS RUNNING: GAMES CAN
  BE LAUNCHED ONCE IT HAS ENDED.": a core must not be loaded while the cores are
  being written.
* Once Main_MiSTer or its menu core has been replaced[^update], a launch asks to
  restart first; `Launcher::launch_target` refuses too, so nothing sends
  `load_core` until then.

# Deliberate differences

| Batocera | MiSTerStation | Why |
|---|---|---|
| `VSync` saved in `es_settings.cfg` | `SavedVSync` | ES's files stay compatible |
| Each save of START ON SYSTEM forgets the last system | only when the choice changed | a MiSTer is usually switched off, not quit: it would lose it |
| A custom collection is saved at exit | saved at once | the same |
| SELECT has no prompt in the system view | "quick access" | ES shows a prompt there |
| START ON SYSTEM is in the collection settings | in UI SETTINGS, but on a Batocera installation | ES's menus are kept |

[^views]: Batocera system view and view controller
[^gamelist]: Batocera game list views
[^menus]: Main menu porting notes
[^emulator-menus]: Batocera emulator and option menus
[^rendering]: Rendering of Batocera theme extensions
[^b-main]: Batocera main.cpp
[^b-vc]: Batocera ViewController.cpp
[^es-settings]: EmulationStation Settings.cpp
[^b-coll-options]: Batocera GuiCollectionSystemsOptions.cpp
[^b-menu]: Batocera GuiMenu.cpp
[^b-options]: Batocera GuiGamelistOptions.cpp
[^b-sv]: Batocera SystemView.cpp
[^b-collections]: Batocera CollectionSystemManager.cpp
[^b-filedata]: Batocera FileData.cpp
[^update]: Native MiSTer updater
