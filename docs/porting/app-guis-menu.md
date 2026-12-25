---
type: Porting Notes
title: Main menu and settings menus (GuiMenu, GuiSettings, screensaver and collection options)
description: "The main menu and the settings menus: how ES's menus are ported to Rust, which Batocera entries are added and where, and the differences and fixes."
tags: [porting, es-app, guis, menu, settings, screensaver, collections, batocera, theme-configuration]
status: draft
sources:
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: b-systemview, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp" }
  - { id: b-log, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Log.cpp, title: "Batocera Log.cpp" }
  - { id: app-data, resource: /porting/app-data.md, title: "Data model porting notes" }
  - { id: batocera-theme, resource: /porting/batocera-theme.md, title: "Batocera theme dialect porting notes" }
  - { id: es-menu, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiMenu.cpp, title: GuiMenu.cpp }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiSettings.cpp, title: GuiSettings.cpp }
  - { id: es-ss-options, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiScreensaverOptions.cpp, title: GuiScreensaverOptions.cpp }
  - { id: es-ss-general, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiGeneralScreensaverOptions.cpp, title: GuiGeneralScreensaverOptions.cpp }
  - { id: es-ss-video, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiVideoScreensaverOptions.cpp, title: GuiVideoScreensaverOptions.cpp }
  - { id: es-ss-slideshow, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiSlideshowScreensaverOptions.cpp, title: GuiSlideshowScreensaverOptions.cpp }
  - { id: es-collections, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: GuiCollectionSystemsOptions.cpp }
  - { id: es-random, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiRandomCollectionOptions.cpp, title: GuiRandomCollectionOptions.cpp }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/main.cpp, title: main.cpp }
  - { id: core-guis, resource: /porting/core-guis.md, title: Core GUIs porting notes }
  - { id: core-lists, resource: /porting/core-components-lists.md, title: Lists, grids, menus and editors porting notes }
  - { id: batocera-menus, resource: /porting/batocera-menus.md, title: Settings-menu framework and file browser porting notes }
  - { id: b43-guimenu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiMenu.cpp, title: "Batocera 43.1 GuiMenu.cpp (quit menu, SYSTEM SETTINGS > HARDWARE)" }
---

# Main menu and settings menus

ES's main menu, its settings menus, and the screen saver and collection
options, ported function by function on top of
[the menus and lists](core-components-lists.md)[^core-lists] and
[the core dialogs](core-guis.md)[^core-guis]. ES's menus keep their look,
their rows and their order; Batocera's entries are added beside them.

On a Batocera installation the menus are Batocera's own: see the
[Batocera installation notes](batocera-installation.md).

## Files

