---
type: Porting Notes
title: "Physical discs on MiSTer"
description: "How a game disc in a USB optical drive is recognized, played by its MiSTer core without changing Main_MiSTer, or copied to the library."
tags: [porting, mister, physical-disc, cdrom, optical-drive, fuse, cue, redump, rip, degauss, uevent]
status: draft
sources:
  - { id: main-psx, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/support/psx/psx.cpp", title: "Main_MiSTer support/psx/psx.cpp (load_cue, psx_mount_cd, psx_mount_save, sbi.zip)" }
  - { id: main-saturn, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/support/saturn/saturncdd.cpp", title: "Main_MiSTer support/saturn/saturncdd.cpp (LoadCUE, sgets)" }
  - { id: main-megacd, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/support/megacd/megacdd.cpp", title: "Main_MiSTer support/megacd/megacdd.cpp (the cue reader the Mega CD and Neo Geo CD share)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/file_io.cpp", title: "Main_MiSTer file_io.cpp (FileOpenEx: open O_CLOEXEC, fdopen, fstat64; FileGenerateSavePath)" }
  - { id: kernel-cdrom, resource: "https://github.com/torvalds/linux/blob/v6.18/drivers/cdrom/cdrom.c", title: "Linux drivers/cdrom/cdrom.c (cdrom_open with CDO_USE_FFLAGS, mmc_ioctl_cdrom_read_data, CDROMREADTOCENTRY)" }
  - { id: kernel-fuse, resource: "https://github.com/torvalds/linux/blob/v6.18/include/uapi/linux/fuse.h", title: "Linux include/uapi/linux/fuse.h (protocol 7.x)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/tree/f1f0d53", title: "Degauss at f1f0d53 (README.md Auto-run Physical Discs, src/physical_disc.rs); behaviour only" }
  - { id: physdisc, resource: "https://github.com/Anime0t4ku/Main_MiSTer_Physical_Disc/tree/ad2da72", title: "Main_MiSTer_Physical_Disc at ad2da72 (physical_disc.cpp: ring cache, prefetch, 4x cap)" }
---

# Scope

A game disc in a USB optical drive can be played by its system's core or
copied to the games folder, with **stock Main_MiSTer**. Neither ES nor
Batocera has this; the option follows Degauss's[^degauss].

Nothing in Main opens an optical drive. Its CD cores ask Main for sectors,
and Main reads them from a `.cue` or `.chd` file with ordinary file calls.
So MiSTerStation shows the disc as such files, in a small file system of
its own, and neither Main nor the cores can tell the difference. Modified
versions of Main that read a drive exist[^physdisc]; they are not offered,
since the stock one is enough.

| File | Role |
|---|---|
| `src/core/sys/cdrom.rs` | the requests to the drive |
| `src/app/hasher/cheevos/disc.rs`, `disc/identify.rs` | which console, serial and title |
| `src/app/mister/system/disc.rs` | the entry points: `Mode`, `probe`, `serve` |
| `.../disc/drive.rs` | the drives and the sectors |
| `.../disc/layout.rs` | the disc as a cue sheet and tracks |
| `.../disc/fuse.rs` | the file system |
| `.../disc/cache.rs` | the sector cache, read ahead |
| `.../disc/rip.rs` | COPY TO LIBRARY |
| `src/app/guis/mister/physical_discs.rs` | the option, the box, the launch |

# What the user sees

**SYSTEM SETTINGS > STORAGE > PHYSICAL DISCS**: OFF (the default), ASK or
AUTO-LAUNCH (`MiSTerPhysicalDiscs` in `es_settings.cfg`).

* **ASK** opens a box, "PLAYSTATION DISC" and the disc's name, with LAUNCH,
  COPY TO LIBRARY and CANCEL. **AUTO-LAUNCH** starts the disc at once,
  including one already in the drive when MiSTerStation starts.
* A disc is offered once while it stays in the drive.
* **The name** is that of the game in the system's list with the same
  RetroAchievements hash, else "PlayStation disc SLUS-00594", else the
  disc's label.
* **LAUNCH** uses the system's core and options, like any of its games. The
  disc has no entry in a list, so no play count is kept and no script event
  is sent.
* **COPY TO LIBRARY** writes `<name>/<name>.cue` and its tracks to the
  system's games folder, with a progress box that B cancels, then reloads
  the lists. It never replaces anything, checks the free space first, and
  stops at a bad sector.
* An audio CD, or a disc no core plays, is ignored.

# Detection

MiSTer mode already listens to the kernel's events for the
[game drives](mister-game-drives.md). The same events tell when a drive
appears or its disc changes. While the option is OFF this costs one atomic
load per event.

A short-lived thread then opens the drive without waiting for a
disc[^kernel-cdrom], waits up to 20 s for it to be ready, reads the table of
contents and the tracks' modes, and identifies the disc. Events that arrive
while a core runs are seen when the menu comes back.

# Identification

The rules are those of the
[RetroAchievements hashes](batocera-retroachievements.md), read from the
drive.

| Console | Recognized by | Serial | Title |
|---|---|---|---|
| Mega CD | `SEGADISCSYSTEM` in sector 0 | yes | yes |
| Saturn | `SEGA SEGASATURN` in sector 0 | yes | yes |
| 3DO | the Opera volume header | | its label |
| PC-FX | `PC-FX:Hu_CD-ROM` | | |
| PC Engine CD | `PC Engine CD-ROM SYSTEM` | | yes |
| PlayStation | `BOOT` in `SYSTEM.CNF`, or `PSX.EXE` (`BOOT2` is a PlayStation 2, refused) | the boot file's name | the volume's name |
| Neo Geo CD | `IPL.TXT` | | the volume's name |
| CD-i | the `CD-I ` label in sector 16 | | the volume's name |

The disc goes to the matching system, even one that has no games yet.

# The disc as files

* **Layout**: one raw `.bin` per track and a cue sheet, as Redump does. The
  table of contents gives only where each track starts, not its pregap; the
  subchannel would tell, and is not read. Two seconds are assumed before
  every track but the first, which is the usual value. With it, the 33
  tracks served from a PlayStation disc's dump are identical to Redump's.
  On a disc with other pregaps the files are cut elsewhere, but the cores
  find each track at the same place.
* **Name**: the serial, else the label and a short id, so it is the same at
  every insertion and the saves follow the disc. It is 80 bytes at most,
  because Main reads cue sheets by lines of
  128[^main-psx][^main-saturn][^main-megacd].
* **A folder per disc**: the PSX core names the memory card after the cue
  sheet's *folder*[^main-psx][^main-file-io]. Files served at the top would
  give every disc the same card.

# The file system

`fuse.rs` speaks the kernel's FUSE protocol[^kernel-fuse] directly on
`/dev/fuse` and mounts itself, read-only, at `/tmp/misterstation/disc`:
MiSTer's Linux has FUSE in its kernel but no `fusermount`, and
MiSTerStation runs as root.

* **Reads bypass the page cache** (`FOPEN_DIRECT_IO`), so the memory used
  does not grow with the disc.
* **One thread answers, another reads ahead**: 128 sectors after each
  request, in a cache of 2048 sectors (4.6 MiB). A request the cache does
  not have goes first.
* **The drive runs at 4x** while a game plays, as in the modified
  Main[^physdisc], and at full speed otherwise.
* **Sectors** are read raw with `CDROMREADRAW`, data and audio alike, one
  per command[^kernel-cdrom]. `SG_IO` would read several at once and the
  subchannel, but needs more unsafe code.
* **Bad sectors** are tried three times. Between a data and an audio track,
  where drives often fail, an unreadable sector is served as silence;
  elsewhere the core gets an error.
* **Another disc** put in during a game is never served as the first one:
  after a failed read the table of contents is compared.
* When the menu core is back, the file system is unmounted and the threads
  and cache are freed. A mount left by a crash is removed at the next
  launch.

# Copying

The tracks go to a hidden folder of the games folder, which is renamed at
the end and never replaces an existing one. The cue sheet is written last.
Written pages are dropped every 32 MiB, as for
[archived games](mister-unpack.md), so that a 700 MB disc does not fill the
memory shared with Main. On an error or a cancel the folder is removed.

# Costs

* **OFF**: one atomic load per event of the drives.
* **On, without a disc**: nothing until an event.
* **A disc inserted**: one thread for a few seconds, a few hundred sectors
  read.
* **During a game**: two threads and about 5 MB. Measured on the DE10-Nano
  with a disc's dump as the source: 110 µs of CPU per sector, so 2 % of one
  core at 2x and 3.4 % at 4x. The file system gives about 7,000 sectors a
  second; a 4x drive gives 300.

# Limits

* **Subchannel data** is not read: CD+G graphics are missing, and a
  LibCrypt-protected PlayStation disc needs its file in `PSX/sbi.zip`, as
  an image does.
* **Multi-session discs** are read as one session.
* **Games on several discs**: Main changes discs from its own list of
  files, where a new disc in the drive does not appear.
* **A copy is not a verified dump**: no correction of the audio offset, no
  subchannel, and the pregaps above.

[^main-psx]: Main_MiSTer support/psx/psx.cpp (load_cue, psx_mount_cd, psx_mount_save, sbi.zip)
[^main-saturn]: Main_MiSTer support/saturn/saturncdd.cpp (LoadCUE, sgets)
[^main-megacd]: Main_MiSTer support/megacd/megacdd.cpp (the cue reader the Mega CD and Neo Geo CD share)
[^main-file-io]: Main_MiSTer file_io.cpp (FileOpenEx: open O_CLOEXEC, fdopen, fstat64; FileGenerateSavePath)
[^kernel-cdrom]: Linux drivers/cdrom/cdrom.c (cdrom_open with CDO_USE_FFLAGS, mmc_ioctl_cdrom_read_data, CDROMREADTOCENTRY)
[^kernel-fuse]: Linux include/uapi/linux/fuse.h (protocol 7.x)
[^degauss]: Degauss at f1f0d53 (README.md Auto-run Physical Discs, src/physical_disc.rs); behaviour only
[^physdisc]: Main_MiSTer_Physical_Disc at ad2da72 (physical_disc.cpp: ring cache, prefetch, 4x cap)
