---
type: Porting Notes
title: App data model (FileData, SystemData, Gamelist, MetaData, sorts, filters, UI mode)
description: How ES's FileData, SystemData, Gamelist, MetaData, FileSorts, FileFilterIndex, PlatformId and UIModeController map to MiSTerStation's Rust modules, with the ownership design, the launch hook, the ES bugs fixed, preserved quirks and deliberate differences.
tags: [porting, es-app, filedata, systemdata, gamelist, metadata, sort, filter, uimode, launch, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T14:00:00Z }
sources:
  - { id: es-filedata, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.cpp, title: FileData.cpp }
  - { id: es-filedata-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.h, title: FileData.h }
  - { id: es-systemdata, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp, title: SystemData.cpp }
  - { id: es-systemdata-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.h, title: SystemData.h }
  - { id: es-gamelist, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/Gamelist.cpp, title: Gamelist.cpp }
  - { id: es-metadata, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/MetaData.cpp, title: MetaData.cpp }
  - { id: es-filesorts, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileSorts.cpp, title: FileSorts.cpp }
  - { id: es-filterindex, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileFilterIndex.cpp, title: FileFilterIndex.cpp }
  - { id: es-platformid, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/PlatformId.cpp, title: PlatformId.cpp }
  - { id: es-uimode, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/UIModeController.cpp, title: UIModeController.cpp }
  - { id: es-viewcontroller, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/ViewController.cpp, title: ViewController.cpp }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: es-systems-md, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/SYSTEMS.md, title: SYSTEMS.md }
  - { id: es-gamelists-md, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/GAMELISTS.md, title: GAMELISTS.md }
  - { id: libstdcxx-algo, resource: https://github.com/gcc-mirror/gcc/blob/releases/gcc-12/libstdc%2B%2B-v3/include/bits/stl_algo.h, title: libstdc++ stl_algo.h (std::stable_sort) }
  - { id: mister, resource: /MISTER.md, title: MiSTerStation on MiSTer FPGA }
  - { id: core-utils, resource: /porting/core-utils.md, title: Core utilities porting notes }
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
---

# App data model: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md).
Every function is ported in ES's order with ES's comments and log
messages; quirks are kept and marked `// ES quirk:` in the code.

## Files

| ES | Rust |
|---|---|
| `es-app/src/FileData.{h,cpp}`[^es-filedata][^es-filedata-h] | `src/app/file_data.rs` |
| `es-app/src/SystemData.{h,cpp}`[^es-systemdata][^es-systemdata-h] | `src/app/system_data.rs`, tests in `src/app/system_data/tests.rs` |
| `es-app/src/Gamelist.{h,cpp}`[^es-gamelist] | `src/app/gamelist.rs` |
| `es-app/src/MetaData.{h,cpp}`[^es-metadata] | `src/app/meta_data.rs` |
| `es-app/src/FileSorts.{h,cpp}`[^es-filesorts] | `src/app/file_sorts.rs` |
| `es-app/src/FileFilterIndex.{h,cpp}`[^es-filterindex] | `src/app/file_filter_index.rs` |
| `es-app/src/PlatformId.{h,cpp}`[^es-platformid] | `src/app/platform_id.rs` |
| `es-app/src/views/UIModeController.{h,cpp}`[^es-uimode] | `src/app/views/ui_mode_controller.rs` |

## Ownership

| ES | Rust |
|---|---|
| `FileData*` | `FileDataRef = Rc<FileData>` |
| `mParent`, `mSystem` | `Weak` links (no reference cycle: folders own children, systems own their root) |
| `metadata` (public member) | `pub metadata: RefCell<MetaDataList>` |
| `mChildren`, `mChildrenByFilename`, `mFilteredChildren`, `mSortDesc` | a boxed `FolderData`, allocated for folders only; games return a shared empty list |
| `SystemData*` | `SystemDataRef = Rc<SystemData>`; theme, filter index and shuffled games behind `RefCell` |
| `SystemEnvironmentData*` | `Rc<SystemEnvironmentData>` (immutable once built), plus the MiSTer `mister` field |
| `SystemData::sSystemVector` | thread-local; `system_vector()` (snapshot) / `with_system_vector(f)` |
| `sSystemVectorShuffled`, `sURNG` (`std::ranlux48`) | thread-local; `with_urng(f)` gives the `StdRng` to `shuffle` with |
| `delete file` | `FileData::destroy()`: unlink from the parent, remove a game from its system's filter index, clear a folder's children |
| `delete system` | `SystemData::destroy()` (save on exit, delete the root) then drop the `Rc` |
| `FileFilterIndex* getIndex()` | `get_index() -> &RefCell<FileFilterIndex>` |
| `UIModeController::getInstance()->foo()` | `ui_mode_controller::foo()` (thread-local singleton) |

Methods that need an `Rc` of themselves take `self: &Rc<Self>`
(`add_child`, `get_source_file_data`, `launch_game`, `destroy`).
Accessors returning ES references return `Ref`s for the child lists
(`get_children`, `get_children_by_filename`,
`get_children_list_to_display`) and owned `String`s for names and paths
built on demand (`get_name`, `get_thumbnail_path`, ...). Do not keep a
`get_children_list_to_display()` borrow across a call that may display the
same folder again: clone it.

### CollectionFileData

`CollectionFileData` is not a separate type: `FileData` carries an optional
`CollectionData` part (source file, cached collection name, dirty flag),
created by `FileData::new_collection(file, system)`. The four virtual
overrides check it the way a virtual call would dispatch:

| ES virtual | `FileData` | `CollectionFileData` |
|---|---|---|
| `getName()` | metadata `name` | source name, without parentheses unless `CollectionsShowParenthesisData`, plus ` [SYSTEM]` when `CollectionShowSystemInfo`; cached until `refreshMetadata()` |
| `refreshMetadata()` | no-op | copy the source metadata, mark the name dirty |
| `getSourceFileData()` | itself | the source |
| `getKey()` | file name | full path |

`is_collection_file_data()` tells them apart. `getSystemName()` (a
`mSystemName` field in ES) is computed: the system name, or the source's
for a collection entry.

## FileData

| ES | Rust |
|---|---|
| `enum FileType` / `FileChangeType` | `FileType::{Game=1, Folder=2, Placeholder=3}` (`mask()` for type masks), `FileChangeType` |
| `fileTypeToString` / `stringToFileType` | not ported: declared in `FileData.h`, defined nowhere in ES |
| `getDisplayName`, `getCleanName`, `isArcadeAsset` | same names (MAME names for `arcade` / `neogeo` platforms) |
| `getThumbnailPath`, `getVideoPath`, `getMarqueePath`, `getImagePath` | same names, `String` |
| `getChildrenListToDisplay` | calls `collection_system_manager::get_system_to_view` (stub contract) |
| `getFilesRecursive(mask, displayedOnly)` | `get_files_recursive(mask, displayed_only)` (one output vector instead of per-level copies) |
| `sort(SortType)`, `getSortDescription` | same names |
| `launchGame(Window*)` | `launch_game()`; `launch_command()` exposes the `%ROM%` expansion |
| `getSortTypeFromString` | `get_sort_type_from_string` |

### launchGame and the platform hook

The sequence is ES's: log, AudioManager / VolumeControl / InputManager
deinit, `Window::deinit`, expansion of `%ROM%` (escaped path),
`%BASENAME%` (stem) and `%ROM_RAW%` (raw path), `game-start` event with
`rom, basename, name`, `runSystemCommand`, warning with the raw `system()`
status, `game-end` event, `Window::init`, InputManager and VolumeControl
init, `normalizeNextUpdate`, then `playcount + 1` and `lastplayed = now`
on the source file, `refreshCollectionSystems(source)` and the source
system's `onMetaDataSavePoint`. ES's `onFileChanged` and cursor restore
happen in `ViewController::launch`[^es-viewcontroller], not here. ES at
this commit has no `%SYSTEM%` tag.

What SDL does inside ES's deinit/init calls is the platform's job here,
behind `file_data::launch_platform`:

* `es_main` registers one `LaunchPlatform` with `launch_platform::set`.
* `release(events, for_core)` is called right after `InputManager::deinit`
  (whose shut-down event source it receives) and `Window::deinit`: drop
  the display platform; with `for_core`, also `FbOwner::release_for_core()`.
* `reacquire(for_core)` is called right before `Window::init`: with
  `for_core`, `FbOwner::acquire()` first; then recreate the platform so
  `Window::init` finds its display, and return the event source handed to
  `InputManager::init`.
* With no platform registered, the old event source is handed back to
  `InputManager::init` unchanged.

MiSTer mode applies when the system has a `<mister>` spec and
`mister::framebuffer::is_mister()` holds: `runSystemCommand` is replaced
by `mister::launcher::launch` + `wait_until_menu`, following
[the MiSTer lifecycle](/MISTER.md)[^mister]. Everything else (events,
deinit/init, metadata) is identical, except that `playcount` /
`lastplayed` are only updated when the core started.

Integration markers left for the audio port (comments, not code):

```rust
// INTEGRATION(audio): AudioManager::getInstance()->deinit();
// INTEGRATION(audio): VolumeControl::getInstance()->deinit();
// INTEGRATION(audio): VolumeControl::getInstance()->init();
```

ES never calls `AudioManager::init()` here (it is initialized again on the
next sound), so there is no fourth marker.

## SystemData

| ES | Rust |
|---|---|
| `SystemData(name, fullName, envData, themeFolder, CollectionSystem)` | `SystemData::new(...) -> SystemDataRef` |
| `getRootFolder`, `getName`, `getFullName`, `getStartPath`, `getExtensions`, `getThemeFolder`, `getSystemEnvData`, `getPlatformIds`, `hasPlatformId`, `getTheme` | same names |
| `getGamelistPath`, `hasGamelist`, `getThemePath`, `getGameCount`, `getDisplayedGameCount` | same names |
| `loadConfig(Window*)` | `load_config(window: bool)` (whether to render the loading screen) |
| `writeExampleConfig`, `getConfigPath`, `deleteSystems` | same names; the example text is byte-identical |
| `isVisible`, `getNext`, `getPrev`, `getRandomSystem`, `getRandomGame`, `setShuffledCacheDirty` | same names |
| `loadTheme` (with `system.name`, `system.theme`, `system.fullName`) | `load_theme` |
| `onMetaDataSavePoint`, `writeMetaData` | same names (`write_meta_data` is `pub(crate)`) |
| — | `get_mister_spec()`: the system's `<mister>` element |

`loadSystem` reads `name`, `fullname`, `path`, `defaultCore` (unused, as
in ES), `extension`, `command`, `platform` and `theme` with pugixml's text
rules (`child(name).text()`: the first PCDATA or CDATA child, whitespace-only
text being dropped by `parse_default`), plus `<mister>` through
`MisterSpec::from_system_node`. An invalid `<mister>` is logged and
ignored; the system keeps working with its `<command>`[^es-systems-md].

### Threaded loading

ES loads each system on a `ThreadPool` worker when `ThreadedLoading` is
set and there are more than 2 cores (never on the DE10-Nano). Here too:
`ThreadedLoader` reads the `<system>` elements on the main thread, each
worker runs `loadSystem` and builds the complete `Rc` graph of its system
(system, environment, file tree, theme), and the main thread collects the
graphs in file order once the pool is done. The graphs cross threads in a
`LoadedSystem` wrapper (`unsafe impl Send`): sound because a freshly
loaded system is a closed graph referenced from nowhere else, moved as a
whole through a mutex. ES queues `loadCollectionSystems(true)` on the pool;
collection systems are `Rc`-based, so it runs on the main thread while the
workers load.

## Gamelist

| ES | Rust |
|---|---|
| `parseGamelist(SystemData*)` | `parse_gamelist(&SystemDataRef)` |
| `updateGamelist(SystemData*)` | `update_gamelist(&SystemData)` |
| `waitForGamelistWrites()` | `wait_for_gamelist_writes()` |
| `findOrCreateFile`, `addFileDataNode` | private, same logic |

`es_systems.cfg` and `gamelist.xml` are read with the pugixml port
(`core::utils::pugixml::XmlDocument::load_file`), so every file ES loads
loads here (control characters and references to them in scraped
descriptions, text after `</gameList>`, other encodings) and every error
has pugixml's description. `updateGamelist` re-reads the file into
the XML writer's round-trip tree (`Document`, also loaded through the
pugixml port), removes the `<game>` /
`<folder>` entries whose resolved path is a changed file, appends the new
entries (metadata in declaration order, paths made relative with `./` or
`~/`), and writes it back: unknown tags and entries of files that are not
loaded are kept byte-for-byte as pugixml would write them[^es-gamelists-md]. With
`AsyncFileIO` the document is serialized on the calling thread and written
by a spawned thread; `wait_for_gamelist_writes` joins them. A rewritten
entry keeps the unknown elements and attributes of the entry it replaces,
and the file is replaced atomically, in order (see "ES bugs fixed").

