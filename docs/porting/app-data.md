---
type: Porting Notes
title: App data model (FileData, SystemData, Gamelist, MetaData, sorts, filters, UI mode)
description: "How MiSTerStation holds games, systems, gamelists and metadata: ES's data classes in Rust, Batocera's additional metadata, gamelist recovery and tools, and the ES bugs fixed."
tags: [porting, es-app, filedata, systemdata, gamelist, metadata, sort, filter, uimode, launch, mister, batocera]
status: draft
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
  - { id: bat-metadata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/MetaData.cpp, title: Batocera MetaData.cpp }
  - { id: bat-gamelist, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/Gamelist.cpp, title: Batocera Gamelist.cpp }
  - { id: bat-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: Batocera FileData.cpp }
  - { id: bat-guimenu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: Batocera GuiMenu.cpp }
  - { id: bat-viewcontroller, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: Batocera ViewController.cpp }
  - { id: bat-systemdata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: Batocera SystemData.cpp }
---

# App data model

The games, systems, gamelists and metadata: ES's `es-app/src` data
classes, ported function by function
([architecture](../ARCHITECTURE.md)), with Batocera's metadata, gamelist
recovery and gamelist tools added. ES's comments, log messages and quirks
are kept.

## Files

| ES | Rust |
|---|---|
| `FileData.{h,cpp}`[^es-filedata][^es-filedata-h] | `src/app/file_data.rs` |
| `SystemData.{h,cpp}`[^es-systemdata][^es-systemdata-h] | `src/app/system_data.rs` |
| `Gamelist.{h,cpp}`[^es-gamelist] | `src/app/gamelist.rs` |
| `MetaData.{h,cpp}`[^es-metadata] | `src/app/meta_data.rs` |
| `FileSorts.{h,cpp}`[^es-filesorts] | `src/app/file_sorts.rs` |
| `FileFilterIndex.{h,cpp}`[^es-filterindex] | `src/app/file_filter_index.rs` |
| `PlatformId.{h,cpp}`[^es-platformid] | `src/app/platform_id.rs` |
| `views/UIModeController.{h,cpp}`[^es-uimode] | `src/app/views/ui_mode_controller.rs` |

Functions keep ES's names in snake_case. `fileTypeToString` and
`stringToFileType` have no counterpart: ES declares them and defines them
nowhere.

## Ownership

| ES | Rust |
|---|---|
| `FileData*` | `FileDataRef = Rc<FileData>` |
| `mParent`, `mSystem` | `Weak` links: folders own their children, systems own their root |
| `metadata` | `RefCell<MetaDataList>` |
| `mChildren`, `mChildrenByFilename`, `mFilteredChildren`, `mSortDesc` | a boxed `FolderData`, allocated for folders only |
| `SystemData*` | `SystemDataRef = Rc<SystemData>`; theme, filter index and shuffled games behind `RefCell` |
| `SystemEnvironmentData*` | `Rc<SystemEnvironmentData>`, immutable, with the system's `<mister>` element |
| `SystemData::sSystemVector` | thread-local: `system_vector()` (snapshot) or `with_system_vector(f)` |
| `sSystemVectorShuffled`, `sURNG` | thread-local; `with_urng(f)` |
| `delete file` | `FileData::destroy()`: unlink from the parent, leave the filter index, clear the children |
| `delete system` | `SystemData::destroy()` (save on exit, delete the root), then drop the `Rc` |
| `UIModeController::getInstance()->foo()` | `ui_mode_controller::foo()` |

`get_children_list_to_display()` returns a borrow: clone the list before a
call that may display the same folder again.

### CollectionFileData

ES's subclass is an optional part of `FileData` (source file, cached
name, dirty flag), made by `FileData::new_collection(file, system)`. The
virtual functions test it:

