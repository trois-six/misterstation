---
type: Porting Notes
title: "Porting notes: physical discs on MiSTer (USB optical drive, stock Main_MiSTer)"
description: How MiSTerStation plays and copies a game disc from a USB optical drive with stock Main_MiSTer (PHYSICAL DISCS OFF, ASK or AUTO-LAUNCH): event-driven detection through the block uevents, offline identification with the RetroAchievements console rules, the disc laid out as Redump-style cue sheet and raw tracks served read-only by a small FUSE server with a prefetch cache, COPY TO LIBRARY, what the study got wrong, the costs, the limits and the checks.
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
  - { id: ra, resource: /porting/batocera-retroachievements.md, title: "Porting notes: Batocera RetroAchievements (the hash rules)" }
  - { id: game-drives, resource: /porting/mister-game-drives.md, title: "Porting notes: game drives on MiSTer (the block uevents)" }
  - { id: unpack, resource: /porting/mister-unpack.md, title: "Porting notes: archived games on MiSTer (discs launched from /tmp, the safe writes)" }

---

# Scope

A game disc in a USB optical drive played by its system's MiSTer core,
or copied to the library, with **stock Main_MiSTer** (no Main fork, no
third-party "physical disc" provider). The owner's answers (2026-12-14
to 2026-12-17): like Degauss[^degauss], an option off by default; a
notification with LAUNCH; COPY TO LIBRARY wanted. Batocera has nothing
similar: a MiSTer addition.

Code:

| File | What |
|---|---|
| `src/core/sys/cdrom.rs` | the drive requests: state, table of contents, raw sector, speed (checked `ioctl` helpers, no new `unsafe`) |
| `src/app/hasher/cheevos/disc.rs`, `disc/identify.rs` | a disc read track by track (`TrackSet`) for the hash rules; which console, serial, title |
| `src/app/mister/system/disc.rs` | the backend's entry points: `Mode`, `probe`, `serve`, `Served`, the names of a disc |
| `src/app/mister/system/disc/drive.rs` | the drives (`/sys/block/sr*`), `Drive`, the tracks' modes, `SectorReader` |
| `src/app/mister/system/disc/layout.rs` | the table of contents as cue sheet and track files |
| `src/app/mister/system/disc/fuse.rs` | the read-only FUSE server on `/dev/fuse` |
| `src/app/mister/system/disc/cache.rs` | the sector cache and its prefetch thread |
| `src/app/mister/system/disc/rip.rs` | COPY TO LIBRARY |
| `src/app/guis/mister/physical_discs.rs` | the option, the uevents, the box, the launch, the copy's progress |
| `src/app/guis/mister/storage.rs` | the PHYSICAL DISCS row (SYSTEM SETTINGS > STORAGE > OPTICAL DRIVE) |
| `src/app/guis/mister/game_drives.rs` | the uevent filter shared with the game drives |

# Behavior

* **PHYSICAL DISCS** (SYSTEM SETTINGS > STORAGE, group OPTICAL DRIVE):
  OFF (default), ASK, AUTO-LAUNCH; `es_settings.cfg` key
  `MiSTerPhysicalDiscs` (`off`, `ask`, `auto`), applied and saved as soon
  as the row changes (the STORAGE screen rebuilds when a drive is
  mounted: a value kept until the menu closes would be lost).
* While it is on, a disc inserted (or a drive plugged in with a disc, or
  a disc already there at start, or when the option is turned on) is
  looked at once. A game disc is offered once while it stays in the
  drive; taking it out and putting it back offers it again.