| ES | Rust, in `src/app/guis/` |
|---|---|
| `GuiMenu`[^es-menu] | `gui_menu.rs`; Batocera's in `gui_menu/` |
| `GuiSettings`[^es-settings] | `gui_settings.rs`, with [Batocera's row helpers](batocera-menus.md)[^batocera-menus] |
| `GuiScreensaverOptions`[^es-ss-options] | `gui_screensaver_options.rs`: ES's class repeats `GuiSettings`, so it wraps one |
| `GuiGeneralScreensaverOptions`, `GuiVideoScreensaverOptions`, `GuiSlideshowScreensaverOptions`[^es-ss-slideshow] | files of the same names, wrapping `GuiScreensaverOptions` |
| `GuiCollectionSystemsOptions`[^es-collections] | `gui_collection_systems_options.rs` ([collections](app-collections.md#the-settings-menu)) |
| `GuiRandomCollectionOptions`[^es-random] | `gui_random_collection_options.rs` |
| Batocera's `GuiFileBrowser` | `gui_file_browser.rs` |

A GUI's constructor returns it by value; it is shown with
`window::push_gui(gui_component::make(gui))`. ES's rows for `_OMX_` builds
are behind the `omxplayer` feature.

## Ownership and destructors

* Row handlers run while the menu, its grid and its list are borrowed.
  GuiMenu's `open*` methods are therefore free functions, and what the
  collection menus' handlers share lives in a private `State` behind an
  `Rc`.
* **Closing saves.** In ES, deleting a `GuiSettings` calls `save()`, whose
  functions may push message boxes. `window::remove_gui` removes a GUI
  only after the current event, so these GUIs register their destructor,
  which `gui_settings::delete_gui(id)` runs first. It runs once.
* **The view controller is the bottom GUI**, pushed first by
  `main.cpp`[^es-main] and never removed. ES's "close everything" loop is
  `delete_guis_above_view_controller()`.

## Batocera's entries

Re-implemented from Batocera's menu[^b-menu]. OTHER SETTINGS plays the
part of Batocera's FRONTEND DEVELOPER OPTIONS, and shares its rows with
the Batocera installation's menu.

| Menu | Entry | Setting or action |
|---|---|---|
| main menu | an icon before each label, from the theme's `menuIcons` | none with RetroPie themes |
| main menu, Kid and Kiosk modes | INFORMATION; UNLOCK USER INTERFACE MODE (not with `--force-kiosk` or `--force-kid`) | a box that waits for the passkey |
| QUICK ACCESS (SELECT on the system view[^b-systemview]) | music rows, LAUNCH SCREENSAVER, VIEW USER MANUAL, the quit entries | SELECT closes |
| QUIT, QUICK ACCESS | FAST SHUTDOWN SYSTEM | shuts down without saving the gamelists |
| UI SETTINGS | GAME LAUNCH TRANSITION, GAME MEDIAS DURING FAST SCROLLING, PRELOAD UI ELEMENTS ON BOOT, QUICK JUMP LETTER, ACCESS GAME OPTIONS WITH NORTH BUTTON | `GameTransitionStyle`, `ScrollLoadMedias`, `PreloadUI`, `QuickJumpLetter`, `GameOptionsAtNorth` |
| UI SETTINGS | "fade & slide" and "auto" in TRANSITION STYLE; the theme's views in GAMELIST VIEW STYLE | `TransitionStyle`, `GamelistViewStyle` |
| UI SETTINGS | THEME CONFIGURATION, for themes with options | [below](#theme-configuration) |
| UI SETTINGS | LANGUAGE (REGION) | `Language`; the views are reloaded |
| UI SETTINGS, last | GAMELIST OPTIONS and ICONS | [below](#game-list-rows) |
| SOUND SETTINGS | the volume follows the slider | saved on close |
| OTHER SETTINGS | VSYNC; ANTI-ALIASING (MSAA) with a GPU renderer | a restart is needed |
| OTHER SETTINGS | LOG LEVEL | `LogLevel`, applied at once |
| OTHER SETTINGS | CLEAR CACHES | empties `<user>/tmp` and `<user>/pdftmp`, reloads the games |
| OTHER SETTINGS | VRAM LIMIT from 40 to 1000 MB (ES: from 0) | `MaxVRAM` |
| OTHER SETTINGS | PRELOAD METADATA MEDIA ON BOOT, DIRECTORY DEPTH TO INDEX, THREADED LOADING, ASYNC IMAGE LOADING, OPTIMIZE IMAGES VRAM USE, OPTIMIZE VIDEO VRAM USAGE, USE FILESYSTEM CACHE | `PreloadMedias`, `IndexDirectoryDepth`, `ThreadedLoading`, `AsyncImages` ([its default](core-resources.md)), `OptimizeVRAM`, `OptimizeVideo`, `UseFileCache` |
| OTHER SETTINGS, not on a MiSTer | HIDE MISTERSTATION WHEN RUNNING A GAME | `HideWindow` |
| OTHER SETTINGS | the gamelist tools; STOP LAUNCHING THIS GAME AT STARTUP | [below](#gamelist-tools) |

Entries of other features (RetroAchievements, controllers, updates, music,
web API, MiSTer's system menus...) come through `menu_stubs.rs`: one
function per entry or group of rows, which returns nothing when the
feature is absent. `gui_menu.rs` decides only the place, the label and the
order. SYSTEM SETTINGS is shown on a MiSTer
([its menus](mister-system-menus.md)), and elsewhere when the screen has a
backlight.

A menu acts on its changes once, when it closes, after every row was
saved (`MenuFlags`): the "REBOOT REQUIRED" message, or quitting with
`--exit-on-reboot-required`, then the games or the views reloaded.

### Game list rows

Batocera's global values for what VIEW CUSTOMIZATION sets per system:
SHOW FAVORITES ON TOP, SHOW FOLDERS, SHOW FOLDERS FIRST, SHOW '..' PARENT
FOLDER, SHOW FILENAMES INSTEAD; then the icons: tags, region flag, save
state, manual, RetroAchievements, gun, wheel, trackball, spinner. SHOW
HIDDEN FILES and IGNORE ARTICLES stay at ES's place.

* Defaults are Batocera's in every mode, and a value is written only when
  the user changes it. The game's own value wins over the system's, and
  the system's over the global one.
* With a RetroPie theme, tags are off unless the user asks for them
  ([views](batocera-views.md)): SHOW TAGS ICONS shows NO, and BEFORE NAME
  stores `0`. The gun, wheel, trackball, spinner and RetroAchievements
  icons have no effect with those themes.

### Theme configuration

THEME CONFIGURATION sets the grid size and the theme's options[^batocera-theme].
It opens only for the theme in use. VIEW CUSTOMIZATION, from a game list's
options, sets for one system: the theme's options for that view, the grid
size, the game list rows above, the folder depth and the file extensions.
A value equal to the option's default is not stored.

When the theme changes, the choices made for the old one are written to
`<user>/themesettings/<theme>.cfg` in Batocera's format, and those of the
new one are read back.

### Gamelist tools

The [data model's tools](app-data.md#gamelist-tools)[^app-data], with their
confirmations and progress screens:

* UPDATE GAMELISTS fires the `update-gamelists` event and reloads every
  game with its gamelist checked. While the scraper or the game hashing
  runs, it first offers to stop it. GAME COLLECTION SETTINGS does not open
  meanwhile.
* CLEAN GAMELISTS & REMOVE UNUSED MEDIA and RESET GAMELISTS USAGE DATA run
  system by system.
* RESET FILE EXTENSIONS removes every `<system>.HiddenExt`.
* REDETECT ALL GAMES' LANG/REGION handles one system per frame on the UI
  thread, which owns the games, while its box is animated.

### Suspend and brightness on plain Linux

Batocera has SUSPEND SYSTEM and BRIGHTNESS[^b43-guimenu]. On a Linux that
is neither a Batocera installation nor a MiSTer, they show when the system
can do it:

* **SUSPEND SYSTEM**, in the quit menus: when Batocera's own test passes,
  or when the kernel can sleep (`/sys/power/state`), a tool exists
  (`systemctl suspend`, or `loginctl suspend`) and logind does not refuse.
  It is looked up once, when a menu first asks.
* **BRIGHTNESS**, in SYSTEM SETTINGS: one slider per device of
  `/sys/class/backlight`. The user needs write access to its `brightness`
  file; without it, a log line and no change.

## MiSTerStation's name

What the user reads names MiSTerStation: RESTART MISTERSTATION, QUIT
MISTERSTATION, HIDE MISTERSTATION WHEN RUNNING A GAME, and the footer of
the main menu, `MISTERSTATION V<version>-<commit>`. ES's version strings
stay where other programs read them, as the ScreenScraper software name
and the web API's `caps` ([main program](app-main.md)).

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| Where | In ES | Here |
|---|---|---|
| SCRAPE FROM[^es-menu] | a `Scraper` setting left by an older ES selects nothing, and closing the menu aborts | the first scraper is selected, as ES's comment says |
| any option list whose value is not offered | the same | the first entry is selected |
| IGNORE ARTICLES | sorts every list again by the *system's* name, which resets it to "name, ascending" | the current sort is kept |

Batocera bugs fixed:

| Where | In Batocera | Here |
|---|---|---|
| LANGUAGE (REGION) | a value not in the list selects nothing | it is added and selected |
| the per-theme file | only `\r` ends a record: a file edited by hand is one record | new lines too |
| REDETECT | changes the games from a background thread | on the UI thread |
| ENABLE GAME FILTERING | the lists change only at the next start | the views are reloaded |

## Differences from ES

* AUDIO CARD and AUDIO DEVICE open the volume control again once, and only
  when one of them changed. ES does it twice at each close, which on a
  MiSTer reads `device.bin` and `Volume.dat` again.
* "Files sorted" (IGNORE ARTICLES) is a notification.
* ES crashes when it rebuilds a random collection that does not exist;
  here it is skipped.

## Differences from Batocera

| Batocera | MiSTerStation | Why |
|---|---|---|
| its own main menu structure | ES's, with entries added | ES's menus are kept |
| LOG LEVEL "default" shows errors only[^b-log] | ES's level: info, or debug with `--debug` | as ES |
| VSYNC applied at once | at the next start | the renderers set it when they start |
| GAMELIST VIEW STYLE moves to THEME CONFIGURATION | always in UI SETTINGS | ES's row |
| an empty `GamelistViewStyle` after a theme change | `automatic` | ES's default |
| reopens the main menu after a theme or language change | no | its icons are read at the next opening |
| tools run on collections too | on game systems | a collection has no gamelist |
| CLEAR CACHES creates the folders it empties | skips the missing ones | no work for nothing |
| plane mode, support file, disk format, overscan, PS3 controllers | on a Batocera installation only | they are Batocera's scripts |
| RetroArch menu driver, Kodi | none | no RetroArch or Kodi on a MiSTer |

## ES quirks kept

* START in a settings menu also deletes the boxes its save functions push:
  with START, changing the UI mode does nothing.
* `GuiVideoScreensaverOptions::save()` is never called: the destructor that
  calls it is the base class's[^es-ss-video]. Neither it nor its warning is
  ported.
* The random collection menu drops from its map the collections that are
  gone. CANCEL closes it without saving, but its lists have already saved
  theirs.
* The message about the sleep time counts whole minutes[^es-ss-general].
* The "PARSE GAMESLISTS ONLY" typo is ES's.

[^b-menu]: Batocera GuiMenu.cpp
[^b-systemview]: Batocera SystemView.cpp
[^b-log]: Batocera Log.cpp
[^app-data]: Data model porting notes
[^batocera-theme]: Batocera theme dialect porting notes
[^es-menu]: GuiMenu.cpp
[^es-settings]: GuiSettings.cpp
[^es-ss-options]: GuiScreensaverOptions.cpp
[^es-ss-general]: GuiGeneralScreensaverOptions.cpp
[^es-ss-video]: GuiVideoScreensaverOptions.cpp
[^es-ss-slideshow]: GuiSlideshowScreensaverOptions.cpp
[^es-collections]: GuiCollectionSystemsOptions.cpp
[^es-random]: GuiRandomCollectionOptions.cpp
[^es-main]: main.cpp
[^core-guis]: Core GUIs porting notes
[^core-lists]: Lists, grids, menus and editors porting notes
[^batocera-menus]: Settings-menu framework and file browser porting notes
[^b43-guimenu]: Batocera 43.1 GuiMenu.cpp (quit menu, SYSTEM SETTINGS > HARDWARE)
