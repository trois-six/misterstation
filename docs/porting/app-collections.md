---
type: Porting Notes
title: Collections (CollectionSystemManager, GuiInfoPopup)
description: How ES's CollectionSystemManager and GuiInfoPopup map to MiSTerStation's Rust modules, with the singleton and re-entrancy design, the ES bugs fixed, the preserved quirks and the deliberate differences.
tags: [porting, es-app, collections, favorites, custom-collections, random, info-popup]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T14:00:00Z }
sources:
  - { id: es-csm, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/CollectionSystemManager.cpp, title: CollectionSystemManager.cpp }
  - { id: es-csm-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/CollectionSystemManager.h, title: CollectionSystemManager.h }
  - { id: es-popup, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiInfoPopup.cpp, title: GuiInfoPopup.cpp }
  - { id: es-simple-view, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/ISimpleGameListView.cpp, title: ISimpleGameListView.cpp }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp, title: Settings.cpp }
  - { id: app-data, resource: /porting/app-data.md, title: App data model porting notes }
  - { id: es-filterindex, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileFilterIndex.cpp, title: FileFilterIndex.cpp }
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
---

# Collections: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md),
on top of [the data model](/porting/app-data.md)[^app-data]. Every function
is ported in ES's order with ES's comments and log messages; quirks are
kept and marked `// ES quirk:` in the code.

## Files

| ES | Rust |
|---|---|
| `es-app/src/CollectionSystemManager.{h,cpp}`[^es-csm][^es-csm-h] | `src/app/collection_system_manager.rs`, tests in `src/app/collection_system_manager/tests.rs` |
| `es-app/src/guis/GuiInfoPopup.{h,cpp}`[^es-popup] | `src/app/guis/gui_info_popup.rs` |

## CollectionSystemManager API

| ES | Rust |
|---|---|
| `CollectionSystemManager::init(window)` / `deinit()` / `get()` | `init()` / `deinit()`; `get()->foo()` is the module function `foo()` |
| `CUSTOM_COLL_ID`, `RANDOM_COLL_ID`, `LAST_PLAYED_MAX`, `RANDOM_SYSTEM_MAX`, `DEFAULT_RANDOM_*` | same constants |
| `enum CollectionSystemType`, `enum class CollectionFlags` | `CollectionSystemType`, `CollectionFlags` (`NONE`, `HOLD_IN_MAP`, `NEEDS_SAVE`, `|`, `&`) |
| `struct CollectionSystemDecl`, `struct CollectionSystemData` | same fields, snake_case |
| `saveCustomCollection`, `loadCollectionSystems(async)`, `loadEnabledListFromSettings`, `updateSystemsList` | same names |
| `refreshCollectionSystems`, `updateCollectionSystem`, `deleteCollectionFiles`, `recreateCollection`, `trimCollectionCount` | same names |
| `getAutoCollectionSystems`, `getCustomCollectionSystems` (copies) | same names, `BTreeMap` copies |
| `getCustomCollectionsBundle`, `getRandomCollection`, `getAllGamesCollection` | same names, `Option<SystemDataRef>` |
| `getUnusedSystemsFromTheme`, `addNewCustomCollection`, `isThemeGenericCollectionCompatible`, `isThemeCustomCollectionCompatible`, `getValidNewCollectionName` | same names |
| `setEditMode`, `exitEditMode`, `isEditing`, `getEditingCollection`, `toggleGameInCollection` | same names |
| `getSystemToView`, `updateCollectionFolderMetadata` | same names |
| free functions `getCustomCollectionConfigPath`, `getCollectionsFolder`, `systemSort` | same names |

Settings read, with ES's keys and defaults[^es-settings]:
`CollectionSystemsAuto`, `CollectionSystemsCustom` (comma lists),
`SortAllSystems`, `UseCustomCollectionsSystem`, `DoublePressRemovesFromFavs`,
`RandomCollectionMaxGames`, `RandomCollectionExclusionCollection`,
`RandomCollectionSystems`, `RandomCollectionSystemsAuto`,
`RandomCollectionSystemsCustom` (maps keyed by system full name),
`ThemeSet`. Custom collections are
`~/.emulationstation/collections/custom-<name>.cfg`, one full game path per
line, `\n`-terminated.

## Design

### Singleton

The manager's members are a thread-local `State` behind `with(|s| ...)`.
No borrow of it spans a call into another module: systems, files,
settings, views and popups are reached after the borrow is released. That
matters because `FileData::get_children_list_to_display` calls
`get_system_to_view`, which reads the state, and is itself reached from
the views the manager calls.

### Pointers into the maps

