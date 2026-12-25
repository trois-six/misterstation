---
type: Porting Notes
title: "MiSTer system integration: the shared parts (src/app/mister/system)"
description: "What MiSTerStation's system menus on a MiSTer are built on: worker threads, safe file writes, the MiSTer.ini reader, network status, and how MiSTer Linux boots and keeps its settings."
tags: [porting, mister, system, mister-ini, network, batocera]
status: draft
sources:
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.cpp", title: "Main_MiSTer cfg.cpp (ini_vars, ini_getline, ini_get_section, ini_parse_var, cfg_parse, cfg_get_name)" }
  - { id: main-cfg-h, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.h", title: "Main_MiSTer cfg.h (cfg_t field sizes)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/user_io.cpp", title: "Main_MiSTer user_io.cpp (altcfg, core names)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/video.cpp", title: "Main_MiSTer video.cpp (video_get_core_mode_name)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp", title: "Main_MiSTer menu.cpp (getNet, System Settings page)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp", title: "Main_MiSTer file_io.cpp (FindStorage, isPathMounted, getRootDir, FileLoad)" }
  - { id: main-audio, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/audio.cpp", title: "Main_MiSTer audio.cpp (set_volume, Volume.dat)" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (linux.img: /MiSTer.version, /etc/fstab)" }
  - { id: rtnetlink, resource: "https://man7.org/linux/man-pages/man7/rtnetlink.7.html", title: "rtnetlink(7)" }
  - { id: linux-kernel, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/tree/3726e2ebac45f7856892f418be01d821d1d72345", title: "Linux-Kernel_MiSTer at 3726e2e (init/do_mounts.c, MiSTer_defconfig)" }
  - { id: linux-image, resource: "https://github.com/MiSTer-devel/Linux_Image_creator_MiSTer/tree/f86912bf2b1889489f323874248811864fd45f81", title: "Linux_Image_creator_MiSTer at f86912b (create_img.sh, rootfs, u-boot)" }
  - { id: linux-release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (linux.img: /etc/inittab, /etc/fstab, /etc/init.d)" }
  - { id: linux-downloader, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/constants.py", title: "Downloader_MiSTer constants.py (FILE_Linux_user_files)" }
---

# Scope

`src/app/mister/system/` is what the system menus on a MiSTer stand on. It
replaces the scripts and Main_MiSTer's own menu for the network, Bluetooth,
the clock, `MiSTer.ini`, the drives and the updates. It is not a port of an
ES file. This page describes the parts the others share; the rest has its
own notes: [menus](mister-system-menus.md),
[settings](mister-system-settings.md), [network](mister-system-network.md),
[Bluetooth](mister-system-bluetooth.md),
[services](mister-system-services.md), [updates](mister-system-update.md).

| File | Content |
|---|---|
| `mod.rs` | `enabled`, the paths (`Roots`, which tests replace), Main's root directory |
| `worker.rs` | the worker thread of a menu |
| `root_rw.rs` | the temporary read-write remount of `/` |
| `atomic.rs` | the strict atomic file writer |
| `info.rs` | system information |
| `ini.rs` | the `MiSTer.ini` parser, its option table, the alternative INI files |
| `net.rs` | network status and kernel events |

The code is compiled with the `mister-system` feature, which the MiSTer
build turns on through `mister-linux-update`, and in test builds. The menus
appear in MiSTer mode (`system::enabled()`: `MiSTer_fb` is there); there is
no setting to hide them, as in Batocera.

# Cost

Nothing runs while no system menu is open: no thread, descriptor, timer or
read.

| Open | Cost |
|---|---|
| The information page | one worker (64 KiB of stack) while it collects: about 15 small reads in memory, one `statvfs` per drive, and once Main's executable (about 1.3 MB), scanned for its version |
| A network page | the [Wi-Fi worker](mister-system-network.md), and one status snapshot per burst of kernel events |
| An INI page | the INI (about 20 KB) read once, its values kept while the page is open |

# Building blocks

* **System calls** go through `rustix` or the safe wrappers of `core::sys`:
  this directory has no unsafe code
  ([unsafe policy](../ARCHITECTURE.md)).

## Worker (`worker.rs`)

`Worker::spawn` runs a menu's thread, `misterstation-<name>`. It sleeps in
`ctx.wait` on its descriptors and a stop `eventfd`; `ctx.wait_timeout`
exists for bounded operations only. A result goes in a one-value slot, the
latest wins, and wakes the main loop. The menu takes it in `update()`.
Dropping the worker stops and joins it, so its body may block only in
`wait` or in calls bounded in time.

## Read-write root (`root_rw.rs`)

The root file system is read-only. `acquire_root()` gives a guard, counted:
the first remounts `/` read-write, the last syncs and remounts it
read-only, if it was read-only before. The other mount flags (`noatime`,
`nosuid`...) are passed again, since `MS_REMOUNT` clears those it is not
given. When the read-only remount fails (`EBUSY`), the root stays writable
and the guard says so.

## Atomic writer (`atomic.rs`)

`write_atomic` writes a temporary file next to the target, then `fsync`,
`rename` and an `fsync` of the folder. A symlink is followed. ES's own files
use a variant that writes in place when this fails; for system files any
failure leaves the target untouched.

## System information (`info.rs`)

`collect` gives the versions of Main, Linux, the kernel and MiSTerStation,
the CPU, load, memory, drives, uptime, framebuffer mode, Bluetooth adapters
and network. There is no temperature: MiSTer's kernel has no sensor driver
for this board.

* Main's version is the text after the first `$VER:` of its executable, up
  to the NUL.
* The Linux version is the first 6 bytes of `/MiSTer.version`[^release].
* The free space has Main's format: `mb` below 10 GiB, `gb`
  above[^main-menu].

## MiSTer.ini (`ini.rs`)

`parse` reads the file as Main does, for a given core and output mode
(`ParseContext`), and gives the values and Main's own error messages.
`INI_VARS` lists the 113 options with Main's types and ranges. Main's
output mode is not visible from Linux; without it no `[video=...]` section
matches.

`AltInis` finds the alternative INI files. The one in use is read from the
memory Main reserves (`0x1FFFFF04`, through `/dev/mem`), and written there
to select another, as Main's OSD does
([INI profiles](degauss-system-features.md#ini-profiles)).

Writing the file: [settings notes](mister-system-settings.md).

## Network (`net.rs`)

`snapshot` gives the host name, the gateway, the DNS servers and each
interface with its kind, MAC, state, speed and IPv4 addresses. `main_ip()`
is the address Main shows: the last one of `eth0`, or that of a `wlan`
interface, without `169.254.x.x`[^main-menu].

`NetlinkSocket` receives the kernel's events for links, IPv4 addresses and
routes[^rtnetlink], so the pages follow a cable or a DHCP lease without
polling. Lost events (`ENOBUFS`) count as an event. Messages are parsed with
bounds checks.

## Main's root directory

`main_root_dir` is Main's `getRootDir()`: the USB drive Main uses
(`config/device.bin` not 0 and one of `/media/usb0..3` mounted, not ext2/3/4),
else `/media/fat`[^main-file-io]. `MiSTer.ini`, `config/` and the cores are
there, and so is `config/Volume.dat`, Main's volume
(`src/app/volume_control.rs`)[^main-audio].

# Main_MiSTer behaviors reproduced

From `cfg.cpp`[^main-cfg] and `cfg.h`[^main-cfg-h]:

* Lines keep 1023 characters; `;` ends a line anywhere; leading spaces are
  skipped until the first non-space character (a dropped character counts,
  so `"  key=1` becomes `  key=1`, an unknown option with an empty name);
  trailing spaces are trimmed.
* Characters outside alphanumerics, space, tab and
  ``[]()-+/=#$@_,.!*:~`` are dropped (quotes, CR, UTF-8). A NUL byte ends
  the file.
* Variables are parsed only inside a matching section; any `[...]` line
  that does not match ends the current one. `[MiSTer]`, `[arcade]`,
  `[arcade_vertical]`, the core name and the original core
  name[^main-user-io] match, case-insensitively; with `*`, only the
  characters before the last `*` are compared.
* A `+name` line outside a matching section starts one when `name` itself
  matches; it does not include a `[name]` section. Inside a matching section
  it is a variable line without `=` and is ignored.
* `[video=<mode>]`: the name is compared with `video` over the length before
  `=` only, so `[vid=...]` and `[=...]` are video sections. The first pass
  uses the mode with its refresh rate[^main-video]; when video sections
  exist and none matched, a second pass uses `WxH`. The second pass reports
  the errors again (the error count is not reset).
* A line without `=` or a space is ignored without error; `name = = v` gives
  `v`.
* `STRING` values keep `sizeof - 2` characters, except `video_gain_offset`
  (`sizeof - 1`).
* `STRINGARR` items fill the first empty slot, so empty values take none;
  `UINT32ARR`/`HEX32ARR` append; both restart when a matching section
  starts.
* Numbers are read as `strtoul`/`strtol` base 0 with a 32-bit `long`: `0x`
  hex, leading-`0` octal, `08` reads `0` then fails as "not a number", `-1`
  as unsigned is `0xFFFFFFFF` and is clamped. An empty value is 0 without
  error unless 0 is out of range. Values are clamped to the range and kept
  even on error. Errors: `not a number`, then `out of range`, then `invalid
  format` (`HEX*` without `0x`), at most 4, 127 characters each.
* `dvi_mode` defaults to 2 (auto), outside its 0-1 range.
* `vga_mode` sets `ypbpr` (0 to 4); `subcarrier` also forces
  `composite_sync=1` and `forced_scandoubler=0`.
* Alternative INIs, from Main 20261203 on: 1 to 3 are the first three
  `MiSTer_*.ini` of the root by name, 4 to 63 the `.ini` files of its `INI`
  folder. An older Main: the first three `MiSTer_*.ini` entries in directory
  order (directories included), then sorted; names keep 63 characters.

## Deviations

* Main writes past its 255-entry arrays when a file has more values; the
  parser keeps 255 and logs a warning.
* Hexadecimal floats (`0x1p4`) may round differently from glibc's in the
  last bit.
* `DEBUG` redirects Main's `stdout`; here it is only a value.

# The MiSTer Linux system

What the code of this directory relies on, from the kernel, the image and
the updater MiSTer ships[^linux-kernel][^linux-image][^linux-release][^linux-downloader].

**Boot.** u-boot reads `/linux/u-boot.txt` as environment variables (the
MAC address is one), then starts `/linux/zImage_dtb` with
`root=/dev/mmcblk0p1 loop=linux/linux.img ro mem=511M`. The root file system
is therefore a file on the card: MiSTer's kernel mounts the exFAT
partition, loop-mounts `linux.img` (ext4) from it on `/dev/loop8`, and
bind-mounts the card at `/media/fat`. Three things follow:

* `/proc/mounts` names the card's source `/dev/root`, not `/dev/mmcblk0p1`;
* the root is read-only. A change under `/etc` needs a read-write remount
  (`root_rw.rs`). `/etc/profile` does one at every login, and nothing
  reverts it before the next boot, so the root may already be writable;
* `mem=511M` keeps the upper half of the memory out of Linux, for the FPGA.

`/tmp`, `/run` and `/var/lib/samba` are in RAM, and so are the logs and
`/etc/resolv.conf` (a link to `/tmp/resolv.conf`).

**Init.** BusyBox init starts Main_MiSTer first, before the init scripts:
the network, Bluetooth and the clock come up while the menu is already on
screen. It also starts a loop that calls `sync` every 5 seconds, and a
login prompt on `tty1`, the console MiSTerStation draws over. The init
scripts then start udev, D-Bus, the network (`S40network`, `S41dhcpcd`),
Bluetooth, `ntpd`, FTP and SSH, Samba only when
`/media/fat/linux/samba.sh` exists, and last
`/media/fat/linux/user-startup.sh`, which starts MiSTerStation at boot.

**Kernel.** It has CIFS, NFS, exFAT, FUSE and the RTC chips' drivers. It has
no IPv6, no TUN device and no temperature sensor for this board.

**What a Linux update keeps.** An update replaces `linux.img`, so
everything under `/etc` goes back to the image's content, except what is
kept on the card:

| Setting | Where it is kept | After a Linux update |
|---|---|---|
| Wi-Fi networks, time zone, MAC address, Bluetooth pairings, Samba, boot hooks | files of `/media/fat/linux/`, used from there | kept |
| `hostname`, `hosts`, `interfaces`, `resolv.conf`, `dhcpcd.conf`, `fstab` | `/etc`; a copy in `/media/fat/linux/`, if there is one | the copy goes into the new image |
| Root password, SSH and FTP on or off, NTP servers | `/etc` only | lost by MiSTer; MiSTerStation applies its saved ones again ([services notes](mister-system-services.md)) |
| Main's settings | `/media/fat/config/`, `MiSTer.ini` | kept |

This is why a change of the hostname or of the address is written twice,
in `/etc` and in `/media/fat/linux/`.

[^main-cfg]: Main_MiSTer cfg.cpp (ini_vars, ini_getline, ini_get_section, ini_parse_var, cfg_parse, cfg_get_name)
[^main-cfg-h]: Main_MiSTer cfg.h (cfg_t field sizes)
[^main-user-io]: Main_MiSTer user_io.cpp (altcfg, core names)
[^main-video]: Main_MiSTer video.cpp (video_get_core_mode_name)
[^main-menu]: Main_MiSTer menu.cpp (getNet, System Settings page)
[^main-file-io]: Main_MiSTer file_io.cpp (FindStorage, isPathMounted, getRootDir, FileLoad)
[^main-audio]: Main_MiSTer audio.cpp (set_volume, Volume.dat)
[^release]: MiSTer Linux release 260912 (linux.img: /MiSTer.version, /etc/fstab)
[^rtnetlink]: rtnetlink(7)
[^linux-kernel]: Linux-Kernel_MiSTer at 3726e2e (init/do_mounts.c, MiSTer_defconfig)
[^linux-image]: Linux_Image_creator_MiSTer at f86912b (create_img.sh, rootfs, u-boot)
[^linux-release]: MiSTer Linux release 260912 (linux.img: /etc/inittab, /etc/fstab, /etc/init.d)
[^linux-downloader]: Downloader_MiSTer constants.py (FILE_Linux_user_files)
