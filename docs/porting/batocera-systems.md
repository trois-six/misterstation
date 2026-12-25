---
type: Porting Notes
title: "Batocera systems: es_systems.cfg, groups, emulators, scan and theme variables"
description: "What Batocera adds to the model of a system: more elements in es_systems.cfg, groups, a choice of emulators, faster and stricter folder scans, hidden systems, multi-disc games, statistics and the variables given to themes."
tags: [porting, batocera, systems, es-systems, scan, groups, emulators, theme]
status: draft
sources:
  - { id: theme-format, resource: /porting/batocera-theme-format.md, title: Batocera theme format }
  - { id: batocera-system-data, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: batocera-file-data, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp (content files)" }
  - { id: batocera-platform-id, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/PlatformId.cpp, title: "Batocera PlatformId.cpp" }
  - { id: batocera-fs, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/FileSystemUtil.cpp, title: "Batocera FileSystemUtil.cpp (FileCache, preloadFileSystemCache)" }
  - { id: es-system-data, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp, title: "RetroPie SystemData.cpp" }
---

# Batocera systems

Batocera's model of a system is richer than ES's[^batocera-system-data].
MiSTerStation has it with Batocera's behavior; `es_systems.cfg` stays
readable by ES, which ignores the added elements, and RetroPie themes get
exactly ES's variables.

| What | Rust |
|---|---|
| Gamelists next to the ROMs | `SystemData::get_gamelist_path` |
| `<manufacturer>`, `<release>`, `<hardware>` | `SystemMetadata`, `get_system_metadata`, `get_system_metadata_or_default`, `resources/systems.tsv` |
| Hidden extensions of a system | `get_hidden_extensions` (`<system>.HiddenExt`), applied by the list builder (`file_data.rs`) |
| Group systems | `SystemData::create_grouped_systems`, `is_group_system`, `is_group_child_system`, `get_parent_group_system`, `get_all_group_names`, `get_group_child_system_names` |
| `es_systems_custom.cfg`, `es_systems_*.cfg` | `get_config_path`, `load_additional_config`; `load_system_named` (`loadSystem(name, fullMode = false)`: one system outside the list, no theme, for the web API's `/addgames`) |
| Extensions without case, comma lists | `SystemEnvironmentData::is_valid_extension`, `read_list` |
| Hidden and empty systems | `hidden_systems`, `is_hidden`, `is_visible`, `load_empty_systems`, `load_system` |
| Media folders skipped, depth limit | `populate_folder`, `get_index_directory_depth` |
| Statistics | `GameCountInfo`, `get_game_count_info`, `update_displayed_game_count`, `get_property` |
| Platforms and arcade boards | `platform_id::{get_platform_id, get_platform_id_ignore_case, ARCADE_SYSTEMS, get_arcade_system}` |
| Image viewer | `PlatformId::Imageviewer`, `is_image_viewer` |
| Emulators and cores | `EmulatorData`, `CoreData`, `get_emulators`, `get_emulator`, `get_core`, `get_default_emulator`, `get_default_core`, `get_launch_command`, `get_core_names`, `has_emulator_selection` |
| Multi-disc content | `system_data::multi_disk` |
| Directory listing cache | `file_system_util::{warm_directory_cache, preload_file_system_cache, get_directory_files, note_file_created}`, `SystemData::preload_media_listings` |
| Per-system overrides | `get_bool_setting`, `get_show_filenames`, `get_show_parent_folder`, `get_show_favorites_first`, `get_folder_view_mode`, `get_show_flags`, `get_show_tags`, `ShowHiddenFiles` in the scan |
| Theme variables | `SystemData::load_theme`, `add_batocera_theme_variables` |

# `es_systems.cfg`

* Added elements, read with the file: `<manufacturer>`, `<release>`
  (an integer, 0 when missing or not a number), `<hardware>`, `<group>`,
  `<emulators>` (below). ES ignores all of them.
* `<platform>` names are matched lower-cased (Batocera), with Batocera's
  names added to ES's; `ignore` on the `imageviewer` system is the image
  viewer platform.
* `<extension>`: ES's list (duplicates removed, case kept, so
  `get_extensions` is unchanged); matching is case-insensitive
  (`is_valid_extension`), so `.nes` also finds `GAME.NES`.
* `es_systems_custom.cfg` in `~/.emulationstation` replaces
  `es_systems.cfg` for reading; the `es_systems_*.cfg` overlays of
  `~/.emulationstation` (name order) replace the elements of the systems
  they name (an empty element removes it, `<emulators>` always replaces)
  or add systems. Lean: only the user folder is listed (Batocera also lists
  the program folder): one `readdir` at boot. Batocera bug fixed: a
  malformed overlay is skipped; Batocera stops at it and ignores the
  following ones.
* Threaded loading (`ThreadedLoading`, off by default as in ES) is used
  from 2 cores (Batocera; ES: 3), so the DE10-Nano can use it.

## Emulators and cores

`<emulators><emulator name command incompatible_extensions><cores><core
default netplay command incompatible_extensions>name</core>`. The
`<emulator>` elements may also sit directly in `<system>`, the `<core>`
elements directly in `<emulator>`. Resolution, as Batocera:

* emulator: the `<system>.emulator` choice of `system_conf` when it names
  one of the emulators, else the emulator of the first `default="true"`
  core, else the first;
* core: the `<system>.core` choice when it is a core of the chosen
  emulator, else that emulator's default core, else its first;
* command: the core's `command`, else the emulator's, else `<command>`.

A system without `<emulators>` keeps ES's `<command>` and offers no
choice. Launching with the choice belongs to the launcher.

* Features come from `es_features.cfg` (`app::custom_features`, read on
  first use; `load_config` invalidates it where Batocera reloads it, once
  per load: the cache stays locked while the catalog loads, so the system
  loaders running in parallel wait for the first one's catalog instead of
  each parsing the file, 483 KB in Batocera 43.1):
  `is_current_feature_supported(flag)` asks the catalog for the chosen
  emulator and core; without the file, Batocera's answer (every feature
  for a system without emulators, none for one with emulators).