* ASK: a box "PLAYSTATION DISC" and the disc's name, with LAUNCH, COPY TO
  LIBRARY and CANCEL. AUTO-LAUNCH: the disc is launched at once (a disc
  in the drive at start launches when MiSTerStation starts: the
  provider's `PHYSICAL_DISC_BOOT`[^physdisc]).
* The name: the game of the system's game list that has the same
  RetroAchievements hash (`cheevosHash`, stored by RetroAchievements'
  indexing), else "<Console> disc <serial>" ("PlayStation disc
  SLUS-00594"; the disc's label, else a short id, when it has no serial).
* LAUNCH: the disc is played by the system's core with the system's
  choices (core, core build, CORE PREFERENCE), as a game of that system
  would be; the menus are as they were when the core quits. Refused, with
  the same boxes as a game, while an update runs or waits for a restart.
  A missing core says CORE IS MISSING.
* COPY TO LIBRARY: the disc is written to the system's games folder as
  `<name>/<name>.cue` and its tracks, with a progress box (percent and
  MB) that B cancels; the game lists are reloaded after it ("THE DISC
  WAS COPIED TO THE LIBRARY"). Nothing is ever replaced ("<name>" IS
  ALREADY IN THE LIBRARY), the free space is checked first, a bad sector
  stops the copy with its address.
* An audio CD or a disc no MiSTer core plays is ignored (logged once).

# Design

## Detection

MiSTer mode already watches the kernel's block uevents for the game
drives[^game-drives] (one netlink socket in the main loop's wait). The
same datagrams are also tested by `physical_discs::is_disc_change`:
`SUBSYSTEM=block`, `DEVNAME=srN`, and `ACTION=add` or `ACTION=change`
with `DISK_MEDIA_CHANGE=1` or `DISK_EJECT_REQUEST=1`. While the option
is off the test is one atomic load (`false`): no socket, thread, timer or
read of its own. The kernel's media polling (`events_dfl_poll_msecs`,
2 s on the board) is what makes a USB drive report a disc; it runs
whether anyone listens or not.

The filter is a plain function run where the poll ran: it records
which kind matched in two atomic flags, and the callback (UI thread)
runs the game drives' detection and/or a disc scan. When datagrams were
lost (`ENOBUFS`) neither flag is set and both run. A disc changed while
a core runs is seen when the menu comes back: the socket kept the
datagrams.

A scan runs on a short-lived thread (`physical-disc`, 256 KiB stack, one
at a time, a change meanwhile scans again after it): each `/dev/srN`
opened `O_RDONLY|O_NONBLOCK` (the kernel then neither locks the door nor
needs a disc: `cdrom_open` with `CDO_USE_FFLAGS`[^kernel-cdrom]),
`CDROM_DRIVE_STATUS` (waiting up to 20 s while the drive reads a disc
just inserted), the table of contents and the tracks' modes (a disc
without a data track stops there: not `CDROM_DISC_STATUS`, which counts
a CD-i program track flagged as audio as audio), then the
identification. The result goes back to the
UI thread, which compares the disc's fingerprint (its tracks, modes and
lead-out) with the one offered last.

## Reading the disc

`CDROMREADRAW` reads one 2352-byte sector by its MSF address whatever
its type (the kernel's `mmc_ioctl_cdrom_read_data` issues `READ CD` with
"any type" and all the header fields[^kernel-cdrom]): data sectors with
their sync, header and error correction, audio sectors as their
little-endian samples, which is what a raw `.bin` holds. The study
expected `SG_IO` might be needed for speed or subchannel data: it is not
used (no new `unsafe`); multi-sector reads would need it, and only a
measurement with a real drive can say whether one command a sector is
too slow (see Costs). A data track's mode is read from its first
sector's header (byte 15); a first track the table of contents calls
audio but whose sector 16 is a mode 2 data sector is a CD-i program
track.

## Layout