ES passes `CollectionSystemData*` into `mAutoCollectionSystemsData` /
`mCustomCollectionSystemsData` to the populate functions, which set
`isPopulated` through them. `populate_auto_collection` and
`populate_custom_collection` take a `&mut CollectionSystemData`;
`populate_entry(kind, name, custom)` copies a map entry, populates it and
writes `is_populated` back (only that flag, so nested updates of the same
entry are never overwritten). `mEditingCollectionSystemData` is the key of
the edited entry. Where ES works on a copy, the port does too (see the
quirks).

### Re-entrancy

`toggleGameInCollection` is called from a gamelist view's Y button
handler[^es-simple-view] and calls back into views (`remove`,
`onFileChanged`), possibly the view being dispatched to, which is
mutably borrowed up the stack here. `toggle_game_in_collection` returns
ES's result at once (whether the file is a game) and runs the toggle
through `window::defer`, right after the input event is handled. Nothing
in the view's handler depends on the toggle having happened. The other
entry points are called from GUIs (`GuiGamelistOptions`,
`GuiCollectionSystemsOptions`, `GuiMetaDataEd`), from `SystemData` while
loading, or from `FileData::launch_game`; they call the views directly.
The view controller must therefore not hold a view borrowed while it runs
a launch (`launch_game` calls `refresh_collection_systems`).

### View controller seam

The three `ViewController::get()` calls (`getGameListView`,
`onFileChanged`, `removeGameListView`) go through a private `views`
module. In test builds it calls a double installed by the tests, which
records the calls and deletes removed games like
`BasicGameListView::remove`.

### SDL_GetTicks

The double-press detection and the popup use
`video_component::get_ticks` (`SDL_GetTicks` with a test override).
`init()` reads it once so that its origin is close to start-up, like
`SDL_Init`: `mFirstPressMs` starts at 0, and a clock started by the first
Y press would take that press for a second one.

## GuiInfoPopup

`GuiInfoPopup::new(message, duration, fadein, fadeout)` builds the same
tree: a `NinePatchComponent` frame (`:/frame.png`, fitted with a `-32`
padding) and a 1x3 `ComponentGrid` holding a `FONT_SIZE_MINI` centered
text (`0x444444FF`) in its middle row. The size is the text's, capped to
90% x 20% of the screen, plus 3% / 2% padding; the popup is centered
horizontally at 2% from the top. The clock starts at the first render;
alpha rises linearly over `fadein`, stays at 255, then falls over
`fadeout`, and is applied to the grid opacity and the frame colors. Past
`duration` (or if the clock goes back) it stops. It implements both
`GuiComponent` and `window::InfoPopup`; one C++ override serves both
`render`s, so both trait methods share the same code. `message()` exposes
`mMessage`.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `populateCustomCollection` (`CollectionSystemManager.cpp:1028-1030`[^es-csm]) | `getline` keeps the `\r` of CRLF files: no entry matches, and the next save rewrites the file from the empty collection, losing every entry (Batocera study, A6[^batocera]) | one trailing `\r` is removed per line (not a full trim: keys may begin or end with spaces) |
| `saveCustomCollection` (`CollectionSystemManager.cpp:101-131`[^es-csm]) | the file is truncated in place (a power cut loses the collection), write errors are ignored | `write_file_atomic`; a failed write is reported like a failed open (same log, `false`) |
| `deleteCollectionFiles` (`CollectionSystemManager.cpp:326-338`[^es-csm]) | `needsSave` is set on the copy in `allCollections`: the deleted game stays in the custom collection file | set on the collection itself |
| `populateRandomCollectionFromCollections` (`CollectionSystemManager.cpp:894-916`[^es-csm]) | populates copies: the collections stay "not populated", are not kept up to date, and are populated again when enabled (their games indexed twice, the duplicates leaked) | the map entries are populated |
| `toggleGameInCollection`, favorites (`CollectionSystemManager.cpp:556-567`[^es-csm]) | a first press that only shows "Press again" returns with the game taken out of its system's filter index | the game is put back first |
| `toggleGameInCollection`, custom collection removal (`CollectionSystemManager.cpp:524`[^es-csm]) | the entry is removed from the collection's index, then the view deletes it and its destructor removes it again: counts drop by two, keys other games use vanish | only the deletion removes it |
| `FileFilterIndex::resetIndex` (`FileFilterIndex.cpp:76-86`[^es-filterindex]) | clears copies: the bundle's index, reset and refilled with `importIndex` at each collection change, keeps the keys of removed collections and counts the others again | cleared (in `recreateCollection`, after the games are removed, which take themselves out of the index) |
| `trimCollectionCount` | reads `games.back()` of an empty vector when only folders are displayed (undefined behavior) | stops trimming |
| `addRandomGames` and `updateCollectionFolderMetadata` | dereference a null `getRandomGame()` when filters hide every game | give up / keep empty media paths |
| `getSystemToView` before `loadCollectionSystems` | dereferences a null bundle | returns `sys` |

