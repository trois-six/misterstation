---
type: Porting Notes
title: "Porting notes: MiSTer cores, MGL files and Main's favorites"
description: How MiSTerStation shows and launches what only Main_MiSTer's Cores menu reached (installed cores, MGL files, Main's _@Favorites, the ao486 MGL collections) as systems of the shipped es_systems.cfg listed with Main's rules, shares Main's favorites both ways with ES's favorite flag and lists the MGL files of every games folder, with the owner's decisions, the design choices, the costs, the deviations and the board checks.
tags: [porting, mister, mgl, cores, favorites, ao486, es_systems, systemdata]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-15T21:00:00Z }
sources:
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp (SelectFile with SCANO_CORES, MENU_CORE_FILE_SELECTED1, PrintDirectory, HomeDir)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp (ScanDirectory, get_display_name, names.txt, isXmlName, getRootDir)" }
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp", title: "Main_MiSTer input.cpp (load_core of the command FIFO)" }
  - { id: main-mra-loader, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/arcade/mra_loader.cpp", title: "Main_MiSTer mra_loader.cpp (xml_load, get_rbf, get_rbf_path, set_arcade_root, scan_mgl, mgl_games_path)" }
  - { id: es-systemdata, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "EmulationStation SystemData.cpp (populateFolder, getGamelistPath, setIsGameSystemStatus)" }
  - { id: es-collections, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/CollectionSystemManager.cpp", title: "EmulationStation CollectionSystemManager.cpp (auto collections: all, favorites, recent; toggleGameInCollection)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/f1f0d53/README.md", title: "Degauss README, favourites, Cores browser, PC (DOS) folders (PolyForm Noncommercial: behaviour only)" }
  - { id: degauss-systems, resource: "https://github.com/giancarloerra/Degauss/blob/main/assets/systems.toml", title: "Degauss systems table: PC (DOS) folders, mgl in every system (behaviour only)" }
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

Then the owner's decisions of 2026-12-15, all four "as Degauss does"
(see "Owner's decisions"): Main's favorites shared both ways, the ao486
collections as game systems, the MGL files of every games folder listed,
and the favorites shown as their games.

Not an ES file. The code: `src/app/mister/core_browser.rs` (Main's
listing rules and names), `src/app/mister/favorites.rs` (Main's
favorites shared with ES's flag), the `browse="main"` attribute of
`<mister>` (`spec.rs`), its scan rules in
`SystemData::populate_folder_from`, its gamelist place in
`SystemData::get_gamelist_path` and its folders in `assign_main_browsers`
(`system_data.rs`), Main's root on a USB drive
(`game_drives::Storages::main_root`), the MGL core check before a launch
(`cores::resolve_mgl_rbf`, `launcher.rs`), the one-system-per-folder rule
of the MGL files (`assign_archive_owners`), and the favorite hooks
(`collection_system_manager.rs`, `gui_meta_data_ed.rs`, `http_api.rs`)
with the place menu (`guis/gui_mister_favorite.rs`), and the Windows
platform ids (`platform_id.rs`, the scrapers' maps).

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
* **An MGL's files** (`scan_mgl`): a `<file>` is loaded when it has
  `delay`, `type` (`f` or `s`), `index` and `path` (tags and attributes
  compared without case); `root="games"` puts its path under Main's games
  folder (`mgl_games_path`), another `root` drops it; else an absolute
  path is used as it is and a relative one is joined to the core's games
  folder (`HomeDir()`: `games/<core>`, the core named by its `<setname>`
  unless `same_dir="1"`)[^main-mra-loader][^main-menu].
* **An `.mra`'s core** is looked up in `<arcade root>/cores`, the arcade
  root being the MRA's path up to its first `_` folder
  (`set_arcade_root`): an `.mra` linked from `_@Favorites` finds its core
  in `_@Favorites/cores`[^main-mra-loader].
* **Favorites**: `_@Favorites` is just one of the root's `_` folders for
  the Cores menu; its sub-folders show when their name starts with `_`.
  Main never writes it: MiSTer's favorites script writes an MGL for a
  game and a symbolic link for a core file (`.mra`, `.rbf`, `.mgl`), plus
  a `cores` link to `_Arcade/cores` for the links' `.mra` (never shown:
  no `_`)[^degauss].

# Owner's decisions

The questions of 2026-12-14 were answered on 2026-12-15, all four "as
Degauss does":

1. **Main's favorites are written.** Favoriting a game also writes its
   entry in `_@Favorites`, un-favoriting it removes the entries naming
   it, and a favorite added in Main shows as a favorite here. The
   gamelist's `favorite` flag stays ES's format.
2. **The ao486 MGL collections are game systems** (scraping, artwork,
   Batocera's theme folders), out of MiSTer Cores, as Degauss's PC (DOS).
3. **The MGL files of a system's games folder are listed** by that
   system; where systems share a folder, one of them lists them, as for
   zips.
4. **Favorites show as their games**: an MGL favorite naming a game of
   another system shows that game's name and artwork, else its file name.

The two questions left open were answered on 2026-12-15 by the owner's
rule "everything Degauss has":

5. **The Windows collections scrape as Windows games**: a Windows
   platform id for the `windows` system (ScreenScraper's "PC Win3.xx" and
   "PC Windows"), as Batocera scrapes its `windows` system.
6. **A favorite's place is offered**: the favorite action offers
   Degauss's choice of a `_` folder of `_@Favorites`, the folder itself
   being the default.

# Design

## Systems, not collections

ES has two ways to show files: systems (`es_systems.cfg`, a folder
scanned at start) and collections (auto collections `all`, `favorites`,
`recent`, and custom ones: lists of games of other
systems[^es-collections]). Main's cores, MGLs and favorites are files of
their own folders, not games of the other systems: an MGL in
`_@Favorites` is not the `snes` system's `Zelda.sfc`, and a core is no
game at all. So they are **systems**, in the shipped
`resources/mister/es_systems.cfg`, launched by the existing `mode="direct"`
(`load_core` of the file itself, as for `.mra` in `arcade`), with a
`browse="main"` attribute that applies Main's Cores menu rules:

| System | `<path>` | Fullname | Shows |
|---|---|---|---|
| `misterfavorites` | `/media/fat/_@Favorites` | MiSTer Favorites | Main's favorites: MGLs and links, in their `_` sub-folders, shown as their games |
| `mistercores` | `/media/fat` | MiSTer Cores | Main's Cores menu: `_Console`, `_Computer`, `_Other`, `_Utility`, `_Unstable`, `_LightGun`, the user's `_` folders |
| `dos` | `/media/fat/_DOS Games` | MS-DOS (ao486) | the ao486 DOS collection |
| `windows` | `/media/fat/_Win 3.1 Games`, `folder="_Win 95 Games, _W95 Games"` | Windows (ao486) | the ao486 Windows collections, in one list |

* **Names**: `misterfavorites` and `mistercores`, `<theme>` the same.
  They collide with no system or collection name of ES (`all`,
  `favorites`, `recent`, the themes' `auto-*`) or Batocera, and say
  where they come from next to ES's own Favorites in the carousel. A
  theme without them shows the fullname as text (ES's fallback for a
  missing logo), as for any system a theme lacks. `dos` and `windows`
  are Batocera's names (next section).
* **`<platform>ignore</platform>`** for the cores and favorites: ES's
  platform for systems that are not one machine; the scrapers and the
  emulator choice skip them (Batocera's `hasEmulatorSelection`, the
  scraper's system list).
* **Game systems**: unlike RetroPie's `retropie` menu system (ES's
  `setIsGameSystemStatus`[^es-systemdata]), they stay game systems, so a
  launched core or favorite joins ES's "last played" collection (Main's
  "Recent cores") and can be an ES favorite.
* **One file, one system**: a top `_` folder another system of the file
  lists (its `<path>` or a `folder=` name) is left out of
  `mistercores`: `_Arcade` is the `arcade` system's, `_@Favorites`
  `misterfavorites`'s, `_DOS Games` `dos`'s, the three Windows folders
  `windows`'s. Computed when the systems load (`assign_main_browsers`),
  from the paths alone (no `stat`); removing a system from the file
  brings its folder back in the cores.
* **`.mgl` in `arcade`**: `_Arcade` holds MGLs too (cores with their
  setname); the arcade system lists `.mgl` besides `.mra`.

## The ao486 MGL collections: `dos` and `windows`

The owner's decision 2. The ao486 databases install folders of MGLs at
the top of the card, each MGL mounting the game's disk (and CD) and
resetting the core. They are two game systems of the shipped file:

* **`dos`** lists `_DOS Games`; **`windows`** lists `_Win 3.1 Games`,
  `_Win 95 Games` and `_W95 Games` (its `<path>` and its `folder=`
  names), merged into one list as the game drives' folders are
  (`core_browser::browse_roots`, `SystemData::populate_roots`: the first
  folder's copy of a file wins; a missing folder is skipped).
* **Batocera's names and theme folders**: Batocera's themes (carbon,
  art-book-next, Alekfull-ARTFLIX on the board) have `dos` and `windows`
  folders; `windows3x`/`windows9x` (ES-DE's names) exist only in one of
  art-book-next's artwork sets, so the Windows collections are one
  `windows` system rather than two that most themes would show as text.
* **Scraping** (the owner's decision 5): `dos` is `<platform>pc</platform>`,
  ES's PC platform (ScreenScraper "PC Dos", TheGamesDB "PC");
  `windows` is `<platform>windows, windows3x</platform>`, two platform
  ids added after Batocera's (ES-DE's names; Batocera's `windows` is an
  alias of Moonlight): ScreenScraper's "PC Win3.xx" (136) and "PC
  Windows" (138, Moonlight's on Batocera), IGDB's and HFSDB's Windows
  ids as Batocera's Moonlight, TheGamesDB's "PC" as `pc`. ScreenScraper
  is asked under Win3.xx first, then PC Windows (ES's request per
  platform), so that both collections' games are found. Both scrape on
  every installation (Batocera's map and ES's). An MGL is scraped by its
  name.
* **Listed with Main's rules** (`browse="main"`): only `_` folders, Main's
  names, the gamelist in `~/.emulationstation/gamelists/<system>`, never
  in the card's folders; on Main's USB root when Main's storage is USB.
  `folder=` of a `browse="main"` system names other top folders of Main's
  root, never the drives' game folders (Main's Cores menu shows Main's
  root only), so the game drives' scan and the drive prompt leave it out.
* **Launch**: `mode="direct"`, the MGL itself, as from Main's menu.
* Any other `_` folder of MGLs (a database's, the user's) stays in MiSTer
  Cores, as in Main's menu, with nothing to configure.

## The MGL files of every games folder

The owner's decision 3, as Degauss's systems[^degauss-systems]: every
system of the shipped file started through an MGL lists `.mgl` (94
systems; `arcade` already did, the `browse="main"` systems list them by
nature). An MGL found there is loaded as it is (`load_core`, its core
checked first), whatever system lists it: `MisterSpec::plan` already
launched `.mra`, `.mgl` and `.rbf` directly in any system.

Where several systems scan a folder (the same `<path>`: `nes` and `fds`,
`gb`, `gbc` and `megaduck`, `neogeo` and `neogeomvs`...; or a `folder=`
on a merged drive), one of them lists its MGLs, chosen as for the
archives (`assign_archive_owners`): the first whose `<path>` the folder
is, else the first scanning it, among the systems listing MGLs. The
choice is made per kind of file (archives, MGLs), so that a system
listing the archives but not the MGLs of a folder never hides its MGLs.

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

## Main's favorites, shared both ways

The owner's decision 1 (`mister::favorites`).

* **Favoriting** a game in MiSTer mode (ES's favorite action, the game
  menu's, the metadata editor's switch, the web API's metadata import)
  sets ES's flag as before and writes the game's entry in `_@Favorites`
  at Main's root (created when missing, as Degauss's first favorite
  does[^degauss]) or in one of its `_` folders (below), unless an entry
  already names the game:
  * a game started through an MGL: the MGL a launch would write (the
    system's slot, setname and `<option>`s, the zip member of a
    cartridge zip, a ROM set's path), with an absolute path and without
    the per-game choices (core, options, light guns: they are
    MiSTerStation's and may change), named `<game file's stem>.mgl`, the
    form MiSTer's favorites script writes[^degauss];
  * a file Main loads itself (`.mra`, `.mgl`, `.rbf`: arcade games,
    cores, MGLs of a games folder or of an ao486 collection): a symbolic
    link to it, under its file name, as the favorites script does; for an
    `.mra`, the `cores` link to its arcade folder's `cores`
    (`<arcade root>/cores`, Main's lookup) when the favorites folder has
    no `cores` yet (Degauss does the same[^degauss]);
  * a name another entry has: `<stem> (2).<ext>`, `(3)`... (Degauss asks
    for a name with its keyboard; Main shows the file's name).
* **A favorite's place** (the owner's decision 6, Degauss's choice):
  when `_@Favorites` has `_` folders and an entry is to be written,
  favoriting from the UI (the favorite action, the game menu, the
  metadata editor) opens FAVORITES FOLDER, a menu of the folder itself
  (first, under the cursor) and its first-level `_` folders, under
  Main's names (`@FAVORITES`, `SHMUPS` for `_Shmups`); the entry is
  written to the choice. Closing the menu without a choice writes it to
  the folder itself, so that Main's favorites still follow ES's flag.
  Nothing is asked without `_` folders, when an entry names the game
  already, for a game with no MGL equivalent, on un-favoriting, or from
  the web API (the folder itself). An `.mra`'s `cores` link stays in
  `_@Favorites`, where Main looks for it whatever the link's folder (its
  first `_` folder). A chosen folder removed meanwhile is made again.
* **Un-favoriting** a game removes every entry of `_@Favorites` (and its
  `_` folders) naming it, whoever wrote it: that is the favorite the user
  removed. Nothing else is touched: other entries, folders, the `cores`
  link, the game.
* **No MGL equivalent**: a game Main cannot load from where it is (a 7z
  or gzip, a zipped disc image or a zip member Main would mount read
  only: MiSTerStation extracts them at launch, see `mister::unpack`)
  stays a favorite of MiSTerStation only (ES's flag), logged; no entry is
  written, since Main's menu could not start it. The same for a game of a
  system without `<mister>` (an emulator system) and outside MiSTer mode.
* **Favorites of Main at load**: once the systems are read, before the
  collections, the entries are read (the folder and its `_` folders: a
  link's target, an MGL's `<file>` items resolved as Main resolves them,
  a zip member naming its zip) and the game each names is a favorite (in
  memory: the gamelist is only written if it changes for another
  reason). A file two systems list (a Neo Geo set under AES and MVS) is
  left unmarked, as Degauss leaves such a row without a heart[^degauss].
  Paths are compared without ASCII case (the SD card's exFAT ignores it);
  a game of a merged folder is the one the system lists at that place.
* **Entries of the favorites folder itself** (games of `misterfavorites`)
  are Main's favorites: their ES flag is ES's only, never synced.
* The favorites system lists a new entry at the next game list update
  (Degauss lists its shelf after Rebuild All System Lists).

## Favorites shown as their games

The owner's decision 4. At the same load step, each entry of
`misterfavorites` whose game a system lists takes, in memory, that
game's shown metadata: name, sort name, description, rating, release
date, developer, publisher, genre, players and every media path (image,
video, marquee, thumbnail, Batocera's fan art, box art, wheel...), not
the game's state (favorite, hidden, kid game, play count, last played).
An entry whose game no system lists (a core link: its `mistercores`
entry names it, so a core shows Main's name; a game gone) keeps the
file's name, as Main. A Neo Geo set two systems list still shows its
(same) name and artwork.

## Gamelists in the home folder

MiSTerStation writes a system's gamelist next to its games (Batocera's
place) unless one exists in the home folder. For the `browse="main"`
systems that would be `/media/fat/gamelist.xml`,
`/media/fat/_@Favorites/gamelist.xml` or `/media/fat/_DOS
Games/gamelist.xml` (a launch counts as a metadata change): they write
to ES's own place instead,
`~/.emulationstation/gamelists/<name>/gamelist.xml` (RetroPie ES's
`getGamelistPath(true)`[^es-systemdata]). A `gamelist.xml` already in
the folder is still read and written, as ES does.

## Main's root on a USB drive

With Main's storage on USB (`config/device.bin`, the first USB drive
mounted), Main's Cores menu and favorites are that drive's. A
`browse="main"` system whose `<path>` is under `/media/fat` then takes
the same path on Main's root drive
(`game_drives::Storages::main_root`, already found by the game drives'
scan: no added read), its `folder=` names too. Main's favorites folder is
the root drive's `_@Favorites` (`favorites::main_root`: `device.bin`
and the mount table, read at load and at each favorite toggle). Other
storages are not added: Main's Cores menu shows its root only.

# Cost

* At start, in MiSTer mode with the shipped file: `misterfavorites` is
  one failed directory check when the folder is missing (like any
  absent system); `mistercores` is one listing of `/media/fat` and one of
  each `_` folder it enters (no `stat` per entry: Batocera's listing
  with `d_type`), about 200 entries on the board's card (`_Computer` 98,
  `_Console` 72, `_Other` 12, `_Utility` 5, `_LightGun` 2), and one
  open of `names.txt`, as Main. `dos` and `windows` are one failed
  directory check each without the collections (four with the Windows
  folders' `stat` when the first exists), one listing per folder with
  them.
* `.mgl` in every system: nothing more is read (the folders are already
  listed); one more extension compared per file.
* Main's favorites at load (`favorites::apply_main_favorites`): the read
  of `config/device.bin` and `/proc/self/mounts` (no SD I/O for the
  latter), one failed `opendir` without `_@Favorites`; with it, one
  listing per `_` folder, one `read` per MGL (a few hundred bytes) and
  one `readlink` per link, then per entry a walk of the system trees by
  name (hash look-ups, no I/O, no game list built). Estimated on the
  DE10-Nano from the board check's figures: about 1 ms per 20 entries,
  warm. Not separable from the start's noise with the board's test set.
* A favorite toggle: one listing of the favorites folder (and its `_`
  folders) with the MGLs' reads, then one MGL written (atomically) or one
  link made, or the entries naming the game removed; for a cartridge zip,
  its central directory read (as a launch does). Only on the user's
  action. Favoriting from the UI first lists the favorites folder's first
  level (one `readdir`); only with `_` folders, the scan and the entry's
  plan run once more before the menu (the place menu is a `GuiSettings`
  made then, dropped when it closes).
* The Windows platforms: two more rows in the scrapers' tables, nothing
  at run time.
* The names and favorites shown: a walk of the scanned tree before the
  gamelist, no I/O.
* A launch of an `.mgl`: one read of the MGL and one listing of its
  core's folder (as Main does), before `load_core`.
* Nothing else: no watch, no thread, nothing outside MiSTer mode (the
  attribute exists only in `<mister>`, the favorites code returns at once
  outside MiSTer mode).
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
* **From Degauss**:
  * Degauss shows the four ao486 folders and `games/AO486` in one PC
    (DOS) system[^degauss-systems]; here `games/AO486` stays `pc` (its
    disk images, MiSTerStation's MGLs) and the MGL collections are
    `dos` and `windows`, Batocera's theme folders (owner's decision 2:
    game systems with their themes).
  * Degauss also offers to make, rename and remove favorites folders;
    here the place is chosen among the existing `_` folders (made with
    Main's file manager, Degauss or by hand), the first level only, and
    a name clash gets `(2)`. Entries anywhere in the `_` folders are
    read and removed alike.
  * The favorite flag of a game Main's favorites name is set in memory
    at load; a game also favorited in MiSTerStation keeps its gamelist
    flag when its Main entry is removed outside MiSTerStation (Degauss
    has no flag of its own). Un-favoriting it here clears both.
  * A relative MGL path is resolved under Main's root's games folder;
    Main finds the core's games folder on the merged USB drives too
    (`findPrefixDir`), so a favorite with a relative path to a USB copy
    is not recognised (absolute paths, which the favorites script,
    Degauss and MiSTerStation write, are).

# Open questions

None: the two of 2026-12-15 became the owner's decisions 5 and 6.

# Tests

* `core_browser::tests`: Main's listing rules (`_` folders, `menu.rbf`,
  `menu_20*`), names (extension, date cut, leading `_` of folders,
  `names.txt` at the line start, empty values, CRLF), the storage root
  of a path, the top folders other systems list, the folders of a system
  listing several top folders (`browse_roots`).
* `favorites::tests`: paths normalized and compared without case, a zip
  member naming its zip; an MGL's files as Main reads them (absolute,
  relative to the core's games folder, `..`, `root="games"`, another
  root, an incomplete item, `<setname>` and `same_dir`, names without
  case, no document); the entries of a favorites folder (`_` folders,
  links, never `cores`, hidden files or other files); the entry a
  favorite writes (the launch's MGL, a link for an MGL of a games folder,
  an arcade link with its cores, an archive with no MGL equivalent);
  the places offered (first-level `_` folders only, never outside the
  folder), an entry written to the chosen folder (a folder gone made
  again, the `cores` link in the favorites folder), the places a toggle
  offers (none without `_` folders, for an entry of the favorites
  folder, for a game already named), the UI's toggle (nothing asked
  without `_` folders, the menu otherwise, closed without a choice: the
  favorites folder itself; un-favoriting never asks);
  favorites added (the folder made, once per game, `(2)` for a name
  clash, the `cores` link made once, a user's `cores` kept) and removed
  (every entry naming the game, nothing else); at load, a fake card's
  systems (Main's script's relative MGL, MiSTerStation's absolute zip
  member, a link, a Neo Geo set two systems list, a game gone): the
  games marked quietly, the shared set unmarked, the favorites showing
  their games' names, descriptions and images but not their state, the
  file's name when nothing is found; the toggles writing and removing
  Main's entries, never for an entry of the favorites folder.
* `spec::tests`: the `browse` attribute; the shipped file's browse
  systems (direct launches of `.rbf`, `.mra`, `.mgl`), `dos` and
  `windows` (paths, `folder=`, platforms `pc` and `windows, windows3x`,
  theme), the arcade system's
  `.mgl`, every system listing `.mgl` and loading it as it is.
* `cores::tests`: `resolve_mgl_rbf` (dated cores, an absolute `<rbf>`
  never found as in Main, a missing core).
* `launcher::tests`: a direct `.rbf`, a favorite's `.mgl` (loaded as
  written, never removed), a missing MGL core refused before `load_core`.
* `game_drives::tests`: `Storages::main_root`.
* `platform_id::tests`, the scrapers' platform tests: `windows` and
  `windows3x` ids and names; ScreenScraper 138 and 136 (ES's and
  Batocera's maps), IGDB, HFSDB and TheGamesDB.
* `system_data::tests`: a fake card scanned through a `browse="main"`
  system (only `_` folders, a folder another system lists left out,
  Main's names, `names.txt`), the favorites' links and `cores` link, the
  gamelist written to the home folder; the MGLs of a shared folder
  listed by one system, chosen among those listing MGLs while another
  lists the archives.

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

# Board check (DE10-Nano, 2026-12-15)

The armv7 release build of commit 874b1f17 on the official menu core, a
scratch home (its `es_systems.cfg` the shipped file's `nes`, `dos`,
`windows`, `misterfavorites` and `mistercores`, `nes` pointed at a
scratch games folder), scratch `_DOS Games` and `_@Favorites` folders
(the card had neither; both removed afterwards), sounds and music off,
driven through the web API (`/systems/{s}/games`, `/systems/{s}/games/{id}`,
`/input`, `/launch`, `/emukill`) and a uinput keyboard for the favorite
action's long press, checked with framebuffer captures:

* **Main's favorites, both ways.** A favorite written in the favorites
  script's form (`_@Favorites/_Mine/Test Beta.mgl`, the NES core and the
  game's absolute path) marked the game a favorite at load ("1 favorites
  of Main, 1 games marked, 1 shown as their games"). Favoriting a game
  through the web API wrote `_@Favorites/Test Alpha.mgl` (the launch's
  MGL: `_Console/NES`, `type="f" index="1" delay="2"`, the absolute
  path), no question asked. The favorite action (long X) on the scratch
  folder's MGL opened FAVORITES FOLDER (`@FAVORITES` under the cursor,
  `MINE`); choosing `MINE` made the link `_Mine/Memtest Check.mgl` to
  the MGL. The same action removed it again without a menu; un-favoriting
  the script-form game removed `_Mine/Test Beta.mgl`; favoriting a game
  again and closing the menu with B wrote it to `_@Favorites` itself;
  the `_Mine` folder was kept each time.
* **The ao486 collection as its own system.** `dos` listed the two MGLs
  of the scratch `_DOS Games` under their file names; MiSTer Cores left
  the folder (and `_@Favorites`, the Windows folders) to the systems
  listing them; `windows`, with no folder on the card, was dropped as an
  empty system.
* **An `.mgl` in a games folder.** `nes` listed the scratch folder's
  `Memtest Check.mgl` beside its ROMs; launched, it was loaded as it is
  (`CORENAME` MEMTEST, the running game reported by the API); `/emukill`
  brought the menu core back and the UI took the screen again, with no
  extraction folder left.
* **A favorite shown as its game.** The script-form favorite showed in
  MiSTer Favorites as the game's gamelist name ("Beta Showcase") with its
  image (served by the API, 156 bytes, the scratch PNG).
* Left as found: MiSTerStation stopped, Main on `menu.rbf` (`CORENAME`
  MENU), the scratch folders and files removed, the key daemon's marks
  file restored. Main's own record of the last core
  (`config/core.txt`) names the memtest launch, as after any launch.
  Silent: no sound or music, the launched core is memtest.

[^main-menu]: Main_MiSTer menu.cpp (SelectFile with SCANO_CORES, MENU_CORE_FILE_SELECTED1, PrintDirectory, HomeDir)
[^main-file-io]: Main_MiSTer file_io.cpp (ScanDirectory, get_display_name, names.txt, isXmlName, getRootDir)
[^main-input]: Main_MiSTer input.cpp (load_core of the command FIFO)
[^main-mra-loader]: Main_MiSTer mra_loader.cpp (xml_load, get_rbf, get_rbf_path, set_arcade_root, scan_mgl, mgl_games_path)
[^es-systemdata]: EmulationStation SystemData.cpp (populateFolder, getGamelistPath, setIsGameSystemStatus)
[^es-collections]: EmulationStation CollectionSystemManager.cpp (auto collections: all, favorites, recent; toggleGameInCollection)
[^degauss]: Degauss README, favourites, Cores browser, PC (DOS) folders (PolyForm Noncommercial: behaviour only)
[^degauss-systems]: Degauss systems table: PC (DOS) folders, mgl in every system (behaviour only)
