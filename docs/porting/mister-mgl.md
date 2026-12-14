---
type: Porting Notes
title: "Porting notes: MiSTer cores, MGL files and Main's favorites"
description: How MiSTerStation shows and launches what only Main_MiSTer's Cores menu reached (installed cores, MGL files, Main's _@Favorites, the _DOS Games-style MGL collections) as two systems of the shipped es_systems.cfg listed with Main's rules, with the design choices, the costs, the deviations and the open questions.
tags: [porting, mister, mgl, cores, favorites, es_systems, systemdata]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-14T21:00:00Z }
sources:
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp (SelectFile with SCANO_CORES, MENU_CORE_FILE_SELECTED1, PrintDirectory)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp (ScanDirectory, get_display_name, names.txt, isXmlName, getRootDir)" }
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp", title: "Main_MiSTer input.cpp (load_core of the command FIFO)" }
  - { id: main-mra-loader, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/arcade/mra_loader.cpp", title: "Main_MiSTer mra_loader.cpp (xml_load, get_rbf, get_rbf_path)" }
  - { id: es-systemdata, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "EmulationStation SystemData.cpp (populateFolder, getGamelistPath, setIsGameSystemStatus)" }
  - { id: es-collections, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/CollectionSystemManager.cpp", title: "EmulationStation CollectionSystemManager.cpp (auto collections: all, favorites, recent)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/f1f0d53/README.md", title: "Degauss README, favourites, Cores browser, PC (DOS) folders (PolyForm Noncommercial: behaviour only)" }
---

# Scope

The owner's decision of 2026-12-14: what Degauss[^degauss] reaches and
MiSTerStation did not is added, so that the user never needs Main's menu.
Four things only Main_MiSTer's **Cores** menu (`SelectFile` with
`SCANO_CORES`[^main-menu]) reached:

1. **MGL files** (MiSTer Game Launcher descriptors) as games, wherever
   Main shows them: `_@Favorites`, `_Arcade`, the `_Console` profiles
   (`_Console/Atari 2600.mgl`), the user's own `_` folders.
2. **Main's favorites**, the `_@Favorites` folder Main's OSD favorites
   script fills (MGLs, and links to `.mra`/`.rbf`/`.mgl` files).
3. **MGL collections** at the top of the card: `_DOS Games`,
   `_Win 3.1 Games`, `_Win 95 Games`, `_W95 Games` (ao486 databases)
   and any other `_` folder of MGLs.
4. **The installed cores** (`_Console`, `_Computer`, `_Other`,
   `_Utility`, `_Unstable`, `_LightGun`...: `.rbf`, `.mra`, `.mgl`), so
   that a core with no games folder (Atari ST's TOS, test patterns, the
   utilities) can be started.

Not an ES file. The new code: `src/app/mister/core_browser.rs` (Main's
listing rules and names), the `browse="main"` attribute of `<mister>`
(`spec.rs`), its scan rules in `SystemData::populate_folder_from` and its
gamelist place in `SystemData::get_gamelist_path` (`system_data.rs`),
Main's root on a USB drive (`game_drives::Storages::main_root`), and the
MGL core check before a launch (`cores::resolve_mgl_rbf`,
`launcher.rs`).

# What Main does

* **The Cores menu** lists Main's root folder (`getRootDir()`: the SD
  card, or the USB drive when Main's storage is USB[^main-file-io]): the
  folders whose name starts with `_` (any other folder is never shown in
  this mode), and the `.rbf`, `.mra` and `.mgl` files (`pFileExt =
  "RBFMRAMGL"`), recursively through `_` folders only. Hidden entries,
  `menu.rbf` and `menu_20*` are left out[^main-file-io].
* **Names** (`get_display_name`): a folder shows without its leading
  `_` (`PrintDirectory`); a file loses its extension, a `.rbf` its date
  (`NES_20240315.rbf` is `NES`: the name is cut at the first `_20`
  followed by at least 6 characters), and `names.txt` at the root, when
  present, renames a core: the line `NES: Nintendo Entertainment System`
  (the text after the colon, leading blanks skipped, up to the end of the
  line)[^main-file-io].
* **A choice** is loaded by `fpga_load_rbf` (`.rbf`) or `xml_load`
  (`.mra`, `.mgl`), which is what the `load_core` command of
  `/dev/MiSTer_cmd` does with a path[^main-input][^main-menu]. An MGL's
  core is its first `<rbf>`, joined to the root as text, the newest dated
  file of that name[^main-mra-loader].
* **Favorites**: `_@Favorites` is just one of the root's `_` folders for
  the Cores menu; its sub-folders show when their name starts with `_`.
  Main's favorites script writes an MGL for a game and a symbolic link
  for a core file (`.mra`, `.rbf`, `.mgl`), plus a `cores` link for the
  arcade cores the links' `.mra` need (never shown: no `_`)[^degauss].

# Design

## Two systems, not collections

ES has two ways to show files: systems (`es_systems.cfg`, a folder
scanned at start) and collections (auto collections `all`, `favorites`,
`recent`, and custom ones: lists of games of other
systems[^es-collections]). Main's cores, MGLs and favorites are files of
their own folders, not games of the other systems: an MGL in
`_@Favorites` is not the `snes` system's `Zelda.sfc`, and a core is no
game at all. So they are **systems**, in the shipped
`resources/mister/es_systems.cfg`, launched by the existing `mode="direct"`
(`load_core` of the file itself, as for `.mra` in `arcade`), with a new
`browse="main"` attribute that applies Main's Cores menu rules:

| System | `<path>` | Fullname | Shows |
|---|---|---|---|
| `misterfavorites` | `/media/fat/_@Favorites` | MiSTer Favorites | Main's favorites: MGLs and links, in their `_` sub-folders |
| `mistercores` | `/media/fat` | MiSTer Cores | Main's Cores menu: `_Console`, `_Computer`, `_Other`, `_Utility`, `_Unstable`, `_LightGun`, the `_DOS Games`-style collections, the user's `_` folders |

* **Names**: `misterfavorites` and `mistercores`, `<theme>` the same.
  They collide with no system or collection name of ES (`all`,
  `favorites`, `recent`, the themes' `auto-*`) or Batocera, and say
  where they come from next to ES's own Favorites in the carousel. A
  theme without them shows the fullname as text (ES's fallback for a
  missing logo), as for any system a theme lacks.
* **`<platform>ignore</platform>`**: ES's platform for systems that are
  not one machine; the scrapers and the emulator choice skip them
  (Batocera's `hasEmulatorSelection`, the scraper's system list).
* **Game systems**: unlike RetroPie's `retropie` menu system (ES's
  `setIsGameSystemStatus`[^es-systemdata]), they stay game systems, so a
  launched core or favorite joins ES's "last played" collection (Main's
  "Recent cores") and can be an ES favorite.