| ES virtual | `FileData` | `CollectionFileData` |
|---|---|---|
| `getName()` | metadata `name` | source name, without parentheses unless `CollectionsShowParenthesisData`, plus ` [SYSTEM]` when `CollectionShowSystemInfo`; cached until `refreshMetadata()` |
| `refreshMetadata()` | nothing | takes the source's metadata, marks the name dirty |
| `getSourceFileData()` | itself | the source |
| `getKey()` | file name | full path |

## Launching a game

`FileData::launch_game` follows ES's sequence: stop the sound, the volume
control, the input and the window; fire `game-start` with
`rom, basename, name`; run the command; fire `game-end`; start everything
again; then update `playcount` and `lastplayed` on the source file, the
collections, and the gamelist. The cursor restore is in
`ViewController::launch`[^es-viewcontroller]. The command itself, the play
time, the exit codes and Batocera's options are in the
[launch notes](batocera-launch.md).

What SDL does inside ES's deinit and init calls is the platform's job
here. `es_main` registers one `LaunchPlatform`
(`file_data::launch_platform`):

* `release(events, for_core)`, after `InputManager` and `Window` are shut
  down, drops the display; with `for_core` it also gives the framebuffer
  to the core;
* `reacquire(for_core)`, before `Window::init`, takes the framebuffer back
  when a core ran, recreates the display and returns the event source.

A system with a `<mister>` element, on a MiSTer, replaces the command by
`mister::launcher` and waits for the menu core to come back
([MiSTerStation on MiSTer](../MISTER.md))[^mister]. Statistics are updated
only when the game exited with code 0, which for a core means that it
started.

## SystemData

`loadSystem` reads `<system>` with pugixml's text rules (the first text or
CDATA child; blank text dropped), plus `<mister>` through
`MisterSpec::from_system_node`. An invalid `<mister>` is logged and
ignored: the system keeps its `<command>`[^es-systems-md]. The example
configuration is ES's, except that its first comment names MiSTerStation.

### Game drives

In MiSTer mode, a system with `<mister folder=...>` also shows its folders
on the merged USB drives and network shares
(`SystemEnvironmentData::roots`). `populateFolder` runs on each, in
Main_MiSTer's order, into one tree: the first copy of a game wins, folders
of the same name are merged, and each folder keeps its own `gamelist.xml`
(`gamelist::Part`). Without merged storages `roots` is empty and the path
is ES's. See the [game drives notes](mister-game-drives.md).

### Threaded loading

