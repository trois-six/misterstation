---
type: Porting Notes
title: "Archived games on MiSTer (src/app/mister/unpack.rs)"
description: "How games kept in zip, 7z or gzip archives are started on a MiSTer, either through Main_MiSTer's own zip support, from a copy in memory, or unpacked once on the card."
tags: [porting, mister, zip, 7z, gzip, launcher, gamelist, collections, saves]
status: draft
sources:
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp (FileIsZipped, FileSeek, FileGenerateSavePath)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp (MGL file items)" }
  - { id: main-psx, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/psx/psx.cpp", title: "Main_MiSTer support/psx/psx.cpp (load_cue, psx_mount_save)" }
  - { id: main-cdi, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/cdi/cdi.cpp", title: "Main_MiSTer support/cdi/cdi.cpp (cdi_mount_save)" }
  - { id: main-saturn, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/saturn/saturn.cpp", title: "Main_MiSTer support/saturn/saturn.cpp (saturn_mount_save)" }
  - { id: main-chd, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/chd/mister_chd.cpp", title: "Main_MiSTer support/chd/mister_chd.cpp (CHD images read through libchdr)" }
  - { id: main-uef, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/uef/uef_reader.cpp", title: "Main_MiSTer support/uef/uef_reader.cpp (gzipped UEF tapes inflated)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/user_io.cpp", title: "Main_MiSTer user_io.cpp (user_io_file_tx, process_ss)" }
  - { id: msx-core, resource: "https://github.com/MiSTer-devel/MSX1_MiSTer/blob/master/MSX.sv", title: "MSX core MSX.sv (CONF_STR: slot 1 ROM load, F3)" }
  - { id: es-gamelist, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/Gamelist.cpp", title: "EmulationStation Gamelist.cpp" }
  - { id: es-csm, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/CollectionSystemManager.cpp", title: "EmulationStation CollectionSystemManager.cpp" }
  - { id: bato-loading, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiLoading.h", title: "Batocera GuiLoading.h" }
---

# Scope

On a MiSTer, Main_MiSTer feeds the core, and it can read some archives by
itself. This page says which ones, what MiSTerStation does with the
others, and how it avoids losing a game. ES and Batocera leave archives to
the emulator's command, so none of this is a port.

| Module | Role |
|---|---|
| `mister::unpack` | which archives are looked into, the member to start, the choice between memory and card (`classify`), the unpacking, its journal, the memory cards |
| `mister::unpack::ram` | the copies in `/tmp` and their removal |
| `mister::unpack::sevenz`, `gzip` | the two formats Main does not read |
| `mister::launcher::plan_with` | a zip started through its member |
| `guis::gui_mister_unpack` | the hook at launch, the progress popup, the messages, moving the game's data (`adopt`) |
| `guis::gui_loading` | Batocera's busy popup[^bato-loading], with a cancel button added |

# The rule

**Only what MiSTer cannot read, or cannot read fast enough, is
extracted.** The rest is started as it is.

| Format | Read by | Treatment |
|---|---|---|
| zip holding a cartridge (loaded whole, `type="f"`) | Main, through `<game>.zip/<member>`[^main-file-io] | started through the zip |
| CHD | Main, for all the CD cores[^main-chd] | started as it is; not an archive here |
| UEF tape (gzipped) | Main[^main-uef] | started as it is |
| zip holding a disc image (mounted, `type="s"`) | Main, but each seek backwards inflates the member again from its start[^main-file-io]: seconds each time on a 700 MB track | extracted |
| 7z | nobody | extracted |
| gzip other than a UEF tape | nobody | extracted |
| RAR | nobody | not supported, to avoid a dependency on UnRAR |

What is extracted goes to one of two places:

* **up to 64 MiB** (`ram::LIMIT`, counting every file of a disc and every
  disc of a set): into `/tmp`, in memory, at each launch. The archive is
  never changed, so the card stays usable under Batocera;
* **more than that**, or an image the core writes to (a `.vhd`, a floppy:
  a copy in memory would lose the changes): unpacked on the card at the
  first launch, in place of the archive.

64 MiB is the size of the largest N64 cartridge. The DE10-Nano has about
440 MB available, shared with Main; the limit and the 128 MiB a 7z
decoder may need leave Main and the core enough. Most CD images are
larger and are unpacked on the card.

# Which systems list archives

`.zip`, `.7z` and `.gz` are listed together, by the systems whose core
loads cartridges whole and by the CD systems. Not listed:

* the Neo Geo and arcade systems: their zips are sets, which Main loads
  as such ([Neo Geo ROM sets](mister.md#neo-geo-rom-sets));
* most computers, whose disk images are mounted and written, and the NDS;
* Jaguar CD: its folder's archives are the Jaguar's, and the unpacked disc
  would appear under another system than the archive.

**One system per folder.** Several systems often share a folder (Game Boy,
Game Boy Color and Mega Duck; NES and FDS...), and the extension does not
tell whose game a zip holds; opening every zip at each start would cost
too much. So one of them lists the archives, and has the slots of the
others: a Game Boy Color game zipped under Game Boy still starts as a
Game Boy Color game. When two systems meet in one folder of a merged
drive, it goes to the one whose `<path>` it is, else to the first that
scans it (`system_data::assign_archive_owners`).

**Names.** As in ES, one extension is removed for display: `Game.nes.gz`
is `Game.nes` until it is scraped (ES quirk kept).

# Cartridges

* **The member started** is the shallowest one that a `<slot>` lists, the
  first by name, for all three formats (`unpack::pick_member`).
* **A zip** is started through the MGL's
  `<file path=".../Zelda.zip/Zelda.nes">`[^main-menu], at the cost of
  reading its directory. A zip of several games can be shown as a folder
  (SHOW MULTI-GAME ZIPS AS FOLDERS,
  [library features](degauss-library-features.md)).
* **A 7z or gzip** is extracted to
  `/tmp/misterstation-archives/<pid>-<n>/<member's name>`, and the MGL
  names that file. The gamelist entry, favorites and options stay the
  archive's.
* **`.zip` in a path.** Main cuts a path after its *first* `.zip`, in any
  case[^main-file-io]. A folder or file such as `Foo.zip.collection/` or
  `My.Zip.Game.zip` would make it open the wrong file, so such a game is
  refused with a message that asks to rename it.
* **Saves and states** are named by Main after the loaded file, so the same
  cartridge has the same ones whether it is plain, zipped, in 7z or gzip,
  or unpacked[^main-file-io]. The save state picker looks for a gzip's
  states under the member's name.
* **MSX2** lists ROM cartridges (`.rom`, `.mx2`), loaded in the core's
  slot 1[^msx-core].

Refused with a message:

* a 7z as the game to start at boot, `/tmp` being empty then (logged);
* a zip whose member the core writes to: Main would mount it read only.

## The copies in memory

* The free space of `/tmp` is checked first (the files plus 4 MiB). The
  copy is not read back: the archive is still there.
* The copy is removed when the menu core is back, and not before, since a
  disc is read during the game[^main-user-io]. It is also removed when the
  launch fails, at the next launch of an archive, and at the next start.
* `/tmp` is open to every user, so the folder is made with mode 0700, made
  again if someone else owns it or can write to it, and links are never
  followed.

# Disc images

A zip or 7z of a CD system is looked into only when the system mounts disc
images. It counts as a disc when every member is an image file (`.cue`,
`.chd`, `.iso`, `.bin`, `.img`, `.sub`, tracks...) or a harmless companion
(`.txt`, `.nfo`, `.md5`...), and at least one can be mounted. The game
started is the shallowest one, the first by name: disc 1 of a set. A zip
of anything else (a PSX `.exe`) is started like a cartridge and never
changed; a 7z like that is refused.

The files go into a folder named after the archive, which keeps its own
layout: `Game.zip` becomes `Game/Game.cue`, `Game/Game (Track 1).bin`...
A folder, because:

* a cue sheet names its tracks relative to itself[^main-psx];
* the PSX and CD-i cores name the memory card after the game's **folder**[^main-psx][^main-cdi]:
  discs unpacked side by side would share one. The card made while the game
  was in its zip (`Game.zip.sav`) is renamed `Game.sav`, never over an
  existing one. The other CD cores use the image's name, which does not
  change[^main-saturn].

In memory, the same folder is made below the launch's own.

# Unpacking on the card safely

The archive is deleted at the end, so the order matters:

1. **Checks before any write.** Refused: encrypted members, methods that
   cannot be read, names that are not UTF-8, links, absolute paths, `..`,
   names equal without case (exFAT). The free space must hold every file
   rounded to the card's clusters, plus the room to rewrite the gamelist.
2. **Extraction** to a hidden folder beside the archive,
   `.unpack-<name>`, each file checked by its CRC-32 and size, and synced.
3. **Everything is read back** from the card and checked again. This
   doubles the reads, but the archive is deleted right after, and a card
   that lies about its capacity fails silently.
4. **The folder is renamed** to `Game/` with `RENAME_NOREPLACE`: an
   existing file or folder is never replaced nor merged. Where the file
   system does not have it, the folder is claimed with `mkdir` and the
   files are moved into it one by one.
5. **The game's data is moved** (below), then the archive deleted. If the
   gamelist cannot be written, nothing changes and the archive stays, with
   a message; if a collection cannot, the game starts and the archive
   stays.

BACK cancels until step 4. A cancel or an error removes the hidden folder
and leaves the archive untouched. A journal
(`~/.emulationstation/unpack.journal`) lets the next start remove what a
power cut left before step 4. After it, the next launch of the archive
finds the folder, checks it against the archive's CRC-32s and finishes; a
folder that differs is left alone and the archive is refused.

There is no question before the first unpacking: the archive is only
deleted once its copy was read back.

## The game's data follows

`gui_mister_unpack::adopt` moves to the unpacked game:

* its gamelist entry[^es-gamelist], elements ES does not know included,
  without the hashes, which described the archive. The previous file is
  kept as `gamelist.xml.old`. It is written whatever `SaveGamelistsMode`
  says, since the file moved;
* its place in every collection[^es-csm], those not loaded yet included;
* its options, its core, and its role as the game to start at boot;
* its PSX or CD-i memory card. Scraped media keep their names, which the
  gamelist gives.

When the unpacked game was already listed, its own data wins and the
archive's fills only what it lacks. The list keeps its cursor on the game.

Not followed: an NFC tag written with the archive's path, and other
frontends' playlists.

# 7z

`sevenz-rust2`, a reader in Rust, is part of every MiSTer build (feature
`mister-linux-update`). It reads LZMA, LZMA2, the branch filters and
delta. BZip2, PPMd, Deflate, Zstandard, Brotli, LZ4 and encryption are
refused from the headers, before anything is written, with a message that
names the method.

* A dictionary over 128 MiB is refused (7-Zip's "ultra" level uses 64).
* `sevenz::check_headers` checks the headers before the library reads
  them: it would accept headers of any size and any dictionary. Headers
  over 16 MiB are refused.
* A member without a CRC-32, or a link, refuses the archive.
* Decoding uses one thread, and a solid archive is decoded once.

# Gzip

A `.gz` holds one file, named like the archive without `.gz`; the name in
its header is ignored. It is checked by its CRC-32 and size. Never more is
written than the size it announces, so a crafted file cannot fill the
memory. Files of 4 GiB or more (the format's size field wraps) and gzips
made of several members (`pigz -i`, `bgzip`) are refused.

# Costs

* Nothing runs for a game that is not an archive. A start in MiSTer mode
  costs two failed look-ups (the journal and `/tmp`'s folder).
* **In memory**: the size of the game while it runs, plus the decoder's
  dictionary during extraction. Estimated on the DE10-Nano: inflate gives
  about 13 MB/s and LZMA2 about 3 MB/s, so a 4 MiB ROM takes about 1.3 s
  from a 7z, and a 64 MiB one about 21 s (5 s from a zip or gzip).
* **On the card**, measured on a DE10-Nano: a 663 MB PSX zip (34 files, 736
  MB) takes 145 s, 113 to extract and 32 to check. The memory of the
  process grows by 0.5 MB: written pages are dropped every 32 MiB, so that
  the disc does not fill the RAM shared with Main.
* **Writes are grouped by 1 MiB.** MiSTer mounts the card `sync`, so each
  write waits for it; writing the inflater's small pieces took twice as
  long. A second thread that writes while the first inflates could save
  about 30 s on such a disc, not worth it for something done once.
* The work runs on the popup's worker thread, which shows
  `EXTRACTING GAME 42% (280 / 663 MB)`, then `CHECKING GAME`.

[^main-file-io]: Main_MiSTer file_io.cpp (FileIsZipped, FileSeek, FileGenerateSavePath)
[^main-menu]: Main_MiSTer menu.cpp (MGL file items)
[^main-psx]: Main_MiSTer support/psx/psx.cpp (load_cue, psx_mount_save)
[^main-cdi]: Main_MiSTer support/cdi/cdi.cpp (cdi_mount_save)
[^main-saturn]: Main_MiSTer support/saturn/saturn.cpp (saturn_mount_save)
[^main-chd]: Main_MiSTer support/chd/mister_chd.cpp (CHD images read through libchdr)
[^main-uef]: Main_MiSTer support/uef/uef_reader.cpp (gzipped UEF tapes inflated)
[^main-user-io]: Main_MiSTer user_io.cpp (user_io_file_tx, process_ss)
[^msx-core]: MSX core MSX.sv (CONF_STR: slot 1 ROM load, F3)
[^es-gamelist]: EmulationStation Gamelist.cpp
[^es-csm]: EmulationStation CollectionSystemManager.cpp
[^bato-loading]: Batocera GuiLoading.h