## Preserved ES quirks

* `updateCollectionSystem` reads `mCollectionSystemDeclsIndex[name]`
  with `operator[]`: for a custom collection it inserts a value-initialized
  declaration (auto type, empty theme folder). Afterwards
  `isThemeGenericCollectionCompatible(false)` looks for an empty theme
  folder and fails, and the name counts as reserved in
  `getValidNewCollectionName`. Kept: nothing calls the `false` variant
  outside the manager, and the name is in use anyway.
* `getValidNewCollectionName` strips the numbered infix only for names in
  use, not for reserved declaration names: the next try appends another
  infix.
* The double-press window counts from the first press, not the last one;
  `getPressCountInDuration` also runs (and resets the window) when
  `DoublePressRemovesFromFavs` is off.
* `updateCollectionFolderMetadata` compares rating, players and release
  dates as strings (`"10" < "2"` players).
* `playcount > "0"` is a string comparison.
* Every enabled custom collection rescans the theme set
  (`themeFolderExists` → `getSystemsFromTheme`) in
  `addEnabledCollectionsToDisplayedSystems`; `getSystemsFromTheme` sets
  `ThemeSet` to the first theme set when the selected one is missing.
* A `<system>` without `<theme>` in `es_systems.cfg` counts as theme
  folder `""`, so its folder is listed by `getUnusedSystemsFromTheme`.
* `exitEditMode` keeps the stale edited-entry pointer (here, key).
* `GuiInfoPopup` uses `0` as "clock not started": a first render at tick
  0 starts the popup again on the next frame.

## Deliberate differences

| ES | MiSTerStation | Why |
|---|---|---|
| `saveCustomCollection` and `updateCollectionFolderMetadata` iterate `getChildrenByFilename()`, an `unordered_map` (libstdc++ hash order) | the children list (sorted collection order) | Rust's `HashMap` order changes on every run; same lines and texts, deterministic order |
| `getSystemToView` looks the root folder up in the bundle before testing `isCollection()` | tests `isCollection()` first | same answer, no allocation or lookup for game systems in a hot path |
| `std::sort(sSystemVector, systemSort)` | stable `sort_by` | identical unless two names only differ in case |
| `populateCustomCollection` copies the all-games map; `addRandomGames` copies the exclusion map | short borrows of the maps | same lookups, no copy |
| `CollectionFileData` deleted on a random clash: `delete newGame` | `FileData::destroy()` (removes it from the index again) | same bookkeeping |
| `toggleGameInCollection` runs inline | deferred to the end of the current event | re-entrancy (see above) |

## Verification

`cargo test` runs characterization tests on fixture systems built on
temporary ROM folders with a view controller double: declarations and
folder creation, auto collections content and order (kodi and non-game
systems excluded, favorites keeping kodi, last played descending),
async loading, last played trimming to 50 on load and after a launch,
favorites following metadata changes and removals through the view,
custom collection files (loading with missing games, CRLF line endings,
non-collection files ignored, bundling, edit mode popups, toggles,
saving), the filter indexes of a custom collection and of the bundle
across removals and collection changes, theme
folders and `UseCustomCollectionsSystem` deciding between the bundle and
an own system, exit of edit mode when the collection is disabled, the
double-press timing with an injected clock, toggling from a collection
entry, the random collection with a seeded `sURNG` (per-system counts,
`RANDOM_SYSTEM_MAX`, negative counts, `RandomCollectionMaxGames`,
exclusion collection, the other collections populated in the map), theme compatibility and
unused theme folders, the declarations pollution, collection names,
`systemSort` and `SortAllSystems` with `retropie` last, folder metadata
texts, deleting a game (and the file saved without it), `deinit`
saving, and `getline` splitting.
`GuiInfoPopup` is tested for its layout, width cap, alpha over time and
stop. The ARM test suite runs the same tests under qemu-arm.

[^es-csm]: CollectionSystemManager.cpp
[^es-csm-h]: CollectionSystemManager.h
[^es-popup]: GuiInfoPopup.cpp
[^es-simple-view]: ISimpleGameListView.cpp
[^es-settings]: Settings.cpp
[^app-data]: App data model porting notes
[^es-filterindex]: FileFilterIndex.cpp
[^batocera]: What MiSTerStation could take from Batocera's EmulationStation fork
