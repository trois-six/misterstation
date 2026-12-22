---
type: Porting Notes
title: "Batocera systems: es_systems.cfg extensions, groups, emulators, scan, statistics and theme variables"
description: "How MiSTerStation adds Batocera's system model to SystemData (system metadata, groups, emulators and cores, configuration overlays, gamelists next to the ROMs, the scan rules, hidden and empty systems, multi-disc content, statistics, per-system overrides, theme variables), Batocera's platform list and the directory listing cache, with their costs and the Batocera bugs fixed."
tags: [porting, batocera, systems, es-systems, scan, groups, emulators, theme]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T11:58:55Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (D14, D23-D32, D35, E1, G-5, V14)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format extensions (system variables, section 4.2)" }
  - { id: batocera-system-data, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: batocera-file-data, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp (content files)" }
  - { id: batocera-platform-id, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/PlatformId.cpp, title: "Batocera PlatformId.cpp" }
  - { id: batocera-fs, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/FileSystemUtil.cpp, title: "Batocera FileSystemUtil.cpp (FileCache, preloadFileSystemCache)" }
  - { id: es-system-data, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp, title: "RetroPie SystemData.cpp" }
---

# Batocera systems

Wave 1 of the Batocera features[^features], system model side: Batocera's
behavior is the default with no switch, `es_systems.cfg` stays readable
by ES (the new elements are additive) and RetroPie themes get exactly
ES's variables[^decisions]. Everything is re-implemented from Batocera's
behavior[^batocera-system-data], not copied.

| Item | Rust |
|---|---|
| D14 gamelists next to the ROMs | `SystemData::get_gamelist_path` |
| D23 `<manufacturer>`, `<release>`, `<hardware>` | `SystemMetadata`, `get_system_metadata`, `get_system_metadata_or_default`, `resources/systems.tsv` |
| D24 per-system hidden extensions | `get_hidden_extensions` (`<system>.HiddenExt`); the filtering belongs to the list builder (`file_data.rs`) |
| D25 group systems | `SystemData::create_grouped_systems`, `is_group_system`, `is_group_child_system`, `get_parent_group_system`, `get_all_group_names`, `get_group_child_system_names` |
| D26 `es_systems_custom.cfg`, `es_systems_*.cfg` | `get_config_path`, `load_additional_config`; `load_system_named` (`loadSystem(name, fullMode = false)`: one system outside the list, no theme, for the web API's `/addgames`) |
| D27 extensions without case, comma lists | `SystemEnvironmentData::is_valid_extension`, `read_list` |
| D28 hidden systems | `hidden_systems`, `is_hidden`, `is_visible` |
| D29 empty systems | `load_empty_systems`, `load_system`, `is_visible` |
| D30 media folders skipped, M20 depth limit | `populate_folder`, `get_index_directory_depth` |
| D31 statistics | `GameCountInfo`, `get_game_count_info`, `update_displayed_game_count`, `get_property` |
| D32 platforms and arcade boards | `platform_id::{get_platform_id, get_platform_id_ignore_case, ARCADE_SYSTEMS, get_arcade_system}` |
| D35 image viewer | `PlatformId::Imageviewer`, `is_image_viewer` |
| E1 emulators and cores | `EmulatorData`, `CoreData`, `get_emulators`, `get_emulator`, `get_core`, `get_default_emulator`, `get_default_core`, `get_launch_command`, `get_core_names`, `has_emulator_selection` |
| G-5 multi-disc content | `system_data::multi_disk` |
| V14 directory listing cache | `file_system_util::{warm_directory_cache, preload_file_system_cache, get_directory_files, note_file_created}`, `SystemData::preload_media_listings` |
| Per-system overrides | `get_bool_setting`, `get_show_filenames`, `get_show_parent_folder`, `get_show_favorites_first`, `get_folder_view_mode`, `get_show_flags`, `get_show_tags`, `ShowHiddenFiles` in the scan |
| Theme variables | `SystemData::load_theme`, `add_batocera_theme_variables` |

# `es_systems.cfg`

* Added elements, read with the file: `<manufacturer>`, `<release>`
  (an integer, 0 when missing or not a number), `<hardware>`, `<group>`,
  `<emulators>` (below). ES ignores all of them.
* `<platform>` names are matched lower-cased (Batocera), with Batocera's
  names added to ES's (D32); `ignore` on the `imageviewer` system is the
  image viewer platform (D35).
* `<extension>`: ES's list (duplicates removed, case kept, so
  `get_extensions` is unchanged); matching is case-insensitive
  (`is_valid_extension`), so `.nes` also finds `GAME.NES`.
* `es_systems_custom.cfg` in `~/.emulationstation` replaces
  `es_systems.cfg` for reading; the `es_systems_*.cfg` overlays of
  `~/.emulationstation` (name order) replace the elements of the systems
  they name (an empty element removes it, `<emulators>` always replaces)
  or add systems. Lean: only the user folder is listed (Batocera also lists
  the program folder): one `readdir` at boot. Batocera bug fixed: a
  malformed overlay is skipped; Batocera stopped at it and ignored the
  following ones.
* Threaded loading (`ThreadedLoading`, off by default as in ES) is used
  from 2 cores (Batocera; ES: 3), so the DE10-Nano can use it.

## Emulators and cores (E1)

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
  loaders running in parallel wait for the first one's catalog. Port bug
  fixed: each loader that asked before it was stored parsed the file,
  Batocera 43.1's 483 KB four times per load on the cabinet):
  `is_current_feature_supported(flag)` asks the catalog for the chosen
  emulator and core; without the file, Batocera's answer (every feature
  for a system without emulators, none for one with emulators).