* **One file, one system**: a top `_` folder another system of the file
  lists (its `<path>` or a `folder=` name) is left out of
  `mistercores`: `_Arcade` is the `arcade` system's and `_@Favorites`
  `misterfavorites`'s. Computed when the systems load
  (`assign_main_browsers`), from the paths alone (no `stat`); removing
  `arcade` from the file brings `_Arcade` back in the cores.
* **`.mgl` in `arcade`**: `_Arcade` holds MGLs too (cores with their
  setname); the arcade system lists `.mgl` besides `.mra`.

## The MGL collections stay where Main shows them

`_DOS Games` and its siblings are folders of `mistercores`, as in Main's
Cores menu, and any other `_` folder of MGLs (a database's, the user's)
appears the same way with nothing to configure. Degauss shows the four
known ao486 folders in its PC (DOS) system instead[^degauss]; doing so
here would need a system's tree to hold folders of another place (ES's
gamelist paths are relative to one `<path>`) or four more systems
(`dos`, `windows`... with their themes), a choice left to the owner (see
"Questions").

## Launch

`mode="direct"`: the path itself goes to `load_core`, `.rbf` to
`fpga_load_rbf`, `.mra`/`.mgl` to `xml_load`, as Main's Cores menu does.
A favorite or collection MGL is loaded as written (its options, setname
and relative paths are Main's business); MiSTerStation's MGL folder is
not involved, so nothing of `_@Favorites` is ever removed after the game.
Before `load_core`, an MGL's core is looked up as `get_rbf` does
(`cores::resolve_mgl_rbf`: its first `<rbf>`, joined to Main's root as
text, the newest dated file): a missing core is CORE IS MISSING at once,
as for an `.mra`, instead of Main's "No rbf found!" behind the released
screen and a 20 s wait.

## Main's favorites: read only

`misterfavorites` only reads `_@Favorites`. ES's favorite flag (the
gamelist's `<favorite>`) stays the favorite mechanism everywhere,
`misterfavorites` included; writing Main's folder when favoriting (as
Degauss does) is the owner's decision (see "Questions"). The system's
gamelist is never written into Main's folders either (next item).

