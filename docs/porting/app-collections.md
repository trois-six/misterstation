---
type: Porting Notes
title: Collections (CollectionSystemManager, GuiInfoPopup, collection settings)
description: "Automatic, custom and dynamic collections: how ES's collection manager works in Rust, what Batocera adds (collections per genre and arcade board, filters, grouping, system sorts), and the ES bugs fixed."
tags: [porting, es-app, collections, favorites, custom-collections, dynamic-collections, random, info-popup, batocera, system-sort, menus]
status: draft
sources:
  - { id: es-csm, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/CollectionSystemManager.cpp, title: CollectionSystemManager.cpp }
  - { id: es-csm-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/CollectionSystemManager.h, title: CollectionSystemManager.h }
  - { id: es-popup, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiInfoPopup.cpp, title: GuiInfoPopup.cpp }
  - { id: es-simple-view, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/views/gamelist/ISimpleGameListView.cpp, title: ISimpleGameListView.cpp }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Settings.cpp, title: Settings.cpp }
  - { id: app-data, resource: /porting/app-data.md, title: App data model porting notes }
  - { id: es-filterindex, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/FileFilterIndex.cpp, title: FileFilterIndex.cpp }
  - { id: batocera-csm, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/CollectionSystemManager.cpp, title: Batocera CollectionSystemManager.cpp }
  - { id: batocera-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: Batocera FileData.cpp }
  - { id: batocera-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: Batocera GuiCollectionSystemsOptions.cpp }
  - { id: es-options, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: GuiCollectionSystemsOptions.cpp }
  - { id: sort-filter, resource: /porting/batocera-sort-filter.md, title: "Batocera sort, filter and search (CollectionFilter)" }
  - { id: b43-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: "Batocera 43.1 GuiCollectionSystemsOptions.cpp" }
---

# Collections

ES's automatic and custom collections, ported function by function on top
of [the data model](app-data.md)[^app-data], with Batocera's collections,
filters and system sorts added[^batocera-csm].

## Files

| ES | Rust |
|---|---|
| `CollectionSystemManager.{h,cpp}`[^es-csm][^es-csm-h] | `src/app/collection_system_manager.rs` |
| `guis/GuiInfoPopup.{h,cpp}`[^es-popup] | `src/app/guis/gui_info_popup.rs` |
| `guis/GuiCollectionSystemsOptions.{h,cpp}`[^es-options] | `src/app/guis/gui_collection_systems_options.rs`, and its `batocera` module for Batocera 43.1's menu |

Functions keep ES's names in snake_case; `get()->foo()` is the module
function `foo()`. From Batocera come `delete_custom_collection`,
`is_custom_collection`, `is_in_custom_collection`,
`is_dynamic_collection`, `get_collection_filter` and
`add_new_dynamic_collection`; `get_auto_collection_decls` is ours, for the
menus.

ES's settings keep their keys and defaults[^es-settings]. The added ones
are Batocera's `SortSystems`, `UseCustomCollectionsSystemEx`,
`HiddenSystems`, `HiddenSystemsShowGames` and `PortableCollections`.

## Design

* **State.** The manager's members are thread-local, and no borrow of them
  spans a call to another module: `FileData::get_children_list_to_display`
  reads this state and is itself reached from the views the manager calls.
* **Map entries.** ES passes pointers into its maps and sets `isPopulated`
  through them. Here `populate_entry` works on a copy of the entry and
  writes back that flag only, so that a nested update of the same entry is
  not lost.
* **Toggles are deferred.** ES toggles a game inside a view's Y
  handler[^es-simple-view], and the toggle calls back into that view.
  `toggle_game_in_collection` answers at once and does the work through
  `window::defer`, after the event. The other entry points call the views
  directly, so the view controller must not hold a view borrowed during a
  launch.
* **Clock.** `init()` reads the clock once: the double-press window starts
  at 0, and a clock that started with the first Y press would take it for
  the second.

## Messages

Batocera shows collection messages as notifications that stack, not as
ES's single popup, and so does MiSTerStation, with ES's texts and
durations, translated:

