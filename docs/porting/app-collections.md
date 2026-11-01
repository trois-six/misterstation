---
type: Porting Notes
title: Collections (CollectionSystemManager, GuiInfoPopup)
description: How ES's CollectionSystemManager and GuiInfoPopup map to MiSTerStation's Rust modules, with the singleton and re-entrancy design, Batocera's added collections, grouping, system sorts and collection files with their costs, the ES bugs fixed, the preserved quirks and the deliberate differences.
tags: [porting, es-app, collections, favorites, custom-collections, random, info-popup, batocera, system-sort]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T23:30:00Z }
sources:
  - { id: es-csm, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/CollectionSystemManager.cpp, title: CollectionSystemManager.cpp }
  - { id: es-csm-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/CollectionSystemManager.h, title: CollectionSystemManager.h }
  - { id: es-popup, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiInfoPopup.cpp, title: GuiInfoPopup.cpp }
  - { id: es-simple-view, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/ISimpleGameListView.cpp, title: ISimpleGameListView.cpp }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp, title: Settings.cpp }
  - { id: app-data, resource: /porting/app-data.md, title: App data model porting notes }
  - { id: es-filterindex, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileFilterIndex.cpp, title: FileFilterIndex.cpp }
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (C1-C4, C6, C8, C9, C11)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: batocera-csm, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/CollectionSystemManager.cpp, title: Batocera CollectionSystemManager.cpp }
  - { id: batocera-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: Batocera FileData.cpp }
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
| Batocera: `deleteCustomCollection`, `isCustomCollection`, `inInCustomCollection` | `delete_custom_collection(name)`, `is_custom_collection`, `is_in_custom_collection` |
| Batocera: `CollectionSystemDecl::displayIfEmpty`, `isGenreCollection`, `isArcadeSubSystem` | `display_if_empty()` (derived from the type), `CollectionSystemType::{is_genre_collection, is_arcade_sub_system}` |
| (new) every automatic declaration with its state, for the menus | `get_auto_collection_decls()` |

Settings read, with ES's keys and defaults[^es-settings]:
`CollectionSystemsAuto`, `CollectionSystemsCustom` (comma lists),
`SortAllSystems`, `UseCustomCollectionsSystem`, `DoublePressRemovesFromFavs`,
`RandomCollectionMaxGames`, `RandomCollectionExclusionCollection`,
`RandomCollectionSystems`, `RandomCollectionSystemsAuto`,
`RandomCollectionSystemsCustom` (maps keyed by system full name),
`ThemeSet`, and Batocera's `SortSystems`, `UseCustomCollectionsSystemEx`,
`HiddenSystems`, `HiddenSystemsShowGames` and `PortableCollections`.
Custom collections are
`~/.emulationstation/collections/custom-<name>.cfg`, one full game path per
line, `\n`-terminated (relative paths and `#` comments are read too, see
C6 below).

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

## Batocera's collections

Batocera's features C1-C4, C6, C8, C9 and C11[^features], re-implemented
from Batocera's behavior[^batocera-csm] (never copied), with Batocera's
behavior by default and ES's files kept compatible[^decisions].

### Added automatic collections (C1, C2)

| Name | Long name | Theme folder | Games |
|---|---|---|---|
| `2players` | 2 players | `auto-at2players` | players range contains 2 |
| `4players` | 4 players | `auto-at4players` | players range contains 4 |
| `neverplayed` | never played | `auto-neverplayed` | `playcount` not above `"0"` (string comparison, like `recent`) |
| `retroachievements` | RetroAchievements | `auto-retroachievements` | `cheevosId` above 0, on a system supporting them |
| `arcade` | arcade | `arcade` | every game of the systems with the `arcade` platform |
| `vertical` | vertical arcade | `auto-verticalarcade` | vertical arcade sets |
| `lightgun`, `wheel`, `trackball`, `spinner` | lightgun games, ... | `auto-lightgun`, ... | games of the light gun / wheel / trackball / spinner database |

* All of them only take games ES's automatic collections take
  (`includeFileInAutoCollections`: not `kodi`, game systems only).