## Gamelists in the home folder

MiSTerStation writes a system's gamelist next to its games (Batocera's
place) unless one exists in the home folder. For the `browse="main"`
systems that would be `/media/fat/gamelist.xml` and
`/media/fat/_@Favorites/gamelist.xml` (a launch counts as a metadata
change): they write to ES's own place instead,
`~/.emulationstation/gamelists/<name>/gamelist.xml` (RetroPie ES's
`getGamelistPath(true)`[^es-systemdata]). A `gamelist.xml` already in
the folder is still read and written, as ES does.

## Main's root on a USB drive

With Main's storage on USB (`config/device.bin`, the first USB drive
mounted), Main's Cores menu and favorites are that drive's. A
`browse="main"` system whose `<path>` is under `/media/fat` then takes
the same path on Main's root drive
(`game_drives::Storages::main_root`, already found by the game drives'
scan: no added read). Other storages are not added: Main's Cores menu
shows its root only.

# Cost

* At start, in MiSTer mode with the shipped file: `misterfavorites` is
  one failed directory check when the folder is missing (like any
  absent system); `mistercores` is one listing of `/media/fat` and one of
  each `_` folder it enters (no `stat` per entry: Batocera's listing
  with `d_type`), about 200 entries on the board's card (`_Computer` 98,
  `_Console` 72, `_Other` 12, `_Utility` 5, `_LightGun` 2), and one
  open of `names.txt`, as Main.
* The names: a walk of the scanned tree before the gamelist, no I/O.
* A launch of an `.mgl`: one read of the MGL and one listing of its
  core's folder (as Main does), before `load_core`.
* Nothing else: no watch, no thread, nothing outside MiSTer mode (the
  attribute exists only in `<mister>`).
* Measured on the DE10-Nano (2026-12-14): the six listings of
  `mistercores` on the board's card (189 entries) took 67 ms cold and
  28 ms warm with `ls`, process start included, an upper bound of what
  the scan adds; not separable from the start's noise (2.4 s from the
  launcher to the web API answering).

# Deviations

* **Main bug fixed: `names.txt` matched anywhere.** Main finds
  `"NES:"` with `strstr` in the whole file, so a `SNES:` line before
  the `NES:` line names NES after SNES; a name matches here at the start
  of a line only. An empty value keeps the file's name (Main shows an
  empty row). Trailing blanks are trimmed.
* Main shows a core's date code beside its name and has "Recent cores";
  ES has no date column (the name is Main's) and "last played" is ES's
  collection.
* Main's multiboot (`<core>*.txt` beside a core on the SD card, chosen in
  a second list and passed to `fpga_load_rbf` as its configuration) is
  not reproduced: `load_core` takes no configuration file.
* Main lists empty `_` folders; ES drops folders without games.

# Questions for the owner

