---
type: Porting Notes
title: Collections (CollectionSystemManager, GuiInfoPopup, collection settings)
description: How ES's CollectionSystemManager and GuiInfoPopup map to MiSTerStation's Rust modules, with the singleton and re-entrancy design, Batocera's added collections, dynamic collections, grouping, system sorts, collection files, theme-declared collections and reorganized collection settings menu with their costs, the ES bugs fixed, the preserved quirks and the deliberate differences.
tags: [porting, es-app, collections, favorites, custom-collections, dynamic-collections, random, info-popup, batocera, system-sort, menus]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T11:58:55Z }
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
  - { id: batocera-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: Batocera GuiCollectionSystemsOptions.cpp }
  - { id: es-options, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: GuiCollectionSystemsOptions.cpp }
  - { id: sort-filter, resource: /porting/batocera-sort-filter.md, title: "Batocera sort, filter and search (CollectionFilter)" }
  - { id: b43-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: "Batocera 43.1 GuiCollectionSystemsOptions.cpp" }
---

# Collections: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md),
on top of [the data model](app-data.md)[^app-data]. Every function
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
| Batocera: `isDynamicCollection`, `CollectionSystemData::filteredIndex`, `reloadCollection` (dynamic) | `is_dynamic_collection(name)`, `get_collection_filter(name)` (kept beside the map), `recreate_collection` |
| Batocera: `addNewCustomCollection` of a `.xcc` | `add_new_dynamic_collection(name)` |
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

### Collection messages as Batocera's notifications

Owner's decision[^decisions]: the collection edit messages use
Batocera's notifications (stacked toasts,
`window::display_notification_message`) instead of ES's single info
popup. Batocera shows no `GuiInfoPopup` at all: its add / remove message
is a toast of 4 s[^batocera-csm], and it has no edit mode. Every ES popup
of the collections is a toast now, with ES's English text as the
translation key (`tr`, placeholders `{}`) and ES's duration:

| Message | When | Duration | Batocera |
|---|---|---|---|
| `Editing the '<NAME>' Collection. Add/remove games with Y.` | entering edit mode (`set_edit_mode`, not quiet) | 8 s | no edit mode; untranslated in its catalogs |
| `Finished editing the '<NAME>' Collection.` | leaving it (`exit_edit_mode`, not quiet; also when the edited collection is disabled) | 4 s | same |
| `Added '<game>' to '<NAME>'` / `Removed '<game>' from '<NAME>'` | ES's Y toggle and Batocera's named toggle (game menu, long X) | 4 s | same text and duration, translated |
| `Press again to remove from '<NAME>'` | first Y on a favorite with `DoublePressRemovesFromFavs` | 1.5 s (`DOUBLE_PRESS_DETECTION_DURATION`) | no double press |
| `Failed creating '<NAME>' Collection. See log for details.` | a new collection file could not be written (collection settings) | 8 s | no message |

ES's fade-in / fade-out times (500 ms, 100 / 200 ms for the double
press) give way to the toasts' own animation. A new message no longer
replaces the previous one: toasts stack, like Batocera's add / remove
messages. Cost: one queued message per action, one small toast texture
while it shows; nothing when no collection is edited. ES's
single-popup slot (`Window::setInfoPopup`) has no other caller, so the
window does not have it.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `populateCustomCollection` (`CollectionSystemManager.cpp:1028-1030`[^es-csm]) | `getline` keeps the `\r` of CRLF files: no entry matches, and the next save rewrites the file from the empty collection, losing every entry (Batocera study, A6[^batocera]) | one trailing `\r` is removed per line (not a full trim: keys may begin or end with spaces) |
| `saveCustomCollection` (`CollectionSystemManager.cpp:101-131`[^es-csm]) | the file is truncated in place (a power cut loses the collection), write errors are ignored | `write_file_atomic`; a failed write is reported like a failed open (same log, `false`) |
| `deleteCollectionFiles` (`CollectionSystemManager.cpp:326-338`[^es-csm]) | `needsSave` is set on the copy in `allCollections`: the deleted game stays in the custom collection file | set on the collection itself |
| `populateRandomCollectionFromCollections` (`CollectionSystemManager.cpp:894-916`[^es-csm]) | populates copies: the collections stay "not populated", are not kept up to date, and are populated again when enabled (their games indexed twice, the duplicates leaked) | the map entries are populated |
| `toggleGameInCollection`, favorites (`CollectionSystemManager.cpp:556-567`[^es-csm]) | a first press that only shows "Press again" returns with the game taken out of its system's filter index | the game is put back first |
| `updateCollectionSystem`, `populateAutoCollection`, `populateCustomCollection`, `recreateCollection` and the toggles (`CollectionSystemManager.cpp:292`, `:543`, `:650`, `:990`, `:1042`[^es-csm]) | a collection is sorted with its declaration's default sort at load and at every refresh (each launch, each favorite toggle): the sort the user chose is lost at the next launch; this port saves the chosen sort (Batocera's `<system>.sort`), applies it to the game systems at load and decorates the collections' names for it, so the collections contradicted the same feature elsewhere (owner's decision, 2026-11-29) | `collection_sort_type`: the sort saved for the collection when one is (`file_sorts::get_saved_system_sort_type`), else its default; "recent" always last played, descending, as Batocera's `sortLastPlayed` (Batocera sorts each displayed list with the saved sort). No reference test covers it. Tests: `a_saved_collection_sort_survives_launches_toggles_and_restarts`, `recent_keeps_its_last_played_order` |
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