* `is_netplay_supported`: with the file, a core with the `netplay`
  feature; without, a `netplay="true"` core or `%NETPLAY%` in
  `<command>`. Batocera bug fixed: without the file its `loadFeatures`
  clears the `netplay` attribute, so the attribute never counts.
* `is_cheevos_supported`: with the file, a core with the `cheevos`
  feature; without, Batocera's list of systems with achievements plus
  the RetroPie and MiSTer names of the same systems (`genesis`,
  `atarijaguar`, `wonderswancolor`, `ngpc`, `msx`, `videopac`, `tg-cd`);
  a group system when one of its systems is. Computed once per system.

# System metadata data file

`resources/systems.tsv` holds the manufacturer, release year and hardware
type of 265 system names, authored for MiSTerStation from general
knowledge of the hardware, MIT like the rest of the
repository; no third-party data is reused. Its header gives
the conventions:

* Names: RetroPie, MiSTer and Batocera system names and the platform
  names of `platform_id.rs`; the names of one machine (`genesis` and
  `megadrive`, `segacd` and `megacd`, `arcade` and `mame`...) repeat the
  same row. Every system of `resources/mister/es_systems.cfg` has a row.
* Release year: the first commercial release anywhere, usually the
  Japanese launch for Japanese hardware (`nes` 1983, `snes` 1990).
* Hardware types: `console`, `portable` (handhelds), `computer`,
  `arcade`, `engine` (game engines, interpreters, fantasy consoles) and
  `port` (ports of games: manufacturer and year of the original game).
  The code adds Batocera's own values for groups (`system`) and
  collections (`Collections`, `Custom collections`).
* Unknown values are empty fields (an empty year reads as 0, shown as
  `Unknown` by `system.releaseYear`): the generic arcade systems (`arcade`,
  `mame*`, `fba`, `fbneo`, `teknoparrot`, `pcarcade`) have no
  manufacturer or year, nor do `lcdgames`, `ports`, `mrboom` and some
  engines (`lowresnx`, `vircon32`, `fpinball`, `vpinball`); several other
  engines have no year.
  `imageviewer` and `moonlight` (no hardware) have no row.

* `get_system_metadata` is what `es_systems.cfg` says (Batocera's
  behavior, used by `IsManufacturerSupported`, system sorting and menus).
* `get_system_metadata_or_default` fills each missing value from the data
  file, looked up by system name, theme folder, then `<platform>` names.
  It is used for the variables of Batocera themes only.
