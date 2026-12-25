---
type: Porting Notes
title: "Porting notes: game drives on MiSTer"
description: How MiSTerStation shows the games of merged USB drives and network shares with those of the SD card in Main_MiSTer's order, keeps a gamelist per storage, and reproduces Batocera's GAME DRIVE DETECTED and NEW DRIVE DETECTED prompts with a native exFAT format, with its costs, deviations and what to check on a DE10-Nano.
tags: [porting, mister, batocera, storage, usb, gamelist, exfat, systemdata]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T10:30:00Z }
sources:
  - { id: bato-window, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp", title: "Batocera Window.cpp (processStorageRequest)" }
  - { id: bato-api, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp", title: "Batocera ApiSystem.cpp (mergeDrive, prepareDrive, ignoreDevicePermanently, ejectDrive)" }
  - { id: bato-http, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/services/HttpServerThread.cpp", title: "Batocera HttpServerThread.cpp (POST /storage/event)" }
  - { id: bato-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (openUnmountDriveSettings)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp", title: "Main_MiSTer file_io.cpp (findPrefixDir, getRootDir)" }
  - { id: es-systemdata, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "EmulationStation SystemData.cpp (populateFolder, getGamelistPath)" }
  - { id: es-gamelist, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/Gamelist.cpp", title: "EmulationStation Gamelist.cpp" }
  - { id: exfat-spec, resource: "https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification", title: "Microsoft exFAT file system specification" }
  - { id: kernel-exfat, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/exfat/nls.c", title: "Linux exfat nls.c (up-case table loading)" }
  - { id: proc-mounts, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/proc_namespace.c", title: "Linux proc_namespace.c (mounts_poll)" }
  - { id: research, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features and MiSTer system integration" }
---

# Scope

Batocera's merged drives (features Y16 to Y19 of the
[feature inventory](../research/batocera/features.md)) on MiSTer, decided
on 2026-11-10[^decisions]: Batocera's user-visible behavior, MiSTer's
mechanisms. Not an ES file: ES has one folder per system.

| Batocera | MiSTerStation |
|---|---|
| `batocera-storage-manager merge` (a union file system over `/userdata/roms`) | the union is made by the scan: `mister::game_drives`, `SystemData::populate_roots` |
| `POST /storage/event` from udev scripts[^bato-http] | `/proc/self/mounts` (`POLLPRI`) and the kernel's block uevents in the main loop's wait (`guis::mister::game_drives`) |
| `Window::processStorageRequest`[^bato-window] | `guis::mister::game_drives::on_detection` (the requests found), `guis::storage_requests::{process_next, show_merge, show_format}` (the queue and the boxes, shared with a Batocera installation, where `POST /storage/event` feeds them) |
| `ApiSystem::mergeDrive`, `ignoreDevicePermanently`, `prepareDrive`[^bato-api] | `mister::system::game_drive::{merge, ignore, prepare}` |
| `mReloadGamelistsCallback` (`reloadAllGames(window, true, true)`) | `view_controller::reload_all_games(false)` |
| btrfs (`system.external_disk_format`) | exFAT, written natively (`mister::system::exfat`) |

Files: `src/app/mister/{game_drives,fs_probe,mounts}.rs` (always
compiled, used in MiSTer mode), `src/app/mister/system/{game_drive,exfat}.rs`
and `src/app/guis/mister/game_drives.rs` (feature `mister-system`, the
DE10-Nano build), `SystemData` and `Gamelist` (the union). The boxes, the
queue and the reload are `src/app/guis/storage_requests.rs`, always
compiled and shared with a Batocera installation (whose answers run
`batocera-storage-manager`, see the
[installation notes](batocera-installation.md)): the MiSTer side gives
it its answers (`Answers`, over `guis::mister::game_drives::Backend`:
the native merge, ignore and exFAT format) and queues the drives it
finds.

# The union of storages

* In MiSTer mode (`framebuffer::is_mister`), `SystemData::load_config`
  lists the merged storages once (`Storages::scan`) and gives each system
  with `<mister folder=...>` its folders
  (`SystemEnvironmentData::roots`), in Main_MiSTer's `findPrefixDir`
  order[^main-file-io], each folder name in turn:
  `/media/usbN/<f>`, `/media/usbN/games/<f>` for every merged drive by
  `N`, `/media/network[/games]/<f>`, `/media/fat/cifs[/games]/<f>`, then
  the SD card's place, where `<path>` goes when it is
  `/media/fat[/games]/<f>` (else after everything).
* `<mister alias=...>` names other folders beside `<path>`, listed after
  it when they exist, with or without a merged drive
  (`game_drives::with_aliases`, one `stat` each): the Apple Lisa's
  `games/LISA`. The other systems with several `folder=` names keep
  `<path>` alone on the SD card.
* The SD card's legacy folder `/media/fat/<f>` is not added: the SD
  card's games are `<path>`'s, as in ES. Drives `usb6` and `usb7`
  (`usbmount` mounts up to 8, Main looks at 6) come after `usb5`.
* A system's tree is filled folder by folder in that order
  (`populate_roots` → `populate_folder_from(..., merge)`): a game whose
  path under its folder is already in the tree is left out (the copy
  Main's file browser opens is kept), folders of the same name are one
  folder (its path is the first storage's). Each game keeps its real
  path, so the MGL names it and the core loads it from its drive.
* A system exists when any of its folders has games; a folder gone since
  the list was made (a drive pulled out) is skipped.
* Network shares are always merged. A USB drive is merged when its file
  system id is `merge` in the choices file, or, without an id, when the
  user said YES this session.
* Main's root drive is always merged: when Main's storage is USB
  (`config/device.bin` on the SD card not 0), the first of
  `/media/usb0..3` mounted with another file system than ext2/3/4
  (`FindStorage`, `isUSBMounted`[^main-file-io]) is Main's `/media/fat`
  (`game_drives::main_root_usb`). It is merged whatever the choices
  file says, never asked about and never offered to format (it is
  mounted, and the format checks name it); its games come in its USB
  place in Main's order, the SD card's `<path>` keeps its place.
* Without merged storages, or outside MiSTer mode, `roots` stays empty
  and everything is ES's (one folder, the same code path).
* `FileData::storage_root` gives a game's storage folder: its media
  folders (`images/`, `videos/`, Batocera's local art), its scraped media
  (`media_root` of the scraper query, the web API's uploads), its
  gamelist entry and the paths in it are relative to it.

# Gamelists

ES's rules: `getGamelistPath` reads `<path>/gamelist.xml` when it exists,
else `~/.emulationstation/gamelists/<name>/gamelist.xml` (where ES writes
a new one), else RetroPie's `/etc/emulationstation/gamelists/<name>/`
one; Batocera writes a new gamelist next to the games (D14, kept)[^es-systemdata].

The choice (game drives only):

* `<path>`'s games stay in ES's gamelist (`Part::Main`: next to them or
  in the home folder, ES's rules unchanged); every other storage folder
  has its own `<folder>/gamelist.xml` (`Part::Storage`), next to its
  games, whatever ES's rules would pick: a drive carries its gamelist and
  media to any ES or MiSTerStation, relative paths (`./game.nes`)
  included. The home folder's gamelist, keyed by system name, stays the
  SD card's.
* Reading: ES's gamelist first (and its recovery entries), then each
  storage's in Main's order. An entry is taken when its file is in the
  tree from the storage the entry names; an entry of a shadowed copy (the
  same game on a storage coming first) is skipped quietly. An absolute
  path into another storage (written by another tool) still applies.
* Writing (`update_gamelist`): the changed games and folders are split
  by storage; each gamelist is rewritten with its own (ES's in-place
  update, atomic). The shadowed copy's entry stays where it is.
* Tools: UPDATE GAMELISTS packs every storage's gamelist (an entry is
  kept when its file is in one of the system's folders); CLEAN GAMELISTS
  cleans each storage's gamelist for its games and its media folders, the
  results added up.
* Batocera's gamelist recovery (journaled metadata changes with
  `SaveGamelistsMode` "on exit") covers ES's gamelist only: the other
  storages' changes are written on exit, as ES does.

# Drive choices

`~/.emulationstation/game_drives.cfg`, one line per drive, written
atomically:

```text
# MiSTerStation game drives: merge or ignore, by drive id
merge 1234-ABCD
ignore usb-0781:5581-4C530001
```

The id is the file system's (`mister::fs_probe`, read from the
partition's first 4 KiB as `blkid` spells it: `XXXX-XXXX` for FAT and
exFAT, 16 hexadecimal digits for NTFS, the dashed UUID for ext) or, for a
disk without a file system, its USB serial number from sysfs. A drive
without an id gets Batocera's two-button box and is merged until it is
unplugged.

# The prompts

Batocera's queue, texts, buttons and notifications, with its msgids (its
catalogs translate them):

| Request | Box | Buttons (id known) | Buttons (no id) |
|---|---|---|---|
| A mounted USB drive with `games/` or a system folder at its top, not decided | GAME DRIVE DETECTED, DEVICE, MODEL, SIZE, MOUNT, "Merge games from this drive partition now?", "(This will also apply on future boots)" | NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, MERGE DRIVE | YES / NO |
| A USB disk with nothing mounted and no vfat, exfat, ext or ntfs (whole disk, MBR, logical or GPT partitions) | NEW DRIVE DETECTED, DEVICE, MODEL, SIZE (N/A when unknown), "Format and prepare this drive for game storage?", "(ALL EXISTING DATA WILL BE ERASED)" | NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, FORMAT & MERGE | NO, IGNORE / YES, FORMAT & MERGE |

* YES, MERGE DRIVE: "Merge requested... Please wait.", the choice
  recorded on a thread, then the next request; MERGE FAILED / "Please
  check the logs." on failure.
* NO, IGNORE FOREVER: "Adding drive to ignore list...", recorded.
* YES, FORMAT & MERGE: ARE YOU SURE? (NO / YES), "Starting format
  process...", the format on a thread; FORMAT FAILED / "Please check the
  logs." on failure.
* When the queue is empty after a merge (or the merged storages changed:
  a merged drive or a share mounted or gone, an eject in STORAGE
  included), the lists are reloaded and "Reloaded the games list..." is
  shown.
* A drive is asked about once while it stays plugged in (its request's
  key: mount point and device, or disk and size); unplugged and plugged
  again, it is asked again unless decided.
* EJECT in STORAGE is Batocera's eject of a merged drive (SAFELY EJECT A
  DISK, which also removes it from the boot configuration[^bato-menu]):
  the drive is unmounted, its merge forgotten (`game_drives::forget_merge`:
  the choices file's `merge` line, or this session's merge), and the
  lists reload; plugged in again, it is asked about again. A drive
  ignored for good stays ignored. Unplugging without EJECT keeps the
  merge (the drive is merged again when it comes back). Drives already merged are
  merged at start-up without a box; ignored ones are never asked about.
* At start-up (after the views exist) the drives already plugged in are
  looked at once, disks to format included.
* Device: the partition (`/dev/sda1`) or the disk (`/dev/sdb`); model:
  sysfs `vendor` and `model`; size: `lsblk`'s style (`29.8G`).

# Format (`exfat.rs`, `game_drive::prepare`)

MiSTer's Linux image (Buildroot 2021.02, BusyBox 1.33) has no
`mkfs.exfat`, `sfdisk` or `fdisk` that the research found[^research];
the partition table and the file system are written natively, which also
keeps the shell out:

* MBR, one partition of type `0x07` from 1 MiB to the end (2^32 sectors
  at most), random disk signature; the first MiB and the last 33 sectors
  (an old GPT) cleared.
* exFAT as `mkfs.exfat` lays it out[^exfat-spec]: clusters of 4 KiB below
  256 MiB, 32 KiB below 32 GiB, 128 KiB above; FAT and heap aligned on
  1 MiB; main and backup boot regions with their checksum; one FAT whose
  chains cover the bitmap, the up-case table, the root, `games` and one
  empty folder per system (`games/<first folder name>` of every system
  with a `<mister>` element, repeats and invalid names left out); random
  volume serial (the new id, recorded as `merge` before the kernel sees
  the partition).
* The up-case table maps each BMP character to its single-character upper
  case (Rust's Unicode tables), compressed with identity runs, and covers
  the whole BMP so the kernel accepts it (it checks the coverage and the
  checksum over exactly the table's bytes[^kernel-exfat]); the names'
  hashes use it.
* Safety, checked when the disk is offered, again before opening it and
  once more with it open: an `sdX` disk on a USB bus in sysfs, not the
  SD card (`mmcblk*` is never a candidate), nothing of it mounted (the
  drive of `/media/fat` included), the same size as when asked; opened
  with `O_EXCL` (the kernel refuses a disk whose partition is in use),
  and only a block device. Then `fsync`, `BLKRRPART` (a safe wrapper in
  `core::sys::block`), and `usbmount` mounts the new partition, whose
  mount reloads the lists (a merged drive appeared).
* Cost: the FAT is written whole (4 bytes per cluster: 2 MiB for 64 GB,
  32 MiB for 1 TB), then the bitmap and a few clusters; a few seconds on
  USB 2.

# Watching (`guis::mister::game_drives`)

* `/proc/self/mounts` is watched for `POLLPRI` (`wait_fds::watch_priority`,
  new: the file is always readable, so `POLLIN` would end every wait); the
  poll itself takes the change[^proc-mounts], the filter reads nothing.
* A `NETLINK_KOBJECT_UEVENT` socket: its filter drains the datagrams and
  accepts `ACTION=add`, `SUBSYSTEM=block`, `DEVTYPE=disk` only (a disk
  without a usable file system is never mounted, so the mount table
  cannot tell).
* Each accepted change runs one detection on a short-lived thread (64 KiB
  stack); a change during a detection runs one more after it.
* `wait_fds::dispatch` now runs at the start of every frame from
  `Window::update` (it was the overlays', which skip it when no overlay is
  shown): one thread-local test when nothing is ready.

# Cost

* Start-up, MiSTer mode: one read of `/proc/self/mounts` (1 to 2 KB from
  RAM), one failed `open` of the choices file (or a read), one 4 KiB
  read per mounted USB drive (its id), two directory listings per merged
  storage (its top folder and `games/`) and up to two failed `opendir`s
  for absent shares; then each system's folders are matched in memory.
  Probing each candidate instead would be one `stat` per candidate per
  system: 94 systems × 16 candidates = 1,504 `stat`s, about 30 to 75 ms on
  exFAT and USB (20 to 50 µs each, an estimate to measure on the
  DE10-Nano). The scan of the merged folders themselves is the games'.
* While idle: two descriptors in the main loop's wait, no thread, no
  timer. A uevent (any device) wakes the UI thread once to drain it; only
  a disk arrival or a mount change runs a detection (about 1 ms plus one
  4 KiB read per USB drive, off the UI thread).
* Memory: a system with merged folders holds their paths (`roots`);
  every game keeps its absolute path as before. Nothing else is kept.
* Outside MiSTer mode: nothing (one `is_mister` test in
  `load_config`).

# Deviations

* **Batocera bug fixed: B on GAME DRIVE DETECTED merged the drive.**
  Batocera's message box presses its last button on B when none is named
  OK or NO, and the last one is YES, MERGE DRIVE (YES, FORMAT & MERGE on
  NEW DRIVE DETECTED). B answers NO, IGNORE THIS TIME (NO, IGNORE) here,
  as B cancels everywhere else (`GuiMsgBox::set_back_button`).
* After FORMAT & MERGE the lists reload when `usbmount` mounts the new
  partition (Batocera's script mounts it before returning, then
  reloads): one reload instead of two.
* exFAT instead of btrfs: Main_MiSTer and the cores read it, and so does
  every computer. There is no `system.external_disk_format` choice.
* MBR, so a disk over 2 TiB (512-byte sectors) gets a 2 TiB partition.

# Tests

* `mister::game_drives`: choices file round trip, USB mounts and ids from
  a fake `/dev`, the union in Main's order (both layouts, any case on
  exFAT, an ignored drive, a `<path>` elsewhere, several folder names),
  session merges, the games folder check, Main's USB root (`device.bin`,
  ext drives skipped, `usb0..3` only, merged though ignored), the merge
  forgotten on eject (by id, for the session, an ignored drive kept).
* `mister::system::storage`: EJECT forgets an ejected drive's merge.
* `system_data::tests::game_drives_union_precedence_and_gamelists`:
  `load_config` on a fake MiSTer (SD card + a USB drive): not merged, then
  merged from the choices file; the shadowed copy, the merged sub-folder,
  each gamelist read for its games and each change written in its
  storage's gamelist; a system with only the drive's folder; outside
  MiSTer mode.
* `mister::fs_probe`: exFAT, FAT32, FAT16, NTFS, ext ids; an image file.
* `mister::system::game_drive`: sysfs (USB bus, model, sizes, serial) on a
  fake tree, the merge and format requests, the choices, MBR / logical /
  GPT file system detection, the refusals (mounted, SD card, other size,
  wrong device, Main's root drive: never asked about, refused as MiSTer's
  storage) and a format of an image file.
* `mister::system::exfat`: the geometry, the up-case table decompressed as
  the kernel does, timestamps, names, and three disk images (64 MiB and
  300 MiB on 512-byte sectors, 80 MiB on 4 KiB sectors) read back (MBR,
  both boot regions and their checksum, root entries, the up-case
  checksum, entry set checksums and name hashes, FAT chains, the bitmap)
  and checked by exfatprogs' `fsck.exfat -n` and `dump.exfat` when
  installed (Debian: `exfatprogs`).
* `guis::mister::game_drives` (through the shared
  `guis::storage_requests`, whose own tests cover Batocera's event lines
  and script): the boxes' texts and buttons, YES then reload, IGNORE
  FOREVER, B, the queue, no second box for the same drive,
  a failed merge, ARE YOU SURE?, the two-button variants, a storage change
  reloading the lists, the uevent filter.

# To check on a DE10-Nano

* `POLLPRI` on `/proc/self/mounts` when `usbmount` mounts and unmounts.
* The uevent socket receives the disk's `add` (eudev runs too).
* `/dev/sdX` exists when the uevent arrives (devtmpfs).
* A merged drive: the games in the lists, a launch from the drive (MGL
  path), its `gamelist.xml` written on the drive.
* FORMAT & MERGE on a real USB stick: `BLKRRPART`, `usbmount` mounting
  the exFAT partition, Main and a core reading it, Windows and macOS
  reading it; the time to format a 64 GB and a 1 TB drive.
* The start-up cost with one merged drive and a CIFS share (to record
  here).

[^bato-window]: Batocera Window.cpp (processStorageRequest)
[^bato-api]: Batocera ApiSystem.cpp (mergeDrive, prepareDrive, ignoreDevicePermanently, ejectDrive)
[^bato-http]: Batocera HttpServerThread.cpp (POST /storage/event)
[^bato-menu]: Batocera GuiMenu.cpp (openUnmountDriveSettings)
[^main-file-io]: Main_MiSTer file_io.cpp (findPrefixDir, getRootDir)
[^es-systemdata]: EmulationStation SystemData.cpp (populateFolder, getGamelistPath)
[^exfat-spec]: Microsoft exFAT file system specification
[^kernel-exfat]: Linux exfat nls.c (up-case table loading)
[^proc-mounts]: Linux proc_namespace.c (mounts_poll)
[^research]: Native MiSTer Linux system integration
[^decisions]: Decisions on Batocera features and MiSTer system integration