`SortSystems`: Batocera's default `manufacturer` on a Batocera
installation; elsewhere `""` with ES's `SortAllSystems` off, ES's order
(owner's decision of 2026-11-11: a fresh RetroPie or MiSTer home lists
the systems in `es_systems.cfg`'s order, as ES). A saved value wins; the
installation's default is not written, and the menus show it
(`settings::added_default`).

| Value | Order |
|---|---|
| `""` | ES's: game systems, custom collections (ES's `SortAllSystems` applies), bundle, automatic collections, random |
| `""` on a Batocera installation | Batocera's: game systems as loaded, custom collections by name (no `SortAllSystems`, which Batocera does not have), automatic collections, bundle, random |
| `alpha`, any other value, or no system has metadata | game systems and custom collections by full name, automatic collections, bundle, random |
| `manufacturer` | collections last (custom before automatic), then manufacturer, release year, name |
| `hardware` | collections last, then hardware type, name |
| `hardware-year` | collections last, then hardware type, release year |
| `releaseDate` | release year (collections, year 0, first among equals), name |
| `subgroup` | collections last, then manufacturer, hardware type (not between collections), release year, name |

* The automatic collections and the bundle are named in the UI language
  (Batocera's `_("all games")`; English is ES's text): the system's full
  name only, the declaration keeps the English name (the key of ES's
  random collection settings); custom collections keep the user's name,
  genre collections their localized genre, arcade boards their name.
* Any non-empty value moves the `retropie` (or `retrobat`) system to the
  very end, after the collections (Batocera).