With `ThreadedLoading`, on two cores or more (ES: more than two), systems
load on a pool of two workers per core, Batocera's size. ES's pool has one
worker per core but one: a single one on the DE10-Nano. With 12,600 scraped games over ten
systems, four workers make the system view usable 0.25 to 0.5 s sooner on
the DE10-Nano, for 0.2 to 0.3 MB more heap at the peak
([performance](../performance.md#starting)).

* The main thread reads the `<system>` elements; each worker builds the
  whole graph of a system (environment, file tree, theme); the main thread
  collects the graphs once the pool is done.
* `Rc` graphs cross threads in `LoadedSystem` (`unsafe impl Send`). This is
  sound because such a graph is closed: only its own members hold its
  `Rc`s, and it moves as a whole. The one shared value, a Batocera theme's
  environment, is an `Arc`.
* The result does not depend on the number of workers. Systems keep their
  file order, and the log lines of a system are held back and written in
  that order (`core::log::capture`).
* Collection systems are `Rc`-based, so they are made on the main thread
  while the workers run.
* A worker first asks the [library index](library-index.md): a valid one
  gives the tree without scanning the folder or reading the gamelist.

## Gamelist

`es_systems.cfg` and `gamelist.xml` are read by a port of pugixml, so
every file ES loads also loads here, control characters and odd encodings
included. `update_gamelist` removes the entries of the changed files,
appends the new ones (keys in declaration order, paths relative with `./`
or `~/`) and keeps everything else as pugixml would write
it[^es-gamelists-md].

With `AsyncFileIO`, a thread writes the file; `wait_for_gamelist_writes`
joins it. `es_main` calls that before[^es-main] and again after
`delete_systems()`: ES's pending futures block at exit, Rust threads do
not.

### Duplicate entries

Some tools write a file twice in one gamelist. ES lets the last entry
replace the first and loses its values. As in Batocera, an entry sets only
the values it holds (`MetaDataList::merge`)[^bat-metadata][^bat-gamelist]:

* an empty element whose default in Batocera is empty (`<genre />`,
  `<players />`, `<publisher />`, `<developer />`) or
  `<rating>0.000000</rating>` sets nothing;
* a value at ES's default but not at Batocera's (`<players>1</players>`,
  `<developer>unknown</developer>`) is a value and replaces an earlier one;
* an empty value of a key whose default is not empty (`<playcount>`,
  `<favorite />`) is set;
* a later empty `<name>` gives the file's display name.

When such a file is saved, one entry replaces them all. It holds the
merged metadata and the unknown elements and attributes of every entry (a
later entry's elements of one name replace the earlier one's; `<scrap>`
elements are matched by scraper). Batocera removes only the last entry, so
the first one's old values come back at the next start.

### Gamelist recovery

With `SaveGamelistsMode` "on exit" (the default), ES writes gamelists only
when it quits, and a power cut loses the session's play counts, favorites
and edits. Batocera journals each change[^bat-gamelist], and so does
MiSTerStation, without a setting:

* each change writes the game's entry to
  `~/.emulationstation/recovery/<system>/<path in the system>.xml`, in a
  `<gameList parentHash="...">` whose value is the size of the gamelist;
* at the next start, the entries whose `parentHash` matches the gamelist's
  size are loaded after it and their files marked changed;
* a save removes the system's recovery files, once the write has landed.

Entries are written after a launch, a metadata edit, a favorite or
collection toggle, and a scrape. "Always" and "never" modes write none.
Cost: one small file with an `fsync` per change; at start, one listing of
`recovery/`, and per system with entries one `stat`, one listing and one
small parse per entry.

Differences from Batocera, each fixing a loss:

* the file is named `a.zip.xml`, not `a.xml`, so that `a.zip` and `a.7z`
  do not overwrite each other;
* an entry back to its default removes its recovery file;
* after a save, new entries carry the size just written; Batocera keeps
  the size read at start and ignores them later.

A change made while an asynchronous write is running loses its recovery
file when the write lands: it is still saved on exit, but a crash in that
window loses it.

### Dot-files

The scan skips a file whose name starts with a dot, unless
`ShowHiddenFiles`. When a gamelist lists one, ES shows it; Batocera loads
it as hidden[^bat-gamelist], and so does MiSTerStation, except with
`ParseGamelistOnly`. The flag alone does not make the gamelist be saved.

### Gamelist tools

Actions of the menus, from Batocera. A rewritten gamelist is kept as
`gamelist.xml.old` and replaced atomically.

| Batocera | Rust |
|---|---|
| `packGamelist` | `gamelist::pack_gamelist` |
| UPDATE GAMELISTS (`reloadAllGames` with its temporary settings)[^bat-viewcontroller][^bat-systemdata] | `gamelist::UpdateGamelists::begin()`, which restores the settings when dropped |
| CLEAN GAMELISTS & REMOVE UNUSED MEDIA[^bat-guimenu] | `gamelist::cleanup_gamelist`, returns counts |
| RESET GAMELISTS USAGE DATA | `gamelist::reset_gamelist_usage_data` |
| REDETECT ALL GAMES' LANG/REGION | `gamelist::redetect_languages_and_regions` |

* **Pack** removes the entries ES would not load (no path, outside the
  system's folder, missing file) and the references to missing media. UPDATE
  GAMELISTS runs it when the user trusts the gamelists
  (`ParseGamelistOnly`), since missing games would stay listed otherwise.
* **Clean** also drops the entries the system did not load, replaces a
  missing media reference with a file named after the game when there is one
  (`images/<stem>-image.png`, `videos/<stem>-video.mp4`,
  `manuals/<stem>-manual.pdf`...), adds the loaded files the gamelist does
  not list, then **deletes** the files of `images`, `videos`, `manuals`,
  `downloaded_images` and `downloaded_videos` (in the system's folder or
  its `media` folder) that nothing references, except `.txt`, `.xml` and
  `.old` files.
* **Reset** clears `gametime`, `playcount` and `lastplayed`; **redetect**
  runs the language and region detection on every game. Both save only when
  a value changed, and not at all in "never" mode.

Differences from Batocera, which fix its bugs:

* root elements other than `<game>` and `<folder>` (`<provider>`...) and
  media elements with children are kept;
* a missing media reference is replaced in place, in memory too; Batocera
  adds a second element and the broken first one is still the one read;
* media are looked up by file name, as scrapers name them, not by display
  name;
* media found for the added entries, referenced by changes not saved yet
  or by another system sharing the folder, or reached through a symlink,
  are not deleted; nor are the entries of a gamelist shared with another
  system;
* recovery entries are cleared only when the gamelist was written.

The tools also run on hidden systems, which Batocera skips
([known limits](follow-ups.md)).

## Metadata

ES keeps a `std::map` per file. Here the values that differ from their
default follow each other in one string, with their end offsets and a bit
mask of the keys that have one; a key is found with a `match`. A game
costs one allocation, or none when it has only defaults. The offsets are
written as 7-bit bytes, so the buffer stays valid UTF-8 and values are
read without `unsafe` and without checking the whole text again: that
check doubled the time of a sort by name. Keys outside the declarations
go to a side list. Copies of a list share both until one of them changes,
which makes a collection entry's copy free.

`get` of an undeclared key panics where ES's `map::at` throws; `get_opt`
returns `None`.

## Extended metadata

Batocera's keys[^bat-metadata] are read and written with Batocera's
behaviour, and `gamelist.xml` stays compatible with ES both ways: ES
ignores what it does not know, and a gamelist with only ES's keys is
written byte for byte as ES does.

* **Keys**: `tags`, `emulator`, `core`, `fanart`, `titleshot`, `manual`,
  `magazine`, `map`, `bezel`, `cartridge`, `boxart`, `boxback`, `wheel`,
  `mix`, `family`, `genres`, `arcadesystemname`, `crc32`, `md5`,
  `gametime`, `lang`, `region`, `cheevosHash`, `cheevosId`, `id`,
  `multidisk`. `id` is an attribute; `genres` lives in memory only.
* **Folders** accept these and the game keys ES does not declare for them
  (`favorite`, `hidden`, `playcount`...).
* **`<hash>`**, an older name, is read as `crc32`.
* **`<scrap name date/>`** elements hold the last scrape of ScreenScraper,
  TheGamesDB, HfsDB and ArcadeDB.
* **`players`** keeps ES's type and default; `parse_players_range` reads
  Batocera's forms[^bat-filedata]: `"1-4"` is 1 to 4, `"2+"` is 2 to
  99999, `"4"` is 1 to 4.
* **On a Batocera installation**, a value at ES's default but not at
  Batocera's (`<rating>0</rating>`, `<players>1</players>`) is kept when
  the entry is rewritten, as Batocera does.

These values are sparse: a game without them costs no memory, and a value
costs 20 bytes on ARMv7 plus its text. Reading makes one pass over an
entry's children, where ES searches them once per declared key.

A rewritten entry has ES's keys in ES's order, the Batocera keys that are
set, the `<scrap>` elements, then every element and attribute the metadata
does not write, in order.

Differences from Batocera: a `<scrap>` date must have the
`YYYYMMDDTHHMMSS` form; a `<genres>` element is kept as unknown data
instead of dropped; `set` marks the list changed even for the same value,
as ES does.

## Sorts

`SORT_TYPES` is ES's table of 20 sorts. `FileData::sort` computes each
file's key once and sorts with a port of libstdc++'s
`std::stable_sort`[^libstdcxx-algo]. Its exact algorithm matters:
`compareTimesPlayed` is not a strict order when folders and games are
mixed, so another sort would give another list. ES's comparators are kept
in the tests as the reference.

A list whose keys are already in order is left alone
(`file_sorts::is_in_order`). Collections are sorted again after each
launch and favorite toggle, mostly for nothing: at 20,000 games that saves
an estimated 35 to 50 ms on the DE10-Nano.

Batocera's "file creation date" sort reads each file's date once per
session. Batocera reads it at every comparison, which on a cold SD card
takes seconds.

## Filters

`FileFilterIndex` keeps one state per filter type, in ES's order and with
ES's labels. `setUIModeFilters` hides the hidden games in kiosk mode and
shows only kid games in kid mode, unless `ForceDisableFilters`.

ES counts every game of every system at start, though only the filter
menu, `setFilter` and imported indexes read the counts. Here the index of
a system, of "all games" and of the favorites keeps its root folder
(`defer_indexing`) and counts at the first such read. That saves 206 M
instructions at start with 20,010 games, about 0.35 s on the DE10-Nano.

## UI mode

`listen(config, input)` follows the passkey (`UIMode_passkey`, by default
`uuddlrlrba`); completing it sets `UIMode` to `Full` and saves.
`monitor_ui_mode()` rebuilds the views when the setting changed.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| Where | In ES | Here |
|---|---|---|
| `updateGamelist`, `addFileDataNode`[^es-gamelist] | a changed entry is rebuilt from the declared keys: other tools' elements and attributes (`<md5>`, `<region>`, `id`) are lost | they are kept, after the metadata |
| `updateGamelist` | only entries of the changed file's tag are removed: a game also listed as a `<folder>` loses each change at the next start | the entries of both tags are removed |
| `updateGamelist` | the file is truncated in place, so a power cut destroys it; two asynchronous writes may land in the wrong order | temporary file, sync and rename (in place only when the file system refuses them); each write joins the pending one |
| `updateGamelist` | never resets the changed flags: every later save rewrites the same entries | reset once the file is written; kept if the write failed |
| `writeExampleConfig`[^es-systemdata] | written in place | atomic |
| `loadConfig` with `AsyncFileIO` | a reload may read a gamelist before its write lands, then save the old entries | `parse_gamelist` joins the pending write first |
| `populateFolder` | the test for recursive links compares prefixes: `<root>/sublink -> <root>/sub` is skipped | the target must be the path or one of its parents |
| `manageGenreEntryInIndex`[^es-filterindex] | an inverted test: the first genre of `A/B` is never offered in the filter | the filter uses [Batocera's genre ids](batocera-sort-filter.md), where a sub-genre's parent is a key too |
| `resetIndex`, `clearIndex` | clear copies: counts are never reset | the maps are cleared |
| Sort by "last played" with folders | throws, ES aborts | folders compare as `""` |
| Rating filter | a rating that is not a number aborts ES | logged and counted as `UNKNOWN` |
| `getNext`, `getPrev` | undefined on a system missing from the list; loop forever when no system is visible | start from an end; one round at most |
| `deleteSystems` | the shuffled list keeps deleted systems | cleared |
| `launchGame`, `%BASENAME%`[^es-filedata] | the name goes to the shell raw: a ROM named `$(reboot).zip` runs `reboot` | the characters the template's quotes do not hold get a backslash; ordinary names give ES's exact command ([launch notes](batocera-launch.md)) |

## Deliberate differences

| ES | MiSTerStation | Why |
|---|---|---|
| comparators read the metadata and settings again at each comparison | keys computed once per sort | same order, no allocation |
| `updateGamelist` parses every gamelist at exit | returns first when no file of the system changed | Batocera's order[^bat-gamelist]; an unreadable gamelist with nothing to save is not logged |
| it compares every entry with every changed file, and edits a document | a set of paths; the output is written straight from the parsed file | same bytes |
| `createFromXML` searches each key | one pass | same values |
| `get` of a folder's `playcount` throws | returns the default | Batocera accepts all keys everywhere |
| each arcade file is named through the MAME names while loading | only the files the gamelist left unnamed | the 8 MB of name databases are not read for the others; their "Parsing XML file" lines come later |
| `parseGamelist` checks each entry's file on the disk | an entry the scan has just listed is taken from the tree; links, deeper files and other spellings are still checked | each `stat` on exFAT searches the folder: an estimated 0.4 to 1.2 s with 20,000 games |

## ES quirks kept

* `getImagePath` looks for `images/<name>-image.png|jpg` even with
  `LocalArt` off; the other media need it on.
* `getFilesRecursive`: `PLACEHOLDER` (3) matches both the `GAME` and
  `FOLDER` masks.
* A folder whose name matches an extension is a game (higan).
* `ignoreLeadingArticles` removes an article found at the start everywhere
  in the name, then tries the next articles on the result.
* `compareTimesPlayed` is false when either file is a folder.
* A `MetaDataList` starts with its changed flag raised; files reset it.
* `setFilter` with values absent from the index still filters: nothing is
  shown.
* `addFileDataNode` drops an entry that has only the default name.
* The loading step of "Favorites" uses an integer division.
* `getRandomSystem` and `getRandomGame` draw without replacement until
  their list is empty.
* `UIModeController::listen`: a wrong input resets the sequence and is not
  tested as its start.
* `exists()` remembers its answers[^core-utils]: a gamelist created after a
  negative check is not seen before the next start.

## Performance

**The displayed list is kept.** ES and Batocera rebuild
`getChildrenListToDisplay` at each call: with sub-folders, every game is
listed, tested and sorted, an estimated 40 to 60 ms at 20,000 games on
the DE10-Nano, up to three times per action. The list is kept with a
stamp made of the generations of the data, the settings and the system
settings, and rebuilt when one moved. Every mutable borrow of a game's
metadata, a folder's children or a filter index counts as a change
(`ChangeCell`), so a change cannot be forgotten; a needless borrow only
costs a rebuild. In test builds, each reuse is compared with a rebuilt
list.

**Memory per game.** "All games" is on by default as in Batocera, so each
game has two `FileData`s. The entry shares its source's metadata and path
(`Rc<str>`), and a folder's map uses a slice of the path as its key. A
`MetaDataList` takes 24 bytes on ARMv7. With 30 systems and 8,050 games,
the live heap is 33 to 35 MB at the first frame.

**Peak at start.** The peak, 45 to 47 MB with that library on a PC with
15 workers against 37 MB without threads, comes from the largest gamelist:
its document (twice the size of the file) is alive while the other systems
load. Limiting how much is parsed at once was rejected: it would only move
the wait to the start-up time.

**Not done.** Storing descriptions compressed (about 600 bytes per game,
mostly descriptions) would need a decompressed copy, or another type,
for every reader of a value.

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
[^libstdcxx-algo]: libstdc++ stl_algo.h (std::stable_sort)
[^mister]: MiSTerStation on MiSTer FPGA
[^core-utils]: Core utilities porting notes
[^bat-metadata]: Batocera MetaData.cpp
[^bat-gamelist]: Batocera Gamelist.cpp
[^bat-filedata]: Batocera FileData.cpp
[^bat-guimenu]: Batocera GuiMenu.cpp
[^bat-viewcontroller]: Batocera ViewController.cpp
[^bat-systemdata]: Batocera SystemData.cpp
