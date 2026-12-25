---
type: Porting Notes
title: "\"MiSTer cores, MGL files and Main's favorites\""
description: "How MiSTerStation shows what Main_MiSTer's Cores menu shows (installed cores, MGL files, ao486 collections), and shares its favorites with Main's."
tags: [porting, mister, mgl, cores, favorites, ao486, es_systems, systemdata]
status: draft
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

Main_MiSTer's **Cores** menu[^main-menu] reaches four things that an ES
system does not normally show. MiSTerStation shows them all, so that the
user never needs Main's menu:

* the **installed cores** (`_Console`, `_Computer`, `_Other`,
  `_Utility`...), including those that have no games folder;
* the **MGL files** (MiSTer Game Launcher descriptors), wherever they are;
* the **MGL collections** for ao486 at the top of the card (`_DOS Games`,
  `_Win 3.1 Games`, `_Win 95 Games`, `_W95 Games`);
* **Main's favorites**, the `_@Favorites` folder that MiSTer's favorites
  script fills.

None of it comes from an ES file. The behaviour follows Main's menu, and
Degauss's for the favorites and the MGL files of games
folders[^degauss][^degauss-systems].

| File | Role |
|---|---|
| `core_browser.rs` | Main's listing rules and names |
| `favorites.rs` | Main's favorites shared with ES's flag |
| `spec.rs` | the attribute `browse="main"` of `<mister>` |
| `system_data.rs` | the scan (`populate_folder_from`), the gamelist's place, which system lists a folder (`assign_main_browsers`, `assign_archive_owners`) |
| `game_drives.rs` | Main's root on a USB drive (`Storages::main_root`) |
| `cores.rs`, `launcher.rs` | the check of an MGL's core before a launch |
| `guis/gui_mister_favorite.rs` | the menu that asks for a favorite's folder |

# What Main does

* **The Cores menu** lists Main's root: the SD card, or the USB drive when
  Main's storage is USB. It shows the folders whose name starts with `_`,
  recursively, and the `.rbf`, `.mra` and `.mgl` files. Hidden entries,
  `menu.rbf` and `menu_20*` are left out[^main-file-io].
* **Names**: a folder loses its leading `_`, a file its extension, a core
  its date. `names.txt` at the root can rename a core
  (`NES: Nintendo Entertainment System`)[^main-file-io].
* **Loading**: the path goes to `fpga_load_rbf` (`.rbf`) or `xml_load`
  (`.mra`, `.mgl`), as with the `load_core` command[^main-input]. An MGL's
  core is its first `<rbf>`, joined to the root as text: the newest dated
  file of that name[^main-mra-loader].
* **An MGL's files**: a `<file>` needs `delay`, `type`, `index` and
  `path`. An absolute path is used as it is, a relative one is joined to
  the core's games folder, and `root="games"` puts it under Main's games
  folder[^main-mra-loader].
* **An `.mra`'s core** is looked up in `<arcade root>/cores`, the arcade
  root being the path up to its first `_` folder. So an `.mra` linked from
  `_@Favorites` finds its core in `_@Favorites/cores`[^main-mra-loader].
* **Favorites** are one more `_` folder: Main never writes it. The
  favorites script writes an MGL for a game, a symbolic link for a core
  file, and a `cores` link to `_Arcade/cores`[^degauss].

# Four systems

Cores and favorites are files of their own, not games of another system,
so they are ES systems rather than collections[^es-collections]. They are
in the shipped `es_systems.cfg`, with `browse="main"`, which applies the
rules of Main's menu, and `mode="direct"`, which loads the file itself.

| System | Folders | Shows |
|---|---|---|
| `misterfavorites` | `_@Favorites` | Main's favorites, shown as the games they name |
| `mistercores` | the root of the card | the installed cores, and any other `_` folder |
| `dos` | `_DOS Games` | the ao486 DOS collection |
| `windows` | `_Win 3.1 Games`, `_Win 95 Games`, `_W95 Games` | the ao486 Windows collections, in one list |

* **One file, one system**: a top folder that another system lists is left
  out of `mistercores`, `_Arcade` for example. This is worked out from the
  paths in `es_systems.cfg`: a system removed from the file gives its
  folder back.
* **They are game systems** (unlike RetroPie's `retropie`
  menu[^es-systemdata]), so a core or favorite that was started appears in
  "last played" and can be an ES favorite.
* **Scraping**: `mistercores` and `misterfavorites` have the platform
  `ignore`. `dos` is ES's `pc`. `windows` has two platform ids that
  neither ES nor Batocera has in this form, `windows` and `windows3x`, so
  that ScreenScraper is asked for "PC Win3.xx", then for "PC Windows".
* **`dos` and `windows` are Batocera's names**, which its themes have
  pictures for. Two Windows systems would be shown as plain text by most
  themes.
* **`folder=`** of such a system names other top folders of Main's root,
  never folders of the game drives, since Main's menu shows its root only.
* **Main's root**: when Main's storage is USB (`config/device.bin`), these
  systems and the favorites use the same folders on that drive.
* **Their gamelists** are in
  `~/.emulationstation/gamelists/<system>/`[^es-systemdata], not beside
  the files as for other systems: that would write `gamelist.xml` at the
  root of the card. One that already exists there is still used.

# MGL files in games folders

Every system started through an MGL also lists the `.mgl` files of its
games folder, and `arcade` those of `_Arcade`. Such a file is loaded as it
is, whichever system lists it.