* The collections' metadata are Batocera's (`SystemData::new_collection`,
  also read by Batocera themes: `system.manufacturer`, the `manufacturer`
  feature, `system.sortedBy`, a grid's `groupBy`): manufacturer and
  hardware type "Custom collections" (custom collections and the bundle)
  or "Collections", year 0 (upstream dcb152c7; before, manufacturer
  "Collections" and hardware type "custom collection" or "auto
  collection"). The orders above are unchanged. A theme that tests
  `Collections` no longer matches the custom ones, as in Batocera.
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
* `populateAutoCollection`'s other rules[^batocera-csm]: the image
  viewer's files (`imageviewer` platform) and the extensions hidden from a
  system's lists (`<system>.HiddenExt`, D24) are not in the automatic
  collections, and a system that is also a group (its root holds its
  child systems' folders) gives only its own games, so a child system's
  games are not listed twice. Hidden games (F13) are in the collections,
  as in Batocera, but neither shown nor counted unless `ShowHiddenFiles`
  ([displayed list](batocera-launch.md)). Cost: one settings
  lookup per system when a collection is populated, one extension compare
  per game when the system has hidden extensions.
* `mSystemsFromTheme`: during `updateSystemsList` the theme folders are
  scanned once (on first need) instead of once per enabled custom
  collection.

### Dynamic collections (C5)

A dynamic collection is a saved filter,
`~/.emulationstation/collections/<name>.xcc` (`CollectionFilter`, see the
sort and filter notes[^sort-filter]); its games are those the filter
selects, computed when it is populated.

* The listing of the collections folder gives the `.xcc` files (their
  stem is the name) with the `custom-<name>.cfg` ones; a name with both
  files is a dynamic collection. They are enabled like any custom
  collection, in `CollectionSystemsCustom`.
* Population (Batocera's `populateCustomCollection` with a
  `filteredIndex`): the filter is read again from its file, then every
  game the "all games" collection would hold
  (`includeFileInAutoCollections`) of the systems it is limited to (all
  when none) is indexed into the filter (the keys its editor offers) and
  added when the filter shows it; the games of hidden systems stay out
  unless `HiddenSystemsShowGames`. Sorted by the custom collections'
  default sort, with the folder metadata of the others. A missing or
  invalid file gives an empty collection.
* After editing a filter: save it (`CollectionFilter::save`) and call
  `recreate_collection(system)` (Batocera's `reloadCollection`).
* `delete_custom_collection` forgets the filter too.
* Batocera bug fixed: a dynamic collection whose game was deleted or
  edited got a `custom-<name>.cfg` written next to its `.xcc` (an
  editable collection at the next start, with the games of the moment);
  `save_custom_collection` writes nothing for a dynamic collection.
* Lean: Batocera evaluates the filter over the "all games" collection,
  populating it first when it is not enabled (an entry per game); here
  the filter goes over the game systems' own games and skips the systems
  it is not limited to. Batocera tests whether `<name>.xcc` exists for
  every custom collection it creates; here the folder listing (or the
  menu that wrote it) tells, without a `stat`.

### Theme-declared collections (C10)

A Batocera theme lists the collections it styles in `collections.info`
at its root, one name per line (empty lines and lines starting with `#`,
`;` or `/` skipped). These names join the theme's folders: they can be
created "from the theme" (`get_unused_systems_from_theme`) and count as
themed (`theme_folder_exists`: such a custom collection is not bundled
as an unthemed one). The file is read only when the listing of the theme
folder, which the theme scan makes anyway, shows it.

### The collection settings menu (C13, D25, D28, D29)

On a Batocera installation the menu is Batocera 43.1's (see "Batocera
43.1's menu" below); elsewhere `GuiCollectionSystemsOptions` keeps ES's look, input (B applies the
settings and closes) and options (random collection, system name and
parenthesis in collections, double press, screensaver collection, sort
all systems), and gains Batocera's entries in Batocera's
order[^batocera-options][^es-options], under group headers that only show
when the theme styles groups:

| Group | Rows |
|---|---|
| COLLECTIONS TO DISPLAY | SYSTEMS DISPLAYED (D28: the game systems; the unchecked ones are written to `HiddenSystems`, `;`-separated); AUTOMATIC GAME COLLECTIONS; COLLECTIONS PER GENRE (C3); COLLECTIONS PER ARCADE SYSTEM (C4, only the boards whose games exist); CUSTOM GAME COLLECTIONS (editable); DYNAMIC GAME COLLECTIONS (C5, when there are some); GROUPED SYSTEMS (D25, when there are groups: the systems of each group; the unchecked ones get `<system>.ungroup`); RANDOM GAME COLLECTION SETTINGS |
| CREATE CUSTOM COLLECTION | CREATE NEW EDITABLE COLLECTION, CREATE NEW DYNAMIC COLLECTION (ES's FINISH EDITING row instead while a collection is edited) |
| OPTIONS | SORT SYSTEMS (C11: NO, ALPHABETICALLY, and the metadata sorts when the systems have metadata); SORT CUSTOM COLLECTIONS AND SYSTEMS (ES); GROUP CUSTOM COLLECTIONS (C9: UNTHEMED, NEVER, ALWAYS); SHOW SYSTEM NAME IN COLLECTIONS and SHOW PARENTHESIS IN COLLECTIONS (ES); SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS; SHOW EMPTY SYSTEMS (D29, `LoadEmptySystems`); DON'T SHOW GROUPS WITH ONLY ONE SYSTEM (`HideUniqueGroups`); PRESS (Y) TWICE TO REMOVE FROM FAVS./COLL. (ES); ADD/REMOVE GAMES WHILE SCREENSAVER TO (ES; editable collections only) |

* Creating a collection: without an unused theme folder, the name popup;
  otherwise a menu with ENTER NAME and the theme's unused folders and
  declared collections (CREATE FROM THEME). An editable collection is
  created as in ES (saved, enabled, edit mode, system view); a dynamic
  one gets a `.xcc` (from a theme folder, its filter searches the
  folder's name in upper case; from a name, it starts empty: every game),
  is enabled and shown.
* Applying: the collection settings refresh the collections as in ES
  (also on a SORT SYSTEMS or GROUP CUSTOM COLLECTIONS change); the
  systems displayed, the grouping, the games of hidden systems, the empty
  systems and the single-system groups reload the systems (Batocera's
  `reloadSystems`: the menus closed, the view controller, the collection
  manager and the systems built again, right after the event).
* GROUP CUSTOM COLLECTIONS replaces ES's GROUP UNTHEMED CUSTOM
  COLLECTIONS switch: with `UseCustomCollectionsSystemEx` empty it shows
  ES's `UseCustomCollectionsSystem` (on: UNTHEMED, off: NEVER); it is
  written only when changed, and UNTHEMED also turns ES's switch on.
* Deviations: Batocera's option lists have group headers in their popup
  (systems by manufacturer, automatic collections by kind, groups); this
  menu keeps each kind in a list of its own and GROUPED SYSTEMS flat
  (Batocera 43.1's menu, above, has the grouped lists). START ON SYSTEM and START ON GAMELIST (C12)
  stay in ES's UI settings menu. CREATE NEW DYNAMIC COLLECTION with a
  name opens the new collection's filter editor at once, as Batocera (see
  the [integration pass](batocera-integration.md)).
* Cost: nothing until the menu opens; then the declarations (the genre
  table on first need, as before), one pass over the games of the arcade
  systems when arcade board collections exist, one theme scan for the
  unused folders (as ES), the group lists from the system vector.
* Batocera bug fixed (all platforms): SORT SYSTEMS without system
  metadata does not offer the default `manufacturer`, so it showed NO
  (the list's first entry) and every close saved `""` and reloaded the
  systems, re-sorting the carousel. Only a change from the choice shown
  when the menu opened is saved.

#### Batocera 43.1's menu

`gui_collection_systems_options::open` (GAME COLLECTION SETTINGS) shows,
on a Batocera installation, Batocera 43.1's
`GuiCollectionSystemsOptions`[^b43-options], a settings menu (`GuiSettings`:
BACK button, B closes and saves) from `gui_collection_systems_options::batocera`:

| Group | Rows |
|---|---|
| COLLECTIONS TO DISPLAY | SYSTEMS DISPLAYED (grouped by manufacturer in its popup when the systems are sorted by manufacturer or by manufacturer and type); AUTOMATIC GAME COLLECTIONS (one list, its popup grouped: AUTOMATIC COLLECTIONS, PER GENRE, ARCADE SYSTEMS with games); CUSTOM GAME COLLECTIONS (when there are some: EDITABLE COLLECTIONS then DYNAMIC COLLECTIONS in one list); GROUPED SYSTEMS (when there are groups, each group a header in its popup) |
| CREATE CUSTOM COLLECTION | CREATE NEW EDITABLE COLLECTION, CREATE NEW DYNAMIC COLLECTION |
| OPTIONS | SORT SYSTEMS; START ON SYSTEM (NONE, RESTORE LAST SELECTED, the visible systems, grouped as above); START ON GAMELIST; GROUP CUSTOM COLLECTIONS; SHOW SYSTEM NAME IN COLLECTIONS; SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS; SHOW EMPTY SYSTEMS; DON'T SHOW GROUPS WITH ONLY ONE SYSTEM |

* Closing: the systems displayed, the grouping, the games of hidden
  systems, the empty systems and the single-system groups reload the
  systems; SORT SYSTEMS, GROUP CUSTOM COLLECTIONS, SHOW SYSTEM NAME and
  the enabled collections reload the collections and the views.
* An editable collection is created, enabled, its file written, the
  menus closed and its game list shown (Batocera; ES's menu enters the
  edit mode instead). A dynamic collection as in ES's menu.
* Not offered there (not in Batocera 43.1's): RANDOM GAME COLLECTION
  SETTINGS, SORT CUSTOM COLLECTIONS AND SYSTEMS, SHOW PARENTHESIS IN
  COLLECTIONS, PRESS (Y) TWICE TO REMOVE FROM FAVS./COLL., ADD/REMOVE
  GAMES WHILE SCREENSAVER TO, FINISH EDITING, UPDATE GAMELISTS (Windows
  only in Batocera); their settings keep their values.
* Batocera bugs fixed: SORT SYSTEMS and START ON SYSTEM save only a
  change from the choice shown when the menu opened (a value the list
  does not offer, such as the default sort without system metadata or a
  hidden start system, was replaced by the first entry at every close,
  reloading the views); START ON SYSTEM forgot the last system
  (`LastSystem`) at every close, now only when it changes. NEVER and
  ALWAYS are translated (Batocera's are not).
* Kept from the menu elsewhere: GROUP CUSTOM COLLECTIONS shows ES's
  `UseCustomCollectionsSystem` while Batocera's setting is empty.
* Cost: as the menu elsewhere; the manufacturers are read only when the
  lists are grouped by them (the system sort read them already).


### Free when unused

| What | Cost when unused | Cost when used |
|---|---|---|
| Fixed declarations (10 rows) | ~1 KB of strings at start | none more |
| A Batocera automatic collection's system | none: created when enabled, or when the collection menu lists them (`get_auto_collection_systems`, the 10 fixed ones) | one `SystemData`: root folder, filter index, theme lookup (2-3 `stat`s, a parse if the theme has its folder) |
| Population | none (never populated while disabled; arcade collections skip non-arcade systems without listing them) | one pass over the games of the game systems per enabled collection (`get_files_recursive`), plus per member one collection entry (~200 B; its metadata and path are shared with the source game, B10 below) |
| Genre and arcade board declarations | none: the genre table is not loaded | added once, on the first enabled name that is not declared, or when the menus ask for every declaration (`get_auto_collection_decls`, `get_valid_new_collection_name`, `get_unused_systems_from_theme`): one genre table load (D6, lazy-once), ~100 rows (~10 KB) |
| Random collection | Batocera's collections are skipped unless a random map (`RandomCollectionSystemsAuto`...) gives them a count above 0: ES would populate each, to add none of its games | as ES |
| SORT SYSTEMS | `""`: ES's path | one sort per `updateSystemsList` (~50 systems) |
| C6 | absolute lines: none | `paths::get()` once per file with a relative line; string work per line, no `stat` |
| C9 | none | one theme folder scan per `updateSystemsList` (ES: one per custom collection) |
| C5 dynamic collections | no `.xcc`: nothing (the folder listing ES does anyway) | per enabled one, one small XML read and one pass over the games of its systems, an entry per member; its filter's index |
| C10 `collections.info` | no file: nothing (seen in the theme listing) | one small read per theme scan |
| Collection settings menu | nothing | see above |

B10[^batocera]: a collection entry shares its source game's metadata
storage (copy on write, `MetaDataList`), its path (`Rc<str>`) and, as its
key in the collection's root folder, a slice of that path, instead of
copies. ES's semantics are kept exactly: `CollectionFileData`'s
`metadata = mSourceFileData->metadata` is a copy, refreshed by
`refreshMetadata()`; here each list still behaves as its own copy (a
change to the source is seen by the entry only after `refreshMetadata`,
a change to the entry never reaches the source), only the bytes are
shared until one of them changes. Measured with "all games" and 8,050
games (`large-startup`), see the [data model](app-data.md)'s
"Performance".

### Reference data

The arcade and controller traits now come from `FileData`'s cached
flags; see the [integration pass](batocera-integration.md). The named toggle
(`toggle_game_in_collection_named`) and the views notified only when
made are described there too.

The `deps` module of `collection_system_manager.rs` holds the calls into
modules written in parallel; its non-test bodies are wired (the tests swap
in fakes) to:

| Function | Needs |
|---|---|
| `top_level_genres()` | `app::genres` (D6): the top-level genres (id, English name, localized name) |
| `game_has_genre(game, id)` | `app::genres`: Batocera's `genreExists(&metadata, id)` (a genre id of the game, or the parent of one), on `genre_filter_ids` (the ids derived from the genre text without writing them, as the genre filter does) |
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
| Bundle added after the automatic collections in every order | ES's place with `SortSystems` empty, except on a Batocera installation | ES's order |
| ES's collections reworked (favorites without `kodi`, `recent` sorted by hand, no random collection) | ES's collections unchanged | outside these features |
| Collections populated on a thread pool with `ThreadedLoading` | on the UI thread | `Rc`-based data, like ES's collections here |
| Dynamic collections evaluated over "all games" (populated for them) | over the game systems | no "all games" copy for them |
| A dynamic collection could be written as a `custom-<name>.cfg` | never | Batocera bug |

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
| `populateAutoCollection` calls `includeFileInAutoCollections` for every game, whose `getName() != "kodi"` looks the system's `ShowFilenames` up and copies the name | the system's `ShowFilenames` looked up once per system, the name compared in place (`FileData::has_name`, tested against `getName()`) | same games; 1.5 k instructions per game and collection: 55 M of the main thread's start-up with 20,010 games and "all games" and favorites on (wave 6, phase B) |
| Batocera's named favorite toggle (`toggleGameInCollection`) tells the source system's view the game changed after `refreshCollectionSystems`, which already told it when the favorites collection added the game | told once: `refresh_collection_systems` returns whether it told the view, the toggle tells it only otherwise | nothing of the source system changes in between, so the second reload gave the same view; it rebuilt a whole view (display list, view-type scan, populate: estimated 0.1-0.4 s for a 20,000-game system on the DE10-Nano) |
| `updateCollectionSystem` sorts every populated collection at each refresh (each launch, each favorite toggle) | the same sort, skipped when the list is already in order (`file_sorts::is_in_order`, see the [data model](app-data.md)) | same order; "all games" at 20,000 games is re-sorted after each launch, mostly unchanged (the sort itself, 286k comparisons: 35-50 ms estimated, saved; the keys are still built) |
| `recreateCollection` removes the first child by file name until none is left | the children taken from a copy, the last first, the view's selected game last | ES's loop is quadratic (the first entry of a map, its search in the folder, the view's cursor moving to a neighbour at each removal: 1.7 s for 10,000 entries and 7 s for 20,000 with the view made, 0.6 s without, estimated); the view ends the same (empty, or as it was when it did not show them). ES's order (by file name) was already not kept (a hash map) |
| `trimCollectionCount` makes the displayed list and the displayed games again after each removal, and shuffles the random collection before each one | both made once, the random collection shuffled once | quadratic: 0.35 s for 1,000 games played (estimated, DE10-Nano); same games removed for "recent"; for a random collection the same distribution (each removed game uniformly among those left), drawn differently |
| `setInfoPopup(new GuiInfoPopup(...))` for the edit mode, add / remove, double press and creation failure messages | Batocera's notifications (toasts), same texts and durations, translated | owner's decision (see "Collection messages as Batocera's notifications") |

## Verification

`cargo test` runs characterization tests on fixture systems built on
temporary ROM folders with a view controller double: declarations and
folder creation, auto collections content and order (kodi and non-game
systems excluded, favorites keeping kodi, last played descending),
async loading, last played trimming to 50 on load and after a launch,
favorites following metadata changes and removals through the view,
custom collection files (loading with missing games, CRLF line endings,
non-collection files ignored, bundling, edit mode toasts (texts and durations), toggles,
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
SORT SYSTEMS mode, and hidden systems; dynamic collections (listing,
both files, population limited to systems or by text, hidden systems,
no `.cfg` written, edited and recreated, invalid file, deletion, a new
one), and `collections.info`. The collection settings menu is tested
for its rows (ES's and Batocera's lists, sort entries, grouping value),
editing, applying without refresh, refreshing on collection settings,
reloading on system list changes (hidden systems, grouping, empty
systems), the creation menus and popups, and a dynamic collection
created from a theme folder.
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
[^batocera-options]: Batocera GuiCollectionSystemsOptions.cpp
[^es-options]: GuiCollectionSystemsOptions.cpp
[^b43-options]: Batocera 43.1 GuiCollectionSystemsOptions.cpp
[^sort-filter]: Batocera sort, filter and search (CollectionFilter)
