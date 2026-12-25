---
type: Porting Notes
title: "MiSTer settings writers (MiSTer.ini, time zone, MAC address, storage, clock)"
description: "How MiSTerStation edits MiSTer.ini without disturbing it, and sets the time zone, the MAC address, the storage and the clock of a MiSTer."
tags: [porting, mister, system, mister-ini, timezone, storage, rtc, ntp, batocera]
status: draft
sources:
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.cpp", title: "Main_MiSTer cfg.cpp (ini_vars, ini_getline, ini_parse_var, ini_parse_numeric)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/video.cpp", title: "Main_MiSTer video.cpp (vmodes, parse_custom_video_mode, video_gain_offset, filters)" }
  - { id: main-audio, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/audio.cpp", title: "Main_MiSTer audio.cpp (afilter_default)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp", title: "Main_MiSTer file_io.cpp (setStorage, getStorage, isPathMounted, isUSBMounted, FindStorage, FileSave)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp", title: "Main_MiSTer menu.cpp (System Settings storage entries)" }
  - { id: main-ini, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/MiSTer.ini", title: "Main_MiSTer MiSTer.ini (option documentation, placeholders)" }
  - { id: scripts, resource: "https://github.com/MiSTer-devel/Scripts_MiSTer/tree/5005d03c43758b1a2cce61ae1a8c1d38b1fe34fa", title: "Scripts_MiSTer at 5005d03 (timezone.sh, rtc.sh, mac_address_change.sh, mac_address.sh, change_ini_property.sh.inc, ini_settings.sh)" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (u-boot.txt_example, uboot.img environment)" }
  - { id: proc-mounts, resource: "https://man7.org/linux/man-pages/man5/proc_pid_mounts.5.html", title: "proc_pid_mounts(5) (POLLPRI on mount changes)" }
  - { id: adjtimex, resource: "https://man7.org/linux/man-pages/man2/adjtimex.2.html", title: "adjtimex(2)" }
  - { id: rtc, resource: "https://man7.org/linux/man-pages/man4/rtc.4.html", title: "rtc(4) (RTC_RD_TIME, RTC_SET_TIME)" }
  - { id: sntp, resource: "https://www.rfc-editor.org/rfc/rfc4330", title: "RFC 4330: Simple Network Time Protocol version 4" }
  - { id: musl-tz, resource: "https://git.musl-libc.org/cgit/musl/tree/src/time/__tz.c?h=v1.2.5", title: "musl __tz.c (do_tzset caches the zone by TZ value)" }
---

# Scope

The writers behind the system menus that only touch the exFAT card
(`/media/fat`), never the read-only root: `MiSTer.ini`, the time zone, the
MAC address, the drives, and the clock. The screens are in the
[system menus' notes](mister-system-menus.md); the shared parts are in the
[system integration notes](mister-system.md)[^foundations].

| File (`src/app/mister/system/`) | Content |
|---|---|
| `ini.rs` | validation of a value, `IniDocument` (the editor that keeps the file's format), `IniFile` (conflicts, backup, saving), the menus' option groups |
| `output.rs` | the files that `MiSTer.ini` options pick from (filters, shadow masks, presets) |
| `timezone.rs` | time zones |
| `uboot.rs` | the MAC address in `u-boot.txt` |
| `storage.rs` | drives, eject, Main's choice between SD card and USB |
| `time.rs` | clock status, SYNC CLOCK NOW, the RTC add-on |

# Cost

Nothing runs until a menu opens. Calls that block run on the menu's
[worker](mister-system.md#worker-workerrs).

| Action | Cost |
|---|---|
| An INI menu open | the file (about 20 KB) in memory |
| Saving the INI | the file read again, then two atomic writes (backup and file), only when something changed |
| STORAGE open | one worker asleep in `poll`; `/proc/self/mounts` and one `statvfs` per drive when a drive comes or goes |
| Name of the current time zone | about 1,800 `stat`s in memory the first time, one afterwards |
| Time zone, MAC address | one atomic write, only when different |
| SYNC CLOCK NOW | one name lookup and one UDP exchange, with a timeout |

# MiSTer.ini

## Validation

`validate` accepts a value only if Main would read it back exactly and
without an error[^main-cfg]:

* only the characters Main keeps (alphanumerics, space, tab,
  ``[]()-+/=#$@_,.!*:~``), no leading separator, no trailing space, within
  Main's line and value lengths;
* numbers read whole, in the option's range, with `0x` for hexadecimal
  options.

It is stricter than Main on purpose: empty numbers, non-finite floats and
empty list items are refused, and so is `fb_terminal=0`, which would turn off
the framebuffer MiSTerStation draws in.

`video_mode`, `video_mode_ntsc` and `video_mode_pal` must be modes Main
uses, read as its `parse_custom_video_mode` does[^main-video]: a preset, or 3,
9, 11, 21 or more values, with its flags. Two modes Main takes are refused: a
preset past the 15 it has, for which it silently uses the first, and a
calculated mode without a size or a refresh rate.

## Editing

The file is kept as its lines, and reading then writing it gives the same
bytes. Each line is classified with Main's own filter, so the editor sees the
options Main sees.

| Operation | Behavior |
|---|---|
| Read | the last line setting the option in the section, as Main |
| Set | the last line setting it has its value replaced; spacing, the name's spelling and the comment stay. Else a commented placeholder (`;name=...`) is uncommented. Else a line is added at the end of the section. Else the section is created: `[MiSTer]` before the first one, so that every other still overrides it, any other at the end |
| Set a list | the lines of the last block that sets it are replaced; Main discards the earlier ones |
| Unset | the lines are commented out, not deleted: the user's value stays visible, and the next set brings it back. This is also how `dvi_mode` goes back to "auto", which Main has no value for |

`[SNES]`-like sections hold "this setting for this core only". New lines use
the file's own line ending. `+name` lines are never edited: which section
they start depends on the running core.

## Files

* A missing `MiSTer.ini` starts from `MiSTer_example.ini`, else empty, as
  `ini_settings.sh` does[^scripts], without its download. Main never reads
  the example, so until the first save the menu names the file as missing,
  with Main's defaults[^main-ini].
* **Conflicts**: before saving, the file is read again. If a script or
  Update_All changed it, the save is refused and the menu reloads.
* The previous content goes to `MiSTer.ini.bak`, the scripts' single
  backup[^scripts]; the file is then replaced atomically.
* The alternative INI files are under Main's root, which may be a USB drive.
  Main lists `MiSTer_example.ini` among them, and so do we.
* An option Main does not know is reported apart from a value it cannot
  read: the first usually comes from another release of Main.
* A file with a NUL byte is refused, since Main stops reading there.

Main reads the changes when it restarts: at the next core, or when
MiSTerStation asks it to load the menu core again.

## Options shown

`MENU_OPTIONS` gives the options in groups (video, analog, picture, audio,
menu, boot, input, CEC). Every other option of `INI_VARS` is in EXPERT, so
each one can be reached.

The options that name a file pick from Main's folders[^main-video][^main-audio]:
`Filters/`, `Shadow_Masks/`, `Presets/` and `Filters_Audio/`, listed up to 4
levels deep, without the names Main could not read back (`Game &
Watch.ini`). `Gamma/` has no INI option.

# Time zone

* `/etc/localtime` links to `/media/fat/linux/timezone`, a copy of a zone
  file. The two menus, regions then cities, are those of
  `timezone.sh`[^scripts].
* That file has no name inside: the current zone is the first whose content
  is the same (`America/New_York` rather than `US/Eastern`). The answer is
  kept until the file changes.
* `apply` takes a `Region/City` name and a real zone file only.
* **MiSTerStation's own clock**: musl, the C library of the MiSTer build,
  reads the zone again only when the `TZ` variable changes[^musl-tz]. So `TZ`
  alternates between two spellings of the same path, under a lock that keeps
  the logging threads from reading the environment meanwhile.
* The script's automatic detection, a query in clear to a web site, is left
  out.

# MAC address

* u-boot reads `/linux/u-boot.txt` as environment variables. Without
  `ethaddr` there, every MiSTer has the same address,
  `02:03:04:05:06:07`[^release], which matters with two on one network.
* The file is read as u-boot does: `#` comments, a name without a value
  deletes it, the last line wins. Only the lines of `ethaddr` are rewritten.
* Script bugs fixed: `mac_address_change.sh` overwrites the whole file,
  kernel arguments included, and draws an address that is not marked as
  local. A random address here is unicast and locally administered.
* Multicast and all-zero addresses are refused. A change applies at the next
  boot, and the menu says so.

# Storage

* **Drives**: the SD card, the USB drives (`/media/usbN`) and the network
  shares, from the mount table. The kernel signals a change of that table
  (`POLLPRI`)[^proc-mounts], so nothing polls. Closing STORAGE does not wait
  for its worker: asking a share whose server is gone for its size can hang.
* **Eject** refuses the SD card and Main's root, syncs, then unmounts; a
  file still open is reported as busy. Ejecting a drive or share that is
  merged with the games reloads the game lists
  ([game drives](mister-game-drives.md)).
* **Main's storage** (SD card or USB) is `config/device.bin`, a 4-byte
  integer. The menu shows and toggles it as Main's System Settings page
  does[^main-file-io][^main-menu]: write the file, then load the menu core,
  at which Main restarts, waits up to 30 s for the USB drive and falls back
  to the SD card. Nothing is written when Main is not running.

# Clock, NTP and RTC

* The status says whether the clock is plausible (year 2000 or later, the
  test Downloader uses), synchronized (`adjtimex`)[^adjtimex], whether `ntpd`
  runs, and what the RTC add-on holds.
* **SYNC CLOCK NOW** is one SNTP exchange[^sntp], checked and applied with
  `clock_settime`, where `rtc.sh` runs `ntpdate`[^scripts]. `ntpd` keeps
  running.
* **Saving to the RTC**[^rtc] is refused while the clock is not plausible.
* The NTP servers are in the [services notes](mister-system-services.md), and
  the wait for a set clock before an HTTPS request in the
  [updater's](mister-system-update.md#clock).

[^foundations]: Porting notes: MiSTer system integration foundations
[^main-cfg]: Main_MiSTer cfg.cpp (ini_vars, ini_getline, ini_parse_var, ini_parse_numeric)
[^main-video]: Main_MiSTer video.cpp (vmodes, parse_custom_video_mode, video_gain_offset, filters)
[^main-audio]: Main_MiSTer audio.cpp (afilter_default)
[^main-file-io]: Main_MiSTer file_io.cpp (setStorage, getStorage, isPathMounted, isUSBMounted, FindStorage, FileSave)
[^main-menu]: Main_MiSTer menu.cpp (System Settings storage entries)
[^main-ini]: Main_MiSTer MiSTer.ini (option documentation, placeholders)
[^scripts]: Scripts_MiSTer at 5005d03 (timezone.sh, rtc.sh, mac_address_change.sh, mac_address.sh, change_ini_property.sh.inc, ini_settings.sh)
[^release]: MiSTer Linux release 260912 (u-boot.txt_example, uboot.img environment)
[^proc-mounts]: proc_pid_mounts(5) (POLLPRI on mount changes)
[^adjtimex]: adjtimex(2)
[^rtc]: rtc(4) (RTC_RD_TIME, RTC_SET_TIME)
[^sntp]: RFC 4330: Simple Network Time Protocol version 4
[^musl-tz]: musl __tz.c (do_tzset caches the zone by TZ value)
