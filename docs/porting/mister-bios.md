---
type: Porting Notes
title: "BIOS check on MiSTer"
description: "Which BIOS files the MiSTer's cores cannot start without, where they are looked for, and what the check leaves out."
tags: [porting, mister, bios, boot-rom, launch, menus, batocera]
status: draft
sources:
  - { id: b43-bios, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBios.cpp", title: "Batocera 43.1 GuiBios.cpp" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/user_io.cpp", title: "Main_MiSTer user_io.cpp (user_io_get_core_path, the boot files sent when a core starts)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/file_io.cpp", title: "Main_MiSTer file_io.cpp (findPrefixDir)" }
  - { id: main-support, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/ac2e102990fd4e3df83809565873db2d25037ecf/support", title: "Main_MiSTer support/ (megacd, saturn, 3do, pcecd, psx, neogeo, st, minimig, x86)" }
  - { id: cores, resource: "https://github.com/MiSTer-devel", title: "The cores' README files and sources" }
  - { id: biosdb, resource: "https://github.com/theypsilon/BiosDB_MiSTer", title: "BiosDB_MiSTer (where Update_All installs the files)" }
---

# Scope

Batocera's MISSING BIOS CHECK[^b43-bios] and its warning before a launch, on
a MiSTer. Batocera asks its `batocera-systems` script; here the answer comes
from a table, `NEEDS` in `src/app/mister/bios.rs`. The screen is the same
([on Batocera](batocera-installation.md#bios-check)).

* **GAME SETTINGS > MISSING BIOS CHECK** lists the files that are missing,
  by system: those that have games, then all.
* **CHECK BIOS FILES BEFORE RUNNING A GAME** (`CheckBiosesAtLaunch`, on by
  default) asks before a launch whose core misses a file, and names it. The
  game can always be launched anyway.

# The table

About ninety systems. A row says which file is needed, and what else will
do. It was made from what Main sends to a core[^main-user-io][^main-support]
and from each core's documentation and source[^cores].

**Only what is certain is in it.** A warning that is wrong teaches the user
to ignore the right ones. So a file is left out when the core has a
replacement built in (Game Boy, Game Boy Advance, ColecoVision...), or when
only some games need it and their name does not tell which. When the file
depends on the disc's region (PlayStation, Nintendo 64), any region's will
do.

A row can be about one kind of file: the NES core needs a BIOS for `.fds`
disks only.

# Where the files are looked for

Where Main looks, in its order:

* The core's **home folder** is the first that exists on the USB drives, the
  network, the CIFS share, then the card[^main-file-io]. A BIOS on the card
  is not seen when a USB drive has a folder of the same name, and the check
  says so.
* A launch with a set name moves the home folder to that name, unless
  `same_dir="1"` keeps the core's[^main-user-io]. The check reads the MGL
  the launch would write, so it looks where the core will. The disk system
  games are launched as `FDS` with `same_dir`: their BIOS is in `games/NES`,
  where Update_All installs it[^biosdb].
* For the CD cores, a `cd_bios.rom` next to the game, or in the folder above
  (for the Mega CD, only there)[^main-support].
* A file chosen in the core's own menu is remembered in `config/`: its
  presence is enough.

# Left out

* **The content of a file** is not checked: the cores take several versions,
  and some files are put together by hand.
* **Another core** than the system's own (JTNGP for the Neo Geo Pocket, the
  Neo Geo Turbo builds) is not judged: its files may differ.
* Super Game Boy, PCXT, Tandy 1000, PCjr, PCAT-286 and MSX only load a file
  chosen in the core's menu: there is no name to look for.
* Studio II and TI-99/4A: some games start without a BIOS.
* Neo Geo's `sfix.sfix` and `000-lo.lo`: the core starts without them, with
  wrong pictures.

# Cost

Nothing until the screen opens, or a launch of a system of the table: then
a few dozen `stat`s.

[^b43-bios]: Batocera 43.1 GuiBios.cpp
[^main-user-io]: Main_MiSTer user_io.cpp
[^main-file-io]: Main_MiSTer file_io.cpp
[^main-support]: Main_MiSTer support/
[^cores]: The cores' README files and sources
[^biosdb]: BiosDB_MiSTer