* Cost: the file (about 8 KB) is read and parsed on the first such
  lookup, once per process (about 20 KB kept); never for RetroPie themes.

# Gamelists

`get_gamelist_path`: `<rom folder>/gamelist.xml` if it exists, else
`~/.emulationstation/gamelists/<system>/gamelist.xml` if it exists. A new
gamelist is written next to the ROMs (ES: in the home folder); for
reading, ES's `/etc/emulationstation/gamelists/<system>/gamelist.xml` is
still the last choice, so RetroPie installations keep their gamelists.
Same number of `stat`s as ES at boot.

`file_system_util::write_file_atomic` records the written file in the
`exists` cache. ES bug fixed: a gamelist written where none existed stays
"missing" for the rest of ES's session.

# Scan

`populate_folder` keeps ES's structure with Batocera's rules:

* entries come from `get_directory_files`: their type comes from `readdir`
  (`d_type`), so the scan makes no `stat` per entry (ES: one
  `is_directory` per entry that is not a game; links and file systems
  without `d_type` still cost one);
* never entered: `artwork`, dot folders (even with `ShowHiddenFiles`),
  `media`, `medias`, `images`, `manuals`, `videos`, `assets`, `html_arrm`,
  `bezels`, `fonts`, `logs`, `screenshots`, `downloaded_*` (names compared
  lower-cased); with `PreloadMedias`, the media folders are listed into
  the listing cache instead;
* `IndexDirectoryDepth` (0: unlimited) and its per-system override
  `<system>.IndexDirectoryDepth` limit the folder levels entered;
* `<system>.ShowHiddenFiles` (`1` / `0`) overrides `ShowHiddenFiles`;
* ES's protection against recursive symbolic links is kept (Batocera
  has none), with the link flag taken from the listing.

Not reproduced (Batocera-only hard-coded folders): `wiiu`'s
`content`/`meta`, `vpinball`'s `roms`.

# Hidden and empty systems

* `HiddenSystems` (`;`-separated names): such a system is loaded but not
  visible; with `HiddenSystemsShowGames` (default) it is loaded fully so
  its games feed the collections; without, the scan runs (so the system
  stays listed in the hidden-systems menu) but its gamelist and theme are
  skipped. Collections are never hidden this way.
* `LoadEmptySystems` (Full UI mode only): a system without games (or
  whose folder is missing) is kept and visible.
* `is_visible`: ES's rule, plus: hidden or grouped systems are not
  visible, any system is with `LoadEmptySystems`.
* Batocera: a system that will be dropped as empty loads no theme (ES
  loads one, then throws it away).
* Not reproduced: Batocera skips the gamelist of a system whose scan found
  nothing; ES's behavior is kept (the gamelist can list games the scan
  skips, such as hidden files), at the cost of reading the gamelist of an
  empty system that has one.
* `get_random_system` draws only among visible-capable systems (not
  hidden, not grouped), as Batocera, so that the cursor cannot jump to a
  system absent from the carousel.

# Group systems

After loading, the systems sharing a `<group>` are gathered under a group
system:

* the system named like the group if it is loaded (it becomes a group
  system and keeps its own games), else a new system with no folder or
  command, `is_game_system` false, its full name, theme folder and
  metadata taken from the group's `es_systems.cfg` entry when there is one
  (an empty system), else the first child's manufacturer and year with
  hardware `system`;
* `<group>.ungroup` or `<system>.ungroup` keeps a system out; a system
  named like its group leaves it; hidden systems stay out;
* with `HideUniqueGroups` (default), a group of one system that has no
  system of its own is dissolved (the system is shown on its own);
* a hidden group system shows its systems ungrouped.

Each child system's **root folder** becomes a folder of the group's root
(Batocera copies it into a new folder sharing the games): the games keep
their own system, so launching, saving and collections are unchanged.
The folder gets a description (`This collection contains N game(s)...`
with the first two games) and the child theme's system logo as image
when it has none. The group system's filter index covers its systems'
games. `destroy` gives the folders back before the root is freed (from
a copy of the child list, since a group may be deleted before its
systems), and a group system without a folder of
its own never writes a gamelist.

Lean: the group's `es_systems.cfg` entry comes from the already parsed
file (Batocera parses the file again for each group). Cost: one folder
object per group, no copy of the games.