`layout.rs` turns the table of contents into Redump's layout: one raw
`.bin` per track (`<stem>.bin` for a single track, `<stem> (Track N).bin`
otherwise, two digits from ten tracks) and a cue sheet with CRLF lines.
The table gives each track's `INDEX 01` only. Every sector of the disc
is in exactly one file, where a cue sheet reader computes it: track N's
file runs from its first sector to track N+1's. Before every track but
the first a disc has a pregap, which Redump stores at the start of the
track's file (`INDEX 00 00:00:00`, `INDEX 01 00:02:00`): two seconds
where the mode changes (the standard's minimum) and, on most discs,
between audio tracks too (the mastering tools' default). Only the
subchannel tells the real one, so the layout stores two seconds before
every track: the files are then Redump's (checked on the board against a
Redump dump with 32 audio tracks, each track's MD5 equal), and on other
discs the sectors and `INDEX 01` are at the same places (a longer pregap
ends the previous file; a gapless track's file starts with the previous
track's last two seconds as its `INDEX 00`). The cores seek to
`INDEX 01`, so what they read is the same either way.

Main's cue readers read lines of 128 bytes[^main-psx][^main-saturn], so a
file stem is at most 80 bytes (`file_stem`: the characters exFAT and the
readers refuse replaced).

## Identification

The RetroAchievements hash rules (`hasher::cheevos::disc`[^ra]) read any
disc image track by track; a `TrackSet` gives them a physical disc
(`drive::Tracks`: each track's raw sectors from the drive, the last
sector kept for the rules' small reads). `identify.rs` adds what decides
the console and the names:

| Console | Seen from | Serial | Title |
|---|---|---|---|
| Mega CD | `SEGADISCSYSTEM` in sector 0 | 0x180 | 0x150, else 0x120 |
| Saturn | `SEGA SEGASATURN` in sector 0 | 0x20 | 0x60 |
| 3DO | the Opera volume header | | its label (0x28) |
| PC-FX | `PC-FX:Hu_CD-ROM` (largest data track, else track 2) | | |
| PC Engine CD | `PC Engine CD-ROM SYSTEM` (first data track, sector 1) | | the header's title |
| PlayStation | `BOOT` in `SYSTEM.CNF` (`BOOT2`, PlayStation 2, is not), or `PSX.EXE` on a `PLAYSTATION` volume | the boot file's name (`SLUS_005.94` → `SLUS-00594`) | the volume name |
| Neo Geo CD | `IPL.TXT` | | the volume name |
| CD-i | the `CD-I ` disc label in sector 16 | | its volume name |

Then the disc's RetroAchievements hash (the same as its image's: checked
against a Redump dump on the board). The systems: `psx`, `saturn`,
`segacd`, `pcenginecd`, `pcfx`, `neogeocd`, `3do`, `cdimono1` (and the
common other names `megacd`, `tg-cd`, `cdi`): a loaded system first,
else the system of `es_systems.cfg` without games yet
(`SystemData::load_system_named`, destroyed after its spec, folder and
choices are copied).

**The stem** (the served and copied files' name) is the disc's serial,
else its label and a short id (the hash's first 8 digits, else the
table of contents'), else the console and the short id: the same at
every insertion, so Main's saves follow the disc.

## Why a file system

Stock Main has no access to a physical drive: nothing in it opens
`/dev/sr*`. Its CD cores ask Main for sectors, and Main reads them from a
`.cue` or `.chd` file with ordinary `open` and `read` calls while the game
runs. The core cannot tell an image from a disc, and an MGL may name a
file anywhere. So a file system that shows the disc as a `.cue` and its
tracks is enough, with Main and the cores unchanged. The kernel has FUSE
but the image has no `fusermount`: MiSTerStation, which runs as root,
mounts it itself.

## Serving

`disc::serve` checks the disc in the drive is still the one offered,
then mounts a read-only FUSE file system at `/tmp/misterstation/disc`
(tmpfs) holding `<stem>/<stem>.cue` and the tracks. The folder is the
disc's own: the PSX core keys its memory card on the cue sheet's folder
(`psx_mount_save(last_dir)`, `FileGenerateSavePath` takes the folder's
name[^main-psx][^main-file-io]), so a flat folder would give every disc
the same card (`saves/PSX/disc.sav`); with it, `saves/PSX/SLUS-00594.sav`.
The cores keying saves on the cue sheet's name get `<stem>.sav`. PSX
looks for `cd_bios.rom` in the folder and its parent and finds none
(its usual BIOS loads); LibCrypt data comes from `PSX/sbi.zip/<id>.sbi`
by the game id it reads, as for an image[^main-psx].

`fuse.rs` speaks the kernel protocol (version 7, answering at most 7.31)
on `/dev/fuse` with `read(2)` and `write(2)`, its structures `bytemuck`
types; the mount is `mount(2)` with `fd=N,rootmode=40000,user_id,
group_id,max_read=131072`, `MS_RDONLY|MS_NOSUID|MS_NODEV|MS_NOEXEC`. No
`libfuse`, no `fusermount`, no crate, no `unsafe`. It answers `INIT`,
`LOOKUP`, `GETATTR`, `OPEN`, `READ`, `OPENDIR`, `READDIR`, `STATFS`,
`ACCESS`, `FLUSH`, `RELEASE`, `RELEASEDIR`, `DESTROY`; `FORGET`,
`BATCH_FORGET` and `INTERRUPT` get no answer; the rest `ENOSYS`.
Anything opened for writing is `EROFS`. Files are opened with
`FOPEN_DIRECT_IO`: every read reaches the server at the reader's size,
and the page cache does not grow with the disc (Main reads through
`stdio` buffers of `st_blksize`, 4096 here, opened `O_CLOEXEC`[^main-file-io]).
Times are 0: nothing depends on the clock.

Two threads live while the disc is served: the server (`disc-fuse`,
asleep in `poll` on the device and a stop `eventfd`, one request
buffer of 16 KiB and one reply buffer of 128 KiB allocated once) and the
prefetch (`disc-prefetch`). `cache.rs` keeps 2048 sectors (4.6 MiB,
direct-mapped); after each request the prefetch reads the next 128
sectors (sequential reads, the drive's fast case); a request the cache
misses is read at once, the prefetch giving way to it. The drive is set
to 4x while served (the provider's cap[^physdisc]) and back to its
fastest after. A sector is tried three times; in a mode transition (the
pregap and the two run-out sectors before it) an unreadable sector reads
as silence, elsewhere the core gets `EIO`. After a failed read the next
read checks the table of contents first: another disc (a swap with the
lid open) is never served as the first one, every read fails as with the
lid open.

When the menu core is back the file system is unmounted (lazily: a file
Main kept open would not block it, but Main's files are closed on its
`exec`), the stop `eventfd` ends the server (closing `/dev/fuse` aborts
the connection: a straggler reads `ENOTCONN`), the threads are joined,
the folder removed, the cache freed. A mount left by a crash is
unmounted at the next launch.

## Launch

The box's LAUNCH (and AUTO-LAUNCH) runs from `window::defer` (the window
must not be in use up the stack when it is released). The disc is served
first (an error says THE DISC CANNOT BE READ before the screen is
released), then `file_data::run_core_session` releases the screen, sound
and input as for a game, and `launcher::launch_with` writes the MGL with
the cue sheet's absolute path and the system's slot (the same path as an
unpacked disc in `/tmp`[^unpack]) and waits for the menu core. The
game's `playcount` and `lastplayed` are not kept (the disc has no entry
in a game list), and no `game-start`/`game-end` event is fired.

## COPY TO LIBRARY

`rip.rs` writes into a hidden folder of the games folder
(`.misterstation-disc-copy`, removed first when a crash left one): each
track through a 1 MiB buffer, its pages dropped from the page cache
every 32 MiB and at its end (MiSTer's card is mounted `sync`; a 700 MB
disc must not fill the RAM Main shares), synced; the cue sheet last;
then the folder is renamed to `<name>` with `RENAME_NOREPLACE` (exFAT
has it; elsewhere `<name>` is made with `mkdir`, which fails on
anything there, and the files moved in, the cue sheet last). The drive
reads at its fastest. On an error or a cancel the hidden folder is
removed. The free space needed is the tracks' size plus 4 MiB.

# Corrections to the study

* **A folder per disc.** The study served `<Name>.cue` and its tracks at
  the mount's top, named after serial and title for stable saves. The
  PSX core keys its memory card on the cue sheet's folder, not its name
  (`psx_mount_save(last_dir)`), so every disc would have shared one card:
  the files are in `<stem>/`. And the name is the serial only (a title
  found later in a game list would have changed it, and the saves with
  it).
* **Line length.** Main's cue readers read 128-byte lines: names are
  limited (80 bytes), which the study did not say.
* **No `SG_IO`.** `CDROMREADRAW` reads audio sectors too; whether it is
  fast enough is a board measurement with a drive (below).
* **Pregaps.** The study asked for pregap lengths "from the disc
  (subchannel Q, or the standard 2 s after a data track)". Without the
  subchannel, two seconds are stored before every track, not only after
  a data track: a Redump dump showed them between audio tracks too, and
  with them the files are Redump's.
* **A swapped disc.** Besides `EIO` after an eject, a different disc put
  in while a game runs is detected (its table of contents) and never
  served as the first.
* **rcheevos 3DO rule.** A 3DO directory whose continuation leads back
  to itself made `rc_hash_3do` loop forever, which would have hung the
  identification of a damaged disc: bounded to 256 sectors (listed in
  the [RetroAchievements notes](batocera-retroachievements.md)).

# Costs

* **Off**: one atomic load per block uevent of the game drives' socket
  (which exists anyway); nothing allocated, no thread, no file opened.
  The `es_settings.cfg` key is not written while it is off.
* **On, no disc**: nothing until a uevent; a scan when the option is
  turned on and at start (one `readdir` of `/sys/block`, and per drive
  an `open` and `CDROM_DRIVE_STATUS`).
* **A disc inserted**: one thread for a few seconds: the table of
  contents, one sector per track, the headers, the ISO 9660 directory
  and, for a PlayStation disc, the boot file (its hash): a few hundred
  sectors at most.
* **While a disc game runs**: two threads (128 KiB and 64 KiB stacks,
  sleeping in `poll` and a condition variable when the core does not
  read), 4.6 MiB of cache, 144 KiB of buffers; per request of the core
  one wake-up, one copy, and from the drive one `READ CD` a sector at 4x
  at most (about 300 sectors a second).
* **After the game**: nothing (threads joined, unmounted, freed).
* **COPY TO LIBRARY**: one worker thread (the busy popup's), 1 MiB of
  buffer; the time is the drive's: one command a sector.

Measured on the DE10-Nano without a drive (a Redump dump on the SD card
read through the same server): about 110 µs of CPU per sector-sized
request (2 % of a core at 2x, 3.4 % at 4x) and about 5 MB of memory
while serving; see "Board check".

# Limits

* **Subchannel data** is not read: Mega CD discs needing their `.sub`
  file (CD+G) and LibCrypt protected PlayStation discs whose `.sbi` is
  not in `PSX/sbi.zip` play as images without them do.
* **Multi-session discs** (CD-Extra) are read as one session.
* **Changing discs** in a multi-disc game: Main switches discs through
  its OSD's image picker; a new disc in the drive is not shown there
  (the served folder holds the first disc only, and its reads fail once
  the disc changed). To test with real discs.
* **COPY TO LIBRARY is not a Redump verification**: no audio offset
  correction, no subchannel, pregaps as above; the copy plays as the
  disc does.
* **Third-party providers** (`_Physical Disc Cores`, Main forks) are not
  offered (an owner decision of the study, still open).
* **Not measured with a drive**: the board has no optical drive (the
  owner has one but no CD games for the tests). The latency of USB
  drives (seeks of 100-250 ms) against the cores' timing, the cache's
  sizes and the 4x cap are the study's and the provider's, to check per
  core with real discs.

# Tests

* `core::sys::cdrom`: the kernel structures' layout, MSF addresses, the
  requests failing cleanly on a file.
* `hasher::cheevos::tests::discs_by_track`: each console identified from
  generated discs read track by track (serials, titles, hashes equal to
  the image's), PlayStation 2 and unknown discs refused, the 3DO
  directory loop bounded.
* `mister::system::disc`: the layout (pregaps at mode changes, names,
  128-byte lines, selectors), the tracks' modes, raw images, the cache
  and its prefetch, failed reads and swapped discs, the copy (silence in
  a transition, a bad sector, a cancel, a crash's leftover, no
  replacement, the fallback without `RENAME_NOREPLACE`), the FUSE
  protocol request by request, and **the whole server through the
  kernel**: the test runs itself again in a user and mount namespace of
  its own (`unshare -rm`, where mounting FUSE needs no privilege) and
  reads the served files with `std::fs`.
* `guis::mister::physical_discs`: the uevents, off, ASK offering once
  while the disc stays, AUTO-LAUNCH, the errors, no system, COPY TO
  LIBRARY and its messages; `storage`: the row.

# Board check (2026-12-17)

The DE10-Nano (Linux 6.18.38, `CONFIG_FUSE_FS=y`, `/dev/fuse` present)
has no optical drive: nothing that needs one was checked (detection,
`CDROMREADRAW`, the 4x cap, seeks). What was checked, with the release
build of the code for armv7 run as root from a scratch folder (removed
after, the board left as found), reading a Redump dump of the card
(*Time Crisis*, PlayStation, a data track and 32 audio tracks, read only)
through the same `SectorReader` interface a drive has:

* **Identification**: PlayStation, serial `SCES-00657`, label
  `TIMECRISIS`, the RetroAchievements hash equal to the image's
  (`7cc06d868e7107591c9c505b0ee93523`), in 14 to 55 ms from the card.
* **Layout**: the table of contents rebuilt from the dump gives back
  Redump's 33 files: each served track's MD5 equal to the dump's (with
  the first rule, two seconds only where the mode changes, 31 of them
  were shifted: hence the rule of "Layout").
* **FUSE on the board**: `mount(2)` as root, `misterstation on
  /tmp/misterstation/disc type fuse (ro,nosuid,nodev,noexec,relatime,
  user_id=0,group_id=0,max_read=131072)`, the folder listed with its 34
  files, read by other processes (`md5sum`, `dd`) as Main reads its
  files; unmounted and the folder removed at the end, no process left.
* **Speed and cost**: the 71 MB data track read in 3.3 s through the
  server against 3.2 s from the card directly (the card is the limit);
  sector-sized reads (`dd bs=2352`, as the cores' requests) at 15 to
  19 MB/s, about 7,000 sectors a second (a 4x drive gives 300). The
  server's process spent about 110 µs of CPU per sector-sized request,
  the card's reads included: about 2 % of one core at the PSX's 2x
  (150 sectors a second), 3.4 % at 4x. Resident memory: 5.6 MB for the
  test program, 10.9 MB at most while serving (the cache and buffers:
  about 5 MB).

Not checked on the board: a core launched on the served cue sheet (the
board's tests stay silent, and a CD core's BIOS plays sound); Main opens the files with `open`, `fstat` and `fread`,
which `md5sum` and `dd` exercised. To check with the owner: a disc in a
real drive, launched per core (PSX, Saturn, Mega CD, PC Engine CD, Neo
Geo CD), its audio tracks and seeks, an eject while playing, COPY TO
LIBRARY of a whole disc (time, and the MD5s against Redump's).

# Open questions for the owner

1. The row's place: SYSTEM SETTINGS > STORAGE (OPTICAL DRIVE group)?
2. AUTO-LAUNCH also launches a disc found in the drive when MiSTerStation
   starts (the provider's `PHYSICAL_DISC_BOOT`): wanted, or only discs
   inserted afterwards?
3. Titles: a shipped serial → title table (licences of Redump-derived or
   libretro tables to check), or game lists and "<Console> disc
   <serial>" only (now)?
4. A disc game does not count in a game list's play count (it has no
   entry): wanted, or should LAUNCH add the disc to a list?

[^main-psx]: Main_MiSTer support/psx/psx.cpp (load_cue, psx_mount_cd, psx_mount_save, sbi.zip)
[^main-saturn]: Main_MiSTer support/saturn/saturncdd.cpp (LoadCUE, sgets)
[^main-file-io]: Main_MiSTer file_io.cpp (FileOpenEx, FileGenerateSavePath)
[^kernel-cdrom]: Linux drivers/cdrom/cdrom.c
[^degauss]: Degauss at f1f0d53; behaviour only
[^physdisc]: Main_MiSTer_Physical_Disc at ad2da72
[^ra]: Porting notes: Batocera RetroAchievements (the hash rules)
[^game-drives]: Porting notes: game drives on MiSTer
[^unpack]: Porting notes: archived games on MiSTer

