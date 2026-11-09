---
type: Porting Notes
title: "Batocera application-layer integration pass"
description: "How the Batocera features built in parallel are wired together in the application layer (startup and exit, main and collection menus, game and list menus, views and theme bindings, collections and reference data, MiSTer launches, the VSYNC row), with the costs, the deviations and what is left to other files."
tags: [porting, batocera, integration, main, menus, views, collections, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T19:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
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

# Batocera application-layer integration pass

The Batocera waves[^features] were built by agents working on disjoint files; each
left the calls into files it did not own in its notes ("Changes needed
elsewhere", "Integration")[^views][^gamelist][^menus][^emulator-menus][^rendering].
This pass wires them in the application layer. Every wired feature stays
free when unused: nothing below loads, allocates or runs before the user
reaches it, unless stated.

# Startup and exit (`es_main.rs`)

| Item | What | Cost |
|---|---|---|
| MiSTer boot tasks | With the system menus on (`mister::system::enabled()`), `persist::start_boot_tasks` runs on a thread before the systems load; its waker posts to the UI thread, which hands the `BootReport` to `view_controller::on_boot_report` (game lists reloaded when network shares were mounted) | off: one settings read; on: one thread on the first start since boot only |
| LOG LEVEL | `gui_menu::apply_log_level()` right after the log opens (Batocera's `Log::init`[^b-main]; `--debug` wins) | none |
| VSYNC | `apply_saved_vsync`: `VSync` takes `SavedVSync` unless `--vsync` is given (see below) | one settings read |
| Volume | `audio.volume` (the menus and the right stick keep it) restores the system volume when it is set to a number | unset: one system configuration read, no mixer opened |
| Game traits | `file_filter_index::set_game_trait_provider(FileData::game_trait)` | none until a filter, binding or `md_` element asks |
| Game menu | `register_game_options()`: `GuiGameOptions` registered with the game lists (long A), pushed after the input | none |
| UI theme | `view_controller::apply_ui_theme()` once the systems are loaded (not in scrape mode) | one theme pointer kept |
| Last system | `view_controller::save_state()` after the GUIs above the view controller are removed, before the systems are deleted[^b-main] | a settings write only when `LastSystem` changed |

# VSYNC

ES never saves `VSync`: it is the `--vsync` command-line option, on ES's
"don't save" list[^es-settings]. Batocera removed it from that list and its
menu row persists. Owner's decision: keep `es_settings.cfg` ES-compatible
and keep the value under another key[^decisions]. The VSYNC row (OTHER SETTINGS)
still shows and sets `VSync`; when it changes, `SavedVSync` (an added key,
default on, so saved only when off) takes its value. At startup `VSync`
takes `SavedVSync` unless `--vsync` was given (`CmdLine::vsync_given`).

# Menus

| Entry | Behavior |
|---|---|
| UPDATE GAMELISTS (OTHER SETTINGS, GAME SETTINGS > TOOLS, GAME COLLECTION SETTINGS) | `view_controller::reload_all_games(true)` (through `gui_menu::ext::reload_all_games`); in the collection settings only when there is no GAME SETTINGS menu, Batocera's rule[^b-coll-options] |
| START ON SYSTEM | gains RESTORE LAST SELECTED (`lastsystem`, Batocera's label); a changed choice forgets `LastSystem` |
| START ON GAMELIST | switch after START ON SYSTEM (`StartupOnGameList`) |
| GAME SETTINGS (main menu, after UI SETTINGS) | shown when the options catalog (`es_features.cfg`) exists: TOOLS > UPDATE GAMELISTS, then `gui_system_options::add_game_settings_options`[^b-menu] |
| EMULATOR SETTINGS (main menu, after GAME COLLECTION SETTINGS) | shown when `gui_emulator_settings::systems_with_choice()` is not empty |
| Game menu: ADVANCED GAME OPTIONS | `gui_system_options::has_options` / `open_game_options`; the game menu's own copy of the options menus (about 400 lines) is gone |
| Game options: LAUNCH THIS GAME AT STARTUP | `gui_menu::add_startup_game_switch` (saves the settings file, which keeps the system values) |
| List options: ADVANCED SYSTEM OPTIONS | `gui_system_options::has_options` / `open_system_options` |
| List options: VIEW OPTIONS | GAMELIST VIEW STYLE when the theme has more than two views; VIEW CUSTOMIZATION (`gui_theme_configuration::open_view_customization` for the view shown). A new style clears `subset.<theme folder>.*`, `set_system_view_mode` stores it (grid size kept), the settings are saved and the view rebuilt with its theme[^b-options] |
| List options: EDIT DYNAMIC COLLECTION FILTERS | edits the manager's own filter (`get_collection_filter`); leaving it populates the collection again (`recreate_collection`) instead of reloading every collection |
| Collection settings: a dynamic collection created from a typed name | its filter editor opens; leaving it populates the collection and shows its games[^b-coll-options] |

# Views

* Long A (or X with `GameOptionsAtNorth`) opens the game menu, now
  registered: the A prompt reads "game options (hold)".
* Theme bindings: the game lists keep `theme_ext::BoundComponents`
  (collected once when a Batocera theme is applied; empty otherwise) and
  re-bind them on cursor changes (`GameBindingSource`); the
  `bindings_updater` hook is gone. The system view collects each
  system's bound extras and re-binds the selected system's
  (`SystemBindingSource`: `system`, `global`, `settings`).
* System view, Batocera themes only (`activateExtras`[^b-sv]): the
  selected system's extras are shown (storyboards start) while the view
  shows, the others hidden; the selected system's extras are updated each
  frame (ES never updates its static extras).
* The grid binds its `<itemTemplate>` instances to their games.
* A theme's custom view draws the view made from its base
  (`IGameListView::set_theme_name`, Batocera's `setThemeName`[^b-vc]):
  `get_name()` returns the custom view's name, interned once per name.
* SELECT on the system view opens QUICK ACCESS on press (ES launched the
  screensaver on release with `ScreenSaverControls`); its prompt reads
  "quick access".
* UI theme: `view_controller::on_theme_changed(theme)` sets the default
  (menu) theme and calls `window::on_theme_changed`; `apply_ui_theme` uses
  the first system's theme at startup, in `reload_all` and after UPDATE
  GAMELISTS (Batocera's `onThemeChanged` with the first system's
  theme[^b-vc]).

# Collections and reference data

* `toggle_game_in_collection_named(file, name)` (Batocera's
  `toggleGameInCollection(file, name)`[^b-collections]): favorites (any
  case of "favorites") or a custom collection, whatever is being edited,
  without double press, with a toast. Used by the game menu and the long
  X of the game lists, replacing the game menu's edit-mode workaround and
  ES's toggle there. Deviation: the custom collection file is saved at
  once (Batocera saves at exit; a MiSTer is usually switched off).
* The manager notifies the views already made
  (`find_game_list_view`) and deletes entries itself when there is no view
  (Batocera's `delete collectionEntry`); ES's "create views for
  collections" in `updateSystemsList` is gone (views are made when shown).
* Arcade and controller flags (D33, D34): `FileData::arcade_rom_flags`
  looks `mame_names::input_flags` and `is_vertical` up once per game and
  keeps them in one byte (in the struct's padding: no size change),
  answering `is_vertical_arcade_game`, `is_lightgun_game`... for the
  filter index provider, the collections, `{game:gunGame}`... and
  `md_gungame`... Batocera bug fixed: the input flags of a collection
  entry were looked up with the collection's system.
* `FileData::has_cheevos`: a RetroAchievements id on a system that
  supports them (Batocera's `hasCheevos`[^b-filedata]).

# MiSTer launches

While `mister::system::update::reboot_pending()` (Main_MiSTer or its menu
core replaced), launching a MiSTer game shows "A SYSTEM UPDATE NEEDS A
RESTART BEFORE GAMES CAN BE LAUNCHED. RESTART NOW?"[^update]; RESTART NOW
quits like RESTART SYSTEM (game lists saved, then init restarts the
board). `Launcher::launch_target` also refuses with
`MisterError::RebootPending`, so nothing sends `load_core` then. One
atomic load per launch; always false without the system menus.

While an update runs (UPDATES: the databases' or the Linux update, not a
check), launching a MiSTer game shows "AN UPDATE IS RUNNING: GAMES CAN BE
LAUNCHED ONCE IT HAS ENDED." instead (`refuse_launch_during_update`): the
restart flag only covers the moment Main_MiSTer is replaced, this tells
the user before a core loads under an update writing the cores. One
thread-local read per launch; always false without the system menus.

# Cost on the DE10-Nano (estimates)

| Item | When used | When unused |
|---|---|---|
| Bound extras | one walk of the extras per theme application; per cursor change, the bound extras only | empty vector (RetroPie themes) |
| System view extras | per cursor change, one `on_show` / `on_hide` per extra of Batocera themes; per frame, the selected system's extras updated | nothing for RetroPie themes |
| Arcade flags | the databases parsed on the first lookup (gamesdb.xml ~60 ms, as before), then one byte read per question | nothing |
| Custom view names | a few bytes leaked once per distinct name | nothing |
| Named toggle | one collection file written per toggle of a custom collection | nothing |
| GAME SETTINGS / EMULATOR SETTINGS entries | building the main menu reads the catalog (cached) and walks the systems once | same (the menu is built when opened) |

# Deviations

| Batocera | MiSTerStation | Why |
|---|---|---|
| `VSync` saved in `es_settings.cfg` | `SavedVSync` | ES compatibility (owner's decision) |
| LastSystem forgotten on every save of START ON SYSTEM | only when the choice changed | a MiSTer switched off would lose it otherwise |
| Custom collections saved at exit after a named toggle | saved at once | idem |
| SELECT on the system view has no prompt | "quick access" prompt at ES's place | ES shows a SELECT prompt there |
| `StartupSystem` label NONE / RESTORE LAST SELECTED in the collection settings | in UI SETTINGS, where ES has START ON SYSTEM | ES's menus are kept |

# Left to other files

All done: `ImageGridComponent::set_grid_size_override` is used by
`build_tiles` and set by the view controller from
`GameListViewChoice::grid_size` before the theme is applied; the input
manager registers `file_data::controllers::set_provider` for
`%CONTROLLERSCONFIG%`.

# Verification

* `es_main` tests: the saved VSYNC value and `--vsync`, the saved volume,
  the boot report delivered once on the UI thread, the game menu
  registration.
* `gui_menu` tests: GAME SETTINGS and EMULATOR SETTINGS with and without
  a catalog and choices, START ON SYSTEM / START ON GAMELIST, the VSYNC
  row's saved value; collection settings: UPDATE GAMELISTS and the filter
  editor of a new dynamic collection.
* `collection_system_manager` tests: the named toggle of the favorites
  (no double press, during an edit) and of a custom collection without
  views (saved file, no view used).
* `file_data` tests: the arcade and controller flags from the bundled
  databases, collection entries, the trait provider.
* View tests: bound extras of a game list and of the system view, custom
  view names, the view chosen from a custom view, SELECT's QUICK ACCESS,
  the UI theme at startup and after a reload, the restart offered instead
  of a launch; launcher: no `load_core` while a restart is pending.
* Screen comparison with the RetroPie theme (`scripts/compare-screens.sh`,
  pixels differing by more than 2%, before and after this pass): `menu`
  (F5) 73 and 73; `gamelist` (Return) 3057 and 3379, the A prompt now
  "game options (hold)" (the game menu is registered); `system` 658 and
  2988, the SELECT prompt now "quick access" instead of ES's "launch
  screensaver", which shifts the prompts after it. Nothing else differs
  (logos, extras and texts are drawn as before).

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^views]: Batocera system view and view controller
[^gamelist]: Batocera game list views
[^menus]: Main menu porting notes
[^emulator-menus]: Batocera emulator and option menus
[^rendering]: Rendering of Batocera theme extensions
[^update]: Native MiSTer updater
[^b-main]: Batocera main.cpp
[^b-menu]: Batocera GuiMenu.cpp
[^b-collections]: Batocera CollectionSystemManager.cpp
[^b-options]: Batocera GuiGamelistOptions.cpp
[^b-coll-options]: Batocera GuiCollectionSystemsOptions.cpp
[^b-sv]: Batocera SystemView.cpp
[^b-vc]: Batocera ViewController.cpp
[^b-filedata]: Batocera FileData.cpp
[^es-settings]: EmulationStation Settings.cpp