* `is_netplay_supported`: with the file, a core with the `netplay`
  feature; without, a `netplay="true"` core or `%NETPLAY%` in
  `<command>`. Batocera bug fixed: without the file its `loadFeatures`
  cleared the `netplay` attribute, so the attribute never counted.
* `is_cheevos_supported`: with the file, a core with the `cheevos`
  feature; without, Batocera's list of systems with achievements plus
  the RetroPie and MiSTer names of the same systems (`genesis`,
  `atarijaguar`, `wonderswancolor`, `ngpc`, `msx`, `videopac`, `tg-cd`);
  a group system when one of its systems is. Computed once per system.

# System metadata data file (D23)

`resources/systems.tsv` holds the manufacturer, release year and hardware
type of 265 system names, authored for MiSTerStation from general
knowledge of the hardware and MIT like the rest of the
repository; no third-party data is reused. Its header gives
the conventions:

* Names: RetroPie, MiSTer and Batocera system names and the platform
  names of `platform_id.rs`; the names of one machine (`genesis` and
  `megadrive`, `segacd` and `megacd`, `arcade` and `mame`...) repeat the
  same row. Every system of `resources/mister/es_systems.cfg` has a row
  (checked by a test).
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

# Gamelists (D14)

`get_gamelist_path`: `<rom folder>/gamelist.xml` if it exists, else
`~/.emulationstation/gamelists/<system>/gamelist.xml` if it exists. A new
gamelist is written next to the ROMs (ES: in the home folder); for
reading, ES's `/etc/emulationstation/gamelists/<system>/gamelist.xml` is
still the last choice, so RetroPie installations keep their gamelists.
Same number of `stat`s as ES at boot.

`file_system_util::write_file_atomic` now records the written file in the
`exists` cache (ES quirk fixed: a gamelist written where none existed
stayed "missing" for the rest of the session).

# Scan (D27, D30, M20)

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
  removed it), with the link flag taken from the listing.

Not reproduced (Batocera-only hard-coded folders): `wiiu`'s
`content`/`meta`, `vpinball`'s `roms` (D36).

# Hidden and empty systems (D28, D29)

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
  loaded one, then threw it away).
* Not reproduced: Batocera skips the gamelist of a system whose scan found
  nothing; ES's behavior is kept (the gamelist can list games the scan
  skips, such as hidden files), at the cost of reading the gamelist of an
  empty system that has one.
* `get_random_system` draws only among visible-capable systems (not
  hidden, not grouped), Batocera's fix of a cursor jumping to a system
  absent from the carousel.

# Group systems (D25)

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
a copy of the child list: removing while the list was borrowed aborted the
exit when the group was deleted before its systems, as with sorted
systems on a Batocera cabinet), and a group system without a folder of
its own never writes a gamelist.

Lean: the group's `es_systems.cfg` entry comes from the already parsed
file (Batocera parses the file again for each group). Cost: one folder
object per group, no copy of the games.

The view side (opening a group, the `system.subSystems` binding in the
system view) belongs to the view controller.

# Multi-disc content (G-5)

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
* A port bug fixed (found on the cabinet): the cache started with a
  `"mtime:<seconds>"` stamp, so every cache Batocera wrote looked stale
  and every sheet game of its gamelists was rewritten at each exit (and
  Batocera read the stamp as a file). Such a cache, written by earlier
  versions, is rebuilt once in Batocera's format.
* Batocera bug fixed: `.m3u` entries went through `getCanonicalPath` (a
  `stat` per path component, and paths that no longer match the scanned
  tree when the ROM folder is a symbolic link); `.` and `..` are removed
  lexically.
* Cost on: first scan, one read per sheet (a few hundred bytes to a few
  KB); then nothing per boot (no `stat`). Off, or a system without sheet
  formats: nothing.