| Message | When | Duration |
|---|---|---|
| `Editing the '<NAME>' Collection. Add/remove games with Y.` | entering edit mode | 8 s |
| `Finished editing the '<NAME>' Collection.` | leaving it | 4 s |
| `Added '<game>' to '<NAME>'`, `Removed '<game>' from '<NAME>'` | each toggle | 4 s |
| `Press again to remove from '<NAME>'` | first Y on a favorite with `DoublePressRemovesFromFavs` | 1.5 s |
| `Failed creating '<NAME>' Collection. See log for details.` | the file could not be written | 8 s |

`GuiInfoPopup` itself is ported: a framed text at the top of the screen,
at most 90% x 20% of it, whose opacity rises and falls over its fade
times.

## Automatic collections

Batocera's are added to ES's four. They hold only games ES's automatic
collections would take, are enabled through ES's `CollectionSystemsAuto`,
and come after the game systems, by name.

| Name | Long name | Theme folder | Games |
|---|---|---|---|
| `2players`, `4players` | 2 players, 4 players | `auto-at2players`, `auto-at4players` | the players range contains 2, or 4 |
| `neverplayed` | never played | `auto-neverplayed` | `playcount` not above `"0"` |
| `retroachievements` | RetroAchievements | `auto-retroachievements` | `cheevosId` above 0, on a system that supports them |
| `arcade` | arcade | `arcade` | every game of the arcade systems |
| `vertical` | vertical arcade | `auto-verticalarcade` | vertical arcade games |
| `lightgun`, `wheel`, `trackball`, `spinner` | lightgun games... | `auto-lightgun`... | the games of each controller's database |

A range `"4"` means 1 to 4 players, so such a game is in both
collections[^batocera-filedata].

* **Per genre**: one collection per top-level genre, named `_<short>` with
  the theme folder `auto-<short>`, where `<short>` is the English name in
  lower case without spaces, `'`, `,`, `-` and `game`.
* **Per arcade board**: named `z<board>`, theme folder `<board>`
  (`cps1`), with the games whose `arcadesystemname` is that board.
* Both kinds are hidden while empty.

As in Batocera, automatic collections leave out the image viewer's files,
the extensions a system hides (`<system>.HiddenExt`) and, with
`HiddenSystemsShowGames` off, the games of hidden systems. A system that
is also a group gives only its own games, so none is listed twice. Hidden
games are members, but neither shown nor counted unless `ShowHiddenFiles`
([displayed list](batocera-launch.md)).

## Dynamic collections

A dynamic collection is a saved filter,
`~/.emulationstation/collections/<name>.xcc`
([sort and filter notes](batocera-sort-filter.md))[^sort-filter], enabled
like a custom collection. Its games are those the filter selects among
the systems it names (all when it names none), computed when it is
populated. A missing or invalid file gives an empty collection. A name
that has both a `.xcc` and a `custom-<name>.cfg` is a dynamic collection.
After its filter is edited, `recreate_collection` rebuilds it.

## Collection files

A custom collection is
`~/.emulationstation/collections/custom-<name>.cfg`, one full game path
per line.

* Empty lines and lines starting with `#` are skipped.
* A line that does not start with `/` is relative to the storage root
  (`core::paths`, the parent of the home folder by default); `~/x` is
  relative to the home.
* Absolute paths are written, so that ES can read the file. With
  `PortableCollections` on, `./...` and `~/...` are written instead, as
  Batocera always does.

`delete_custom_collection` deletes the file, forgets the collection and,
unlike Batocera, removes it from the screen at once. It also ends its
edit mode without saving, which would write the file again.

A Batocera theme can list the collections it styles in `collections.info`
at its root, one name per line. They count as themed and are offered
under CREATE FROM THEME.

## Grouping

`UseCustomCollectionsSystemEx` says which collections are folders of the
"collections" system (the bundle):

| Value | Custom collections | Genre and arcade board collections |
|---|---|---|
| `""` (default) | ES's `UseCustomCollectionsSystem`: on, those without a theme folder; off, none | the same, unless the theme has a logo for them |
| `"true"` | all | all, unless the theme has a logo for them |
| `"false"` | none | none |

## Sorting the systems

`SortSystems` is `manufacturer` by default on a Batocera installation, as
Batocera's. Elsewhere it is empty and `SortAllSystems` is off, so a
RetroPie or MiSTer home shows the order of `es_systems.cfg`, as ES does.