`main.cpp` calls `waitForGamelistWrites()` before `deleteSystems()`[^es-main];
ES's pending `std::future`s still block at exit, Rust threads do not:
`es_main` must call `wait_for_gamelist_writes()` again after
`SystemData::delete_systems()`.

## MetaData

| ES | Rust |
|---|---|
| `MetaDataType`, `MetaDataDecl`, `MetaDataListType` | `MetaDataType::Md*`, `MetaDataDecl`, `GameMetadata` / `FolderMetadata` |
| `getMDDByType` | `get_mdd_by_type` (folder `releasedate` default computed from `BLANK_DATE` on first use) |
| `MetaDataList::createFromXML(type, node, relativeTo)` | `create_from_xml(type, pugixml::XmlNode, relative_to)` |
| `appendToXML(parent, ignoreDefaults, relativeTo)` | `append_to_xml(&mut Element, ...)` |
| `set`, `get`, `getInt` (`atoi`), `getFloat` (`atof`), `wasChanged`, `resetChangedFlag`, `getType`, `getMDD` | same names; `get_opt` added (`None` where `get` panics like `std::map::at`) |

Values are stored in declaration order rather than in a `std::map`, and a
value equal to its default borrows the declaration's string: same
behavior, a fraction of the memory per game. Keys outside the
declarations are kept in a side list. ES at this commit has no
`isDefault` / `getTime`.

