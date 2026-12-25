---
type: Porting Notes
title: "Porting notes: MiSTer system integration foundations (src/app/mister/system)"
description: API, cost and Main_MiSTer behaviors reproduced by the foundations of the native MiSTer Linux system menus (worker, read-write root, atomic writer, system information, MiSTer.ini parser, network status), wave 1 of the system integration.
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

`src/app/mister/system/` is not an ES file. It holds the foundations of
the Batocera-style system menus on MiSTer: everything here is
read-only, nothing is written outside `/tmp`. The menus
([notes](mister-system-menus.md)) call these APIs.

| File | Content |
|---|---|
| `mod.rs` | gating ([`enabled`](#gating-and-build)), injectable paths (`Roots`), Main's root directory (`main_root_dir`) |
| `worker.rs` | the per-menu worker thread (`Worker`, `WorkerContext`, `Source`, `Ready`) |
| `root_rw.rs` | temporary read-write remount of `/` (`RootRwManager`, `RootRw`, `acquire_root`); implemented and tested, not used yet |
| `atomic.rs` | the strict atomic file writer (`write_atomic`) |
| `info.rs` | system information (`collect` and one function per item) |
| `ini.rs` | `MiSTer.ini` parser, option table, alternative INI files |
| `net.rs` | network status (`snapshot`), rtnetlink events (`NetlinkSocket`) |

The study put the worker, `RootRw` and the atomic writer in `mod.rs`; they
are submodules of their own instead, so each stays small and testable.

# Gating and build

* Cargo feature `mister-system` (no dependency). The module is compiled
  with the feature and in test builds (`cfg(any(feature = "mister-system",
  test))`), so `cargo test` and `scripts/test-arm.sh` run its tests while
  desktop builds do not contain it.
* The DE10-Nano build enables it:
  `cargo zigbuild --release --target armv7-unknown-linux-musleabihf --no-default-features --features mister-linux-update,music,ffmpeg`
  (`mister-linux-update` enables `mister-system`).
  Cargo has no per-target default features, so the flag must be given.
* `system::enabled()`: MiSTer mode (`MiSTer_fb` present), with no setting
  to turn the menus off (Batocera's behavior). The `MiSTerSystemMenus`
  setting of earlier versions (default off, which hid SYSTEM SETTINGS on
  every fresh install) is gone: `settings::REMOVED_KEYS` still loads it
  from an old `es_settings.cfg`, ignores it and leaves it out of the next
  save. The main menu calls `enabled()` when it is built.

# Cost

| State | Threads | fds | Timers | Reads | Writes |
|---|---|---|---|---|---|
| Feature off | not compiled | | | | |
| Setting off, or no system menu open | 0 | 0 | 0 | 0 (one `settings::get_bool` when the main menu is built) | 0 |
| Information page open | 1 worker (64 KiB stack) while collecting | 0 after | 0 | about 15 procfs/sysfs reads (RAM), one `statvfs` per drive; the first time, Main's executable (about 1.3 MB, 64 KiB blocks, 30 to 60 ms on SD, estimate), then cached by size and mtime | 0 |
| Network menu open | the Wi-Fi worker (see the [network notes](mister-system-network.md)) | its netlink socket (8 KiB buffer) | 0 | one snapshot (one `getifaddrs`, about 6 sysfs reads per interface, `/proc/net/route`, `resolv.conf`; well under 1 ms, estimate) per burst of kernel events | 0 |
| INI page open | 0 (parsed on the GUI thread or the worker) | 0 | 0 | the INI (about 20 KB) once; 113 values (a few KB) held while open | 0 |

Measured binary size of the module is part of the integrator's ARM build;
it adds no crate.

# APIs for the menus

## System calls

The system integration has no unsafe code: `eventfd`, `timerfd`,
`pidfd_open`, `statvfs`/`statfs`, `mount`/`umount2`, `sync`, `kill`,
`sethostname`, `geteuid`, `clock_settime` and the netlink, Bluetooth
and D-Bus sockets go through `rustix`; `poll`, the ioctls (HCI, loop
devices, `BLKFLSBUF`, RTC, evdev), the `/dev/mem` page, `getifaddrs`,
`adjtimex` and the daemons' `pre_exec` through the safe wrappers of
`core::sys` (see the "Unsafe policy" section of `/ARCHITECTURE.md`).
The calls, their flags and their order are unchanged; the update lock
is `File::try_lock` (`flock(LOCK_EX | LOCK_NB)`).

## Worker (`worker.rs`)

* `Worker::spawn(name, waker, body)`: thread `misterstation-<name>`,
  64 KiB stack. `body(&WorkerContext<T>)` sleeps in
  `ctx.wait(&[Source::readable(fd), Source::priority(fd)...])` (at most 7
  sources plus the stop `eventfd`) and returns on `Ready::Stop`.
  `ctx.wait_timeout` exists for bounded operations only.
* `ctx.post(value)`: one-value slot, the latest value wins, then calls the
  optional `Waker` (menus pass one that pushes an event from another
  thread, so a result shows while the main loop sleeps in power-saver
  standby).
* `worker.take()` in the GUI's `update()`; dropping the worker (or
  `worker.stop()`) signals the `eventfd` and joins the thread. Bodies must
  only block in `wait` or in calls bounded in time.

## Read-write root (`root_rw.rs`)

* `acquire_root()` returns a guard; `guard.release()` reports a failed
  read-only remount (most likely `EBUSY`: the root stays read-write),
  dropping it logs it.
* Reference-counted: the first guard remounts read-write, the last one
  syncs and remounts read-only, only if the root was read-only before
  (`/etc/profile` remounts it read-write for every login shell).
* `MS_REMOUNT` clears the per-mount flags it is not given, so the other
  `statvfs` flags (`noatime`, `nodiratime`, `nosuid`...) are carried over
  (`remount_flags`).

## Atomic writer (`atomic.rs`)

`write_atomic(path, data, mode)`: temporary file next to the target,
`fsync`, `rename`, directory `fsync`; symlinks are followed (the link is
kept). It is `file_system_util::write_file_atomic`'s procedure without its
fallback to writing in place, which suits ES's own files but not system
files: any failure leaves the target untouched. Permissions are an
explicit mode, else the existing file's, set only when they differ (exFAT
has no per-file modes).

## System information (`info.rs`)

`collect(&Roots::system())` returns `SystemInfo`: Main and Linux versions,
kernel, MiSTerStation version, CPU, load, temperature (always `None`: no
sensor driver in MiSTer's kernel), memory, Main's root, drives, uptime,
framebuffer mode, Bluetooth adapters and the network snapshot. Each item
also has its own function (`main_version`, `linux_version`, `storages`...).
`available_space_text` is Main's "Available space" format (`mb` below
10 GiB, `gb` above)[^main-menu].

* Main version: the text after the first `$VER:` of `/media/fat/MiSTer`
  up to the NUL (Main prints `version + 5`), scanned in 64 KiB blocks.
* Linux version: the first 6 bytes of `/MiSTer.version` (`fread(str, 6,
  1, f)`; nothing when the file is shorter). Release 260912 ships it
  without a newline[^release].
* Drives: the SD card always (Main's `statvfs(getRootDir())`), then
  `/media/usbN`, `/media/network` and `/media/fat/cifs*` mounts from
  `/proc/self/mounts`.

## MiSTer.ini (`ini.rs`)

* `parse(Some(bytes), &ParseContext::menu(vmode))` or `parse_file` returns
  `Parsed { config, errors, has_video_sections, using_video_section }`;
  `parsed.error_message()` is Main's `cfg_check_errors` text.
* `Config::get/uint/int/float/str(name)`, case-insensitive; `INI_VARS`
  (113 options, Main's order, types and ranges) and `find_var`.
* `ParseContext`: the core names, arcade flags and the output mode names
  (`video_mode_names(w, h, vtime)` is `video_get_core_mode_name`). Main's
  output mode is not visible to MiSTerStation; `None` means no
  `[video=...]` section matches.
* `AltInis::scan(root)`: `count()`, `name(alt)`, `path(root, alt)`, as
  `cfg_get_name`; `read_altcfg("/dev/mem")` reads the selected INI from
  Main's reserved memory (`0x1FFFFF04`, magic `34 99 BA`), mapped
  read-only; `write_altcfg` selects one, as Main's OSD does (PROFILE IN
  USE, [notes](degauss-system-features.md#ini-profiles)).
* `sections(bytes)`: the section names, for a per-core menu.

## Network (`net.rs`)

* `snapshot(&roots)`: `NetStatus { hostname, interfaces, gateway, dns }`.
  Each `Interface` has its kind (loopback, Ethernet, wireless from
  `/sys/class/net/<if>/wireless`), MAC, `operstate`, carrier, speed and
  IPv4 addresses. `main_ip()` is Main's `getNet`: the last IPv4 of `eth0`,
  overridden by a `wlan*` one, skipping `169.254.x.x`[^main-menu].
* `NetlinkSocket::open()` subscribes to rtnetlink
  (`RTMGRP_LINK | RTMGRP_IPV4_IFADDR | RTMGRP_IPV4_ROUTE`)[^rtnetlink].
  The route group is added to the study's two so a new default gateway is
  seen even when dhcpcd adds it after the address. `ENOBUFS` (lost
  events) is reported as an event, so it also triggers a snapshot.
* NETWORK SETTINGS takes its snapshots from the Wi-Fi worker
  (`WifiMonitor::take_net`): a first one when it starts, after its netlink
  socket is subscribed, then a new one after each burst of events. A
  separate status worker (`NetMonitor`) made the screen run two threads
  and two netlink sockets for the same events; it was removed
  (2026-11-13).
* `parse_messages` is a bounds-checked parser of the kernel's datagrams;
  malformed input ends the parse.

## Main's root directory and the volume mapping

`main_root_dir(&roots)` is Main's `getRootDir()`: `/media/usbN` when
`config/device.bin` (an `int`, read as `FileLoad` does) is not 0 and
`isPathMounted` accepts one of `/media/usb0..3` (a directory on another
device than `/media`, not ext2/3/4), else `/media/fat`[^main-file-io].
`MiSTer.ini`, `config/` and the cores are read from there.

The volume mapping of this wave (ES's "SYSTEM VOLUME" onto Main's
`volume` FIFO command, `Volume.dat` read once) already exists in
`src/app/volume_control.rs` (`MisterVolume`)[^main-audio]. It reads
`/media/fat/config/Volume.dat`; with USB storage Main keeps it in
`<root>/config/Volume.dat`, so it should use `main_root_dir` (see
follow-ups).

# Main_MiSTer behaviors reproduced

From `cfg.cpp`[^main-cfg] and `cfg.h`[^main-cfg-h]:

* Lines keep 1023 characters; `;` ends a line anywhere; leading spaces
  are skipped until the first non-space character (a dropped character
  counts, so `"  key=1` becomes `  key=1`, an unknown option with an empty
  name); trailing spaces are trimmed.
* Characters outside alphanumerics, space, tab and ``[]()-+/=#$@_,.!*:~``
  are dropped (quotes, CR, UTF-8). A NUL byte ends the file.
* Variables are parsed only inside a matching section; any `[...]` line
  that does not match ends the current one. `[MiSTer]`, `[arcade]`,
  `[arcade_vertical]`, the core name and the original core name match,
  case-insensitively; with `*`, only the characters before the last `*`
  are compared.
* A `+name` line outside a matching section starts one when `name` itself
  matches; it does not include a `[name]` section (the study's wording
  "includes another section" is loose). Inside a matching section it is a
  variable line without `=` and is ignored.
* `[video=<mode>]`: the name is compared with `video` over the length
  before `=` only, so `[vid=...]` and `[=...]` are video sections. The
  first pass uses the mode with its refresh rate; when video sections
  exist and none matched, a second pass uses `WxH`. The second pass
  reports the errors again (the error count is not reset).
* A line without `=` or a space is ignored without error; `name = = v`
  gives `v`.
* `STRING` values keep `sizeof - 2` characters (`snprintf(var, sizeof - 1,
  ...)`), except `video_gain_offset` (`sizeof - 1`).
* `STRINGARR` items fill the first empty slot, so empty values take none;
  `UINT32ARR`/`HEX32ARR` append; both restart when a matching section
  starts.
* Numbers: `strtoul`/`strtol` base 0 with 32-bit `long` (ARM): `0x` hex,
  leading-`0` octal, `08` reads `0` then fails as "not a number", `-1` as
  unsigned is `0xFFFFFFFF` and is clamped to the maximum. An empty value
  is 0 without error unless 0 is out of range. Values are clamped to the
  range; the stored value is kept even on error. Errors: `not a number`,
  then `out of range`, then `invalid format` (`HEX*` without `0x`), at
  most 4, 127 characters each.
* `dvi_mode` defaults to 2 (auto), outside its 0-1 range.
* `vga_mode` sets `ypbpr` (0 to 4); `subcarrier` also forces
  `composite_sync=1` and `forced_scandoubler=0`.
* Alternative INIs, since Main 20261203: 1 to 3 are the first three
  `MiSTer_*.ini` of the root by name, 4 to 63 the `.ini` files of its
  `INI` folder. An older Main: the first three `MiSTer_*.ini` entries in
  directory order (directories included), then sorted; names keep 63
  characters.

## Deviations

* Main writes past its 255-entry `UINT32ARR`/`HEX32ARR` arrays when a file
  has more values; the parser keeps 255 and logs a warning.
* Hexadecimal floats (`0x1p4`) are converted through `f64`, which may
  round differently from glibc's `strtof` in the last bit. Decimal floats
  use Rust's correctly rounded parser, like glibc.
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

# Tests

46 unit tests, run on the host and under `qemu-arm`
(`scripts/test-arm.sh`):

* fake `/proc`, `/sys`, `/media` trees built by the tests: a DE10-Nano's
  `cpuinfo`, `meminfo`, `mounts` (SD, USB, CIFS), interfaces (`lo`,
  `eth0`, a wireless `wlan0`), `/proc/net/route`, `resolv.conf`,
  `MiSTer_fb` mode; `MiSTer.version` as release 260912 ships it;
* `tests/fixtures/mister-system/MiSTer.ini`: the active settings of the
  `MiSTer.ini` Main ships (at `afb917f`), without its comment text
  (Main_MiSTer is GPL-3.0); parsed without errors. With
  `MISTER_MAIN_DIR=<Main_MiSTer checkout>`, its own `MiSTer.ini` is parsed
  too;
* `strtoul`/`strtol`/`strtof` edge cases, every parser quirk above;
* rtnetlink messages built byte by byte, malformed and truncated input;
* a real netlink socket and `getifaddrs`, the worker's stop and wake
  paths, `RootRw` against a fake mount, `read_altcfg` on a sparse 512 MiB
  file.

To check on a DE10-Nano: netlink events at DHCP lease time and Wi-Fi
association, `read_altcfg` on `/dev/mem`, the remount flags on the real
loop root (wave 5), the 64 KiB worker stack in release builds.

[^main-cfg]: Main_MiSTer cfg.cpp
[^main-cfg-h]: Main_MiSTer cfg.h
[^main-menu]: Main_MiSTer menu.cpp
[^main-file-io]: Main_MiSTer file_io.cpp
[^main-audio]: Main_MiSTer audio.cpp
[^release]: MiSTer Linux release 260912
[^rtnetlink]: rtnetlink(7)
[^linux-kernel]: Linux-Kernel_MiSTer at 3726e2e
[^linux-image]: Linux_Image_creator_MiSTer at f86912b
[^linux-release]: MiSTer Linux release 260912
[^linux-downloader]: Downloader_MiSTer constants.py