Opening a group, and the `system.subSystems` binding in the system view,
are the view controller's.

# Multi-disc content

With `RemoveMultiDiskContent` (Batocera's default: on), in systems whose
extensions include `.cue`, `.ccd`, `.gdi` or `.m3u` (and another one),
the files a sheet refers to are removed from the game list, then the
folders left empty[^batocera-file-data]:

* `.cue`: the file of each `FILE` line; `.ccd`: `<stem>.cue/.img/.bin/
  .sub`; `.m3u`: each non-comment line, relative to the sheet; `.gdi`: the
  track file names.
* The list is cached in the sheet's `multidisk` metadata in Batocera
  43.1's format, a JSON array of the files (`["./relative", ...]`); the
  game is marked changed when the cache is written, so the gamelist is
  rewritten once at exit. As in Batocera, a sheet with a cache is not read
  again (its items ending with `/` skipped, a value that is not a JSON
  array giving no file); `BuildMultiDiskContentCache` re-reads every
  sheet. A gamelist Batocera wrote is therefore not rewritten while
  nothing changes.
* Batocera bug fixed: `.m3u` entries go through `getCanonicalPath` (a
  `stat` per path component, and paths that no longer match the scanned
  tree when the ROM folder is a symbolic link); here `.` and `..` are
  removed lexically.
* Cost on: first scan, one read per sheet (a few hundred bytes to a few
  KB); then nothing per boot (no `stat`). Off, or a system without sheet
  formats: nothing.

# Statistics and bindings

`get_game_count_info` computes, in one pass over the displayed games
(plus one unfiltered count when a filter is active), the visible and total
counts, favorites, hidden, play counts, games played, play time, the most
played game and the last played date, and keeps them until
`update_displayed_game_count` (to be called by whoever changes games,
metadata or filters). `get_property(name)` is Batocera's `system` binding
namespace: the metadata, settings and capabilities (`showFlags`,
`showCheevos`...), `image` / `logo` (the theme's system logo),
`subSystems`, and the statistics (`total` as `visible / total` when
filtered, `gameTime` as `[DD:]HH:MM:SS`, `lastPlayedDate` with `%x`,
`lastPlayedDateTime` as gamelists write it, which sorts by time).
Batocera calls `setlocale(LC_TIME, "")` at start-up, so its `%x` is the
date format of the environment's locale (`LC_ALL`, `LC_TIME`, then
`LANG`, which Batocera's launcher sets from `system.language`):
`time_util::time_to_locale_string` writes glibc's `d_fmt` of each
language of Batocera's language menu (with their month and day
abbreviations where the format names them), the "C" locale's `%m/%d/%y`
for any other locale; ES's own dates stay in the "C" locale. A game counts as played (`gamesPlayed`, `playCount`) when
Batocera's `toInteger` of its `playcount` is above 0, over the displayed
games (`getFilesRecursive(GAME, true)`).
`filter` is the label of the active filters (`getDisplayLabel(true)`),
empty without one. The statistics are computed when a theme first binds
them. Cost: nothing until then.

# Per-system overrides

Through `system_conf`: `ShowHiddenFiles` (scan), `ShowFilenames`
(through the group showing the system), `ShowParentFolder`,
`FavoritesFirst`, `FolderViewMode` (`always` for the custom collections
bundle and `windows_installers`), `ShowFlags`, `ShowTags`, any bool with
`get_bool_setting`, `IndexDirectoryDepth`. One map lookup each.

# Theme variables

`load_theme` gives a RetroPie theme ES's three variables, nothing more.
A Batocera theme also gets Batocera's[^theme-format]: `global.cheevos`,
`global.cheevos.username`, `global.netplay`, `global.netplay.username`,
`cheevos.username`, `system.cheevos`, `system.netplay`,
`system.savestates`, `system.sortedBy` (the hardware type, capitalized,
when `SortSystems` is `hardware` or `hardware-year`, else the
manufacturer), `system.showSystemName`, `system.releaseYear` (`Unknown`
when unknown), `system.releaseYearOrNull`, and every property of the
system (`manufacturer`, `hardwareType`, `command`, `group`, `collection`,
`showManual`, `showSaveStates`, `showCheevos`, `showFlags`,
`showFavorites`, `showGun`, `showWheel`, `showTrackball`, `showSpinner`,
`showParentFolder`, `hasKeyboardMapping`, `isCheevosSupported`,
`isNetplaySupported`, `hasfilter`, `filter`). `global.help`,
`global.clock`, `global.architecture`, `screen.*` and `lang` are built
into the dialect.

* With the `auto` dialect, the dialect is known once the theme is parsed:
  a theme file found to be Batocera's is parsed again with Batocera's
  variables and remembered (per thread), so the other systems sharing it
  get them on the first parse (`ThemeData::load_system_file`, which
  computes them only for a Batocera parse). Cost: one extra parse per
  Batocera root file per load, its files coming from the theme file
  cache; none for RetroPie themes. With `ThemeDialect` forced, no extra
  parse.
* `system.manufacturer`, `releaseYear` and `hardwareType` take the data
  file's values when `es_systems.cfg` has none; a `hardwareType` still
  unknown is `system`, a group without a description
  has its first system's.
* `hasKeyboardMapping` costs one `stat` per system per Batocera theme
  load.
* `load_config` keeps a `theme_data::FileCacheScope` alive while every
  system loads its theme, so shared theme files are parsed once. The
  loading pass is shared by the threads holding a scope, and each threaded
  loading worker holds one, so the workers share the parsed files too (see the
  [theme notes](core-theme.md), "Performance"). Theme reloads
  outside `load_config` (view controller) hold one too.

# Directory listing cache

`file_system_util` has the folder entries of Batocera's
`FileCache`[^batocera-fs]:

* `warm_directory_cache(folder)` lists a folder once and keeps its entry
  names; `exists` then answers for any file of that folder without a
  `stat` (missing from the listing: does not exist).
* `SystemData::preload_media_listings` (called by the system view and the
  view controller when a system gets the focus; checks `UseFileCache`) lists the
  `images`, `videos` and `manuals` folders of the ROM folder on a
  short-lived thread, once per folder per session.
* The listings stay current for MiSTerStation's own changes:
  `remove_file`, `create_directory`, `write_file_atomic`, and
  `note_file_created` for files written otherwise (the scraper downloads
  call it).
* `reset_directory_cache` forgets the listings (ES's `exists` answers are
  kept, as in ES).
* Not done: Batocera also lists the system's save folder;
  `file_system_util::preload_file_system_cache` lists only `images`,
  `videos` and `manuals`.
* Cost: nothing until a folder is warmed; then one `readdir` per media
  folder per system focus (first time only), about 50 to 100 bytes of RAM
  per entry; every later media lookup in those folders is a hash lookup
  instead of a `stat`.

# Platforms

Batocera's names are added after ES's: ES's ids keep their numbers
(`PlatformCount` is still ES's count) and Batocera's ids are numbered after
it; every ES name keeps its id and its exact, case-sensitive match
(`get_platform_id`), Batocera's aliases of ES ids (`megacd`, `jaguar`,
`xegs`, `thomson`, `sg1000`...) and new ids (`naomi`, `atomiswave`,
`msx2`, `imageviewer`...) follow. `get_platform_id_ignore_case` is
Batocera's lower-cased lookup, used for `es_systems.cfg`. Not reproduced:
`bbcmicro` mapped to a second BBC Micro id. `windows` is not Batocera's
alias of Moonlight but an id of its own, with `windows3x` (ES-DE's
names, see
[MiSTer cores, MGL files and Main's favorites](mister-mgl.md)): scraped
as Batocera scrapes Moonlight (ScreenScraper's "PC Windows", 138; IGDB's
and HFSDB's Windows ids), `windows3x` as ScreenScraper's "PC Win3.xx"
(136), both as TheGamesDB's PC, on every installation. `ARCADE_SYSTEMS` is Batocera's table of 62 arcade boards by
ScreenScraper system id. The ScreenScraper ids of the new platforms
belong to the scraper notes.

# Differences from ES

* Extensions are matched without case: a `.Nes` file is a game.
* Dot folders are never scanned, even with `ShowHiddenFiles`.
* A new gamelist is written next to the ROMs, not in the home folder.

[^theme-format]: Batocera theme format
[^batocera-system-data]: Batocera SystemData.cpp
[^batocera-file-data]: Batocera FileData.cpp (content files)
[^batocera-fs]: Batocera FileSystemUtil.cpp (FileCache, preloadFileSystemCache)