## FileSorts

`SORT_TYPES` is ES's table of 20 sort types; `Comparator` names ES's
comparator functions (`compare_name`, `compare_rating`, ...), which are
ported line by line. `FileData::sort` computes each file's comparison key
once (upper-cased name with leading articles stripped, rating, ...) and
sorts with a port of libstdc++'s `std::stable_sort`[^libstdcxx-algo]
(chunked insertion sort, buffered merges, adaptive final merge).
Descending sorts are ES's `stable_sort(rbegin, rend)`: reverse, sort,
reverse. The order is identical to ES's, including for
`compareTimesPlayed`, which is not a strict weak ordering when folders and
games are mixed; the tests check every sort type against the ES-style
comparators.

There is no "favorites first" sorting in ES at this commit.

## FileFilterIndex

The `FilterDataDecl` pointers into the index become one state per filter
type (`all_index_keys`, `is_filtered_by`, `current_filtered_keys`); the
declarations (`get_filter_data_decls`) keep ES's order and labels.
`setUIModeFilters` filters hidden games in kiosk mode and shows kid games
only in kid mode, unless `ForceDisableFilters`.

## UIModeController

`listen(config, input)` follows the passkey (`UIMode_passkey`, default
`uuddlrlrba`) on mapped, non-hat key-down inputs; completing it sets
`UIMode` to `Full` and saves the settings. `monitor_ui_mode()` calls
`view_controller::reload_and_go_to_start()` when the setting changed.