# Statistics and bindings (D31)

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
for any other locale; ES's own dates stay in the "C" locale. Port bug
fixed: the cabinet (fr_FR) showed `11/11/26` where Batocera shows
`11/11/2026`. A game counts as played (`gamesPlayed`, `playCount`) when
Batocera's `toInteger` of its `playcount` is above 0, over the displayed
games (`getFilesRecursive(GAME, true)`); the port read the count with
C's `atoi` (`"2x"` counted).
`filter` is the label of the active filters (`getDisplayLabel(true)`),
empty without one. Port bug fixed: `filter` was missing and fell
through to the statistics, which the theme variables of a collection
computed and cached before its games were added (carbon's ALL GAMES
statistics read 0 games). The statistics are computed when a theme first
binds them. Cost: nothing until then.

# Per-system overrides

Through `system_conf` (A2): `ShowHiddenFiles` (scan), `ShowFilenames`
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
  parse. Until 2026-11-08 the detection's own reparse ran without them
  before a third parse with them: two parses too many, and every `if` on
  a system variable logged "expression is invalid" (found by the theme
  sweep).
* `system.manufacturer`, `releaseYear` and `hardwareType` take the data
  file's values when `es_systems.cfg` has none; a `hardwareType` still
  unknown is `system` (upstream dcb152c7), a group without a description
  has its first system's.
* `hasKeyboardMapping` costs one `stat` per system per Batocera theme
  load.
* `load_config` keeps a `theme_data::FileCacheScope` alive while every
  system loads its theme, so shared theme files are parsed once. The
  loading pass is shared by the threads holding a scope, and each threaded
  loading worker holds one, so the workers share the parsed files too (see the
  [theme notes](core-theme.md), "Performance"). Theme reloads
  outside `load_config` (view controller) hold one too.

# Directory listing cache (V14)

`file_system_util` gains Batocera's folder entries of its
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

# Platforms (D32)

Batocera's names are added after ES's: ES's ids keep their numbers
(`PlatformCount` is still ES's count) and Batocera's ids are numbered after
it; every ES name keeps its id and its exact, case-sensitive match
(`get_platform_id`), Batocera's aliases of ES ids (`megacd`, `jaguar`,
`xegs`, `thomson`, `sg1000`...) and new ids (`naomi`, `atomiswave`,
`msx2`, `imageviewer`...) follow. `get_platform_id_ignore_case` is
Batocera's lower-cased lookup, used for `es_systems.cfg`. Not reproduced:
`bbcmicro` mapped to a second BBC Micro id. `windows` is not Batocera's
alias of Moonlight but an id of its own, with `windows3x` (ES-DE's
names; the owner's decision of 2026-12-15, see
[MiSTer cores, MGL files and Main's favorites](mister-mgl.md)): scraped
as Batocera scrapes Moonlight (ScreenScraper's "PC Windows", 138; IGDB's
and HFSDB's Windows ids), `windows3x` as ScreenScraper's "PC Win3.xx"
(136), both as TheGamesDB's PC, on every installation. `ARCADE_SYSTEMS` is Batocera's table of 62 arcade boards by
ScreenScraper system id. The ScreenScraper ids of the new platforms
belong to the scraper notes.

# Deviations from ES (reference tests)

These change results the ES reference comparison
(`tests/es_reference_gamelist.rs`) checks:

* extensions matched without case (a `.Nes` file is a game): the
  comparison gives ES every case variant its random trees use, so both
  programs scan the same files;
* `batocera-systems: dot folders are never scanned, even with
  ShowHiddenFiles` (documented deviation; such scenarios are not
  compared further);
* `batocera-systems: a new gamelist is written next to the ROMs, not in
  the home folder` (documented deviation; the written contents are still
  compared).

# Verification

* `cargo test --lib system_data`: Batocera's elements and emulators,
  emulator and core resolution with `system_conf`, overlays and the custom
  file, the scan rules (media folders, depth, per-system hidden files,
  media preloading), hidden and empty systems, multi-disc content and its
  cache, group systems (creation, metadata, dissolution, ungrouping,
  hidden groups, destruction), statistics and bindings, per-system
  overrides, the image viewer, and the theme variables of both dialects.
* `cargo test --lib platform_id`, `file_system_util`: platform names and
  arcade boards, typed listings, the listing cache and its updates.

[^features]: Inventory of Batocera EmulationStation features (D14, D23-D32, D35, E1, G-5, V14)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^theme-format]: Batocera theme format extensions (system variables, section 4.2)
[^batocera-system-data]: Batocera SystemData.cpp
[^batocera-file-data]: Batocera FileData.cpp (content files)
[^batocera-fs]: Batocera FileSystemUtil.cpp (FileCache, preloadFileSystemCache)