1. **Writing `_@Favorites`**: should favoriting a game (ES's Y/favorite
   action) also write Main's MGL or link there, as Degauss does, so
   favorites are shared both ways? Implemented: read only.
2. **The ao486 MGL collections** (`_DOS Games`, `_Win 3.1 Games`,
   `_Win 95 Games`, `_W95 Games`): keep them as folders of MiSTer Cores
   (Main's place, implemented), or make them game systems of their own
   (scraping, artwork, the `dos`/`windows` theme folders of Batocera's
   themes) as Degauss's PC (DOS)?
3. **MGLs in a system's games folder** (`games/NES/x.mgl`, listed by
   Degauss, not by Main's core file browser): list `.mgl` in every
   system? Where systems share a folder, one of them would list them (as
   for zips).
4. **Favorites as their games**: an MGL favorite naming a game of another
   system could show that game's name and artwork (Degauss resolves it);
   here it shows its file name, as Main.

# Tests

* `core_browser::tests`: Main's listing rules (`_` folders, `menu.rbf`,
  `menu_20*`), names (extension, date cut, leading `_` of folders,
  `names.txt` at the line start, empty values, CRLF), the storage root
  of a path, the top folders other systems list.
* `spec::tests`: the `browse` attribute; the shipped file's two systems
  (direct launches of `.rbf`, `.mra`, `.mgl`), the arcade system's `.mgl`.
* `cores::tests`: `resolve_mgl_rbf` (dated cores, an absolute `<rbf>`
  never found as in Main, a missing core).
* `launcher::tests`: a direct `.rbf`, a favorite's `.mgl` (loaded as
  written, never removed), a missing MGL core refused before `load_core`.
* `game_drives::tests`: `Storages::main_root`.
* `system_data::tests`: a fake card scanned through a `browse="main"`
  system (only `_` folders, a folder another system lists left out,
  Main's names, `names.txt`), the favorites' links and `cores` link, the
  gamelist written to the home folder.

# Board check (DE10-Nano, 2026-12-14)

The armv7 release build on a scratch home with the shipped file (the
favorites system pointed at a scratch `_@Favorites`, the card having
none), driven through the web API (`/systems/{s}/games`, `/launch`,
`/emukill`):

* MiSTer Cores listed 189 entries of `_Computer`, `_Console`,
  `_LightGun`, `_Other` and `_Utility` under Main's names (`Chess`,
  `memtest`, the `InputTest Light Gun.mgl` profile...), `_Arcade` left to
  `arcade` (logged), no `menu.rbf`.
* MiSTer Favorites listed an MGL, a link to a core in a `_` folder and
  an MGL whose core is missing; the folder without `_` and the `cores`
  link were not listed.
* The favorite MGL (`_Other/Donut`) and `_Other/Chess_20240410.rbf`
  started (`load_core` of the file itself, `CORENAME` Donut then Chess);
  `/emukill` brought the menu core back and the UI took the screen again
  each time. The MGL whose core is missing was refused before
  `load_core` (CORE IS MISSING, the menu core untouched).
* Nothing was written into the card's root or the favorites folder.

[^main-menu]: Main_MiSTer menu.cpp (SelectFile with SCANO_CORES, MENU_CORE_FILE_SELECTED1, PrintDirectory)
[^main-file-io]: Main_MiSTer file_io.cpp (ScanDirectory, get_display_name, names.txt, isXmlName, getRootDir)
[^main-input]: Main_MiSTer input.cpp (load_core of the command FIFO)
[^main-mra-loader]: Main_MiSTer mra_loader.cpp (xml_load, get_rbf, get_rbf_path)
[^es-systemdata]: EmulationStation SystemData.cpp (populateFolder, getGamelistPath, setIsGameSystemStatus)
[^es-collections]: EmulationStation CollectionSystemManager.cpp (auto collections: all, favorites, recent)
[^degauss]: Degauss README, favourites, Cores browser, PC (DOS) folders (PolyForm Noncommercial: behaviour only)