| Value | Order |
|---|---|
| `""` | ES's: game systems, custom collections, bundle, automatic collections, random |
| `""` on a Batocera installation | game systems as loaded, custom collections by name, automatic collections, bundle, random |
| `alpha`, any other value, or no system with metadata | game systems and custom collections by name, automatic collections, bundle, random |
| `manufacturer` | collections last, then manufacturer, year, name |
| `hardware` | collections last, then hardware type, name |
| `hardware-year` | collections last, then hardware type, year |
| `releaseDate` | year (collections count as year 0), name |
| `subgroup` | collections last, then manufacturer, hardware type, year, name |

* Any non-empty value puts `retropie` (or `retrobat`) at the very end.
* Collections have metadata too, which Batocera's themes read:
  manufacturer and hardware type "Custom collections" for the custom ones
  and the bundle, "Collections" for the others, year 0.
* The full names of the automatic collections and the bundle are
  translated; their declarations keep the English name, which is the key
  of ES's random collection settings.

## The settings menu

On a Batocera installation, GAME COLLECTION SETTINGS is Batocera 43.1's
menu[^b43-options]. Elsewhere it is ES's menu, with its look and its
input, plus Batocera's entries[^batocera-options]:

| Group | Rows |
|---|---|
| COLLECTIONS TO DISPLAY | SYSTEMS DISPLAYED (the unchecked ones go to `HiddenSystems`); AUTOMATIC GAME COLLECTIONS; COLLECTIONS PER GENRE; COLLECTIONS PER ARCADE SYSTEM (the boards that have games); CUSTOM GAME COLLECTIONS; DYNAMIC GAME COLLECTIONS; GROUPED SYSTEMS (the unchecked ones get `<system>.ungroup`); RANDOM GAME COLLECTION SETTINGS |
| CREATE CUSTOM COLLECTION | CREATE NEW EDITABLE COLLECTION, CREATE NEW DYNAMIC COLLECTION; FINISH EDITING instead while a collection is edited |
| OPTIONS | SORT SYSTEMS; SORT CUSTOM COLLECTIONS AND SYSTEMS; GROUP CUSTOM COLLECTIONS (UNTHEMED, NEVER, ALWAYS); SHOW SYSTEM NAME IN COLLECTIONS; SHOW PARENTHESIS IN COLLECTIONS; SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS; SHOW EMPTY SYSTEMS; DON'T SHOW GROUPS WITH ONLY ONE SYSTEM; GROUP GAME CLONES/VERSIONS and ASK WHICH VERSION TO LAUNCH ([versions of a game](batocera-versions.md)); PRESS (Y) TWICE TO REMOVE FROM FAVS./COLL.; ADD/REMOVE GAMES WHILE SCREENSAVER TO |

* A new collection takes its name from a popup, or from the theme's unused
  folders. An editable one enters ES's edit mode. A dynamic one opens its
  filter; made from a theme folder, it searches the folder's name.
* Collection settings refresh the collections, as in ES. The systems
  displayed, their grouping, the empty systems, the games of hidden
  systems and the single-system groups rebuild the systems and the views.
* GROUP CUSTOM COLLECTIONS replaces ES's GROUP UNTHEMED CUSTOM
  COLLECTIONS and shows ES's setting while Batocera's is empty.
* Lists are flat here; Batocera 43.1's menu has headers in them.

Batocera 43.1's menu has one automatic list, one custom list, and START ON
SYSTEM and START ON GAMELIST. It does not have ES's own rows (random
collection, sort custom collections, parenthesis, double press, screen
saver collection, finish editing); their settings keep their values. A
new editable collection opens its game list instead of the edit mode.

Batocera bugs fixed in both menus: SORT SYSTEMS and START ON SYSTEM are
saved only when the user changes them. Batocera saves the list's first
entry at every close when the current value is not offered, and forgets
the last system.

## Cost

| What | Unused | Used |
|---|---|---|
| Batocera's automatic collections | about 1 KB of declarations | a system and one pass over the games per enabled one, one entry per member |
| Genre and board collections | nothing; the genre table is not read | one table read, about 100 declarations |
| Dynamic collections | nothing (the folder is listed anyway) | one small file and one pass over the games of its systems |
| Sort and grouping | ES's path | one sort of the systems, one listing of the theme folder per update |
| Settings menu | nothing | one pass over the arcade games when it opens |

