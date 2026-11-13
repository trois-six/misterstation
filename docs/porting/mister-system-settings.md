---
type: Porting Notes
title: "Porting notes: MiSTer system settings writers (MiSTer.ini, output settings, time zone, MAC address, storage, clock)"
description: API, threads, costs and Main_MiSTer or Scripts behaviors of wave 2 of the MiSTer system integration, the settings writers that only touch the exFAT card (MiSTer.ini editor and typed output settings, time zone, u-boot.txt MAC address, drives and Main's storage switch, clock, NTP and RTC).
tags: [porting, mister, system, mister-ini, timezone, storage, rtc, ntp, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-13T12:00:00Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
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
  - { id: timerfd, resource: "https://man7.org/linux/man-pages/man2/timerfd_create.2.html", title: "timerfd_create(2) (TFD_TIMER_CANCEL_ON_SET)" }
  - { id: adjtimex, resource: "https://man7.org/linux/man-pages/man2/adjtimex.2.html", title: "adjtimex(2)" }
  - { id: rtc, resource: "https://man7.org/linux/man-pages/man4/rtc.4.html", title: "rtc(4) (RTC_RD_TIME, RTC_SET_TIME)" }
  - { id: sntp, resource: "https://www.rfc-editor.org/rfc/rfc4330", title: "RFC 4330: Simple Network Time Protocol version 4" }
  - { id: musl-tz, resource: "https://git.musl-libc.org/cgit/musl/tree/src/time/__tz.c?h=v1.2.5", title: "musl __tz.c (do_tzset caches the zone by TZ value)" }
---

# Scope

Wave 2 of the [system integration study](../research/mister-system.md)[^study]:
the settings writers that only write to the exFAT card (`/media/fat`),
never to the read-only root. No GUI yet: these are the backend APIs the
system menus will call. Everything is in `src/app/mister/system/`, behind
the `mister-system` feature, like the [foundations](mister-system.md)[^foundations].

| File | Content |
|---|---|
| `ini.rs` (writer side) | `validate`, `IniDocument` (format-preserving editor), `IniFile` (open, conflict check, backup, atomic save), `MENU_OPTIONS` / `menu_options` (the study's option groups) |
| `output.rs` | typed audio and video output settings of `MiSTer.ini` (`Setting`, `get`, `set`, `reset`, `VideoMode`, `list_files`) |
| `timezone.rs` | time zone lists, apply, current zone, C library reload |
| `uboot.rs` | `u-boot.txt` editor and the MAC address |
| `storage.rs` | drive list, `DriveMonitor`, eject, Main's SD/USB storage switch |
| `time.rs` | clock status (`adjtimex`), RTC, "sync clock now" (SNTP), waiting for a set clock |

# Cost

Nothing runs by itself: no thread, fd, timer or read until a menu calls
an API. Menus are expected to run the blocking calls on their
[worker](mister-system.md#worker-workerrs).

| API | Thread | Blocks | Reads | Writes |
|---|---|---|---|---|
| `IniFile::open`, `IniDocument::*` | GUI or worker | no (one file read) | the INI (about 20 KB), held while the menu is open | none |
| `IniFile::save` | worker | SD write | the INI again (conflict check) | only when modified: the backup and the INI, 2 atomic writes of about 20 KB |
| `output::get/set/reset` | GUI | no | none (parsed INI / document in memory) | none (the document) |
| `output::list_files` | worker | SD reads | one directory tree (filters: a few hundred entries) | none |
| `timezone::regions/zones` | worker | no (rootfs in RAM) | directory listings | none |
| `timezone::current_zone` | worker | no | one `stat` of `linux/timezone`; when it changed: about 1,800 `stat`s and 30 listings (RAM) and the few files of the same size | none |
| `timezone::apply` | worker | SD write | the zone file (1 to 3 KB) and the current one | 1 atomic write, only when different |
| `timezone::reload_local_time` | GUI only | no | none | none (environment on musl) |
| `uboot::mac_status` | GUI | no | `u-boot.txt` (under 100 bytes), `eth0`'s sysfs address | none |
| `uboot::write_mac` | worker | SD write | the file again | 1 atomic write, only when different |
| `storage::DriveMonitor` | its own worker | sleeps in `poll` | `/proc/self/mounts` (1 to 2 KB, RAM) per change, one `statvfs` per drive per change | none |
| `storage::eject` | worker | `sync()`, `umount2` | `/proc/self/mounts` | the kernel flushes the drive |
| `storage::switch_main_storage` | worker | FIFO drain wait (1 s at most) | `stat`/`statfs` of `/media/usb0..3` | `config/device.bin` (4 bytes) |
| `time::clock_status` | worker | no | `adjtimex`, a stat and an `ioctl` of `/dev/rtc0`, `ntpd`'s pid file and its `comm`, else one scan of `/proc` (about 100 `comm` reads, RAM) | none |
| `time::sync_now` | worker | DNS + one UDP exchange, bounded by the timeout | none | none (the clock) |
| `time::save_to_rtc` | worker | one `ioctl` | none | the RTC chip |
| `time::wait_for_plausible_clock` | worker | sleeps on a `timerfd` | none | none |

Memory: the INI document holds the file's lines (about 20 KB) while the
INI menu is open; everything else is a few hundred bytes.

# MiSTer.ini writer (`ini.rs`)

## Validation

`validate(name, value)` returns the option's index in `INI_VARS` when
Main would read the value back exactly, without an error[^main-cfg]:

* only the characters `ini_getline` keeps (alphanumerics, space, tab,
  ``[]()-+/=#$@_,.!*:~``): no quotes, `;`, CR/LF or non-ASCII;
* no leading separator (`=`, space: Main skips them) and no trailing
  space (Main trims it);
* `name=value` within the 1023 characters of a line; `STRING` values
  within the length Main keeps (`sizeof - 2`, `video_gain_offset`
  `sizeof - 1`), `STRINGARR` items within their size;
* numbers through the parser's own `parse_numeric` (now a free function
  shared with the parser): read whole, in range, `0x` for `HEX*` (so
  `08`, `1x`, out-of-range values are refused).

Stricter than Main on purpose: empty numbers (Main reads 0), non-finite
floats (Main accepts `nan`) and empty list items (Main ignores them) are
refused, and `fb_terminal=0` is refused (`IniError::Protected`): it would
turn off the Linux framebuffer MiSTerStation draws in. The study asks for
`fb_terminal` to be read-only in the menu; `MENU_OPTIONS` marks it so.

`validate_section(name)`: a name Main can match once written as `[name]`
(kept characters, no `[`/`]`, no leading or trailing space); `*` and
`video=<mode>` names are allowed.

## Editing (`IniDocument`)

The file is kept as its lines, each with its terminator; a round trip is
byte-exact. Each line is classified by running Main's `ini_getline`
filter on it, so the line the editor sees as `name=value` is exactly the
line Main parses.

| Operation | Behavior |
|---|---|
| `get(section, name)` | the value of the last line setting it in the section's blocks (Main's later-wins rule) |
| `get_list(section, name)` | the lines of the last block that sets it (Main restarts a list at each matching section) |
| `set(section, name, value)` | 1. the last line setting it: only the value is replaced; indentation, the name's spelling, the separator (`=`, ` = `, space) and the comment are kept, and a comment aligned with spaces keeps its column (at least one space). 2. else a placeholder `;name=...` of the section (`;` directly before the name, as the shipped file's `;dvi_mode=0`; `; text` comments are left alone) is uncommented with the new value, keeping its comment's column. 3. else `name=value` after the last content line of the section's last block. 4. else the section is created: `[MiSTer]` before the first section (so every other section still overrides it), any other at the end after a blank line. |
| `set_list(section, name, values)` | the lines of the last block that sets the list are replaced in place, extra lines removed, new ones added after the last; earlier blocks are left alone (Main discards them). An empty list is `unset`. |
| `unset(section, name)` | every line setting it in the section is commented out (`;name=value`), so a later `set` uncomments it. Used for "use the global value" and for `dvi_mode` "auto" (Main's default 2 is outside the option's range and cannot be written). |
| `effective_section(name, ctx)` | the section whose line gives the value for a core and output mode: Main's section matching (`section_match`, now shared with the parser), the second pass without the refresh rate, `+name` lines. The menu shows it when a value set in `[MiSTer]` is overridden. |

New lines use the file's line ending (CRLF when its first line has one)
and a final newline is added before appending to a file without one.
Names are written lower-case, as in the shipped file[^main-ini].

Placing a new `[MiSTer]` before the first section matters: variables
before any section are ignored, and later sections override earlier
ones. Per-core sections (`[SNES]`) go to the end, so they override
`[MiSTer]` and `[video=...]`, which is what "this setting for this core
only" means. Core names come from the RBF name or `setname`.

## Files (`IniFile`)

* `IniFile::open(path)`: a missing `MiSTer.ini` starts from
  `MiSTer_example.ini` in the same directory, else from an empty
  document, as `ini_settings.sh` does[^scripts] (the Scripts' other
  fallback, downloading the file, is not reproduced: no network access
  for this). Main itself never reads the example in place of a missing
  `MiSTer.ini`: `ini_parse` returns when `FileOpen` fails and `cfg_parse`
  keeps its defaults[^main-cfg]. So `exists()` tells whether Main reads
  the file, and `template()` names the example the document came from
  until the first `save()` creates the file (the menu names a missing
  file as Main's defaults).
* `Parsed::unknown_options` (every option Main reports as unknown, once,
  ignoring case) and `Parsed::value_errors` (the other errors, 4 at most;
  `value_error_message()` in Main's `cfg_check_errors` form) are not
  Main's: they let the menus tell an option of another Main release
  (the example of a newer release names `vrr_min_framerate` and
  `vrr_max_framerate`, unknown to an older Main) from a value Main cannot
  read. `Parsed::errors` stays Main's `cfg_errors` exactly.
* `IniFile::open_alt(root, alt)`: the file Main reads for alternative
  `alt` (`AltInis`), under Main's root (`main_root_dir`, the USB drive
  when Main uses one). Main lists `MiSTer_example.ini` as an alternative
  too (it matches `MiSTer_*.ini`); kept as Main does it.
* `save()`: nothing when unchanged. Otherwise the file is read again and
  must still hold what was loaded (`IniError::Conflict`: a script,
  Update_All or another editor changed it; the menu reloads and applies
  again), the previous content is written to `MiSTer.ini.bak` (the
  Scripts' single backup, `change_ini_property.sh.inc`)[^scripts], then
  the new content replaces the file atomically.
* A file containing a NUL byte is refused (`IniError::NulByte`): Main
  stops reading there.

Changes take effect when Main restarts: the next core load, or
`load_core menu.rbf` sent by MiSTerStation, which then takes the screen
back.

## Menu option groups

`MENU_OPTIONS` lists the study's "Options worth a frontend menu", group by
group, in its order: video output, analog output, picture, audio, menu
and OSD, boot, input, HDMI-CEC. `menu_options(OptionGroup::Expert)`
returns every other option of `INI_VARS`, in Main's order, so every
option is reachable ("everything in MiSTerStation's UI"[^decisions]).
`hdmi_audio_96k` is in both video output and audio, as in the study.

# Typed output settings (`output.rs`)

Each setting is a type implementing `Setting` (`NAME`, `from_config`,
`to_ini`); `get::<S>(&config)` reads what Main uses from a parsed INI,
`set(&mut doc, section, &value)` writes it (validated), `reset::<S>(&mut
doc, section)` unsets it.

| Group | Types |
|---|---|
| Choices (Main's numbers) | `VsyncAdjust`, `VscaleMode`, `VrrMode`, `Hdr`, `HdmiLimited`, `NtscMode`, `DirectVideo`, `DviMode` (`Auto` unsets), `VgaMode` (keyword; read from Main's resulting `ypbpr`, so an old `ypbpr=1` shows as YPbPr) |
| On/off | `HdmiAudio96k`, `HdmiGameMode`, `CompositeSync`, `VgaScaler`, `VgaSog`, `ForcedScandoubler` |
| Numbers | `VscaleBorder`, `RefreshMin`, `RefreshMax`, `VideoBrightness`, `VideoContrast`, `VideoSaturation`, `VideoHue`, `ShmaskModeDefault`, `HdrMaxNits`, `HdrAvgNits`, `VrrVesaFramerate` |
| Files | `VfilterDefault`, `VfilterVerticalDefault`, `VfilterScanlinesDefault`, `VfilterInterlaceDefault`, `ShmaskDefault`, `PresetDefault`, `AfilterDefault`; `list_files(root, kind)` lists `Filters/`, `Shadow_Masks/`, `Presets/` (`.ini`), `Filters_Audio/`, `Gamma/` (`.txt`) up to 4 levels, without hidden entries and names Main could not read back (`Game & Watch.ini`) |
| Video modes | `VideoModeSetting`, `VideoModeNtsc`, `VideoModePal` holding a `VideoMode`; `set_video_mode` refuses modes Main would reject or replace |
| `video_gain_offset` | `VideoGainOffset([f32; 6])`, parsed as `video.cpp` does (numbers separated by spaces or commas, `sscanf("%f")`, missing ones default to `1, 0, 1, 0, 1, 0`) |

`VideoMode::parse` is `parse_custom_video_mode`'s classification[^main-video]:
tokens split on `,` with empty ones dropped (`strtok_r`), leading numbers
read whole by `strtoul` (spaces before a number are skipped, after it
they make the token a flag), a third token read by `strtod` after two
numbers, then flags (`+hsync`, `-hsync`, `+vsync`, `-vsync`, `cvt`,
`cvtrb`, `pr`, case-insensitive, the last one wins). One number is a
preset (`VIDEO_MODE_PRESETS`, Main uses 0 past the table), three a
calculated CVT mode, 9 or 11 a custom modeline, 21 or more raw values;
anything else is `Invalid` (Main reports "Invalid video_mode" and uses its
default). Changing `video_mode` also changes MiSTerStation's own
framebuffer size, which `framebuffer.rs` already follows.

Filter values are relative to their directory under Main's root
(`filters/` is `COEFF_DIR`)[^main-video][^main-audio]; the directories are
spelled as the distribution installs them, which exFAT matches
case-insensitively.

# Time zone (`timezone.rs`)

* `/etc/localtime` links to `/media/fat/linux/timezone`, a copy of a
  `/usr/share/zoneinfo/posix/<Region>/<City>` file[^study].
* `regions` (top-level directories) and `zones(region)` (files or links
  to files below it, `Argentina/Buenos_Aires` included) are
  `timezone.sh`'s two menus[^scripts]; top-level files (`UTC`, `GB`) are
  not offered, as in the script (`Etc/UTC` is).
* `apply(zone)`: `Region/City` names only (the script's check), no `.`
  or `..` part; the file must be a `TZif` file of at most 64 KiB; written
  atomically, nothing when identical.
* `current_zone`: the script stores no name, so the zone is found by
  content: the first zone, in list order, whose file equals
  `linux/timezone` (`America/New_York` rather than `US/Eastern`).
* `current_zone` remembers its answer (wave 6): the search (the zone
  list built from about 600 files, two `stat`s each, then one `stat` per
  zone until the match) runs again only when `linux/timezone` changed
  (device, inode, size or modification time; one `stat` per call) or
  `apply` wrote it. The zone files are on the read-only root, which only a
  reboot replaces. One entry (about 100 bytes) once DATE & TIME was
  opened. `find_current_zone` is the search itself; a test checks both
  agree. An edit by another program keeping the exact size within
  exFAT's 10 ms timestamp would go unseen.
* `localtime_linked`: whether `/etc/localtime` points to the file (a menu
  can warn when it does not).
* `reload_local_time`: MiSTerStation's own dates (`time_util`'s
  `localtime_r`). glibc re-reads `/etc/localtime` in `tzset()` when its
  inode changed (the atomic rename gives a new one). musl, the DE10-Nano
  build, caches the zone until the `TZ` value changes[^musl-tz], so on musl
  `TZ` alternates between `:/etc/localtime` and `/etc/localtime` (both
  load the same file); a `TZ` set to anything else is left alone. The
  change goes through `time_util::reload_zone`, which holds the time
  zone lock alone around `setenv` and `tzset`: every C time call of
  `time_util` holds it shared, so the logging threads (each log line is
  stamped with `localtime_r`, which reads `TZ` with `getenv`) never walk
  an environment array `setenv` is freeing.
* Main (glibc) calls `localtime()`, which runs `tzset` and sees the new
  file without a restart (to confirm on the device).
* Automatic detection (`timezone.sh`'s ip-api.com query over plain HTTP)
  is left out, as the study recommends.

# MAC address (`uboot.rs`)

* u-boot's `scrtest` loads `/linux/u-boot.txt` and runs `env import -t`
  on it before booting; the built-in `ethaddr` is `02:03:04:05:06:07`,
  the same on every board[^release].
* `UbootEnv` reads the file as `himport_r` does: leading blanks skipped,
  `#` lines are comments, `name` or `name=` deletes, the last line wins.
  `set` rewrites every line naming the variable (indentation and line
  ending kept) or appends `name=value`; every other line, comment and
  variable (`v=` kernel arguments of `u-boot.txt_example`) is kept.
* `mac_address_change.sh` **overwrites** the file with only
  `ethaddr=<random>` and masks the first octet with `0xFC`, which gives a
  unicast but universally administered address[^scripts]. Fixed:
  `write_mac` edits only `ethaddr`, and `Mac::random` gives
  `(x & 0xFC) | 0x02` (locally administered, unicast). The newer
  `mac_address.sh` already edits in place and converts manual input to a
  locally administered address; `Mac::to_local_unicast` is that
  suggestion.
* `Mac::parse` accepts `XX:XX:XX:XX:XX:XX` or `XX-XX-...`;
  `Mac::validate` refuses multicast (broadcast included) and all-zero
  addresses. Displayed upper-case with colons, as the Scripts write it.
* `mac_status`: `current` (`/sys/class/net/eth0/address`), `configured`
  (the file, else the default; `None` for a value that is not a MAC),
  `pending()` (applies at the next boot), `is_default()` (the shared
  address).

# Storage (`storage.rs`)

* `drives`: the SD card, `/media/usbN` (vfat, exfat, ext4, ntfs/fuseblk,
  mounted by `usbmount` with `sync`), `/media/fat/cifs*` and
  `/media/network`, from `/proc/self/mounts`; a mount point mounted twice
  shows its last (visible) mount. `Drive::main_root` marks Main's root;
  `ejectable()` is false for it and for the SD card.
* `DriveMonitor::start` opens `/proc/self/mounts` before the first read,
  posts the list, then sleeps in `poll(POLLPRI)`; the kernel reports
  `POLLPRI | POLLERR` when the mount table changed since the last poll
  (the poll itself consumes the event)[^proc-mounts]. A new list is posted
  only when the table's text changed. Dropping it (STORAGE closed) stops
  the worker without joining it: its `statvfs` of a share whose server
  is gone can hang until the CIFS timeout, and the UI thread used to wait
  for it (quality review M15).
* `eject`: refuses anything but a USB drive or share in the table, the SD
  card and Main's root (unmounting it would break Main); `sync()`, then
  `umount2(path, 0)`; `EBUSY` is `StorageError::Busy` (a file is open on
  the drive). Network shares are "ejected" the same way.
* Ejecting a merged drive or a share (or unplugging it, or mounting a
  share) changes the merged storages, which reloads the game lists (the
  game drives' watch); an ejected USB drive's merge is forgotten, as
  Batocera's eject does (see the [game drives notes](mister-game-drives.md)).
* Main's storage switch, as `setStorage` and the System Settings page do
  it[^main-file-io][^main-menu]:
  * `main_storage`: `configured` (`device.bin`, `getStorage(1)`),
    `active` and `root` (`getRootDir()`, see `main_root_dir`), `usb`
    (`isUSBMounted`: the first of `/media/usb0..3` that is a mount point
    and not ext2/3/4); `device.bin` is read and the drives checked once,
    `root` derived from them as `main_root_dir` does (wave 6: one read
    and up to eight `stat`s fewer per STORAGE opening);
  * `label()`: `Storage: USB`, `No USB found, using SD card`, `Storage:
    SD card`;
  * `switch_target()`: Main toggles the setting
    (`if (getStorage(1) || isUSBMounted()) setStorage(!getStorage(1))`),
    greyed out on the SD card without a USB drive;
  * `switch_main_storage`: checks the FIFO exists (so `device.bin` is not
    changed behind a Main that is not running), writes
    `/media/fat/config/device.bin` (4-byte little-endian `int`,
    atomically, as `FileSave` writes a temporary file and renames it),
    then sends `load_core menu.rbf`. Main restarts, `FindStorage` waits up
    to 30 s for the USB drive or falls back to the SD card (and writes 0).
    MiSTerStation takes the screen back as after a core; its own
    `MiSTer.ini` and `config/` paths follow `main_root_dir`.

# Clock, NTP, RTC (`time.rs`)

* `clock_status`: `plausible` (year 2000 or later, the test `update.sh`
  and Downloader use), `sync` (`adjtimex` with no change: synchronized
  unless `TIME_ERROR` or `STA_UNSYNC`)[^adjtimex], the RTC (`/dev/rtc0`
  present, its time through `RTC_RD_TIME`), `ntpd_running` (a
  `/proc/<pid>/comm` equal to `ntpd`). `can_save_to_rtc()`: an RTC and a
  synchronized, plausible clock.
* `sync_now(NTP_SERVER, timeout)`: "Sync clock now". `rtc.sh` runs
  `ntpdate -s -b -u 0.pool.ntp.org`[^scripts]; here one SNTPv4 exchange
  (RFC 4330[^sntp]): request with the transmit timestamp set to the local
  time, reply checked (server mode, version 3 or 4, stratum 1 to 15,
  leap indicator not 3, originate timestamp equal to ours, non-zero
  transmit time; stray datagrams are skipped), offset
  `((T2 - T1) + (T3 - T4)) / 2`, then `clock_settime` (root). IPv4 only
  (the kernel has no IPv6). NTP era 1 (after 2036) is handled by the
  RFC's high-bit rule. ntpd keeps running.
* `save_to_rtc`: `RTC_SET_TIME` with the current UTC time
  (`hwclock -wu`)[^rtc], refused while the clock is not plausible. No
  root remount: the script's is unnecessary (`/dev/rtc0` is a device on
  devtmpfs).
* `wait_for_plausible_clock(ctx, timeout)`: for the updater, before
  HTTPS. A `timerfd` armed far in the future with
  `TFD_TIMER_ABSTIME | TFD_TIMER_CANCEL_ON_SET` becomes readable when the
  clock is set (ntpd `-g` steps it at its first sync)[^timerfd]; the worker
  sleeps on it and on its stop `eventfd`, with the timeout. Returns
  `Plausible`, `TimedOut` or `Stopped`. `ntp.conf` is never rewritten
  (the decision to keep NTP settings across Linux updates is wave 5's).
* `RtcTime::from_unix`/`to_unix`: `gmtime`/`timegm` without the C
  library (no `time_t` width issue on 32-bit musl), checked against
  chrono's proleptic Gregorian UTC (what `gmtime_r` computes). The
  structure itself is `core::sys::rtc::RtcTime`, read and written with
  the typed `RTC_RD_TIME` / `RTC_SET_TIME` wrappers; `adjtimex` is
  `core::sys::time::adjtimex_read`; the clock-set `timerfd` and
  `clock_settime` go through `rustix` (64-bit `time_t` on every target).

# Deviations and limitations

* Validation is stricter than Main (see [Validation](#validation)).
* `unset` comments lines out instead of deleting them, so the user's
  value stays visible and is restored by the next `set`.
* `+name` lines are kept as plain lines and never targeted by `set`: Main
  starts a section from them only when outside a matching section, which
  depends on the running core. `effective_section` does follow them.
* `IniFile::open` does not download a missing `MiSTer.ini` as
  `change_ini_property.sh.inc` does; it starts from the example or an
  empty document.
* `timezone::zones` lists every file below a region, without reading it
  (a non-zone file there would be listed; `apply` refuses it).
* `storage::space` is the one `statvfs` helper (`info.rs` uses it), and
  `storage::read_device_bin` the one `device.bin` reader
  (`main_root_dir` uses it).

# Tests

41 unit tests (`cargo test`, and `scripts/test-arm.sh` under `qemu-arm`):

* `tests/fixtures/mister-system/MiSTer_commented.ini`: the active settings
  of Main's shipped `MiSTer.ini` (afb917f) with comments written for the
  fixture (Main_MiSTer is GPL-3.0), aligned like the shipped file, with
  placeholders, a `[video=...]` and a core section: edits change only
  the targeted lines and Main's parser reads the values back without
  errors;
* `tests/fixtures/mister-system/u-boot.txt_example`: the file of MiSTer
  Linux release 260912;
* `tests/fixtures/mister-system/mounts`: a `/proc/self/mounts` of MiSTer
  Linux reconstructed from its `fstab`, `usbmount` options and kernel
  mount code (SD, USB drives mounted twice, NTFS and ext4, two CIFS
  shares);
* editor: byte-exact round trips (LF, CRLF, no final newline), every
  `set`/`set_list`/`unset` placement rule, comment columns, placeholder
  uncommenting, section creation, `effective_section` with video
  sections, the second pass and `+name` lines, saving with backup and
  conflict detection, alternative INIs, a missing file's example
  (`exists`, `template`), unknown options listed apart from value
  errors;
* output: every setting type read from a parsed INI and written back,
  `video_mode` classification against `parse_custom_video_mode`'s rules,
  `video_gain_offset`, the file pickers;
* u-boot: `himport_r` rules, editing that keeps every line, MAC
  validation, random addresses, status;
* time zone: listings, names, apply, identification by content, the
  `/etc/localtime` link;
* storage: drive kinds and list, eject refusals, Main's storage states
  and labels, the switch through a real FIFO with a reader thread (the
  line is `load_core menu.rbf`, `device.bin` is written first), polling
  the host's real `/proc/self/mounts`, the monitor's worker;
* time: `RtcTime` against chrono's UTC calendar over 1970 to 2100, the
  RTC ioctl numbers (in `core::sys::rtc`), `adjtimex` on the host, SNTP packets and an exchange with
  a local UDP server (stray packet, timeout), the clock-set `timerfd`.

## To check on a DE10-Nano

* `POLLPRI` on `/proc/self/mounts` when `usbmount` mounts and unmounts a
  drive, and the real table's lines (root device name, `/media/fat`
  source).
* `eject` of a `sync`-mounted USB drive, and `EBUSY` while a core has a
  file open on it.
* The storage switch round trip (`device.bin`, Main's 30 s wait, the
  screen taken back), including on a USB root.
* `clock_settime` and `RTC_SET_TIME` on the board with the RTC add-on
  (DS1307/PCF8563/M41T80 drivers), and `RTC_RD_TIME` at boot.
* That ntpd tolerates the step of `sync_now`, and that the `timerfd`
  wakes when ntpd `-g` steps a 1970 clock.
* That Main's core RTC (`localtime()`) follows a time zone change without
  a restart, and that MiSTerStation's dates follow after
  `reload_local_time` on musl.
* That u-boot accepts `u-boot.txt` with `ethaddr` appended after `v=`,
  and with CRLF line endings.
* `MiSTer.ini` edits on exFAT: atomic rename, `MiSTer.ini.bak`, Main
  reading the result after `load_core menu.rbf`.

[^study]: Native MiSTer Linux system integration
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^foundations]: Porting notes: MiSTer system integration foundations
[^main-cfg]: Main_MiSTer cfg.cpp
[^main-video]: Main_MiSTer video.cpp
[^main-audio]: Main_MiSTer audio.cpp
[^main-file-io]: Main_MiSTer file_io.cpp
[^main-menu]: Main_MiSTer menu.cpp
[^main-ini]: Main_MiSTer MiSTer.ini
[^scripts]: Scripts_MiSTer
[^release]: MiSTer Linux release 260912
[^proc-mounts]: proc_pid_mounts(5)
[^timerfd]: timerfd_create(2)
[^adjtimex]: adjtimex(2)
[^rtc]: rtc(4)
[^sntp]: RFC 4330
[^musl-tz]: musl __tz.c
