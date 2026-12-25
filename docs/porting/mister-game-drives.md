---
type: Porting Notes
title: "Game drives on MiSTer"
description: "How the games of USB drives and network shares appear with those of the SD card on a MiSTer, where their gamelists live, and how a new drive is detected, merged or formatted."
tags: [porting, mister, batocera, storage, usb, gamelist, exfat, systemdata]
status: draft
sources:
  - { id: bato-window, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp", title: "Batocera Window.cpp (processStorageRequest)" }
  - { id: bato-api, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp", title: "Batocera ApiSystem.cpp (mergeDrive, prepareDrive, ignoreDevicePermanently, ejectDrive)" }
  - { id: bato-http, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/services/HttpServerThread.cpp", title: "Batocera HttpServerThread.cpp (POST /storage/event)" }
  - { id: bato-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (openUnmountDriveSettings)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp", title: "Main_MiSTer file_io.cpp (findPrefixDir, getRootDir)" }
  - { id: es-systemdata, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/SystemData.cpp", title: "EmulationStation SystemData.cpp (populateFolder, getGamelistPath)" }
  - { id: es-gamelist, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/Gamelist.cpp", title: "EmulationStation Gamelist.cpp" }
  - { id: exfat-spec, resource: "https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification", title: "Microsoft exFAT file system specification" }
  - { id: kernel-exfat, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/exfat/nls.c", title: "Linux exfat nls.c (up-case table loading)" }
  - { id: proc-mounts, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/proc_namespace.c", title: "Linux proc_namespace.c (mounts_poll)" }
---

# Scope

Batocera can merge a drive: its games appear with those of the main
storage. MiSTerStation does it on a MiSTer with Batocera's questions and
texts, and MiSTer's own rules for the folders. ES has one folder per
system, so nothing here is ES's.

| Batocera | MiSTerStation |
|---|---|
| `batocera-storage-manager merge`, a union file system | the union is made by the scan: `mister::game_drives`, `SystemData::populate_roots` |
| `POST /storage/event` from udev scripts[^bato-http] | the mount table and the kernel's block events, watched by the main loop (`guis::mister::game_drives`) |
| `Window::processStorageRequest`[^bato-window] | `guis::storage_requests`, shared with a Batocera installation ([installation](batocera-installation.md)) |
| `ApiSystem::mergeDrive`, `ignoreDevicePermanently`, `prepareDrive`[^bato-api] | `mister::system::game_drive::{merge, ignore, prepare}` |
| btrfs | exFAT, written natively (`mister::system::exfat`) |

`src/app/mister/{game_drives,fs_probe,mounts}.rs` are always compiled; the
watching, the prompts and the format need the feature `mister-system`.

# One list from several storages

A system with `<mister folder=...>` takes its games from every merged
storage, in the order Main_MiSTer looks for files[^main-file-io]:

1. the USB drives, by number: `/media/usbN/<folder>`, then
   `/media/usbN/games/<folder>`;
2. `/media/network[/games]/<folder>`, `/media/fat/cifs[/games]/<folder>`;
3. the SD card's `<path>`.

* **The first copy wins**: a game at the same place on two storages is
  listed once, and it is the copy Main would open. Folders of the same
  name become one. Each game keeps its real path, so the core loads it
  from its own drive.
* **What is merged**: network shares always, a USB drive when the user said
  so. When Main's storage is USB, that drive is always merged, never asked
  about, and never offered for formatting.
* **`<mister alias=...>`** names other folders to list beside `<path>`, with
  or without a drive: the Apple Lisa's `games/LISA`.
* The SD card's folders outside `games/` are not added: the card's games
  are those of `<path>`, as in ES. Drives `usb6` and `usb7`, which Main
  does not look at, come last.
* Without a merged storage, or outside MiSTer mode, everything is ES's.

# Gamelists

* The games of `<path>` stay in ES's gamelist, by ES's rules, and a new
  one is written beside the games as Batocera does[^es-systemdata]. Every
  other storage has its own `<folder>/gamelist.xml`. So a drive carries its
  names and pictures to any other ES.
* **Reading**: ES's first, then each storage's in order. The entry of a
  copy that is not shown is skipped.
* **Writing**: each change goes to the gamelist of the game's storage
  (ES's update in place, atomic)[^es-gamelist]. Media paths are relative to
  the storage's folder (`FileData::storage_root`).
* UPDATE GAMELISTS and CLEAN GAMELISTS work on every storage.
* The recovery of changes not yet written, with `SaveGamelistsMode` "on
  exit", covers ES's gamelist only.

# Drive choices

`~/.emulationstation/game_drives.cfg` has one line per drive:

```text
# MiSTerStation game drives: merge or ignore, by drive id
merge 1234-ABCD
ignore usb-0781:5581-4C530001
```

The id is the file system's, as `blkid` writes it (`mister::fs_probe`), or
the USB serial number for a disk without a file system. A drive without an
id is merged until it is unplugged.

# The questions

Batocera's texts and buttons, so that its translations apply:

| When | Box | Answers |
|---|---|---|
| a mounted USB drive has `games/` or a system folder | GAME DRIVE DETECTED: "Merge games from this drive partition now?" | NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, MERGE DRIVE |
| a USB disk has no file system MiSTer can mount | NEW DRIVE DETECTED: "Format and prepare this drive for game storage?" (ALL EXISTING DATA WILL BE ERASED) | NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, FORMAT & MERGE, then ARE YOU SURE? |

* A drive without an id has no IGNORE FOREVER.
* A drive is asked about once while it stays plugged in. Those present at
  start are looked at as well.
* The game lists are reloaded when a merged drive or a share comes or goes.
* EJECT in STORAGE also forgets the merge, as Batocera's SAFELY EJECT A
  DISK does[^bato-menu]: the drive is asked about again next time. A drive
  pulled out without EJECT stays merged, and one ignored forever stays
  ignored.

# Formatting

MiSTer's Linux has no tool to partition a disk or to make an exFAT file
system, so both are written by the program.

* **exFAT**, because Main, the cores and every computer read it; Batocera's
  btrfs would be readable by none of them. One MBR partition, so a disk
  over 2 TiB gets a 2 TiB one.
* The layout is that of `mkfs.exfat`[^exfat-spec], with `games/` and one
  empty folder per system. The up-case table covers all the characters
  Linux checks[^kernel-exfat].
* **Safety**: only a disk on a USB bus, never the card, with nothing
  mounted, of the size the user was shown. This is checked when it is
  offered, before opening it, and once more when it is open. `O_EXCL` makes
  the kernel refuse a disk in use.
* The new drive is recorded as merged before the kernel sees it; the lists
  reload when it is mounted.
* **Cost**: the allocation table is written whole, 2 MiB for 64 GB and 32
  MiB for 1 TB.

# Watching for drives

The main loop sleeps on two descriptors, with no thread and no timer:

* `/proc/self/mounts`, watched for `POLLPRI`: the file is always readable,
  so `POLLIN` would never let the loop sleep[^proc-mounts];
* a socket of kernel events, filtered on new disks: a disk without a file
  system is never mounted, so the mount table does not show it.

A change runs one detection on a short thread, about 1 ms plus one 4 KiB
read per drive.

# Cost at start

One read of the mount table, one small file, and per merged storage one 4
KiB read and two folder listings. The folders of the systems are then
matched in memory. Testing each possible folder instead would be thousands
of `stat`s (16 for each system). The rest is the scan of the drive's games.

# Batocera bug fixed

B on these boxes merged or formatted the drive: Batocera's message box
presses its last button when none is named OK or NO. Here B means NO,
IGNORE THIS TIME (`GuiMsgBox::set_back_button`).

[^bato-window]: Batocera Window.cpp (processStorageRequest)
[^bato-api]: Batocera ApiSystem.cpp (mergeDrive, prepareDrive, ignoreDevicePermanently, ejectDrive)
[^bato-http]: Batocera HttpServerThread.cpp (POST /storage/event)
[^bato-menu]: Batocera GuiMenu.cpp (openUnmountDriveSettings)
[^main-file-io]: Main_MiSTer file_io.cpp (findPrefixDir, getRootDir)
[^es-systemdata]: EmulationStation SystemData.cpp (populateFolder, getGamelistPath)
[^es-gamelist]: EmulationStation Gamelist.cpp
[^exfat-spec]: Microsoft exFAT file system specification
[^kernel-exfat]: Linux exfat nls.c (up-case table loading)
[^proc-mounts]: Linux proc_namespace.c (mounts_poll)