* Players ranges (Batocera's `parsePlayersRange`[^batocera-filedata]):
  `"4"` is 1 to 4 players (so in both collections), `"1-4"`, `"2+"` (2 to
  99999); an empty value is in neither.
* They are enabled through ES's `CollectionSystemsAuto`, sorted by name
  and displayed after the game systems like ES's.

### Per-genre and per-arcade-board collections (C3, C4)

* One collection per top-level genre (not the light gun, wheel, trackball
  and spinner genres, which have their own): name `_<short>`, theme folder
  `auto-<short>`, long name the localized genre name; `<short>` is the
  English name in lower case without spaces, `'`, `,`, `-` and `game`.
* One per arcade board (`PlatformIds::ArcadeSystems`): name `z<board>`,
  theme folder `<board>` (e.g. `cps1`), long name the board's (`CPS-1`);
  games of arcade systems whose `arcadesystemname` is the board.
* They are not displayed while empty (`displayIfEmpty`), and can be
  folders of the custom collections bundle (C9), which then shows their
  folder description.

### Grouping (C9)

`UseCustomCollectionsSystemEx` decides which collections are folders of
the "collections" bundle:

| Value | Custom collections | Genre / arcade board collections |
|---|---|---|
| `""` (default) | ES's `UseCustomCollectionsSystem`: on, those without a theme folder; off, none | the same, unless the theme has their folder with a system logo |
| `"true"` | all | all, unless the theme has their folder with a system logo |
| `"false"` | none | none |

In ES's order (`SortSystems` empty), the bundle stays at ES's place; when
only genre or arcade board collections are bundled, it is added after the
automatic collections.

### SORT SYSTEMS (C11)

`SortSystems` (Batocera's default `manufacturer`):

| Value | Order |
|---|---|
| `""` | ES's: game systems, custom collections (ES's `SortAllSystems` applies), bundle, automatic collections, random |
| `alpha`, any other value, or no system has metadata | game systems and custom collections by full name, automatic collections, bundle, random |
| `manufacturer` | collections last (custom before automatic), then manufacturer, release year, name |
| `hardware` | collections last, then hardware type, name |
| `hardware-year` | collections last, then hardware type, release year |
| `releaseDate` | release year (collections, year 0, first among equals), name |
| `subgroup` | collections last, then manufacturer, hardware type (not between collections), release year, name |

* Any non-empty value moves the `retropie` (or `retrobat`) system to the
  very end, after the collections (Batocera).
* The collections' metadata are Batocera's: manufacturer "Collections",
  hardware type "custom collection" (custom collections and the bundle)
  or "auto collection", year 0.
* The sort is stable (`std::sort` in Batocera); keys are computed once
  per system and sort.

### Collection files (C6)

* Lines starting with `#` and empty lines are skipped.
* A line not starting with `/` is relative to the storage root
  (`core::paths`, `root`: the parent of the home folder by default):
  `./x`, `x`, or `~/x` (home). Resolved without any `stat`.
* Files are written with ES's absolute paths, so that ES still reads
  them, unless `PortableCollections` is on: then paths under the root are
  written `./...`, under the home `~/...` (Batocera always writes them
  relative).

### Deleting a collection (C8)

`delete_custom_collection(name)` deletes `<name>.xcc` (a dynamic
collection) or `custom-<name>.cfg`, removes the name from
`CollectionSystemsCustom` and forgets the collection; `false` without such
a file. Unlike Batocera, the collection also leaves the displayed systems
and the bundle at once, its system and entries are deleted, and an edit
of it ends without saving (which would write the file again). The caller
then runs `load_enabled_list_from_settings`, `update_systems_list` and
reloads the views. Also added: `is_custom_collection(name)` and
`is_in_custom_collection(file, name)` (Batocera's `inInCustomCollection`).

### Also from Batocera

* Hidden systems (D28): with `HiddenSystemsShowGames` off, the games of
  the systems listed in `HiddenSystems` (`;`-separated) are not in the
  automatic collections (the random collection excepted).
* `mSystemsFromTheme`: during `updateSystemsList` the theme folders are
  scanned once (on first need) instead of once per enabled custom
  collection.

### Free when unused

| What | Cost when unused | Cost when used |
|---|---|---|
| Fixed declarations (10 rows) | ~1 KB of strings at start | none more |
| A Batocera automatic collection's system | none: created when enabled, or when the collection menu lists them (`get_auto_collection_systems`, the 10 fixed ones) | one `SystemData`: root folder, filter index, theme lookup (2-3 `stat`s, a parse if the theme has its folder) |
| Population | none (never populated while disabled; arcade collections skip non-arcade systems without listing them) | one pass over the games of the game systems per enabled collection (`get_files_recursive`), plus per member one collection entry (~200 B, plus a copy of the source metadata until B10, below) |
| Genre and arcade board declarations | none: the genre table is not loaded | added once, on the first enabled name that is not declared, or when the menus ask for every declaration (`get_auto_collection_decls`, `get_valid_new_collection_name`, `get_unused_systems_from_theme`): one genre table load (D6, lazy-once), ~100 rows (~10 KB) |
| Random collection | Batocera's collections are skipped unless a random map (`RandomCollectionSystemsAuto`...) gives them a count above 0: ES would populate each, to add none of its games | as ES |
| SORT SYSTEMS | `""`: ES's path | one sort per `updateSystemsList` (~50 systems) |
| C6 | absolute lines: none | `paths::get()` once per file with a relative line; string work per line, no `stat` |
| C9 | none | one theme folder scan per `updateSystemsList` (ES: one per custom collection) |

B10[^batocera] (collection entries sharing their source's metadata values
instead of a deep copy, ~10-50 MB saved for 20k scraped games in "all
games") needs `MetaDataList` values to become shared (`Rc<str>`, copy on
write) in `meta_data.rs`, used by `FileData::new_collection` and
`refresh_metadata` in `file_data.rs`: not done here (files of other
areas), listed in the follow-ups.

### Reference data (to be wired)

The `deps` module of `collection_system_manager.rs` holds the calls into
modules written in parallel; its non-test bodies are stubs (no genres, no
arcade boards, no light gun / wheel / trackball / spinner / vertical
game, cheevos supported everywhere, no system metadata) to be wired to:

| Function | Needs |
|---|---|
| `top_level_genres()` | `app::genres` (D6): the top-level genres (id, English name, localized name) |
| `game_has_genre(game, id)` | `app::genres`: Batocera's `genreExists(&metadata, id)` (a genre id of the game, or the parent of one) |
| `is_vertical_arcade_game`, `is_lightgun_game`, `is_wheel_game`, `is_trackball_game`, `is_spinner_game` | `core::mame_names` (D33, D34) or `FileData::is_*_game` |
| `is_cheevos_supported(system)` | `SystemData::isCheevosSupported` (H6) |
| `arcade_systems()` | `app::platform_id` (D32): `(board id, short name, long name)` |
| `system_metadata(system)`, `is_manufacturer_supported()` | `app::system_data` (D23) |

### Batocera differences

| Batocera | MiSTerStation | Why |
|---|---|---|
| A system for every declared collection at start (theme loaded only when enabled) | systems created when enabled or listed | free when unused (`SystemData::new` always loads the theme) |
| Genre declarations built at start | built on first need | the genre table is not loaded at start |
| Collection lines trimmed; lines starting with `0` skipped | only a trailing `\r` removed; `0...` lines read | ES keys may begin or end with spaces; the `0` test is a Batocera bug (it meant `'\0'`) |
| Relative paths always written | ES's absolute paths unless `PortableCollections` | ES compatibility |
| Empty genre / board collections bundled | not bundled either | "hidden when empty" |
| Bundle added after the automatic collections in every order | ES's place with `SortSystems` empty | ES's order |
| ES's collections reworked (favorites without `kodi`, `recent` sorted by hand, no random collection) | ES's collections unchanged | outside these features |
| Collections populated on a thread pool with `ThreadedLoading` | on the UI thread | `Rc`-based data, like ES's collections here |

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
* `getSystemsFromTheme` sets `ThemeSet` to the first theme set when the
  selected one is missing. (ES rescans the theme set for every enabled
  custom collection in `addEnabledCollectionsToDisplayedSystems`; during
  `updateSystemsList` it is now scanned once, as Batocera does.)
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
saving, and `getline` splitting. Batocera's features are tested with a
double of the reference data (`deps::TestDeps`): the content of each added
automatic collection and the players ranges, nothing created or loaded
for disabled collections (and the random collection leaving them alone
without a count), genre and arcade board declarations, content, hiding
when empty and bundling, a themed genre collection with a logo, the three
grouping states, comments and relative paths in collection files and
`PortableCollections`, deleting custom and dynamic collections, every
SORT SYSTEMS mode, and hidden systems.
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
[^features]: Inventory of Batocera EmulationStation features (C1-C4, C6, C8, C9, C11)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^batocera-csm]: Batocera CollectionSystemManager.cpp
[^batocera-filedata]: Batocera FileData.cpp