An entry shares its game's metadata and path until one of them changes
([data model](app-data.md#performance)).

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| Where in `CollectionSystemManager.cpp`[^es-csm] | In ES | Here |
|---|---|---|
| `populateCustomCollection` | the `\r` of a CRLF file stays: no game matches, and the next save empties the file | removed; other blanks are kept, since a name may end with a space |
| `saveCustomCollection` | truncated in place, write errors ignored | atomic; a failure is reported |
| `deleteCollectionFiles` | marks a copy to save: the deleted game stays in the file | marks the collection |
| `populateRandomCollectionFromCollections` | populates copies, which are populated again when enabled: games indexed twice | populates the map entries |
| `toggleGameInCollection` | the first press of a double press leaves the game out of its system's filter index | the game is put back |
| the same, removal | the entry leaves the index twice: counts drop by two | once |
| collection sorts | the default sort is applied at each load and refresh, so the chosen sort is lost at the next launch | the saved sort is applied; "recent" stays by last played, as in Batocera |
| `FileFilterIndex::resetIndex`[^es-filterindex] | clears copies: the bundle keeps the keys of removed collections | cleared |
| `trimCollectionCount` | reads the last element of an empty list | stops |
| `addRandomGames`, `updateCollectionFolderMetadata` | use a null game when filters hide them all | give up; empty media |
| `getSystemToView` before loading | uses a null bundle | returns the system |

## Differences from Batocera

| Batocera | MiSTerStation | Why |
|---|---|---|
| makes a system for every declared collection at start | only when enabled or listed | free when unused |
| trims collection lines, skips lines starting with `0` | removes only `\r`, reads them | names may have blanks; the `0` test meant `'\0'` |
| always writes relative paths | absolute, unless `PortableCollections` | ES reads the files |
| puts empty genre and board collections in the bundle | leaves them out | they are hidden when empty |
| reworks ES's collections (favorites without `kodi`, no random collection) | ES's own | compatibility |
| filters a dynamic collection over "all games", populated for it | over the game systems | no second copy of every game |
| may write a `custom-<name>.cfg` beside a `.xcc` | never | a bug: it turns into an editable collection |
| a favorite toggle reloads the source system's view twice | once | the second gave the same view, for an estimated 0.1 to 0.4 s with 20,000 games |

## Differences from ES

| ES | MiSTerStation | Why |
|---|---|---|
| `saveCustomCollection` and the folder descriptions follow a hash map's order | the collection's sorted order | Rust's map order changes at each run |
| `systemSort` with `std::sort` | a stable sort | same unless two names differ only by case |
| toggles run inside the event | after it | the view is borrowed |
| `recreateCollection` removes the games one by one from the first | from the last, the selected one at the end | ES's loop is quadratic: an estimated 7 s for 20,000 entries |
| `trimCollectionCount` rebuilds the displayed list, and shuffles the random collection, at each removal | once | quadratic too; same games for "recent", same distribution for a random one |
| sorts every collection at each refresh | skipped when already in order | same order |

## ES quirks kept

* `updateCollectionSystem` adds an empty declaration for each custom
  collection it updates. Its name then counts as reserved.
* `getValidNewCollectionName` removes the number of a name in use, not of a
  reserved one: the next try appends a second number.
* The double-press window starts at the first press, and runs even when
  the option is off.
* Folder descriptions compare ratings, players and dates as text
  (`"10" < "2"`); so does `playcount > "0"`.
* `getSystemsFromTheme` sets `ThemeSet` to the first theme when the
  selected one is missing.
* A `<system>` without `<theme>` counts as the theme folder `""`.
* `exitEditMode` keeps the last edited entry.
* `GuiInfoPopup` takes 0 as "not started": a first render at tick 0 starts
  it again.

[^es-csm]: CollectionSystemManager.cpp
[^es-csm-h]: CollectionSystemManager.h
[^es-popup]: GuiInfoPopup.cpp
[^es-simple-view]: ISimpleGameListView.cpp
[^es-settings]: Settings.cpp
[^app-data]: App data model porting notes
[^es-filterindex]: FileFilterIndex.cpp
[^batocera-csm]: Batocera CollectionSystemManager.cpp
[^batocera-filedata]: Batocera FileData.cpp
[^batocera-options]: Batocera GuiCollectionSystemsOptions.cpp
[^es-options]: GuiCollectionSystemsOptions.cpp
[^sort-filter]: Batocera sort, filter and search (CollectionFilter)
[^b43-options]: Batocera 43.1 GuiCollectionSystemsOptions.cpp