Where several systems scan one folder (`nes` and `fds`, `neogeo` and
`neogeomvs`...), one of them lists its MGLs: the first whose `<path>` it
is, else the first that scans it. The rule is the one for archives, but
the choice is made apart, so that a folder's MGLs are never hidden by a
system that lists only its archives.

# Launch

The path goes to `load_core`, as from Main's menu. An MGL is loaded as
written: its options, setname and relative paths are Main's business, and
it is never removed after the game.

Before that, `cores::resolve_mgl_rbf` looks for the MGL's core as Main
does. A missing one gives CORE IS MISSING at once, where Main would show
"No rbf found!" on a screen already given up, with 20 seconds to wait.

# Favorites shared both ways

## A game favorited in MiSTerStation

ES's flag is set as usual, and an entry is written in `_@Favorites`
(created if needed), unless one already names the game. This holds for
every way to favorite a game: the button, the game menu, the metadata
editor, the web API.

* **A game started through an MGL** gets the MGL a launch would write,
  named after the game's file, with an absolute path. The user's choices
  for this game (core, options, light gun) are left out: they are
  MiSTerStation's and may change.
* **A file Main loads itself** (`.mra`, `.mgl`, `.rbf`) gets a symbolic
  link, as the favorites script does. For an `.mra`, the `cores` link is
  added when the folder has none.
* **A name already taken** gets `(2)`, `(3)`...
* **The folder**: when `_@Favorites` has `_` folders, the menu FAVORITES
  FOLDER asks for one. Closing it without a choice writes the entry in
  `_@Favorites` itself, so that Main always follows ES's flag. The web API
  never asks.
* **A game Main cannot load from where it is** stays a favorite of
  MiSTerStation only, and this is logged: a 7z or gzip file or a zipped
  disc image ([extracted at launch](mister-unpack.md)), or a game of a
  system without `<mister>`.

Un-favoriting a game removes every entry of `_@Favorites` that names it,
whoever wrote it. Nothing else is touched. The favorites system shows the
change at the next update of the game lists.

## A favorite made in Main

When the systems are loaded, the entries are read (the target of a link,
the files of an MGL resolved as Main does) and each game they name becomes
a favorite, in memory. Its gamelist is written only if it changes for
another reason.

* In `misterfavorites`, the entry shows the game's name, texts and
  pictures, but not its state (play count, hidden...). An entry whose game
  is in no system keeps its file name.
* A file that two systems list (a Neo Geo set under AES and MVS) shows its
  name and artwork, but neither system's game is marked.
* Paths are compared without regard to ASCII case, as on the card's exFAT.
* The entries of `misterfavorites` have ES's own flag, which is not
  shared.

# Cost

* At start: one listing of the card's root and one of each `_` folder,
  without a `stat` per entry. For 189 entries on a DE10-Nano this is less
  than 28 ms warm and 67 ms cold. A missing folder costs one failed check.
  `.mgl` in the other systems adds one extension to compare.
* Main's favorites: one listing per folder, one small read per entry, then
  look-ups in memory, about 1 ms for 20 entries (estimated).
* A change of favorite: one listing of the favorites folders and one file
  written. A launch of an MGL: one read and one listing of the core's
  folder.
* No thread and no watch, and nothing outside MiSTer mode.

# Main bug fixed

`names.txt`: Main looks for `NES:` anywhere in the file, so a `SNES:` line
placed first renames the NES. Here a name matches at the start of a line
only, and an empty value keeps the file's name.

# Deliberate differences

From Main:

* The date of a core is not shown (ES has no column for it), and "Recent
  cores" is ES's "last played".
* The second list of a core that has several configuration files
  (`<core>*.txt`) is missing: `load_core` cannot pass one.
* Empty `_` folders are not listed, as ES does.

From Degauss:

* Degauss has one PC system for the ao486 collections and `games/AO486`.
  Here the disk images stay in `pc`, and the collections have the names
  that themes know.
* Favorites folders are not made, renamed or removed here, and only the
  first level is offered. Entries at any depth are read and removed.
* A game marked both here and in Main keeps its flag here when its entry is
  removed from outside. Un-favoriting it here clears both.
* A relative path in an MGL is looked for under the games folder of Main's
  root only, so a favorite that names a copy on another drive this way is
  not recognized. MiSTerStation, Degauss and the favorites script write
  absolute paths.

[^main-menu]: Main_MiSTer menu.cpp (SelectFile with SCANO_CORES, MENU_CORE_FILE_SELECTED1, PrintDirectory, HomeDir)
[^main-file-io]: Main_MiSTer file_io.cpp (ScanDirectory, get_display_name, names.txt, isXmlName, getRootDir)
[^main-input]: Main_MiSTer input.cpp (load_core of the command FIFO)
[^main-mra-loader]: Main_MiSTer mra_loader.cpp (xml_load, get_rbf, get_rbf_path, set_arcade_root, scan_mgl, mgl_games_path)
[^es-systemdata]: EmulationStation SystemData.cpp (populateFolder, getGamelistPath, setIsGameSystemStatus)
[^es-collections]: EmulationStation CollectionSystemManager.cpp (auto collections: all, favorites, recent; toggleGameInCollection)
[^degauss]: Degauss README, favourites, Cores browser, PC (DOS) folders (PolyForm Noncommercial: behaviour only)
[^degauss-systems]: Degauss systems table: PC (DOS) folders, mgl in every system (behaviour only)
