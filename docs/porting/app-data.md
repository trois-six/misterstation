---
type: Porting Notes
title: App data model (FileData, SystemData, Gamelist, MetaData, sorts, filters, UI mode)
description: How ES's FileData, SystemData, Gamelist, MetaData, FileSorts, FileFilterIndex, PlatformId and UIModeController map to MiSTerStation's Rust modules, with the ownership design, the launch hook, Batocera's metadata keys, gamelist recovery and gamelist tools, the ES bugs fixed, preserved quirks and deliberate differences.
tags: [porting, es-app, filedata, systemdata, gamelist, metadata, sort, filter, uimode, launch, mister, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-15T22:30:00Z }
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
  - { id: batocera-features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features for MiSTerStation" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bat-metadata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/MetaData.cpp, title: Batocera MetaData.cpp }
  - { id: bat-gamelist, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/Gamelist.cpp, title: Batocera Gamelist.cpp }
  - { id: bat-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: Batocera FileData.cpp }
  - { id: bat-guimenu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: Batocera GuiMenu.cpp }
  - { id: bat-viewcontroller, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: Batocera ViewController.cpp }
  - { id: bat-systemdata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: Batocera SystemData.cpp }
---

# App data model: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md).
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
| `refreshMetadata()` | no-op | copy the source metadata (a copy sharing its storage until either changes, see "Performance"), mark the name dirty |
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
| `getChildrenListToDisplay` | calls `collection_system_manager::get_system_to_view` |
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
by `mister::launcher::launch_with` + `wait_until_menu_after` (which
removes the game's MGL once the menu core is back), following
[the MiSTer lifecycle](../MISTER.md)[^mister]. Everything else (events,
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
| `writeExampleConfig`, `getConfigPath`, `deleteSystems` | same names; the example text is byte-identical but for its first comment, which names MiSTerStation (`This is the MiSTerStation Systems configuration file.`) |
| `isVisible`, `getNext`, `getPrev`, `getRandomSystem`, `getRandomGame`, `setShuffledCacheDirty` | same names |
| `loadTheme` (with `system.name`, `system.theme`, `system.fullName`) | `load_theme` |
| `onMetaDataSavePoint`, `writeMetaData` | same names (`write_meta_data` is `pub(crate)`) |
| — | `get_mister_spec()`: the system's `<mister>` element |
| — | `SystemEnvironmentData::{roots, storage_roots, root_of}`, `FileData::storage_root`: the game drives' folders (MiSTer mode) |

`loadSystem` reads `name`, `fullname`, `path`, `defaultCore` (unused, as
in ES), `extension`, `command`, `platform` and `theme` with pugixml's text
rules (`child(name).text()`: the first PCDATA or CDATA child, whitespace-only
text being dropped by `parse_default`), plus `<mister>` through
`MisterSpec::from_system_node`. An invalid `<mister>` is logged and
ignored; the system keeps working with its `<command>`[^es-systems-md].

### Game drives (MiSTer mode)

In MiSTer mode a system with `<mister folder=...>` also shows its folders
on the merged USB drives and network shares
(`SystemEnvironmentData::roots`, found once per `load_config` by
`mister::game_drives`): `populateFolder` runs on each folder in
Main_MiSTer's order into one tree, the first copy of a game kept and
folders of the same name merged, and each storage folder keeps its own
`gamelist.xml` (`gamelist::Part`), ES's gamelist rules being those of
`<path>`. Outside MiSTer mode, or without merged storages, `roots` is
empty and the code path is ES's. See the
[game drives notes](mister-game-drives.md).

### Threaded loading

ES loads each system on a `ThreadPool` worker when `ThreadedLoading` is
set and there are more than 2 cores; Batocera (whose default turns
`ThreadedLoading` on) from 2 cores, as here (on the DE10-Nano, ES's
`ThreadPool` would have a single worker, one per core but one, loading
the systems one after the other while the main thread draws the
progress). Here:
`ThreadedLoader` reads the `<system>` elements on the main thread, each
worker runs `loadSystem` and builds the complete `Rc` graph of its system
(system, environment, file tree, theme), and the main thread collects the
graphs in file order once the pool is done. The graphs cross threads in a
`LoadedSystem` wrapper (`unsafe impl Send`): sound because a freshly
loaded system is a closed graph whose `Rc`s are referenced only from
inside it, moved as a whole through a mutex. The one value it shares with
the worker's thread-locals, a Batocera theme's environment
(`ThemeExt::env`), is an `Arc` (unsafe-code review, S8: it was an `Rc`
cloned from the worker's thread-local, safe only because the pool is
joined, thread-local destructors included, before the main thread touches
the graphs; that join stays a second line of defense, and a debug build
asserts that each received system has a single strong reference). ES queues `loadCollectionSystems(true)` on the pool;
collection systems are `Rc`-based, so it runs on the main thread while the
workers load. The pool's size is Batocera's (`ThreadPool("loadConfig")`,
two workers per core: four on the DE10-Nano): owner's decision of
2026-12-14, which replaces the one of 2026-11-29 (no second loader: it
raises the heap peak when two large gamelists are parsed at once).
Measured on the board (start-up study, lever 2 and "Owner's decisions of
2026-12-14", see the [study](../research/startup-large-library.md)): with
12,600 scraped games over ten systems, four workers make the system view
usable 0.25-0.5 s sooner, the heap peak 0.2-0.3 MB higher.

The result does not depend on the pool's size: the systems keep their
file order (each worker fills its system's slot), each is built from its
own files, and the log reads as if the systems were loaded one after the
other: each worker holds back the lines it logs for its system
(`core::log::capture`) and the lines are written system after system, in
file order, as soon as the systems before are done. A resource read once
for every system (the arcade databases, `es_features.cfg`) logs its
reading at the first request in that order, whichever worker read it
(`core::log::shared_ref` / `shared_init`). A test loads the same library
with one, four and eight workers and compares the systems, their games
and metadata, and the log.

Each worker first asks the library index (owner's decision of
2026-12-14): when the system's index is valid, its tree, its log lines
and its effects come from it instead of the folder scan and the gamelist
reading; otherwise the system is scanned as above and indexed later in the
background. See the [library index notes](library-index.md).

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

### Duplicate entries (Batocera)

A gamelist written by several tools can list a file twice (the
cabinet's c64 gamelist: about forty files, `Sheepoid DX.prg` with its
play count in the first entry only, `Leaderboard.crt` with its genre in
the first and `<genre />` in the second). ES replaces the file's
metadata with each entry (`createFromXML`), so the last one wins and the
first one's values are lost: on the cabinet 926 games played instead of
Batocera's 928, one game less in the `genre-action` and `genre-sport`
filter collections. Batocera loads each entry into the metadata the
file already has (`loadFromXML`[^bat-metadata], `Gamelist.cpp` 208-209[^bat-gamelist]):
an entry sets the values it holds, a missing value or one at Batocera's
default (`<genre />`, `<players />`) keeps the earlier one. This is the
behavior here (`MetaDataList::merge`), for the entries of one gamelist
file, `<game>` and `<folder>` entries alike (ES loads the games first,
then the folders); recovery entries, which hold the whole entry, still
replace it. The merged values are the ones Batocera has:

* An empty element of a key whose Batocera default is empty
  (`<publisher />`, `<publisher></publisher>`, `<developer />`,
  `<genre />`, `<players />`) is not set by Batocera, in any entry: when
  no entry holds another value, the key is at its default (ES's
  `unknown` here), not set explicitly empty as ES sets a single entry's
  `<publisher />`. The same for `<rating>0.000000</rating>`.
* A value at ES's default but not at Batocera's (`<players>1</players>`,
  `<rating>0</rating>`, `<developer>unknown</developer>`) is a value for
  Batocera: a later entry holding it replaces the earlier value (a
  duplicate entry is read with Batocera's rule, `create_from_xml_as`).
  Outside a Batocera installation, the result is stored as ES's default
  (left out when the entry is written, as ES).
* An empty value of a key whose Batocera default is not empty
  (`<playcount></playcount>`, `<favorite />`) is a value: it is set.
* A later `<name>` is set even empty, then the file's display name
  replaces the empty name (`Gamelist.cpp`: `getDisplayName()`), not the
  earlier entry's name.

Saving: ES and the port remove every entry of a changed file and append
one. That entry holds the merged metadata, plus the elements and
attributes the metadata does not hold of all the removed entries (a
later entry's elements of one name replacing all the earlier one's of
that name, at the first one's place, and a `<scrap>` only its
scraper's, matched by its `name` attribute: `merge_entry`), so nothing is
lost and the duplicate is gone. Port bug fixed (Q-5, 2026-11-16): each
later element replaced the first of its name only, so another program's
repeated elements (`<x>1</x><x>2</x>`) lost one, and a later
`<scrap name="ScreenScraper">` replaced an unknown scraper's
`<scrap name="Foo">` (`merged_entries_keep_repeated_elements_and_other_scrapers`). Batocera
bug not copied: Batocera removes only the last entry of the file and
keeps the first, whose values come back at the next start over a change
made since (a play count or a favorite reset, a genre cleared). The
entries of both tags are removed (an ES bug fixed, see "ES bugs fixed":
ES removes the entries of the file's tag only; Batocera removes the
file's last entry whatever its tag). The scrape dates of all the entries
are kept too (Batocera clears the earlier entry's).

Cost: one pointer and one reference to the file per entry in a map
while a gamelist loads (the reference keeps a file the tree does not
hold, a game inside a game folder, alive until the end of the load: a
file made later could otherwise get its address and be taken for a
second entry of it, a port bug fixed); a merge (one copy of the list)
per duplicate entry.

Reference tests: `tests/es_reference_gamelist.rs` finds the files a
random gamelist lists several times (the entries ES loads, by resolved
path) and gives ES that gamelist with their entries merged as Batocera
loads them (`batocera_merged`: the last element Batocera sets of each
name, the path, attributes and place of the first entry loaded); the
trees, sorts and written gamelists are then compared as usual. The
duplicate entries of the files not rewritten, which the port keeps, are
merged the same way in the gamelist it writes before the comparison.
Each case is counted under this deviation.

### Gamelist recovery (Batocera)

With `SaveGamelistsMode` "on exit" (ES's default), ES writes the
gamelists only when it quits, so a crash or a power cut loses the play
counts, favorites and edits of the session. Batocera journals each
change[^bat-gamelist] (feature D13[^batocera-features]); this is its
behavior, on by default with no setting[^decisions].

| Batocera | Rust |
|---|---|
| `saveToGamelistRecovery(file)` | `gamelist::save_to_gamelist_recovery(&FileData)`: only in "on exit" mode (and not with `IgnoreGamelist`, nor for collection entries); writes `~/.emulationstation/recovery/<system>/<path in the system>.xml`, `<gameList parentHash="<gamelist size>">` with the entry as `updateGamelist` writes it (atomically) |
| `removeFromGamelistRecovery(file)` | `remove_from_gamelist_recovery(&FileData)` |
| `parseGamelist`: the recovery files whose `parentHash` is the gamelist's size are loaded after it, their files marked changed (`setDirty`) | `parse_gamelist` → `replay_gamelist_recovery` |
| `clearTemporaryGamelistRecovery` after a save, or when nothing is changed | same, in `update_gamelist` (after the asynchronous write lands, with `AsyncFileIO`) |
| `getGamelistHash` / `setGamelistHash`: the size read at load | the size at load or at the last save (the size written), else a `stat` when the first entry is written |

The callers are where ES calls `onMetaDataSavePoint()`: launch
statistics (`FileData::launch_game`), the metadata editor, the favorites
and collection toggles; the scraper's entries are journaled when a game
is scraped.

Cost: nothing in the "always" and "never" modes. At start, one `readdir`
of `recovery/` for all systems (a failed `open` when it does not exist),
not one per system; a system with recovery entries costs one `stat` of
its gamelist, one listing of its folder and one small parse per entry.
Each journaled change writes one small file (well under 1 KiB) with a
temporary file, `fsync` and rename. Memory: the list of systems having a
recovery folder and one size per system that journaled.

Deviations from Batocera:

* The file name is the file's whole name plus `.xml` (`a.zip.xml`):
  Batocera replaces the extension, so `a.zip` and `a.7z` overwrite each
  other's entry.
* An entry left with only the default name removes the recovery file
  (Batocera leaves the previous entry, which comes back at the next start).
* After a save during the session, the next entries are made for the
  size written (Batocera keeps the size read at start, so they are
  ignored at the next start).
* An entry journaled while an asynchronous gamelist write is in flight
  is removed with the others when the write lands; its file stays
  changed in memory and is saved on exit (only a crash in that window
  loses it).

### Dot-files listed in a gamelist (Batocera)

A file whose name starts with a dot is hidden: the scan skips it unless
`ShowHiddenFiles` is on. ES still loads it when a gamelist lists it, as a
normal game. Batocera loads it with `hidden` set[^bat-gamelist] (D15[^batocera-features]),
so it is filtered like any hidden game; this is the behavior here,
with no setting[^decisions]. Not with `ParseGamelistOnly` (the gamelist
is taken as is), and not for a dot-file found only by the scan. The flag
is set in memory without marking the file changed: the gamelist is
written only when the entry changes for another reason (it then holds
`<hidden>true</hidden>`, which ES reads). Cost: a test of the file name's
first byte per entry.

### Gamelist tools (Batocera)

Explicit actions (features D16-D19, D21[^batocera-features]); nothing is
read, allocated or run until one is called. Their file checks are fresh
`stat`s, not the `exists` cache, since they are about files that changed
on disk; a gamelist they rewrite is kept as `gamelist.xml.old` and
replaced atomically, after the pending asynchronous writes landed. The
recovery entries are cleared like after any save, and the files still
changed in memory are journaled again.

| Batocera | Rust |
|---|---|
| `packGamelist(system)` | `gamelist::pack_gamelist(&SystemData) -> bool` |
| `SystemData`: `packGamelist` before `parseGamelist` when `PackGamelists` is set[^bat-systemdata] | `parse_gamelist` packs first while an `UpdateGamelists` guard asks for it |
| `reloadAllGames(..., updateGameLists)`: `ParseGamelistOnly` and `IgnoreGamelist` off, `RemoveMultiDiskContent` on, `PackGamelists` = the user's `ParseGamelistOnly`, restored after[^bat-viewcontroller] | `gamelist::UpdateGamelists::begin()`, restored on drop |
| `cleanupGamelist(system)` (CLEAN GAMELISTS & REMOVE UNUSED MEDIA[^bat-guimenu]) | `gamelist::cleanup_gamelist(&SystemDataRef) -> GamelistCleanup` (counts for the UI) |
| `resetGamelistUsageData(system)` (RESET GAMELISTS USAGE DATA) | `gamelist::reset_gamelist_usage_data(&SystemData) -> usize` |
| REDETECT ALL GAMES' LANG/REGION: `detectLanguageAndRegion(true)` on every game[^bat-guimenu] | `gamelist::redetect_languages_and_regions(&SystemData, detect) -> usize`, `detect` being `FileData`'s detection |

* **Pack**: removes the `<game>` / `<folder>` entries ES would not load
  (no `<path>`, outside the system's folder, file missing) and the media
  references (`image`, `video`, `marquee`, `thumbnail` and Batocera's
  media keys) whose file is missing. Run by UPDATE GAMELISTS when the user
  trusts the gamelists (`ParseGamelistOnly`), whose missing ROMs would
  otherwise stay listed. Cost: one gamelist read, one `stat` per entry and
  per media reference, one write if something was removed.
* **Clean**: for a loaded system, removes the entries of files the system
  did not load; replaces each missing media reference with the file named
  after the game in the system's folder (`images/<stem>-image.jpg|png`,
  `<stem>.jpg|png` for the image, `-thumb`, `-marquee`, `-fanart`,
  `-boxback`, `-box`, `-wheel`, `-titleshot`, `-map`, `-cartridge`;
  `videos/<stem>-video.mp4` or `<stem>.mp4`; `manuals/` and `magazines/`
  `<stem>-manual.pdf`, `<stem>.pdf` or `<stem>.cbz`), else removes it;
  adds entries for the loaded files it does not list (with their media
  found by name); then **deletes** the files of the folders `images`,
  `videos`, `manuals`, `downloaded_images` and `downloaded_videos` (in
  the system's folder or in a folder named `media`) that nothing
  references, except `.txt`, `.xml` and `.old` files. The metadata in
  memory follows the references changed (unless a change not saved yet is
  there), without being marked changed. Cost: one gamelist read, a `stat`
  per media reference, one listing per media folder (the names are then
  looked up in memory, not `stat`ed), one walk of the folder (a `readdir`
  per folder, files not `stat`ed), a `realpath` per unreferenced media
  file (and once per referenced one when there is any), the removals, one
  write if the gamelist changed.
* **Reset usage data**: sets `gametime`, `playcount` and `lastplayed` of
  every game back to their defaults. **Redetect languages and regions**:
  runs the detection on every game. Both mark changed only the games whose
  values changed, then save the gamelist right away (one write instead of
  a recovery entry per game) unless `SaveGamelistsMode` is "never". Cost:
  one pass over the games in memory, one write if anything changed.

Deviations from Batocera (its bugs fixed):

* Pack and clean keep the root elements other than `<game>` and
  `<folder>` (Batocera removes every element without `<path>`, a
  scraper's `<provider>` included), and media elements with child
  elements (not metadata, see "Extended metadata").
* Pack checks each entry with a `stat` instead of listing and
  canonicalizing the whole ROM folder; an entry is kept when ES would
  load it.
* A missing media reference is replaced in place (Batocera appends a
  second element and the broken first one stays the one read), and the
  metadata in memory follows (Batocera's next save of the game put the
  broken reference back).
* Media are looked up by the file's name, as the scrapers name them
  (Batocera uses the display name, an arcade game's full title).
* Entries added by the cleaning get their media by name (Batocera then
  deletes those media, which nothing references).
* The media referenced by the metadata in memory (changes not saved yet)
  and by the other systems sharing the folder are not deleted, nor media
  reached through a symlinked folder or referenced through a symlink.
* The entries of a gamelist shared with another system (same folder)
  that are that system's games are kept (Batocera removes them).
* The recovery entries are cleared only when a tool writes the gamelist,
  and the changes still in memory are journaled again.
* Reset and redetect save the gamelist themselves and mark only the
  games that changed (Batocera marks every game; its menu then reloads
  everything, which saves in "on exit" mode only).
* Batocera's tools skip its hidden systems unless their games feed
  collections. The port has hidden systems (D28, `HiddenSystems`), but
  its tools (`gui_menu::game_systems`) do not check them: a hidden system
  is still scanned (with `HiddenSystemsShowGames` off, its gamelist is
  not read at start-up), so the tools also run on it.

The menu entries (confirmation box, progress per system, reload),
UPDATE GAMELISTS' reload and `update-gamelists` event, and RESET FILE
EXTENSIONS (clearing the `<system>.HiddenExt` settings, D24) belong to
the menu and view controller.

## MetaData

| ES | Rust |
|---|---|
| `MetaDataType`, `MetaDataDecl`, `MetaDataListType` | `MetaDataType::Md*`, `MetaDataDecl`, `GameMetadata` / `FolderMetadata` |
| `getMDDByType` | `get_mdd_by_type` (folder `releasedate` default computed from `BLANK_DATE` on first use) |
| `MetaDataList::createFromXML(type, node, relativeTo)` | `create_from_xml(type, pugixml::XmlNode, relative_to)` |
| `appendToXML(parent, ignoreDefaults, relativeTo)` | `append_to_xml(&mut Element, ...)` |
| `set`, `get`, `getInt` (`atoi`), `getFloat` (`atof`), `wasChanged`, `resetChangedFlag`, `getType`, `getMDD` | same names; `get_opt` added (`None` where `get` panics like `std::map::at`) |

Values are stored by position in the declaration list rather than in a
`std::map`: a value equal to its default is not stored (the declaration's
string is read), the others follow each other in one buffer followed by
their end offsets, with a bit mask of the keys that have one, and a key
is found with a `match` on its name (see "Performance"). Same behavior,
one allocation per file. Keys outside the declarations are kept in a
side list. The string and the side list are shared by the copies of a
list (copy on write), so a collection entry's copy of its source's
metadata costs nothing until one of them changes. `set_str` is `set`
for a borrowed value. ES at this commit has no `isDefault` / `getTime`.

## Extended metadata (Batocera)

Batocera's metadata[^bat-metadata] is added with Batocera's behavior by
default[^decisions] (features D1-D5[^batocera-features]), keeping
`gamelist.xml` compatible with ES both ways.

| Batocera | Rust |
|---|---|
| keys added to `gameDecls` (`MetaData.cpp:30-101`) | `get_extended_mdd()`: `tags`, `emulator`, `core`, `fanart`, `titleshot`, `manual`, `magazine`, `map`, `bezel`, `cartridge`, `boxart`, `boxback`, `wheel`, `mix`, `family`, `genres`, `arcadesystemname`, `crc32`, `md5`, `gametime`, `lang`, `region`, `cheevosHash`, `cheevosId`, `id`, `multidisk` |
| `MetaDataDecl::isAttribute`, `GenreIds` not serialized | `MetaDataDecl::xml`: `XmlForm::Element` (all ES keys), `Attribute` (`id`), `InMemory` (`genres`) |
| one table for games and folders (`visibleForFolder` only hides editor rows) | `get_sparse_mdd_by_type`: games accept Batocera's keys; folders accept the game keys ES does not declare for folders (`favorite`, `hidden`, `kidgame`, `playcount`, `lastplayed`, game defaults) and Batocera's (D3) |
| `loadFromXML` | `create_from_xml`: one pass over the children; ES's keys as ES reads them (first element of each name), sparse keys skipped when empty or equal to their default, trimmed when they start and end with blanks, paths resolved like ES's; `id` from the attribute. On a Batocera installation (`create_from_xml_as`), a value of ES's keys that is ES's default but not Batocera's (`<rating>0</rating>`: Batocera's default is `0.000000`; `<players>1</players>`, `<developer>unknown</developer>`...: Batocera's are empty) is kept as a value of its own, so a rewritten entry keeps it as Batocera does (a port bug fixed, found on the cabinet: Batocera's gamelists lost them); `set` to the same value leaves it so |
| `migrate`: `<hash>` to `crc32` (D5) | in `create_from_xml`, when `crc32` is not set |
| `<scrap name date/>`, `setScrapeDate`, `getScrapeDate` | `set_scrape_date(scraper, time)`, `get_scrape_date(scraper)`, `KNOWN_SCRAPERS` (ScreenScraper, TheGamesDB, HfsDB, ArcadeDB) |
| `appendToXML` | ES's keys in ES's order, then the sparse keys that are set (elements, or attributes of the entry) in table order, then the `<scrap>` elements |
| `set` (`MetaDataList::set`) | `set` on a sparse key: trimmed like Batocera, removed when empty or default, the list marked changed by every `set` as ES does (Batocera skips an unchanged value: an ES-style `set` keeps the rewrite of the entry identical to ES's), except `genres` (nothing to save) |
| `get` of an unset key: its default | same for sparse keys; `get_opt` is `None` for an unset sparse key, and `get` still panics on a key nobody declares |
| `FileData::parsePlayersRange`[^bat-filedata] (D2) | `meta_data::parse_players_range`: `"1-4"` → (1, 4), `"2+"` → (2, 99999), `"n"` → (1, n), `""` → `None`; ES's `players` key, type and `"1"` default are unchanged (and the `"unknown"` defaults of developer / publisher / genre) |

* **Memory**: the sparse values live in the side list ES's port already
  had (`Vec`, unallocated while empty), so `MetaDataList` keeps its size
  (6 words, 24 bytes on ARMv7) and a game without Batocera keys costs
  nothing more. A set key costs one side-list entry (20 bytes on ARMv7)
  plus its text; with Batocera's single `std::map`-like layout or ES's
  map it would be 40-80 bytes. 20,000 games of an ES-only gamelist: 0
  bytes added.
* **CPU**: `create_from_xml` used one `node.child(key)` scan per declared
  key (18 scans of the children); it now makes one pass, with a lookup in
  the 18 ES keys per child and, only for the other children, in the 26 to
  31 sparse keys. Same or less work for ES-only gamelists.
* **Writing**: Batocera keys are written only when set; an ES-only
  gamelist is rewritten byte for byte as ES writes it. ES ignores the
  added elements and the `id` attribute when it reads a gamelist written
  here (checked by `tests/es_reference_gamelist.rs`).
* **Rewrite of an entry** (`add_file_data_node`): from the replaced entry,
  the elements the metadata writes (`MetaDataList::rewrites_element`: ES's
  keys, sparse keys holding text, `<scrap>` of known scrapers, `<hash>`
  once migrated) and the attributes it writes (`id`) are dropped; every
  other element and attribute is kept after the metadata, in order (the
  ES bug fix below). A sparse-key element with child elements (another
  program's structured data) is never read and is kept as is.
* Display names follow ES's lower-case style ("fan art", "game time");
  the editor rows, the scraper fields and the emulator / core choice that
  use these keys come with their own features (G-2, S9, D9).

Deviations from Batocera:

* Duplicate entries of a file: merged as Batocera, written back as one
  entry holding what all of them held (Batocera keeps the first entry,
  see "Duplicate entries").
* `<scrap>` dates are kept only when they have the
  `YYYYMMDDTHHMMSS` shape (ES's date parser accepts any text).
* A `<genres>` element of a gamelist is kept as unknown data instead of
  being dropped on rewrite.
* `emulator` and `core` have the string type (Batocera's `MD_LIST` only
  selects an editor widget).

## FileSorts

`SORT_TYPES` is ES's table of 20 sort types; `Comparator` names ES's
comparator functions (`compare_name`, `compare_rating`, ...), which are
ported line by line and compiled for the tests only, as the oracle the
key sort is checked against. `FileData::sort` computes each file's comparison key
once (upper-cased name with leading articles stripped, rating, ...) and
sorts with a port of libstdc++'s `std::stable_sort`[^libstdcxx-algo]
(chunked insertion sort, buffered merges, adaptive final merge).
Descending sorts are ES's `stable_sort(rbegin, rend)`: reverse, sort,
reverse. The order is identical to ES's, including for
`compareTimesPlayed`, which is not a strict weak ordering when folders and
games are mixed; the tests check every sort type against the ES-style
comparators.

There is no "favorites first" sorting in ES at this commit.

Not in ES (performance): a list whose keys are already in order is left
as it is, without the sort nor its copy (`file_sorts::is_in_order`). The
port of `stable_sort` only ever compares an element with one before it
and moves one only when that comparison is true, so a list where no key
is less than one before it comes back unchanged; for keys of one kind
ordered totally (strings, integers, times, games' play counts, ratings
that are numbers) that is checked on each pair of neighbours, and the
other keys (folders' play counts, the system / year keys, a NaN) are
always sorted. A test compares the check with the sort on random lists.
The collections are sorted again after each launch and favorite toggle,
mostly with an unchanged order ("all games" at 20,000 games: about 286k
string comparisons over memory beyond the L2, 35-50 ms estimated on the
DE10-Nano, saved; the keys are still built).

Batocera's "file creation date" sort reads each file's `st_ctime` once
per session (Batocera stats both files at every comparison, this port
once per file and sort): with the displayed list sorted again at each
change (`FolderViewMode` `never`, see "Performance"), it statted every
game of the system each time (20,000 `stat`s on the UI thread, seconds on
a cold SD card). A file changed during the session keeps its first date;
nothing is kept until the sort is used.

## FileFilterIndex

The `FilterDataDecl` pointers into the index become one state per filter
type (`all_index_keys`, `is_filtered_by`, `current_filtered_keys`); the
declarations (`get_filter_data_decls`) keep ES's order and labels.
`setUIModeFilters` filters hidden games in kiosk mode and shows kid games
only in kid mode, unless `ForceDisableFilters`.

Deferred counts (wave 6, phase B): ES counts every game of every system
(`indexAllGameFilters`) and of the "all games" and favorites collections
(`populateAutoCollection`) at start-up, ten keys per game, although only
the filter menu, `setFilter` (the active filters, the kid and kiosk
modes, a dynamic collection) and the indexes they import read the
counts. A system's index and those two collections' (when populated
from nothing) now hold their root folder instead
(`FileFilterIndex::defer_indexing`) and count its games on the first of
these reads (`ensure_indexed`; an import from a deferred index counts
its games into a scratch index). Until then `addToIndex` and
`removeFromIndex` do nothing: their games are in or out of the tree
that is counted, so the counts read are ES's (a test compares them with
eager counts after metadata edits, a deletion and an import). A
system's index is deferred before its folder is populated, as Batocera's
index only exists once read (`getIndex(true)`): the games the populate
drops (the disks of a multi-disk game) are not taken out of an index that
never counted them (port bug fixed: the Batocera cabinet's x68000, 98
`.m3u` files over 134 disk images, logged 536 "Couldn't find entry in
index!" lines at start-up). Filtering
itself (`showFile`, the text filter) never needed the counts. A group
system and the other collections count as ES does.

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
| `updateGamelist` / `addFileDataNode` (`Gamelist.cpp:318`[^es-gamelist]) | a changed entry (any launch updates `playcount`) is rebuilt from the declared metadata: its other child elements and its attributes (Skraper / Skyscraper `<md5>`, `<region>`, `<fanart>`, `id="..."`) are lost | the replaced entry's attributes are kept, and its child elements that are neither `<path>` nor written from the metadata (ES's keys and Batocera's, see "Extended metadata") are appended after the metadata, in order (merged when the file has several entries, see "Duplicate entries"); such an entry is kept even when only the default name is left. Gamelists with only ES's elements are written byte for byte as ES does (Batocera study, A4[^batocera]) |
| `updateGamelist` (`Gamelist.cpp:293-320`[^es-gamelist]) | only the entries of the changed file's tag are removed: a game listed as a `<folder>` (or a folder as a `<game>`) keeps that entry next to the new one, and since the folders load after the games, it replaces the game's metadata at the next start: every change (play count, favorite, edit) is lost | the file's entries of both tags are removed (merged into the one written, see "Duplicate entries"), as Batocera removes the file's entry whatever its tag; ES's "no `<path>` child" error is still logged for the entries of the pass's tag only |
| `updateGamelist` writes (`Gamelist.cpp:348, 373-377`[^es-gamelist]) | `save_file` / `std::ofstream` truncate the file in place: a power cut during the save leaves a truncated file ES then refuses to update; two `AsyncFileIO` writes of the same path run at once, the older content may land last | `Document::save_file` / `write_file_atomic` (temporary file, sync, rename; a failed write or sync of the data, a full disk say, leaves the file untouched and is reported: only a folder or file system refusing the temporary file, its permissions or the rename falls back to writing in place); each write of a path first joins the pending write of that path |
| `writeExampleConfig` (`SystemData.cpp:395`[^es-systemdata]) | written in place | `write_file_atomic` |
| `loadConfig` with `AsyncFileIO` (`SystemData.cpp:263-265`[^es-systemdata], `Gamelist.cpp:345-377`[^es-gamelist]) | `deleteSystems` queues the systems' "on exit" writes, then the gamelists are read at once: on a slow card the old file is read (and the writer then removes the recovery entries), so a later save writes the stale entries back | `parse_gamelist` first joins the pending write of that system's gamelist (either path it is written to); nothing but a lock when no write is pending |
| `populateFolder` (`SystemData.cpp:83-90`[^es-systemdata]) | the recursive-symlink test is a string prefix test: `<root>/sublink -> <root>/sub` is skipped | the target must be the path itself or one of its folders |
| `FileFilterIndex::manageGenreEntryInIndex` (`FileFilterIndex.cpp:389-393`[^es-filterindex]) | inverted condition: the secondary key (the first genre of `A/B`, which `showFile` matches) is never indexed, so it is never offered in the genre filter | indexed unless it is `UNKNOWN`; superseded since: the genre filter uses Batocera's genre ids (owner's decision, see [sorting and filters](batocera-sort-filter.md)), where a sub-genre's parent is a key too |
| `FileFilterIndex::resetIndex` / `clearIndex` (`FileFilterIndex.cpp:76-86, 537-540`[^es-filterindex]) | `clearIndex` takes the map by value: nothing is cleared, the collections bundle keeps the keys of the collections taken out of it and counts the others again | the maps are cleared (see [collections](app-collections.md) for the caller) |
| Sorting by "last played" with folders in the list: `mMap.at("lastplayed")` throws `std::out_of_range` | ES aborts | folders compare as `""` |
| `FileFilterIndex` rating key: `std::stod` throws on a non-numeric rating; `catch (int)` does not catch it | ES aborts | the rating is logged and ignored (`UNKNOWN`) |
| `getNext` / `getPrev` on a system missing from `sSystemVector` | start from `end()` (undefined behavior) | start from the last / first system |
| `deleteSystems` (`SystemData.cpp:439`[^es-systemdata]) | `sSystemVectorShuffled` is not cleared: after a reload, `getRandomSystem` returns destroyed systems (dangling pointers) until the round is over | cleared with the systems |
| `getNext` / `getPrev` with no visible system (kid mode without kid games, favorites disabled: `goToStart` shows the first system anyway) | loop forever: L2 / R2 hang the UI | one round at most, then the same system |
| `launchGame`: `%BASENAME%` (`FileData.cpp:296`[^es-filedata]) | the stem is inserted raw: a ROM named `$(reboot).zip` or ``a`reboot`.zip`` runs `reboot` when the command uses `%BASENAME%` (the MAME family, some ports); so does `a;reboot.zip` with a bare `%BASENAME%` | ES's raw text with ES's backslashes added where it would not hold (security reviews S11 and SEC-7, owner's decisions; `%ROM_RAW%` too, see the [launch notes](batocera-launch.md)): outside quotes (the template's words, or an inner shell's script), every special character but its blanks gets a backslash, so it is still split into words at its blanks (ES quirk kept: templates add their own quotes); inside the template's quotes (`"%BASENAME%"`, the usual form), the raw stem as ES writes it, byte for byte, but for the characters those quotes do not hold (`$( )`, `$NAME`, a backquote, `"`, `\` before them), which get a backslash (ninth review: no reading again is assumed for raw text, a program called directly gets exactly ES's argument); a `'` inside `'%BASENAME%'`, or a line break outside quotes, refuses the game. The command logged is the command run; the `game-start` event keeps the raw stem (it quotes its arguments). Tested through dash, bash and busybox's `ash` (`es_s_misses_get_its_backslash`, `repairs_hold_at_every_depth`, `quotes_in_paths_and_names_never_leave_the_template_s_quotes`); against the reference ES's `launchGame` substitution (`es_reference_launch.rs`) |
| `updateGamelist` never calls `resetChangedFlag` | a saved file stays changed: its entry is rebuilt (same content) at every later save, and its system's gamelist is read and rewritten at every save (every launch with `SaveGamelistsMode` "always", and at exit) | the flags of the files written are reset once the file is written (nothing to write counts as written; a failed read or write keeps them); with `AsyncFileIO` they are reset when the write starts, and the next save of that gamelist marks them changed again unless the write landed (`restore_unsaved_async_writes`), so the content read before an earlier write lands is never older than memory. Each entry is written as in ES; a later save no longer moves the entries saved earlier to the end of the file (the reference tests compare the entries sorted). Cost: one `Weak` per file written asynchronously, kept until the next save of that gamelist |

## Deliberate differences

| ES | MiSTerStation | Why |
|---|---|---|
| Comparators re-read the metadata, upper-case and re-read `IgnoreLeadingArticles` / `LeadingArticles` on every comparison | keys computed once per file and per sort | same order, no allocation in the comparison loop |
| `updateGamelist` compares every XML entry with every changed file | a set of changed paths | same result, O(n) |
| `loadCollectionSystems(true)` runs on a pool worker | on the main thread during threaded loading | collection systems are `Rc`-based |
| `MetaDataList` is a `std::map` | the non-default values in one string, by declaration position | memory, allocations |
| `updateGamelist` reads and parses the gamelist of every system at exit, then writes nothing when no file changed | returns before reading it when no file of the system changed | Batocera's order[^bat-gamelist]; only the error logs of an unreadable gamelist with nothing to save differ (Batocera's) |
| `updateGamelist` loads the file into a modifiable document, edits and saves it | written straight from the parsed file, replaced entries skipped, new ones appended | same bytes (tested), no copy of every entry |
| `CollectionFileData`'s base constructor names the entry after its file (and MAME name), then copies the source's metadata over it | the source's metadata is copied directly | the overwritten name is never read |
| `getIndexableKey` upper-cases and trims in two or three string copies | trimmed in place, one copy, none for constant keys | same keys (tested against ES's steps) |
| `createFromXML` looks each declared key up with `node.child(key)` | one pass over the children | same values; also reads Batocera's keys |
| `get` of a key the list does not declare throws (`mMap.at`), e.g. a folder's `playcount` | Batocera's keys and a folder's game keys give their default | Batocera accepts the full key set everywhere (D3) |
| `FileData`'s constructor names a file of an arcade or Neo Geo system through MAME names, also while the system loads | the files the scan and `parseGamelist` create are named after the gamelist is read, only those it left unnamed (`FileData::new_unnamed`); `isArcadeAsset` first asks whether the name is a BIOS or device candidate at all (`mame_names::may_be_bios_or_device`) | the gamelist names nearly every game: `mamenames.xml`, `arcaderoms.xml` and `gamesdb.xml` (8 MB, 4.7 MB of tables) are not read for them; same names, same hidden sets; their "Parsing XML file" lines appear at the first lookup that needs them |
| `indexAllGameFilters` and `populateAutoCollection` count every game in the filter index at start-up | a system's and the "all games" and favorites collections' counts are made on their first read (`FileFilterIndex::defer_indexing`) | same counts when read; 206 M instructions (0.35 s on the DE10-Nano) at start-up with 20,010 games |
| `parseGamelist` `stat`s every entry's file (`exists`), right after the folder scan listed it | an entry whose file the scan listed as a file or folder that is not a link (`FileData::is_listed`) is taken from the tree; links, files deeper than the scan and other spellings are still `stat`ed | on MiSTer's exFAT each `stat` is a linear search of the folder; same entries kept and same "does not exist!" lines (only a file deleted in the milliseconds between the scan and the parse differs, ES's two `stat`s have that race too) |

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
  reset it.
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

## Performance

### The displayed list, kept until something changes

Batocera's `getChildrenListToDisplay` (`FileData::get_children_list_to_display`)
rebuilds the list at each call. With Batocera's default `FolderViewMode`
(`never`) and any sub-folder (MiSTer packs split by letter or region),
that flattens every game of the system, checks each one, builds a sort
key per game, sorts, and groups favorites and folders first: 40-60 ms
per call at 20,000 games on the DE10-Nano (estimated), one to three
calls per action (each view creation, populate, options menu and letter
jump). The list is now kept in the folder's buffer with a stamp
(`DisplayStamp`): the data generation, the settings' and the system
settings' generations (`settings::generation`,
`system_conf::generation`), and reused while the stamp is unchanged.

The data generation (`file_data::data_changed`) counts the changes of
what the list is made of: every mutable borrow of a game's metadata,
a folder's children, child map and sort description, and a system's
filter index (they are `ChangeCell`s: a `RefCell` whose `borrow_mut`
records a change), the UI mode and the custom collections bundle. It is
per thread, each thread counting from a base of its own (the systems
load on worker threads). A borrow that changes nothing also counts:
only a rebuild more. In tests, every kept list is checked against a
rebuilt one (an assertion on each reuse), so a change missed by the
stamp fails the test that makes it; `displayed_list_is_kept_until_something_changes`
checks the main changes. Cost: one `Cell` increment per mutable borrow,
one stamp (24 bytes) per folder, the list itself was already kept.

Wave 6 (hot spots #5, #9 and #13 of the
[performance baseline](../research/performance-baseline.md)) measured
start-up with 30 systems and 8,050 games (`large-startup`): 1.07 M
allocations before the first frame, about 150 per game. What the data
model changed, same behavior:

* `MetaDataList`: the values that differ from their key's default
  follow each other in one string (`Values`: end offsets, a bit mask of
  the keys holding a value, a boxed string), instead of an array of
  copy-on-write strings (432 bytes and one allocation per value). One
  allocation per file, none for a file with only defaults; a copy (every
  collection entry) is one allocation instead of ten. Keys are found with
  a `match` (`decl_index`, checked against the declarations by a test)
  instead of comparing every declared key. `create_from_xml` borrows the
  values from the parsed document and stores them at once. Cost: 72 more
  bytes inline per file (the offsets), against 400 to 700 bytes of heap
  saved. The buffer is allocated zeroed (an exact-size iterator: still
  one allocation) and then filled, so no uninitialized memory is
  involved; the memset of a few hundred bytes per file is not
  measurable. The buffer is a `str` (2026-11-18, the unsafe reduction):
  the end offsets are written as four 7-bit ASCII bytes each (28 bits:
  256 MB of values per file), so a value is read back as a `str` slice,
  two O(1) boundary checks instead of the UTF-8 scan that made a
  10,000-game sort by name about twice as slow (x86-64, 20 sorts: 43-55
  ms unchecked, 87-119 ms checked) or the `from_utf8_unchecked` read it
  replaced. Built in a reused thread-local `String`, then one exact
  allocation (`Arc<str>`). Cost against the unchecked read: one sort of
  10,000 games by name 58.5 M -> 62.4 M ARM instructions (+6.7 %, qemu-arm,
  `meta_data::tests::bench_sort_by_name`, construction subtracted),
  about 6 ms on the A9 at its estimated 600 M instructions per second; a
  DE10-Nano measurement decides whether the unchecked read comes back
  (only if the board shows more than about 1 %, see the follow-ups).
* `FileFilterIndex::getIndexableKey`: ES upper-cases and trims each value
  in two or three copies, ten keys per game, for every system and auto
  collection (370 k allocations); trimmed in place and copied once now,
  the constant keys (`UNKNOWN`, `TRUE`, `FALSE`, star counts) not at all.
  A test compares every key with ES's steps.
* `CollectionFileData`: the base constructor's name (file stem, MAME name
  for arcade systems) is not computed, the source's metadata replaces it.
* `parseGamelist` reads the replaced entry's name in place instead of
  copying it first.
* `updateGamelist` (every system at exit, and after a game launch): a
  system without changed files returns before reading its gamelist
  (Batocera's order; ES parses every gamelist at exit); a changed one is
  written straight from the parsed file (`xml_writer::Writer`) instead of
  being copied into a modifiable document, edited and saved. A test
  compares the bytes with the document path on gamelists with comments,
  CDATA, several roots, entries without path, duplicates, attributes and
  no file at all.

Measured (callgrind `Ir`, allocation counters), before -> after, with the
XML and MAME names changes of [core utilities](core-utils.md):

| Scenario | Metric | Before | After |
|---|---|---|---|
| `large-startup` | allocations before the first frame | 1,074,665 | 469,186 |
| `large-startup` | heap peak | 52.2 MB | 43.0 MB |
| `large-startup` | RSS peak | 89.2 MB | 71.7 MB |
| `large-startup` | `Ir` to the first frame | 1.48 G | 1.08 G |
| `large-startup` | `Ir` at exit (30 gamelists, none changed) | 386 M | 24 M |
| `launch` | `updateGamelist` at exit (3 systems, one changed) | 28.7 M | 3.8 M |
| `startup` | allocations before the first frame | 88,325 | 7,346 |

On the DE10-Nano (600 M instructions per second, estimated): about 0.65 s
less start-up CPU with 8,050 games, 0.6 s less at exit, 40 ms less per
gamelist save after a game; 9 MB less heap. Cost: none at rest (no
cache, no thread); a document being parsed now keeps its parse buffer
(the file's size) instead of a copy of its strings, which lowers the
peak of a parse.

The one `stat` per ROM at load is skipped for the files the folder scan
listed (wave 6, phase B; see the deliberate differences): `huge-startup`
(30 systems, 20,010 games) makes 591 `stat`s instead of 20,603 (the ROM
folders' `statx` 20,130 -> 120), and 1,672 M instructions to the first
frame instead of 1,781 M (the `exists` cache lookups and inserts, and
`findOrCreateFile`'s second walk of the tree); the `exists` cache no
longer holds an answer per ROM (0.77 MB with 20,010 games). On the
DE10-Nano's exFAT, where `getdents` fills no dentry cache and each
`stat` searches the folder linearly, about 20-60 us per ROM: 0.4-1.2 s
of start-up with 20,000 games, about 0.5 s for one 5,000-game folder
(estimated). What remains of the data model's start-up cost is mostly
`file_system_util` (`get_generic_path`, see
[core utilities](core-utils.md)).

### Memory per game (wave 6, phase B)

Batocera enables the "all games" collection by default, so every game
also has a collection entry (`CollectionFileData`). What changed, same
behavior:

* Copy-on-write metadata (Batocera's B10): `MetaDataList`'s values and
  side list live in shared buffers (`Arc`; scraper results cross
  threads). A copy (`new_collection`, `refresh_metadata`, the genre
  filter's scratch copy) allocates nothing; a change builds the changed
  list's own buffer, the other copies keep theirs, so ES's copy
  semantics (`metadata = mSourceFileData->metadata`, refreshed by
  `refreshMetadata()`) are unchanged. Tests check the sharing and the
  independence of both copies.
* The end offsets of the values (an inline `[u32; 18]`) move into the
  value buffer, after the text (4 bytes per value of its own, last value
  first, so a value is found with one popcount): a `MetaDataList` is 48
  bytes instead of 120 (24 instead of 96 on ARMv7), a `FileData` 144
  bytes instead of 232 (allocation included). The buffer is written in
  one allocation with `memcpy` (no intermediate `String`); `get` reads a
  value as `str` without validating it again (`unsafe`, the buffer only
  holds whole `str`s).
* A file's path is an `Rc<str>` shared with its collection entries, and
  a folder's by-file-name map (`ChildrenByFilename`, looked up with any
  string like the `std::map`) keys a child by a slice of its path: no
  copy of the file name per game, nor of the full path per collection
  entry (`getKey()`), and no `String` built by `add_child` /
  `remove_child`.
* `populate_folder`, `FileData::new` (the default name), `is_arcade_asset`
  and the filter index's `isImage` borrow the stem or extension from the
  path (`path_stem`, `path_extension`, compared with
  `file_system_util::get_stem` / `get_extension` by a test) instead of
  building two or three `String`s per game; `set_str` sets a value
  without building a `String`.

Measured (`large-startup`, 30 systems, 8,050 games, "all games" on;
`perf-stats` counters and callgrind), before -> after:

| Metric | Before | After |
|---|---|---|
| live heap at the first frame (and at rest) | 44.13 MB | 34.59 MB |
| allocations before the first frame | 331,478 | 257,859 |
| RSS peak | 71.9 MB | 60.5 MB |
| heaptrack peak heap | 44.4 MB | 41.0 MB |
| `Ir`, collections (`load_config` -> `update_systems_list`) | 118.9 M | 113.9 M |
| `Ir`, system loading (30 `SystemData::create`, worker threads) | 553.2 M | 555.4 M |
| `Ir`, `FileFilterIndex::add_to_index` | 96.1 M | 99.0 M |

About 1.2 KB less per game with its "all games" entry (9.5 MB for 8,050
games, about 24 MB for 20k), 9 allocations less per game. The heap peak
now comes from the systems loading in parallel (see "Start-up heap peak"
below), not from the data model. CPU: about neutral
(-5 M `Ir` for the collections, +2 M for loading, +3 M for the filter
index, whose metadata reads cost a popcount more on x86-64 without
`POPCNT`; ARMv7 NEON counts bits in a few instructions): within a few ms
on the DE10-Nano either way. Cost when collections are off: none (a
source game's buffers and keys cost what they cost before, plus the 16
bytes of `Arc` / `Rc` counters per path and per value buffer, against
the 72 bytes of offsets and 8 bytes of path capacity saved).

The by-file-name maps hash with FxHash instead of SipHash (wave 6,
phase B): their keys are the file names and paths of the user's own
folders, with no hash flooding to resist, and every game is hashed when
scanned, when its gamelist entry is found and when it joins a
collection. Nothing is produced in their order (SipHash's is random per
process). `huge-startup` (20,010 games): 1,138.5 M -> 1,100.7 M
instructions to the first frame, 388.7 M -> 360.0 M on the main thread
(`add_child` 68.8 M -> 35.4 M), about 60 ms on the DE10-Nano.

Not done (start-up and memory review, #7 and #8): descriptions stored
compressed, and collection entries pointing at their game instead of
being whole `FileData`s. `MetaDataList::get` returns a `&str` borrowed
from the list's buffer to every reader (views, sorts, the text filter,
saving); a compressed description needs either a decompressed copy
kept per list (the memory back once a game was shown or searched) or
`get` returning an owned or guarded string at every call site. On the
`huge` home the metadata values are 12.2 MB at the heap's peak (about
600 bytes per game, mostly the descriptions); the fixture's repeated
text would overstate what deflate saves on real descriptions.

### Start-up heap peak (threaded loading)

The live heap of `large-startup` (30 systems, one of 5,000 games, 29 of
100, threaded loading on) is 33.1-33.4 MB at the first frame, its peak
45-47 MB (`perf-stats`, three runs). heaptrack places most of the
difference in one parsed document: the 5,000-game `gamelist.xml` (4.0 MB) held while its
entries are read (the file's bytes, 4.0 MB, and the node array, 4.65 MB);
the other 29 systems' documents (77 KB files) are small. That
document cannot be dropped earlier: `parseGamelist` reads the metadata
from it, and the system's files exist before (the folder scan). What
the threads add is the overlap: the other systems' files, metadata and
`exists` answers (about 4.7 MB) are loaded while the large document is
alive, plus whatever the busy workers hold at that moment.

| `ThreadedLoading` (`large-startup`) | peak heap | live at the first frame |
|---|---|---|
| on (15 workers on the development PC) | 45.6-47.2 MB | 33.4 MB |
| off (one system after the other) | 37.4 MB | 33.4 MB |

On the DE10-Nano the single worker loads the systems in order, so its
peak is the second line's (the largest gamelist's document on top of the
systems loaded before it). Bounding the gamelist bytes parsed at once
(the follow-up's proposal) cannot lower the peak below that, and only
does so on boards with several workers by making the other workers wait
while a large gamelist is parsed: start-up becomes the large system's
load plus the others' instead of the longer of the two (about 19 % more
system-loading time on a 4-core Raspberry Pi with this home, estimated
from the share of the games). Not done: the start-up time is the cost,
and the boards with several cores have the RAM; the DE10-Nano gains
nothing. Shrinking the document itself (the node array, 40 bytes per
node: about 23 nodes per game) is the remaining lever, in the pugixml
port.

## Stub contracts used

When this module was ported, `collection_system_manager::{load_collection_systems,
update_systems_list, refresh_collection_systems, get_system_to_view}`,
`view_controller::reload_and_go_to_start`, and `window::{init, deinit,
render_loading_screen}` were stubs. They are all ported now (see
[collections](app-collections.md)), and `load_config` is also
tested end to end (`system_data/tests.rs`); `launch_game` is still tested
through `launch_command` and the statistics update.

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
filter indexes (the genres as Batocera's genre ids, indexed on first use) and kid /
kiosk modes, collection entries, media paths,
MAME names and BIOS sets, `%ROM%` expansion and escaping, launch
statistics, random games and systems, `getNext` / `getPrev`, threaded
loading order, local themes with system variables, metadata defaults and
XML, platform ids and the UI mode passkey. Batocera's metadata: the
extended table, sparse storage (no allocation without Batocera keys),
the compact values against a map of strings, values of any length, copies
sharing their storage until changed, and the `match` against the
declarations, get / set semantics,
`<hash>` migration, `<scrap>` dates, the `id` attribute, folder game
keys, structured elements kept, player ranges, and in `gamelist.rs` the
byte-exact rewrite of an ES-only gamelist, a rewrite keeping Batocera
keys and unknown data, and the recovery journal (replay after a crash,
stale entries ignored then removed, no gamelist, default-only entries,
other save modes, size baseline after an asynchronous save), dot-files
listed in a gamelist (hidden, not written unless changed, not with
`ParseGamelistOnly`), and the gamelist tools (pack output and
`gamelist.xml.old`, untouched complete gamelists, packing during UPDATE
GAMELISTS and the settings restored, cleaning with relinks, added
entries, deleted and kept media, memory sync and re-journaled changes,
folders shared with another system, media referenced through a symlink,
usage reset and redetection saving only changed games).
`tests/es_reference_gamelist.rs` adds Batocera keys to its random
gamelists and has the reference ES load every gamelist MiSTerStation
wrote: ES sees the same metadata. Dot-files listed in its gamelists are
hidden here and not in ES (documented deviation "app-data: Batocera: a
dot-file listed in a gamelist is loaded hidden"): trees, sorts and
written gamelists that differ are compared again without the `hidden`
flag of dot-files. Without `ShowHiddenFiles`, the displayed game count
and `getFilesRecursive(mask, true)` leave out the hidden games as
Batocera does (documented deviation "batocera-launch: the displayed games
leave out hidden games unless ShowHiddenFiles"): they are compared with
ES's without the games hidden here.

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
[^batocera-features]: Inventory of Batocera EmulationStation features for MiSTerStation
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bat-metadata]: Batocera MetaData.cpp
[^bat-gamelist]: Batocera Gamelist.cpp
[^bat-filedata]: Batocera FileData.cpp