## ES bugs fixed

Marked `// ES bug fixed:` in the code; the reference tests
(`tests/es_reference_gamelist.rs`) treat them as documented deviations.

| ES | Symptom in ES | Fix |
|---|---|---|
| `updateGamelist` / `addFileDataNode` (`Gamelist.cpp:318`[^es-gamelist]) | a changed entry (any launch updates `playcount`) is rebuilt from the declared metadata: its other child elements and its attributes (Skraper / Skyscraper `<md5>`, `<region>`, `<fanart>`, `id="..."`) are lost | the replaced entry's attributes are kept, and its child elements that are neither `<path>` nor a declared key of its type are appended after the metadata, in order (the first entry when the file has several); such an entry is kept even when only the default name is left. Gamelists with only ES's elements are written byte for byte as ES does (Batocera study, A4[^batocera]) |
| `updateGamelist` writes (`Gamelist.cpp:348, 373-377`[^es-gamelist]) | `save_file` / `std::ofstream` truncate the file in place: a power cut during the save leaves a truncated file ES then refuses to update; two `AsyncFileIO` writes of the same path run at once, the older content may land last | `Document::save_file` / `write_file_atomic` (temporary file, sync, rename); each write of a path first joins the pending write of that path |
| `writeExampleConfig` (`SystemData.cpp:395`[^es-systemdata]) | written in place | `write_file_atomic` |
| `populateFolder` (`SystemData.cpp:83-90`[^es-systemdata]) | the recursive-symlink test is a string prefix test: `<root>/sublink -> <root>/sub` is skipped | the target must be the path itself or one of its folders |
| `FileFilterIndex::manageGenreEntryInIndex` (`FileFilterIndex.cpp:389-393`[^es-filterindex]) | inverted condition: the secondary key (the first genre of `A/B`, which `showFile` matches) is never indexed, so it is never offered in the genre filter | indexed unless it is `UNKNOWN` |
| `FileFilterIndex::resetIndex` / `clearIndex` (`FileFilterIndex.cpp:76-86, 537-540`[^es-filterindex]) | `clearIndex` takes the map by value: nothing is cleared, the collections bundle keeps the keys of the collections taken out of it and counts the others again | the maps are cleared (see [collections](/porting/app-collections.md) for the caller) |
| Sorting by "last played" with folders in the list: `mMap.at("lastplayed")` throws `std::out_of_range` | ES aborts | folders compare as `""` |
| `FileFilterIndex` rating key: `std::stod` throws on a non-numeric rating; `catch (int)` does not catch it | ES aborts | the rating is logged and ignored (`UNKNOWN`) |
| `getNext` / `getPrev` on a system missing from `sSystemVector` | start from `end()` (undefined behavior) | start from the last / first system |

## Deliberate differences

| ES | MiSTerStation | Why |
|---|---|---|
| Comparators re-read the metadata, upper-case and re-read `IgnoreLeadingArticles` / `LeadingArticles` on every comparison | keys computed once per file and per sort | same order, no allocation in the comparison loop |
| `updateGamelist` compares every XML entry with every changed file | a set of changed paths | same result, O(n) |
| `loadCollectionSystems(true)` runs on a pool worker | on the main thread during threaded loading | collection systems are `Rc`-based |
| `MetaDataList` is a `std::map` | values in declaration order | memory |

## Preserved ES quirks

* `getImagePath` looks for `images/<name>-image.png|jpg` even when
  `LocalArt` is off; the other media paths require it.
* `getFilesRecursive`: `PLACEHOLDER` (3) matches both the `GAME` and
  `FOLDER` masks.
* A folder whose name matches an extension is a game (higan, ES issue #75).
* `ignoreLeadingArticles` removes an article found at the start everywhere
  in the name, and tries the next articles on the result.
* `compareTimesPlayed` returns false when either file is a folder.
* `MetaDataList` keeps the changed flag raised by its constructor; files
  reset it. Gamelist saves never reset it, so a changed entry is rewritten
  (with the same content) at every later save.
* `setFilter` with values absent from the index still turns the filter on
  (nothing shown); the filter GUI only offers indexed values.
* `addFileDataNode` drops an entry whose only element is the default
  name.
* `loadConfig`'s "Favorites" loading step uses an integer division.
* `getRandomSystem` and `getRandomGame` draw without replacement until
  their shuffled cache is empty.
* `UIModeController::listen`: a wrong input resets the progress without
  being tested as the start of the sequence; the current mode only
  changes through `monitorUIMode`.
* `exists()` caches its answers[^core-utils]: a gamelist created after a
  negative check is not seen until restart (ES does the same).
* ES's `getDisplayName` tests `mSystem && A || B`; the system is never
  null here.

## Stub contracts used

When this module was ported, `collection_system_manager::{load_collection_systems,
update_systems_list, refresh_collection_systems, get_system_to_view}`,
`view_controller::reload_and_go_to_start`, and `window::{init, deinit,
render_loading_screen}` were not ported yet (the collection manager and the
window are ported now, see [collections](/porting/app-collections.md)). Tests therefore stop
before them: `load_config` is tested on its error paths, the threaded and
sequential loaders directly, and `launch_game` through `launch_command`
and the statistics update.

## Verification

`cargo test` runs characterization tests on temporary ROM trees:
`es_systems.cfg` parsing (multiple systems, extensions, platform lists
with unknown and `ignore` platforms, theme defaults, missing tags, invalid
XML, the example config), `<mister>` parsing on a system,
`populateFolder` (extension case, hidden files, symlink loops, links to
sibling folders sharing a name prefix, folders without games, folders
matching an extension,
`ParseGamelistOnly`), gamelist parsing (relative paths, missing files,
unregistered extensions, folders, `ParseGamelistOnly` creating folders,
home gamelists, parse errors), byte-exact gamelist updates (unknown tags
and missing files kept, changed entries replaced keeping their unknown
elements and attributes, new ones appended, default-only entries
skipped, `~/` paths, `AsyncFileIO` writes landing in order without
temporary files left, `IgnoreGamelist`, "always" and "on exit" saves), every sort type against the ES
comparators with and without leading articles, the libstdc++ merge order,
filter indexes (the first genre of a genre list included) and kid /
kiosk modes, collection entries, media paths,
MAME names and BIOS sets, `%ROM%` expansion and escaping, launch
statistics, random games and systems, `getNext` / `getPrev`, threaded
loading order, local themes with system variables, metadata defaults and
XML, platform ids and the UI mode passkey.

[^es-filedata]: FileData.cpp
[^es-filedata-h]: FileData.h
[^es-systemdata]: SystemData.cpp
[^es-systemdata-h]: SystemData.h
[^es-gamelist]: Gamelist.cpp
[^es-metadata]: MetaData.cpp
[^es-filesorts]: FileSorts.cpp
[^es-filterindex]: FileFilterIndex.cpp
[^es-platformid]: PlatformId.cpp
[^es-uimode]: UIModeController.cpp
[^es-viewcontroller]: ViewController.cpp
[^es-main]: main.cpp
[^es-systems-md]: SYSTEMS.md
[^es-gamelists-md]: GAMELISTS.md
[^libstdcxx-algo]: libstdc++ stl_algo.h
[^mister]: MiSTerStation on MiSTer FPGA
[^core-utils]: Core utilities porting notes
[^batocera]: What MiSTerStation could take from Batocera's EmulationStation fork
