---
type: Research Report
title: "Native MiSTer Linux system integration"
description: "How MiSTer's Linux side handles network, Wi-Fi, Bluetooth, services, storage, updates, MiSTer.ini, audio, video, power and system information, and how MiSTerStation can manage them natively, without scripts, with Batocera-style system menus."
tags: [research, mister, linux, network, wifi, bluetooth, updates, mister-ini, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-13T12:00:00Z }
sources:
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/afb917fce1f3089e3d242331ddae6456ac0da8e4", title: "Main_MiSTer at afb917f (cfg.cpp, menu.cpp, file_io.cpp, audio.cpp, fpga_io.cpp, user_io.cpp, input.cpp, MiSTer.ini)" }
  - { id: kernel, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/tree/3726e2ebac45f7856892f418be01d821d1d72345", title: "Linux-Kernel_MiSTer MiSTer-v6.18 at 3726e2e (init/do_mounts.c, arch/arm/configs/MiSTer_defconfig)" }
  - { id: image, resource: "https://github.com/MiSTer-devel/Linux_Image_creator_MiSTer/tree/f86912bf2b1889489f323874248811864fd45f81", title: "Linux_Image_creator_MiSTer at f86912b (create_img.sh, rootfs.tar.bz2, addon.tar, uboot.img)" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (linux.img, updateboot, _samba.sh, _wpa_supplicant.conf, u-boot.txt_example)" }
  - { id: distribution, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/tree/ab7a78093e95ac61696559a3403204a92a16fa30", title: "Distribution_MiSTer at ab7a780 (db.json.zip, Scripts/wifi.sh, Scripts/update.sh)" }
  - { id: scripts, resource: "https://github.com/MiSTer-devel/Scripts_MiSTer/tree/5005d03c43758b1a2cce61ae1a8c1d38b1fe34fa", title: "Scripts_MiSTer at 5005d03 (ssh/ftp/samba on/off, cifs_mount, mac_address_change, security_fixes, rtc, timezone, bluetooth_pair)" }
  - { id: downloader, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/tree/5d0771359ae396aaea64453e6791ac87781d78f4", title: "Downloader_MiSTer at 5d07713 (linux_updater.py, constants.py, local_store_wrapper.py, docs/custom-databases.md, docs/check.md)" }
  - { id: update-all, resource: "https://github.com/theypsilon/Update_All_MiSTer/tree/10f9b9a398826234f1f851150a50d6b33f43845b", title: "Update_All_MiSTer at 10f9b9a (mister_ini_repository.py)" }
  - { id: mr-fusion, resource: "https://github.com/MiSTer-devel/mr-fusion/blob/6dadcf17a8b2d785f5bd66a248c3d3bef396710b/builder/scripts/S99install-MiSTer.sh", title: "mr-fusion first-boot installer" }
  - { id: sd-installer, resource: "https://github.com/MiSTer-devel/SD-Installer-Win64_MiSTer/tree/cd80db9c0ab64ba38be95071a090a80c367d63cf", title: "SD-Installer-Win64_MiSTer at cd80db9 (7za.gz, release archives)" }
  - { id: mister-docs, resource: "https://github.com/MiSTer-devel/MkDocs_MiSTer/tree/56d747bcedf0f8c83422beedad908a86a3da37d8/docs", title: "MiSTer documentation (advanced/network.md, basics/bluetooth.md, advanced/rtc.md)" }
  - { id: dhcpcd, resource: "https://github.com/NetworkConfiguration/dhcpcd/blob/v9.4.0/src/dhcpcd.c", title: "dhcpcd 9.4.0 signal handling" }
  - { id: bluez, resource: "https://github.com/bluez/bluez/blob/5.61/src/device.c", title: "BlueZ 5.61 device.c (pairing IO capability without agent)" }
  - { id: hostap, resource: "https://w1.fi/cgit/hostap/tree/?h=hostap_2_9", title: "hostap 2.9 (wpa_supplicant config_file.c, wpa_ctrl.c)" }
  - { id: busybox, resource: "https://github.com/mirror/busybox/blob/1_33_1/init/init.c", title: "BusyBox 1.33.1 init (halt/reboot/poweroff signals)" }
  - { id: batocera, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52", title: "batocera-emulationstation at 703116c (GuiMenu.cpp, ApiSystem.cpp, GuiControllersSettings.cpp, GuiSystemInformation.cpp)" }
  - { id: es, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/platform.cpp", title: "EmulationStation platform.cpp (runShutdownCommand, runRestartCommand)" }
---

# Native MiSTer Linux system integration

This report answers one question: what MiSTerStation must read, write and
call to manage MiSTer's Linux side itself. The areas are network, Wi-Fi,
Bluetooth, services, storage, updates, `MiSTer.ini`, audio, video, power
and system information. The model is the set of system menus of
Batocera's EmulationStation[^batocera]. The difference is in how the work
gets done. Batocera's `ApiSystem` shells out to `batocera-*` scripts.
MiSTer's own menu runs `.sh` files from **Scripts**[^main]. MiSTerStation
does the work in-process instead: config files, kernel interfaces, control
sockets, D-Bus and HTTP. The whole integration sits behind one setting.

Current MiSTer integration (framebuffer, MGL, `/dev/MiSTer_cmd`):
[MiSTer integration guide](../MISTER.md).

## Summary

* **The system.** MiSTer Linux is Buildroot 2021.02.4 with BusyBox 1.33.1
  init, glibc 2.31 and kernel 6.18.38-MiSTer. The root filesystem is an
  ext4 file, `linux/linux.img`, on the exFAT card. It is loop-mounted
  **read-only**, and the card itself is bind-mounted at `/media/fat`[^kernel][^image].
  Running daemons: syslogd, klogd, udev, dbus, dhcpcd 9.4.0, ntpd 4.2.8p15,
  proftpd 1.3.6e, OpenSSH 8.6p1 sshd, and bluetoothd from BlueZ 5.61.
  wpa_supplicant 2.9 runs when a Wi-Fi dongle is present. smbd/nmbd from
  Samba 4.14.6 run only when `/media/fat/linux/samba.sh` exists[^image][^release].
* **Persistence.**
  * Anything under `/media/fat/linux/` survives updates: the Wi-Fi config,
    timezone, `u-boot.txt` (the MAC address), `samba.sh`, `user-startup.sh`
    and the Bluetooth pairing image.
  * The `/etc` files on the image are **replaced** by every Linux update.
    Downloader copies back only six files: `hostname`, `hosts`,
    `interfaces`, `resolv.conf`, `dhcpcd.conf` and `fstab`. It takes them
    from `/media/fat/linux/`[^downloader].
  * Lost on every Linux update: the root password (`/etc/shadow`), the
    SSH/FTP on/off state (init script renames), `ntp.conf`, `sshd_config`
    and `smb.conf`.
* **Everything can be done natively.** One action is borderline: starting
  a daemon. That means exec'ing the daemon binary itself (`wpa_supplicant`,
  `sshd`, `proftpd`, `smbd`/`nmbd`, `smbpasswd`) with the arguments MiSTer's
  init uses. It never runs a shell script. See the open questions.
* **Recommended mechanisms.** All are pure Rust or `libc` with no new C
  dependency:

  | Area | Mechanism |
  |---|---|
  | Wi-Fi | wpa_supplicant control socket |
  | Bluetooth | a minimal in-tree D-Bus client (BlueZ needs the agent and the input profile, so the mgmt socket is not enough) |
  | DHCP | `dhcpcd.conf` plus `SIGHUP` |
  | Link and address changes | rtnetlink |
  | Mounts | `mount(2)`/`umount2(2)`, `poll` on `/proc/self/mounts` |
  | Volume | `/dev/MiSTer_cmd` |
  | Power | signals to BusyBox init |
  | Updates | existing `ureq`/rustls, the in-tree RapidJSON port, `md-5` |
* **Zero cost when off.** When the setting is off, or no system menu is
  open, there is no thread, socket, timer or file read. Each menu opens its
  resources when it is pushed and closes them when it is popped. A
  per-menu worker thread blocks in `poll(2)` on event sources and never
  polls on a timer.
* **Highest risks.**
  * The Linux image update writes u-boot to a raw partition. A failure
    there bricks the card until it is reflashed.
  * After Main's binary is replaced, a `load_core` makes Main cold-reset
    the board. Main can no longer `exec` itself, so it hardware-resets with
    no clean Linux shutdown.
  * Every `/etc` change needs a read-write remount of the loop root.
  * Downloader's local store must stay consistent with any native updater.

## Method and evidence

* Main_MiSTer, Scripts_MiSTer, Distribution_MiSTer, Downloader_MiSTer,
  Update_All_MiSTer, mr-fusion, the MiSTer docs and the image creator were
  cloned at the commits listed in `sources`. Kernel files were fetched at
  the pinned commit.
* The rootfs tarball and `addon.tar` from the image creator were unpacked
  as data. The real `linux.img` of release 260912 was read with `debugfs`
  without mounting it. Its MD5 `7cec2206…` matches the `linux` entry of
  Distribution's `db.json`. Nothing downloaded was executed.
* Daemon versions come from the binaries' strings. Binary sizes were
  measured by building a scratch crate for `armv7-unknown-linux-musleabihf`
  with this project's release profile (see
  [Dependencies](#dependencies-and-measured-binary-size)).
* Nothing was run on a DE10-Nano. Every "test on device" item is still
  open, and every CPU, RAM or latency figure not marked *measured* is an
  estimate.

Line links below use `https://github.com/MiSTer-devel/<repo>/blob/<commit>/<path>#L<n>`
with the commits above.

# The MiSTer Linux system

## Boot and filesystems

* u-boot (`linux/uboot.img`, written to the card's raw u-boot partition)
  imports `/linux/u-boot.txt` as environment variables. It then boots
  `/linux/zImage_dtb` with `root=/dev/mmcblk0p1 loop=linux/linux.img ro rootwait`,
  `mem=511M` and `loop.max_part=8`. The default
  `ethaddr=02:03:04:05:06:07` is overridden by `u-boot.txt`[^image].
* The kernel's MiSTer patch to `prepare_namespace` mounts the exFAT
  partition at `/root2` and loop-mounts `linux.img` from it on
  `/dev/loop8` as root. It then bind-mounts `/root2` to `/media/fat`
  ([do_mounts.c#L449](https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/3726e2ebac45f7856892f418be01d821d1d72345/init/do_mounts.c#L449)).
  The root filesystem is therefore a file on the SD card's exFAT, mounted
  read-only.
* `/etc/fstab` lists the root (`ext4 rw,noauto,noatime,nodiratime`), with
  tmpfs on `/tmp`, `/run`, `/dev/shm`, `/var/lib/samba` and `/var/db/dhcpcd`.
  `/var/run`, `/var/log`, `/var/lock` and `/var/cache` are symlinks into
  tmpfs, and so is `/etc/resolv.conf` (`→ /tmp/resolv.conf`)[^release].
  DHCP leases and the Samba passdb are lost at every boot.
* `/etc/profile` runs `mount -o remount,rw /` for every login shell[^image].
  Once someone has logged in over SSH or the console, the root stays
  read-write until reboot. Native code must check the current state
  (`statvfs` `ST_RDONLY`) and restore only what it changed.
* `/etc/inittab` (BusyBox init) does the following[^release]:
  * runs `/media/fat/MiSTer &` (Main) as a sysinit action **before**
    `rcS`;
  * runs `/etc/resync &`, a `while true; do sync; sleep 5; done` loop, so
    the whole system already syncs every 5 seconds;
  * runs `/etc/init.d/rcS` (the `S??*` scripts in order);
  * respawns `agetty` on the serial console and on `tty1`;
  * on shutdown, runs `rcK`, `swapoff -a`, `umount -a -r`.
* The kernel has no IPv6, no TUN and no thermal or hwmon sensor driver for
  the HPS. It has `CONFIG_CIFS`, `CONFIG_NFS_FS`, `CONFIG_EXFAT_FS`,
  `CONFIG_FUSE_FS`, `CONFIG_BT` with `BT_HIDP`, and `CFG80211`/`MAC80211`
  as modules. It also has `RTC_DRV_DS1307`, `RTC_DRV_PCF8563`,
  `RTC_DRV_M41T80` with `RTC_HCTOSYS` but not `RTC_SYSTOHC`,
  `HID_BATTERY_STRENGTH`, and `IKCONFIG_PROC`[^kernel].

## Init scripts and daemons

Image 260912, `/etc/init.d`, from `debugfs`[^release]:

| Script | What it does | On by default |
|---|---|---|
| `S01syslogd`, `S02klogd` | BusyBox logging to RAM | yes |
| `S10udev` | eudev; `70-persistent-net.rules` renames any `wlan*` to `wlan0` and runs `ifup -a` on hotplug | yes |
| `S30dbus` | system bus (`/var/lib/dbus → /tmp/dbus`); policies for `bluetooth.conf` and `wpa_supplicant.conf` | yes |
| `S39usb-coldplug` | `udevadm trigger --subsystem-match=usb` | yes |
| `S40network` | `ifup -a`: `lo`, plus `wlan0`/`wlan1` only if `/media/fat/linux/wpa_supplicant.conf` exists | yes |
| `S41dhcpcd` | `dhcpcd -f /etc/dhcpcd.conf` in master mode (all interfaces), pid `/var/run/dhcpcd.pid` | yes |
| `S45bluetooth` → `/bin/bluetoothd` (wrapper) | mounts `/media/fat/linux/bluetooth` (a 2 MiB ext4 image, created on first start) on `/var/lib/bluetooth` with `sync,dirsync`; starts `/usr/libexec/bluetooth/bluetoothd -n -E -C` | yes |
| `S49ntp` | `ntpd -g` against `0..3.pool.ntp.org` | yes |
| `S50proftpd` | FTP as root, **anonymous login with write access** (`<Anonymous ~ftp>`, `<Limit WRITE> AllowAll`) | yes |
| `S50sshd` | `ssh-keygen -A`, then `sshd` (`PermitRootLogin yes`) | yes |
| `S91smb` | exits unless `/media/fat/linux/samba.sh` exists; otherwise `smbd -D`, `nmbd -D`, then runs `samba.sh` | no |
| `S99user` | runs `/media/fat/linux/user-startup.sh start` | if the file exists |

Defaults that ship with the image:

* The root password is `1` (sha256-crypt `$5$` in `/etc/shadow`), and so
  is the Samba password, set by `_samba.sh`[^release][^mister-docs].
* All installs share the same SSH host keys. They ship in `addon.tar`, and
  `security_fixes.sh` detects them by their fingerprint[^scripts].
* `/usr/sbin/btpair` and `/usr/sbin/btctl` are a bash script and a Python
  D-Bus script. `/usr/sbin/vmode` and `/usr/sbin/uartmode` are bash
  scripts[^image].

## What persists where

| Data | Live location | Persistent source | Survives a Linux update |
|---|---|---|---|
| Wi-Fi networks, country | read by wpa_supplicant | `/media/fat/linux/wpa_supplicant.conf` | yes (exFAT) |
| Timezone | `/etc/localtime → /media/fat/linux/timezone` | same file (a zoneinfo binary) | yes |
| MAC address | u-boot env `ethaddr` | `/media/fat/linux/u-boot.txt` | yes |
| Bluetooth pairings | `/var/lib/bluetooth` | `/media/fat/linux/bluetooth` (ext4 image) | yes |
| Samba on, Samba password | `S91smb` test | `/media/fat/linux/samba.sh` | yes |
| Boot hooks | `S99user` | `/media/fat/linux/user-startup.sh` | yes |
| Hostname | `/etc/hostname` (rootfs) | `/media/fat/linux/hostname`, if present | copied back by Downloader[^downloader] |
| `dhcpcd.conf` (static IP) | `/etc/dhcpcd.conf` | `/media/fat/linux/dhcpcd.conf`, if present | copied back by Downloader |
| `hosts`, `interfaces`, `resolv.conf`, `fstab` | `/etc/...` | `/media/fat/linux/<name>` | copied back by Downloader |
| Root password | `/etc/shadow` | none | **no** |
| SSH/FTP enabled | `S50sshd` vs `_S50sshd` rename | none | **no** (re-enabled) |
| NTP servers | `/etc/ntp.conf` | none | **no** |
| Main settings | `/media/fat/config/*` | same | yes |

Downloader's `FILE_Linux_user_files`
([constants.py#L102](https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/constants.py#L102))
copies the six files from `/media/fat/linux/` into the new image before
flashing it. A native implementation should therefore write the
`/media/fat/linux/` copy of those six files as well as `/etc`. It should
warn that the root password and the SSH/FTP state reset on Linux updates.
It could also re-apply them after an update; see the open questions.

# Cost model

Requirement: the DE10-Nano has two Cortex-A9 cores at 800 MHz and about
500 MB of RAM, shared with Main. Storage is an SD card.

| State | Threads | Sockets/fds | Timers | File reads | SD writes |
|---|---|---|---|---|---|
| Setting off | 0 | 0 | 0 | 0 | 0 |
| Setting on, no system menu open | 0 | 0 | 0 | 0 (one `settings::get_bool` when building the main menu, which ES already does for its other entries) | 0 |
| A system menu open | ≤ 1 worker, 64 KiB stack (`thread::Builder::stack_size`) | only those of that menu | 0 (events only) | on open, mostly procfs/sysfs (RAM) | 0 |
| User applies a change | same | same | 0 | re-read the target file | 1 atomic write per file (tmp + `fsync` + `rename` + dir `fsync`) |

* **Worker model.** Each system GUI that needs I/O creates one worker
  thread when it is pushed. The worker blocks in `poll(2)` on its sources
  and on an `eventfd`. It posts results to a `Mutex`/atomic slot that the
  GUI reads in `update()`. This is the pattern `HttpReq`/`AsyncHandle`
  already use in `src/core/http_req.rs`. When the GUI is popped, it writes
  the `eventfd`; the worker closes its fds and is joined. The cost when
  idle is no CPU and about 64 KiB of stack plus buffers.
* **No polling.** Each source has an event:
  * Wi-Fi: wpa_supplicant `ATTACH` events.
  * Addresses and links: rtnetlink multicast groups.
  * Bluetooth: D-Bus signals filtered by `AddMatch`.
  * Mounts: `POLLPRI` on `/proc/self/mounts`.
  * Core changes: the existing inotify watch on `/tmp`.
  * DHCP leases: dhcpcd has no event channel, so they show up as rtnetlink
    `RTM_NEWADDR`.
* **SD writes.** Writes happen only on explicit user actions. There are no
  status files and no logs on the SD card (logs go to the existing ES log).
  Every write goes to a temporary file and is renamed, as Main's `FileSave`
  does ([file_io.cpp#L769](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp#L769)).

# Areas

Each area covers how MiSTer does it, the native mechanism, the files
touched, the cost, the risks and what must be tested on the device.

## Network status and Ethernet

How MiSTer does it:

* `dhcpcd` runs in master mode on every interface. `/etc/dhcpcd.conf` has
  `hostname`, `clientid`, `persistent`, `option host_name` and
  `slaac private` uncommented (from `create_img.sh`[^image]).
* `eth0` is the on-board stmmac, which is not listed in
  `/etc/network/interfaces`.
* Main's menu detects connectivity with `getifaddrs`. It shows the IPv4 of
  `eth0` and of `wlan*`
  ([menu.cpp#L691](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp#L691)).
* The MiSTer docs explain static IP and hostname as manual edits of
  `/etc/dhcpcd.conf` and `/etc/hostname`[^mister-docs].

Native mechanism:

* **Status**:
  * `getifaddrs` (in `libc`) for IPv4 addresses.
  * `/sys/class/net/<if>/{operstate,carrier,address,speed}` for the link.
  * `/proc/net/route` for the default gateway.
  * `/etc/resolv.conf` (tmpfs) for DNS.
  * Updates come from an `AF_NETLINK`/`NETLINK_ROUTE` socket bound to
    `RTMGRP_LINK | RTMGRP_IPV4_IFADDR`, opened only while the network menu
    is open. About 150 lines on `libc`, no crate (`rtnetlink` and
    `netlink-packet-route` exist but are not needed).
* **Static IP / DHCP**: edit `/etc/dhcpcd.conf`, adding or removing an
  `interface eth0` block with `static ip_address=`, `static routers=` and
  `static domain_name_servers=`. Write the same content to
  `/media/fat/linux/dhcpcd.conf`. Then send `SIGHUP` to the pid in
  `/var/run/dhcpcd.pid`. In dhcpcd 9.4.0, `SIGHUP` means "reload config and
  rebind"; `SIGALRM` means release, and `SIGUSR1` renew[^dhcpcd].
* **Internet check** (Batocera's "INTERNET STATUS"): one non-blocking TCP
  connect to a fixed host, done only when the user opens the panel.

Files: `/etc/dhcpcd.conf` (needs a rw remount),
`/media/fat/linux/dhcpcd.conf`.

Cost: on open, one `getifaddrs` and a few sysfs reads (under 1 ms,
estimate). One netlink socket with an 8 KiB buffer. A static-IP change
writes two files of about 1.5 KB.

Risks:

* A wrong static configuration cuts network access. Keep the previous file
  and offer to revert.
* Editing `/etc/dhcpcd.conf` needs a rw remount, and a Linux update
  replaces the file unless the `/media/fat/linux/` copy exists.

Test on device:

* `SIGHUP` re-applies a static address on `eth0` and on `wlan0`.
* Netlink events arrive at lease time.
* `dhcpcd.conf` round-trips through a Linux update.

## Wi-Fi

How MiSTer does it:

* `/etc/network/interfaces` (from `addon.tar`) declares `wlan0` and
  `wlan1` as `manual`. Its `pre-up` runs
  `wpa_supplicant -s -B -P /run/wpa_supplicant.$IFACE.pid -i $IFACE -D nl80211,wext -c /media/fat/linux/wpa_supplicant.conf`,
  only if that file exists. `post-down` runs `killall wpa_supplicant`.
  udev runs `ifup -a` when a dongle is plugged in. dhcpcd picks up the
  interface by itself.
* The release ships `linux/_wpa_supplicant.conf` with
  `ctrl_interface=/run/wpa_supplicant`, `update_config=1`, `country=TW`
  and a placeholder network[^release].
* mr-fusion copies a user-provided `wpa_supplicant.conf` at first
  boot[^mr-fusion].
* `Scripts/wifi.sh` v2.3.0 in Distribution
  ([wifi.sh#L40](https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh#L40))
  edits `/media/fat/linux/wpa_supplicant.conf` directly:
  * It works on a temp file, then `mv` and `sync`
    ([#L271](https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh#L271)).
  * It creates the file with `ctrl_interface=/run/wpa_supplicant` and
    `update_config=1` when it is missing
    ([#L410](https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh#L410)).
  * It sets the regulatory country with `iw reg set` before scanning
    ([#L1088](https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh#L1088)).
  * It applies changes with `wpa_cli reconfigure` plus `reassociate`, or
    starts `wpa_supplicant -B` itself
    ([#L2034](https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh#L2034)).
  * It then waits for a lease with `dhcpcd -n`
    ([#L2019](https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh#L2019)).
  * It deliberately avoids `ifup`/`ifdown`, so the CIFS `if-up.d` hooks do
    not run.
* wpa_supplicant 2.9 is built with the control interface, DPP and the
  D-Bus interface (`fi.w1.wpa_supplicant1`).

Native mechanism: the **wpa_supplicant control socket**. It is a Unix
datagram socket at `<ctrl_interface>/wlan0`.

* The client binds its own socket and `connect`s to the server's.
  `wpa_ctrl.c` binds `/tmp/wpa_ctrl_<pid>-<n>`[^hostap]. An abstract-namespace
  address avoids even the tmpfs file; test on device that replies reach
  it.
* Requests are ASCII and replies are at most 4 KiB:
  * `PING`, `STATUS`, `SIGNAL_POLL`
  * `SCAN`, `SCAN_RESULTS` (tab-separated `bssid freq signal flags ssid`,
    SSID escaped printf-style)
  * `LIST_NETWORKS`, `ADD_NETWORK`
  * `SET_NETWORK <id> ssid <hex>`, `SET_NETWORK <id> psk "<pass>"` (or
    `key_mgmt NONE`, `scan_ssid 1`)
  * `SELECT_NETWORK`/`ENABLE_NETWORK`, `REMOVE_NETWORK`, `DISCONNECT`,
    `RECONNECT`
  * `SET country <CC>`, which makes wpa_supplicant send the nl80211
    regulatory hint itself, so `iw` and nl80211 code are not needed
  * `SAVE_CONFIG`
* `ATTACH` subscribes the socket to events: `CTRL-EVENT-SCAN-RESULTS`,
  `CTRL-EVENT-CONNECTED`, `CTRL-EVENT-DISCONNECTED`,
  `CTRL-EVENT-SSID-TEMP-DISABLED reason=WRONG_KEY`.
* `SAVE_CONFIG` writes `<conf>.tmp` and renames it over the config
  ([config_file.c](https://w1.fi/cgit/hostap/tree/wpa_supplicant/config_file.c?h=hostap_2_9#n1566)).
  The write is atomic, but wpa_supplicant regenerates the file, so
  comments and unknown lines are lost.
* **Enable Wi-Fi the first time** (no config, no running supplicant):
  * Write the config file atomically, in the form `wifi.sh` writes it.
  * Exec `/usr/sbin/wpa_supplicant` with the exact `interfaces` arguments.
    That runs the daemon binary, not a script; see the open questions.
* **Disable Wi-Fi**: `DISCONNECT`, then `TERMINATE` over the control
  socket. To keep it off across reboots, rename the config to
  `_wpa_supplicant.conf`, the same convention the release uses.
* **Hidden networks**: `scan_ssid 1`.
* **WPS**: `WPS_PBC` is cheap to offer (Batocera has no equivalent).

Files: `/media/fat/linux/wpa_supplicant.conf` (exFAT, written by
wpa_supplicant on `SAVE_CONFIG`).

Cost: one datagram socket with 4 KiB request and reply buffers. A scan
costs radio time, not CPU. A results reply of about 2 to 4 KB is parsed
into a `Vec` only while the list is shown. Saving rewrites a file of about
200 B.

Risks:

* If the existing config has no `ctrl_interface=`, there is no socket.
  Add the line and restart wpa_supplicant (this needs a daemon exec).
* `ctrl_interface` may name `/var/run/...`, which is a symlink to `/run`.
* The user may run `wifi.sh` from Main's Scripts while MiSTerStation is
  hidden. Re-read before writing, and only act while the framebuffer is
  shown.
* PSKs are stored in clear text, as `wifi.sh` and wpa_supplicant do;
  `SET_NETWORK psk` with a passphrase stores the passphrase.

Test on device:

* Supported dongles (rtw88, rtw89, mt76, rtl8192cu, ...).
* The abstract-address reply path.
* `SET country` without `iw`.
* `SAVE_CONFIG` on exFAT.
* Hot-plugging a dongle while the menu is open.

## Hostname, MAC address, DNS, time

**Hostname**

* `/etc/hostname` is `MiSTer`, applied by `hostname -F` at sysinit.
  dhcpcd sends it (`hostname`).
* Native:
  * Validate the name: `[A-Za-z0-9-]`, 1 to 63 characters, no leading
    digit or hyphen. The docs recommend 15 or fewer for NetBIOS[^mister-docs].
  * `sethostname(2)` changes it live.
  * Persist it with a rw remount of `/` plus `/etc/hostname`, and write
    `/media/fat/linux/hostname` for Downloader.
  * Send dhcpcd `SIGHUP` so the new name is announced.
* Quirks to keep in mind:
  * `security_fixes.sh` refuses to run unless `uname -n` is
    `MiSTer`[^scripts].
  * Samba's NetBIOS name follows the hostname.

**MAC address**

* `mac_address_change.sh`
  ([#L47](https://github.com/MiSTer-devel/Scripts_MiSTer/blob/5005d03c43758b1a2cce61ae1a8c1d38b1fe34fa/mac_address_change.sh#L47))
  **overwrites** `/media/fat/linux/u-boot.txt` with only
  `ethaddr=<random>`. This drops other u-boot variables such as
  `v=loglevel=4 usbhid.jspoll=1 xpad.cpoll=1` from `u-boot.txt_example`[^release].
  It masks the first octet with `0xFC`, which gives unicast but
  *universally* administered addresses.
* mr-fusion writes `ethaddr=` at install time[^mr-fusion].
* Native:
  * Edit only the `ethaddr=` line of `u-boot.txt`, keeping the other
    lines.
  * Generate the address with the locally-administered bit set and the
    multicast bit clear (first octet `(x & 0xFC) | 0x02`). This fixes the
    script's quirk; see the porting rule on bugs.
  * Validate manual input as the docs require (not multicast, not all
    zeros or all ones).
  * The change takes effect at the next reboot.
* The current MAC is in `/sys/class/net/eth0/address`.

**DNS**

* `/etc/resolv.conf → /tmp/resolv.conf` is written by dhcpcd.
* Static DNS goes through dhcpcd's `static domain_name_servers=`.

**Time, NTP, RTC**

* `ntpd -g` runs at boot. `update.sh`/`downloader.sh` check for a clock
  before 2000 (no RTC). If they find one, they add servers to
  `/etc/ntp.conf` and restart ntpd, because TLS fails at 1970[^distribution][^downloader].
* `rtc.sh` does the following[^scripts]:
  * `ntpdate -s -b -u 0.pool.ntp.org`;
  * then remounts rw for `hwclock -wu`.
* `RTC_SYSTOHC` is off in the kernel, so the RTC add-on board is only
  written by an explicit `hwclock -w`[^kernel].
* Native:
  * Read the sync state with `adjtimex(2)`: `TIME_ERROR`/`STA_UNSYNC`
    means unsynced.
  * "Save to RTC" is `ioctl(RTC_SET_TIME)` on `/dev/rtc0`, offered only
    when synced and when `/dev/rtc0` exists. It needs no remount; the
    script's remount is unnecessary.
  * Before any HTTPS (updates), check that the year is at least 2000. If
    it is not, wait for ntpd (`adjtimex`), with a timeout and a clear
    message. Do not rewrite `ntp.conf`.

**Timezone**

* `/etc/localtime → /media/fat/linux/timezone`, a copy of a
  `/usr/share/zoneinfo/posix/<Region>/<City>` file[^image][^scripts].
  `timezone.sh` can also auto-detect it with `ip-api.com`.
* Native:
  * List `/usr/share/zoneinfo/posix` when the picker opens (the rootfs is
    RAM-cached after the first read).
  * Copy the selected file atomically to `/media/fat/linux/timezone`
    (about 1 to 3 KB).
  * MiSTerStation itself must re-run its local-time setup.
  * Main uses `localtime()` for the core RTC
    ([user_io.cpp#L1145](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/user_io.cpp#L1145)).
    It probably sees the change only after a restart, which happens at the
    next core load. Test on device.
* Auto-detection over HTTP is an optional extra (plain-HTTP API,
  privacy). Leave it out by default.

## Bluetooth

How MiSTer does it:

* The `S45bluetooth` wrapper mounts the persistent pairing image and
  starts bluetoothd 5.61 with `-n -E -C`. `/etc/bluetooth/main.conf` has
  `Name = MiSTer`, `FastConnectable`, `JustWorksRepairing = always` and
  `AutoEnable = true`[^image].
* Main's menu:
  * Polls `hci_get_route(0)` every 3 s to show the BT icon.
  * Kicks a stuck dongle 6 s after start with `/bin/bluetoothd hcireset &`,
    which toggles the USB `authorized` attribute
    ([menu.cpp#L1137](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp#L1137)).
  * F11, or a long press of the OSD button, opens **BT Pairing**
    ([#L7841](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp#L7841)).
    It optionally runs `hciconfig hci0 reset` (`bt_reset_before_pair`),
    then `popen("/usr/sbin/btpair")`. Cancel runs `killall -SIGINT btpair btctl`.
  * Backspace runs `/bin/bluetoothd renew`, which deletes the pairing
    image and so forgets every pairing.
* `btctl pair` (Python, dbus-python) does the following[^image]:
  1. `GetManagedObjects`.
  2. `RegisterAgent("/test/agent", "KeyboardDisplay"|"DisplayOnly")`.
     The agent answers `RequestPinCode` with `"0000"` and accepts all
     confirmations.
  3. `SetDiscoveryFilter({})`, then `StartDiscovery`.
  4. Watches `InterfacesAdded` and `PropertiesChanged` for a `Device1`
     whose `Icon` starts with `input-`.
  5. If that device is already paired: `RemoveDevice`, then waits until
     it is seen again.
  6. `Pair()` (60 s timeout), then sets `Trusted = true`, then
     `Connect()`.
* Main's input layer sets a disconnect timeout for Bluetooth pads
  (`bt_auto_disconnect`). The controller battery is exposed by the kernel
  (`HID_BATTERY_STRENGTH`) under `/sys/class/power_supply/hid-*-battery`.

Native mechanism, evaluated:

* **The BlueZ mgmt socket** (`AF_BLUETOOTH`/`HCI_CHANNEL_CONTROL`) is the
  smallest API, but it is **not enough**:
  * Pairing over mgmt bypasses bluetoothd's SDP discovery and its input
    plugin, so the HID connection is not set up.
  * `Trusted` lives in bluetoothd's storage.
  * bluetoothd keeps managing the adapter regardless.

  Use it at most for read-only adapter presence. `/sys/class/bluetooth/hci0`
  already covers that, with no socket.
* **D-Bus to `org.bluez`** is required, as `btctl` uses it.
  * BlueZ pairs without a registered agent using `NoInputNoOutput`
    ([device.c#L2849](https://github.com/bluez/bluez/blob/5.61/src/device.c#L2849))[^bluez].
    That covers Just Works controllers.
  * Legacy-PIN devices and passkey keyboards need an `Agent1` object, so
    the client must also **serve** method calls.
* **Client choice** (measured sizes in [Dependencies](#dependencies-and-measured-binary-size)):
  * `zbus` 5 with the blocking API adds **1.12 MB** to the armv7 binary
    and pulls in an async executor. Rejected.
  * `bluer` links libdbus (C). Rejected.
  * `rustbus` 0.19 is synchronous and adds 110 KB, but has been unmaintained
    since 2023.
  * **Recommended: a minimal in-tree D-Bus client** of about 1,000 to
    1,500 lines, estimated at 40 to 80 KB:
    * a Unix stream socket to `/run/dbus/system_bus_socket` (the default
      path; check `/var/run/dbus` on the device);
    * `AUTH EXTERNAL` with uid 0, then `Hello`;
    * marshalling of `y b q u s o g v a{sv} a{oa{sa{sv}}}` (little-endian);
    * method calls with serial and reply matching;
    * `AddMatch` for `InterfacesAdded`, `InterfacesRemoved` and
      `PropertiesChanged` (sender `org.bluez`);
    * replies to incoming `Agent1` calls and to `Introspect`.
    * Unit tests can use captured byte streams.
* Operations:
  * Adapter state: `Powered`, `Discovering`.
  * Device list: `GetManagedObjects`, filtering `Device1` by `Paired`,
    `Connected`, `Icon` and `Name`.
  * Scan/pair: as `btctl` does. Add a "pair any device" option, because
    `btctl` skips non-`input-` icons.
  * Connect, disconnect.
  * Forget one device: `Adapter1.RemoveDevice`.
  * Forget all: `RemoveDevice` on each device. Main's `renew` deletes the
    pairing image while bluetoothd is stopped, which needs a daemon
    restart.
  * Battery: `Battery1.Percentage` if BlueZ exposes it, otherwise the
    sysfs power supply.
  * Stuck-dongle reset (Main's `hcireset`): write `0` then `1` to
    `/sys/bus/usb/devices/<dev>/authorized`. This is a plain sysfs write.

Files:

* None written by MiSTerStation. bluetoothd writes `/var/lib/bluetooth`,
  which is the persistent ext4 image mounted with `sync`, so each pairing
  costs a few small synchronous writes.
* Relevant MiSTer.ini options: `bt_auto_disconnect` and
  `bt_reset_before_pair`.

Cost:

* One Unix socket, only while the Bluetooth menu is open.
* `GetManagedObjects` replies are 2 to 20 KB (estimate).
* Discovery uses the radio; the CPU only handles signals.
* Discovery is stopped and the socket is closed when the menu closes.

Risks:

* Main's F11 pairing can run at the same time: two discovery clients and
  two agents. BlueZ reference-counts discovery per client, and `Pair()`
  uses the caller's agent.
* `RemoveDevice` on a device that is in use drops the controller.
* Root on the system bus: the message parsing must be robust against
  malformed input. Fuzz the unmarshaller.

Test on device:

* 8BitDo, DualShock 4, DualSense, Switch Pro and Xbox (BLE) pads, plus a
  PIN keyboard.
* Reconnection after reboot.
* `Trusted` persists in the image.
* Coexistence with Main's F11 pairing.

## Services: SSH, FTP, Samba, passwords, firewall

How MiSTer does it[^scripts]:

* `ssh_on.sh`/`ssh_off.sh` and `ftp_on.sh`/`ftp_off.sh`:
  * remount `/` rw if it was ro;
  * rename `S50sshd ↔ _S50sshd` (`S50proftpd ↔ _S50proftpd`);
  * `sync`, remount ro;
  * comment or uncomment the port's line in
    `/media/fat/linux/iptables.up.rules`, and re-run
    `/etc/network/if-pre-up.d/iptables` if present;
  * call the init script's `start` (`stop` before the rename for "off").
* `samba_on.sh`/`samba_off.sh` do the same with `S91smb`, plus
  `/media/fat/linux/_samba.sh ↔ samba.sh` and ports 137 to 139 and 445.
  Distribution ships only `samba_on.sh`.
* `samba.sh` sets the Samba password: `smbpasswd -a -s root` with
  `SAMBA_PASS` (default `1`). The passdb is on tmpfs, so this runs at
  every boot[^release].
* `security_fixes.sh`:
  * checks `/root/.ssh` and `authorized_keys` permissions (seeded from
    `/media/fat/config/authorized_keys`);
  * detects the default root password by re-hashing `1` with the stored
    salt (`openssl passwd -5`);
  * offers `passwd root`;
  * repairs CA certificates;
  * regenerates the shared SSH host keys.

Native mechanism:

* **Enabled at boot**: rename the init scripts the same way (rw remount
  of the root). For Samba, rename `samba.sh` (exFAT).
* **Running state**: scan `/proc/*/comm` for `sshd`, `proftpd`, `smbd`
  and `nmbd`, only when the services panel opens. Use `/run/sshd.pid` if
  present.
* **Start**: exec the daemon binaries the way the init scripts do:
  * `sshd`: `/usr/bin/ssh-keygen -A` only if keys are missing, then
    `/usr/sbin/sshd`.
  * FTP: `/usr/sbin/proftpd`.
  * Samba: `smbd -D`, `nmbd -D`, then `smbpasswd -a -s root` with the
    password on stdin.

  These are ELF binaries, not scripts. It must be confirmed whether that
  fits the user's rule.
* **Stop**: `kill(SIGTERM)` on the found pids. The init scripts use
  `killall` and `kill -9`.
* **Root password**:
  * Hash with `sha-crypt` (pure Rust, `$5$` as shipped; `$6$` also
    works).
  * Replace only root's field in `/etc/shadow`, atomically, with mode
    0600 (rw remount).
  * The password is lost on Linux update; see the open questions.
* **Samba password**: rewrite `SAMBA_PASS` in `/media/fat/linux/samba.sh`.
  MiSTer's own boot runs that file. MiSTerStation only edits a value in
  it.
* **FTP anonymous write** is on by default. Offer "disable anonymous FTP"
  only as a documented `proftpd.conf` edit. It would be lost on Linux
  update, so mark it optional.
* **Firewall**: `iptables.up.rules` exists only once `firewall_on.sh` has
  run. Native iptables means xtables over netlink, a large job. Out of
  scope: keep the comment and uncomment edits of the rules file for the
  three services, and leave the rest to the existing hook.

Files: `/etc/init.d/{S50sshd,S50proftpd,S91smb}` (renames),
`/media/fat/linux/{samba.sh,_samba.sh,iptables.up.rules}` and
`/etc/shadow`.

Cost: the panel scans `/proc`, about 100 to 150 small reads on open (RAM,
under 5 ms, estimate). Nothing runs while the panel is idle.

Risks:

* Disabling SSH and FTP on a box with no keyboard locks the user out.
  Confirm before applying, and keep at least one access path or require
  a confirmation code.
* A corrupted `/etc/shadow` locks root out. Write it atomically, validate
  the format first, and keep a backup in `/etc/shadow-`, as `passwd`
  does.
* Renames on the loop root need a rw remount.
* Linux updates revert the SSH and FTP state.

Test on device:

* An exec'd `sshd` survives MiSTerStation's exit (`setsid`, closed fds).
* `smbpasswd` from a non-tty.
* Remount rw and ro with Main running.

## Storage: USB, eject, CIFS/NFS, Main's storage switch

How MiSTer does it:

* `usbmount` (udev) mounts USB drives on the first free `/media/usb0..7`.
  Supported filesystems are vfat, exfat, ext4, ntfs and fuseblk, mounted
  with `sync,noexec,nodev,noatime,nodiratime`[^image].
* Main's **System Settings** shows the storage (SD or USB) and offers
  "Switch to USB/SD" (`setStorage`). It writes `config/device.bin` (an
  `int`, 4 bytes) and reloads `menu.rbf`
  ([file_io.cpp#L1193](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp#L1193)).
  * At start, `FindStorage` waits up to 30 s for USB before falling back
    to SD.
  * `isUSBMounted` checks `/media/usb0..3`. It counts only non-ext4
    mountpoints, despite the log text that says "VFAT".
  * Once the storage is USB, `getRootDir()` is `/media/usbN`, so
    `MiSTer.ini`, `config/`, `saves/` and `games/` are read from it.
* Games folder priority (`findPrefixDir`), the order of the game drives'
  union (`game_drives::Storages`): `/media/usb0..5[/games]`, `/media/network[/games]`,
  `/media/fat/cifs[/games]`, `/media/fat[/games]`
  ([file_io.cpp#L1060](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/file_io.cpp#L1060)).
* `cifs_mount.sh` 2.2.5[^scripts]:
  * Configuration lives in `cifs_mount.ini`: `SERVER`, `SHARE`,
    `SHARE_DIRECTORY`, `USERNAME`, `PASSWORD`, `DOMAIN`, `LOCAL_DIR`
    (default `cifs`; `a|b|c`, or `*`), `ADDITIONAL_MOUNT_OPTIONS`,
    `WAIT_FOR_SERVER` and `MOUNT_AT_BOOT`.
  * It mounts with `mount -t cifs //server/share <dir> -o username=..,password=..[,domain=..]`
    (`sec=none` for guest). With `SINGLE_CIFS_CONNECTION`, it uses a
    single mount in `/tmp/cifs_mount` plus bind mounts.
  * It resolves the server by DNS, then NetBIOS (`nmblookup`).
  * Boot mounting goes through `/media/fat/linux/user-startup.sh`.
* There is no `mount.cifs` in the rootfs. BusyBox `mount` resolves the
  host and adds `ip=`/`unc=` itself, and the kernel has CIFS built in[^kernel].

Native mechanism:

* **Drive list**: parse `/proc/self/mounts` for `/media/usb*`,
  `/media/fat/cifs*` and `/media/network`, plus `statvfs` for free space.
  Watch for changes with `poll(POLLPRI)` on `/proc/self/mounts`: one fd,
  no uevent socket.
* **Eject**: `sync()`, then `umount2(path, 0)` (`EBUSY` means a file is
  open: report it).
* **Main storage switch**: write `/media/fat/config/device.bin` (4-byte
  `int`, atomic), then `load_core menu.rbf` through `/dev/MiSTer_cmd`.
  This is exactly what `setStorage` does. Main reloads, and MiSTerStation
  reacquires the screen as it does after a core.
* **CIFS**:
  * Keep `cifs_mount.ini` as the shared configuration format, so both
    tools agree.
  * Resolve the server with `getaddrinfo`. musl's resolver reads
    `/etc/resolv.conf`. NetBIOS name lookup is one UDP packet to port
    137, about 100 lines, optional.
  * Then call `mount(2)`: source `//server/share`, type `cifs`, data
    `ip=<addr>,unc=\\server\share,username=…,password=…[,domain=…][,vers=…]`.
  * `LOCAL_DIR=*` and single-connection mode need a directory listing
    plus `MS_BIND` mounts.
  * "Mount at boot" needs a boot hook. Recommended: MiSTerStation mounts
    the shares itself when it starts at boot (`--boot`), so no script line
    is added. Note that games launched before MiSTerStation starts would
    not see the share.
* **NFS**: `nfs_mount.sh` exists. Kernel NFS without `mount.nfs` needs
  the binary `nfs_mount_data` structure (v2/v3) or text options (v4).
  Treat it as optional.
* **Format a drive** (Batocera): first judged out of scope (mkfs
  implementations, the highest data-loss risk, no MiSTer counterpart);
  decided on 2026-11-10 as Batocera's FORMAT & MERGE, exFAT written
  natively with checks against erasing the wrong disk (see the
  [game drives notes](../porting/mister-game-drives.md)).

Files: `/media/fat/config/device.bin`,
`/media/fat/Scripts/cifs_mount.ini` (or MiSTerStation's own copy; see the
open questions) and `/media/fat/cifs`.

Cost: one fd while the storage menu is open. Re-reading `/proc/self/mounts`
(about 1 to 2 KB) happens only when it changes.

Risks:

* Unmounting the storage Main is using as root (`getRootDir()` on USB)
  would break Main. Refuse to eject the active storage.
* CIFS passwords are stored in clear text in the ini, as the script does.
* `mount(2)` blocks on unreachable servers. Run it on the worker and keep
  the menu cancellable.

Test on device:

* `cifs` `mount(2)` options with kernel 6.18 (`vers=` defaults).
* `POLLPRI` on `/proc/self/mounts` when usbmount mounts a drive.
* The storage switch round trip.

## Updates

How MiSTer does it:

* **Downloader** (Python, `Scripts/update.sh`) reads `/media/fat/downloader.ini`.
  The default database is `distribution_mister`, from
  `https://raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip`[^downloader].
* **Database format** (`v: 1`): `db_id`, `timestamp`, `base_files_url`,
  and `files{path: {hash (MD5), size, url?, tags, overwrite, path:"pext", reboot, tmp, backup, tangle}}`.
  It also has `folders`, `tag_dictionary`, `archives` and `default_options`.
  The integrity check is **MD5 plus size only; there is no signature**
  ([custom-databases.md](https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/custom-databases.md)).
  Trust rests on HTTPS to GitHub.
* Distribution's `db.json` at ab7a780 has 1,806 files and 355 folders.
  * `MiSTer` has `tmp: "MiSTer.new"`, `backup: ".MiSTer.old"` and
    `reboot: true`.
  * `menu.rbf` has `reboot: true`.
  * `linux` is `{url: …/linux_release_20260912.7z, hash, size: 126546478, version: "260912"}`[^distribution].
* **Local state**:
  * `Scripts/.config/downloader/downloader.json(.zip)` is a versioned
    store with migrations up to v9+, holding per-db file lists and
    external-drive stores.
  * `downloader_fingerprints.json` holds, per db, the `hash`/`size` of the
    last transferred db file, its `timestamp` and the filter
    ([local_store_wrapper.py#L343](https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/local_store_wrapper.py#L343)).
  * `update.sh --check` compares remote databases with that state without
    installing anything ([check.md](https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/check.md)).
* **File install**:
  * Writes to a temporary or `._downloader_in_progress` path, checks MD5,
    renames into place, and keeps a backup where declared.
  * Storage priority places `pext` paths on `/media/usb0..5` or
    `/media/fat/cifs` when those exist.
  * When a reboot is needed, touches `/tmp/MiSTer_downloader_needs_reboot`.
* **Linux update**
  ([linux_updater.py#L112](https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/linux_updater.py#L112)):
  1. Compare `/MiSTer.version` with `linux.version[-6:]`.
  2. Download to `/media/fat/linux.7z` and check its MD5.
  3. Fetch `7za.gz` if needed (MD5-pinned, from SD-Installer[^sd-installer]).
  4. `7za t`, then extract `files/linux/*` to `/media/fat/linux.update`.
  5. Loop-mount the new `linux.img` and copy the six user files into it.
  6. `mv linux.img → linux/linux.img.new`, and `rsync` the rest of
     `files/linux/` into `/media/fat/linux/` (except `gamecontrollerdb/`).
  7. Run `/media/fat/linux/updateboot`. If `uboot.img` exists, it zeroes
     sector 1 of `/dev/mmcblk0` (the saved u-boot environment) and `dd`s
     `uboot.img` to `/dev/mmcblk0p2`, or to `p3` on the old layout[^release].
  8. `mv linux.img.new → linux.img`, `sync`, then reboot.

  The release archive is LZMA2 with a `2^26` dictionary plus BCJ2[^release].
* **Update_All** wraps Downloader. It adds databases to `downloader.ini`,
  the arcade organizer, and other services. It edits `MiSTer.ini` through a
  pending `.MiSTer.ini.new` file, a backup and an `fsync` of the parent
  directory[^update-all].

Native mechanism, in increasing risk:

1. **Check for updates** (read-only):
   * Parse `downloader.ini` (ini, `[db_id]` sections with `db_url`).
   * Fetch each `db.json.zip` with `ureq`/rustls, which is already linked.
   * Inflate it with `miniz_oxide`, which `png` already links.
   * Compare the transfer MD5 and size with `downloader_fingerprints.json`.
   * Show per-database "update available" and a rough count of changed
     files: compare `files[*].hash` against on-disk sizes, never hashing
     the card.
   * Compare `linux.version` with `/MiSTer.version`.
   * Nothing is written.
2. **Update cores, MRAs, docs, Main and menu.rbf natively**:
   * Download each file to `<path>._downloader_in_progress` with an
     incremental MD5 (`md-5`), then `fsync`, `rename`, and handle the
     backup.
   * Honour `tmp`/`backup` for `MiSTer`, `pext` storage priority,
     `overwrite: false`, filters, `tangle`, and folder creation.
   * **Must also update Downloader's store.** Otherwise the next
     Downloader run trusts a stale store and may delete or re-download
     files. That means writing the store format and following its
     migrations; see the open questions.
3. **Linux image update**:
   * `sevenz-rust2` (pure Rust) reads the archive, including BCJ2.
   * Copy the six user files into the new image without mounting it: a
     loop mount plus copy, or write them before flashing (ext4 writing in
     Rust is not practical, so use a loop `mount(2)` of the extracted
     image).
   * Write u-boot to the raw partition natively: `O_SYNC` writes, read
     back and compare.
   * Swap the image file last, as Downloader does.

Reboot after updating Main:

* Main restarts through `app_restart`, which `execl`s `getappname()`, the
  `readlink("/proc/<pid>/exe")` path
  ([fpga_io.cpp#L608](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/fpga_io.cpp#L608)).
* After `MiSTer` is renamed over, that link reads `/media/fat/MiSTer (deleted)`.
  The `execl` fails, and Main falls through to `reboot(1)`: a cold hardware
  reset through the reset manager, with no init shutdown
  ([#L588](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/fpga_io.cpp#L588)).
  This is inferred from the code; verify on the device.
* So after replacing `MiSTer` or `menu.rbf`, the native updater must
  **reboot through init**, as in [Power](#power), and must not send
  `load_core`.

Cost:

* The check downloads about 50 to 100 KB of zip per database and inflates
  it to about 300 KB of JSON. Parsing it with the in-tree RapidJSON port
  (`src/app/scrapers/rapid_json.rs`) peaks at about 2 to 4 MB of RAM
  (estimate), all freed afterwards. No SD writes.
* File updates stream to disk in 64 KiB chunks with incremental MD5. The
  SD writes are exactly the new files plus the store.
* A Linux update needs a **64 MiB LZMA dictionary**, plus buffers, which
  is the same as 7za. On a 500 MB board shared with Main, it must run with
  no core loaded and with MiSTerStation's texture caches released. It
  writes about 400 MB to the SD card.

Risks:

* Bricking during the u-boot write. Power loss between u-boot and image
  swap leaves a new u-boot with an old image, which Downloader also
  accepts.
* A wrong store makes Downloader delete or duplicate files.
* No signatures, so a compromised GitHub path or DNS spoofing combined
  with a weak clock means arbitrary root code (`MiSTer` binary). Validate
  the TLS chain against the bundled roots and refuse to run with a 1970
  clock.
* Concurrent runs with Downloader or Update_All launched from Main's
  Scripts menu. There is no lock file; use an advisory `flock` on our own
  lock and refuse while a `downloader` or `update_all` process exists
  (`/proc` scan).
* Free-space accounting uses exFAT cluster sizes: 32 KiB, or 128 KiB on
  cards over 32 GB (Downloader constants).

Test on device:

* The check against real stores.
* Swapping and backing up `MiSTer`.
* Reboot after a Main update.
* Peak RAM of a Linux update with Main idle on the menu core.
* `updateboot` equivalence on both partition layouts. Use a sacrificial
  card.

## MiSTer.ini and Main's own settings

### Parsing rules (cfg.cpp)

Source: [cfg.cpp#L193](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.cpp#L193)
to [#L645](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.cpp#L645).

* **File.**
  * `MiSTer.ini` in `getRootDir()`, which is `/media/fat` or the USB root.
  * Up to three alternates, `MiSTer_*.ini`, sorted by name (`cfg_get_name`).
    The selected one is kept in shared memory at `0x1FFFFF04`
    (`altcfg`, magic `34 99 BA`), set from the menu core's OSD.
  * Main never writes any INI.
* **Lines**:
  * Up to 1,023 characters; `\n` ends a line (CR is dropped as invalid).
  * Leading spaces are skipped, trailing spaces trimmed.
  * `;` starts a comment.
  * Any character outside alphanumerics and ``[]()-+/=#$@_,.!*:~`` and
    space or tab is **silently dropped**. Quotes and non-ASCII are lost.
* **Sections**:
  * Only lines inside a matching section are parsed. Variables before the
    first `[MiSTer]` are ignored.
  * Matching names, case-insensitive: `[MiSTer]`, `[arcade]` (any arcade
    core), `[arcade_vertical]`, the core name, or the original core
    (`orig_name`). A `*` wildcard matches a prefix (`[SNES*]`).
  * `[video=<mode>]` sections match the current output mode: first with
    the refresh rate, then without it (second pass).
  * A line `+name` includes another section while outside any section.
* **Variables**:
  * `name=value` or `name value`; names are case-insensitive. Unknown
    names produce a cfg error (shown on the OSD when `sanity_check=1`).
  * Numbers go through `strtoul`/`strtol(…, 0)`, so `0x` and octal work;
    values are clamped to the range with an error. `HEX*` types require a
    `0x` prefix.
  * Arrays (`deadzone`, `player_N_controller`, `no_merge_vidpid`,
    `controller_unique_mapping`, `keyboard_as_joystick`) **append** within
    a section, and restart when a new matching section begins.
  * Later sections override earlier ones.
* **Defaults** (`cfg_parse`):
  * `composite_sync=1`, `bootscreen=1`, `fb_terminal=1`,
    `controller_info=6`, `browse_expand=1`, `logo=1`, `rumble=1`,
    `dpad_threshold=50`, `wheel_force=50`, `dvi_mode=2` (auto),
    `lookahead=1`.
  * `hdmi_cec_input_mode=1`, `hdmi_cec_power_on=1`, `hdr_max_nits=1000`,
    `hdr_avg_nits=250`.
  * `video_brightness=50`, `video_contrast=50`, `video_saturation=100`,
    `video_gain_offset="1, 0, 1, 0, 1, 0"`.
  * `main=MiSTer`, `autofire_rates=10,15,30`, `screenshot_image_format=png`,
    `screenshot_info=1`.
  * `vga_mode` (`rgb`/`ypbpr`/`svideo`/`cvbs`/`subcarrier`) overrides
    `ypbpr`.
* **When it applies**: Main parses the INI on every start, that is on
  every core load and menu reload. A changed INI therefore takes effect at
  the next `load_core menu.rbf`, which MiSTerStation can trigger. It then
  reacquires the framebuffer.

### Writing it natively

* Edit the text, keeping comments, order and unknown lines. Change only
  the first matching `key=` line inside the target section, or append it
  to the section.
* Never reformat the file. Write atomically (tmp, `fsync`, `rename`,
  directory `fsync`), as Update_All does[^update-all].
* Keep one backup, `MiSTer.ini.bak` (the script convention). If the file
  is missing, start from the shipped `MiSTer_example.ini`[^release].
  Main never reads the example itself: without `MiSTer.ini` (or the
  alternative chosen in its OSD) `ini_parse` returns at `FileOpen` and
  Main runs on `cfg_parse`'s defaults, with no error. The example only
  becomes a configuration when it is saved as `MiSTer.ini`, so a menu
  must not name it as the file in effect. Main does list it as an
  alternative INI (it matches `MiSTer_*.ini`).
* An option Main does not know is reported as "unknown option" and
  ignored (`ini_parse_var`). The example of one release can name options
  another Main lacks (`vrr_min_framerate`, `vrr_max_framerate`): not the
  user's mistakes, worded apart from the values Main cannot read.
* Validate every value against the exact `ini_vars` ranges
  ([cfg.cpp#L37](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.cpp#L37))
  and the character filter above, so Main never logs an error.
* A Rust table generated from `ini_vars` (name, type, min, max, default)
  is about 150 entries, all static data with no allocation.

### Options worth a frontend menu

| Group | Options (ranges) | Notes |
|---|---|---|
| Video output | `video_mode` (0-14, custom, calculated), `video_mode_ntsc`, `video_mode_pal`, `vsync_adjust` (0-2), `vscale_mode` (0-5), `vscale_border` (0-399), `vrr_mode` (0-4), `hdr` (0-2), `dvi_mode` (0-1, default auto), `hdmi_limited` (0-2), `hdmi_audio_96k`, `hdmi_game_mode`, `refresh_min`/`refresh_max` | Changing `video_mode` also changes MiSTerStation's own framebuffer size (`fb_cmd1` adapts) |
| Analog output | `vga_mode` (rgb/ypbpr/svideo/cvbs/subcarrier), `ntsc_mode`, `composite_sync`, `vga_scaler`, `vga_sog`, `forced_scandoubler`, `direct_video` | `vga_scaler=1` is needed for MiSTerStation on VGA (see the [MiSTer integration guide](../MISTER.md)) |
| Picture | `video_brightness`, `video_contrast`, `video_saturation`, `video_hue`, `video_gain_offset`, `vfilter_default`, `vfilter_vertical_default`, `vfilter_scanlines_default`, `shmask_default`, `shmask_mode_default`, `preset_default` | Filter pickers list `/media/fat/{Filters,Shadow_Masks,Presets,Gamma}` |
| Audio | `afilter_default` (`Filters_Audio`), `hdmi_audio_96k` | Volume goes through the FIFO, not the INI |
| Menu and OSD | `osd_timeout`, `video_off`, `video_off_logo`, `osd_rotate`, `rbf_hide_datecode`, `menu_pal`, `logo`, `recents`, `browse_expand`, `lookahead`, `video_info`, `controller_info`, `osd_lock`/`osd_lock_time` | `fb_terminal` must stay ≥ 1: read-only in the menu, with a warning |
| Boot | `bootcore`, `bootcore_timeout` (2-30), `bootscreen` | `bootcore` set means a core loads before MiSTerStation shows |
| Input | `bt_auto_disconnect` (0-180 min), `bt_reset_before_pair`, `rumble`, `deadzone`, `dpad_threshold`, `gamepad_defaults`, `sniper_mode`, `reset_combo`, `key_menu_as_rgui`, `disable_autofire`, `autofire_rates`, `wheel_force`, `wheel_range`, `player_N_controller` | Per-device options need VID:PID pickers |
| HDMI-CEC | `hdmi_cec`, `hdmi_cec_input_mode`, `hdmi_cec_power_on`, `hdmi_cec_sleep`, `hdmi_cec_wake` | |
| Expert only | `fb_size`, `log_file_entry`, `shared_folder`, `waitmount`, `main`, `debug`, `sanity_check`, `spd_quirk`, `xbe2_shift`, `keyrah_mode`, `jamma*`, `spinner_*`, `no_merge_*`, `custom_aspect_ratio_N` | Show raw, validated |

Per-core sections: offer "this setting for <core> only" by writing to
`[<core name>]`. Core names come from the rbf name or `setname`.

### Main's other settings files (`/media/fat/config`)

| File | Content | Native handling |
|---|---|---|
| `Volume.dat` | 1 byte: bit 4 mute, bits 0-2 attenuation | Never write it: Main keeps the value in RAM and saves it 1 s after a change ([audio.cpp#L229](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/audio.cpp#L229)). Use the FIFO |
| `<core>_volume.cfg` | per-core attenuation and boost | Main only |
| `device.bin` | storage (0 SD, 1 USB) | see [Storage](#storage-usb-eject-cifsnfs-mains-storage-switch) |
| `inputs/input_<vidpid>[_m]_v3.map`, `<core>_input_*_v3.map`, `*_jk.map`, `kbd_*.map` | binary joystick and keyboard mappings | Leave them to Main's OSD (**Define joystick buttons**, **Remap keyboard**). Offer a "reset mapping" that deletes a file, with confirmation |
| `/media/fat/linux/gamecontrollerdb/gamecontrollerdb_user.txt` | SDL mappings used by Main | optional text editor; out of scope |
| `<core>.CFG`, `cores_recent.cfg`, `lastcore.dat`, `script_confirm` | core OSD options, recents | Main only |
| `saves/`, `savestates/`, `screenshots/`, `cheats/` | per-core data | System info can show their sizes; a "screenshots" viewer is a later idea |

## Audio

* MiSTer's volume is the HPS-to-FPGA attenuation (0 to 7, plus mute).
  Main accepts `volume mute|unmute|0..7` on `/dev/MiSTer_cmd`
  ([input.cpp#L6602](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/input.cpp#L6602)),
  as documented in [the MiSTer integration guide](../MISTER.md).
* Read the current value from `config/Volume.dat` once when the panel
  opens.
* ES's **System volume** slider (`VolumeControl`) can map onto that on
  MiSTer: 8 steps, one FIFO write per change, no SD write by MiSTerStation.
* The audio filter and `hdmi_audio_96k` are INI options. There is no ALSA
  mixer: `asound.conf` sends PCM to the `/dev/MrAudio` file plugin[^image].
* Cost: one FIFO write per step.
* Test on device: `Volume.dat` is saved while the menu core runs with the
  framebuffer shown.

## Video output

* Output modes are INI-only: `video_mode` with the 15 presets, a custom
  modeline or calculated timings; `[video=…]` sections; and the options
  in the table above. Changes need a Main restart (`load_core menu.rbf`).
* The FIFO's `video_mode <modeline>` command sets a custom mode live, but
  only for the current core run. It could serve a "try this mode for 15 s
  then revert" flow, like a desktop mode change. Optional; test on device.
* MiSTerStation's own resolution (`fb_cmd1`) is already handled by
  `framebuffer.rs`.
* Main has no current EDID or output-mode report except its log. Reading
  `/sys/module/MiSTer_fb/parameters/mode` gives the console mode only.

## Power

* ES's quit menu runs `sudo shutdown -r now` and `sudo shutdown -h now`
  through `system()`[^es], ported as is in `src/core/platform.rs`. The
  MiSTer rootfs has `sudo`, but **no `shutdown` binary** (`reboot`, `halt`
  and `poweroff` are BusyBox links). On MiSTer these entries fail. In
  MiSTer mode they must instead do the following:
  * **Restart system**: `sync()`, then `kill(1, SIGTERM)`. BusyBox init
    runs the shutdown actions (`rcK`, `umount -a -r`) and reboots with
    `RB_AUTOBOOT`[^busybox].
  * **Shutdown system**: `kill(1, SIGUSR2)` (`RB_POWER_OFF`). The DE10-Nano
    has no software power switch, so this halts the system and makes it
    safe to unplug. Say so in the message.
  * Don't call `reboot(2)` directly: it skips `rcK` and the unmounts.
* Main's own **Reboot** item reloads `menu.rbf`; holding it does
  `reboot(1)`, the cold hardware reset. Expose "Restart MiSTer menu" as
  `load_core menu.rbf`; it is distinct from a system restart.
* Cost: none until used.
* Risk: a cold reset during SD writes. Prefer init, and the `resync` loop
  limits exposure.
* Test on device: init shutdown with Main and MiSTerStation running;
  halt behaviour on the DE10-Nano (LEDs, HDMI).

## System information

Batocera's information page shows version, disk usage, system details and
video driver[^batocera]. MiSTer sources for each, all read once when the
page opens:

| Item | Source | Cost |
|---|---|---|
| Main version | `$VER:yymmdd` string in `/media/fat/MiSTer` ([main.cpp `version`](https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/main.cpp#L38)); cache by `(mtime, size)` | one sequential read of about 1.2 to 1.3 MB on first open (about 30 to 60 ms on SD, estimate); 0 afterwards |
| Linux image version | `/MiSTer.version` (6 bytes), as Main shows it | trivial |
| Kernel | `uname(2)` | trivial |
| MiSTerStation version | build constants | 0 |
| Core count and date codes | existing `cores` scan (date suffix of `.rbf`) | reuse the existing scan |
| CPU | `/proc/cpuinfo` (2× ARMv7, 800 MHz nominal); load from `/proc/loadavg`; `/sys/devices/system/cpu/cpu0/cpufreq/` if present | trivial |
| Temperature | **none**: no HPS thermal or hwmon driver in the kernel config[^kernel], and Main exposes none. Show "N/A". The RTC v1.3 board's sensor is not wired to any driver | 0 |
| Memory | `/proc/meminfo` (about 511 MB visible, `mem=511M`) | trivial |
| Storage | `statvfs` on `/media/fat`, `/media/usbN` and CIFS (Main uses `statvfs(getRootDir())`) | trivial; CIFS `statvfs` goes to the network, so do it on the worker |
| Network | interfaces, IPv4, MAC, SSID and signal (`STATUS`, `SIGNAL_POLL`), hostname | see Network |
| Bluetooth | adapter present (`/sys/class/bluetooth`), paired and connected counts | D-Bus only if the BT panel is open; otherwise sysfs only |
| Uptime | `/proc/uptime` | trivial |
| Display | `MiSTer_fb` `mode`, INI `video_mode` | trivial |

## Batocera system menus mapped to MiSTer

| Batocera menu item | MiSTer mapping | Status |
|---|---|---|
| System › Information | [System information](#system-information) | do |
| Language, keyboard layout | ES has no translations. Keyboard layout = `/etc/kbd.map` (console only; Main has its own remapping) | skip |
| Time zone, 12-hour clock | `/media/fat/linux/timezone` | do |
| Power saving mode | ES `PowerSaver` already exists; INI `video_off` and `hdmi_off` are Main's | INI options |
| Screen reader, Kodi, DMD, multiscreens, LEDs, overclock, splash | no MiSTer counterpart | skip |
| Hardware › Video output, video mode, rotation, HDR, VRR | INI `video_mode`, `osd_rotate`, `hdr`, `vrr_mode` | do (INI) |
| Hardware › Audio output, profile | HDMI vs analog is always both; `hdmi_audio_96k`, audio filter | INI |
| Storage › storage device | Main's SD/USB switch (`device.bin`) | do |
| Storage › backup user data, eject disk, format | eject: do; backup of `config/` and `saves/` to USB: later idea; format: skip | partial |
| Advanced › Security (root password, enforce share password) | `/etc/shadow`; `samba.sh` password | do, with the persistence warning |
| Advanced › Services (on/off list) | SSH, FTP, Samba (+ NFS/CIFS mounts) | do |
| Network › IP, internet status, hostname, Wi-Fi enable, networks, country, SSID/key | dhcpcd, wpa_supplicant control socket, hostname | do |
| Controllers & Bluetooth › pair, device list, forget, connect | BlueZ over D-Bus | do |
| Controllers › player assignment, hotkeys, gun settings | Main's INI `player_N_controller`, `reset_combo`; mappings stay in Main's OSD | partial |
| Updates & downloads › check, start update, update type | Downloader databases; "update type" = enabling databases in `downloader.ini` | check: do; update: later wave |
| Updates › themes, bezel project, content downloader | ES theme downloader is not in RetroPie ES; skip | skip |
| Quit › restart, shutdown, fast shutdown | init signals; "Restart MiSTer menu" | do |
| Sound › system volume | FIFO `volume` | do |

# Dependencies and measured binary size

Measured by building a scratch binary for `armv7-unknown-linux-musleabihf`
with this repository's release profile (`opt-level=3`, fat LTO, one
codegen unit, `panic=abort`, stripped), rustc 1.99.1, cargo-zigbuild.
Each binary calls one representative API. Base (std hello world):
**310,900 B**.

| Crate (version) | Use | Binary | Delta | Verdict |
|---|---|---|---|---|
| `zbus` 5.19 (`blocking-api`, `async-io`) | D-Bus | 1,433,880 | **+1,122,980** | reject (size, executor threads) |
| `rustbus` 0.19.3 | D-Bus, sync | 421,352 | +110,452 | fallback only (unmaintained since 2023) |
| in-tree minimal D-Bus | BlueZ | not built | est. +40 to 80 KB | **recommended** |
| `sevenz-rust2` 0.20.2 (no default features + `util`) | Linux update `.7z` (LZMA2 + BCJ2) | 583,728 | +272,828 | only with the Linux-update wave, behind a feature flag |
| `md-5` 0.10.6 | db hashes | 322,100 | +11,200 | accept (or about 150 lines in-tree) |
| `miniz_oxide` (inflate) | `db.json.zip` | 333,628 | +22,728 standalone; **already linked** by `png` | accept, no marginal cost |
| `zip` 2.6 (`deflate`) | `db.json.zip` | 403,132 | +92,232 | reject: a single-entry zip needs only a local-header parse (about 60 lines) plus `miniz_oxide` |
| `serde_json` 1.0.154 (`Value`) | `db.json` | 375,644 | +64,744 | reject: reuse `src/app/scrapers/rapid_json.rs` |
| `sha-crypt` 0.5.0 | `/etc/shadow` | 359,152 | +48,252 | accept (feature-gated `mister-system`) |

No crate is needed for wpa_supplicant (`std::os::unix::net::UnixDatagram`),
rtnetlink, mounts, `adjtimex`, RTC ioctls, init signals, hostname or
`getifaddrs`: all of that is `std` plus `libc`, which is already a
dependency. HTTP and TLS reuse `ureq` and rustls/ring. No new C
dependency is needed.

Estimated total for the full system integration, without the Linux image
update: about **+150 to 250 KB** of armv7 code (D-Bus client, wpa client,
netlink, INI table and editor, updater check and installer, menus), plus
the two small crates. With `sevenz-rust2` it is about +0.45 MB. Put
everything behind a cargo feature (`mister-system`, enabled for the
DE10-Nano build), so desktop builds stay unchanged.

# Cross-cutting risks

* **Running as root.** MiSTerStation is started by Main's Scripts entry or
  `user-startup.sh`, both as root. No shell is ever involved, so there is
  no command injection. Every value written to a config file is still
  validated against that file's grammar: hostnames, INI characters, MAC
  syntax, `dhcpcd.conf` keywords, and SSIDs and PSKs through the control
  socket's hex or quoted forms. Parsers of daemon replies must tolerate
  malformed input.
* **Bricking.** Only the u-boot write can make the card unbootable. Keep
  it in the last wave, behind an extra confirmation, on both partition
  layouts. A broken `linux.img` swap is recoverable by restoring
  `linux.img` from a PC; document that.
* **Remounting the root read-write.**
  * Use `mount(2)` with `MS_REMOUNT` and restore `MS_RDONLY` only if it
    was set before.
  * Hold the rw window for the shortest time and `fsync` the files.
  * The root is an ext4 journal inside a file on exFAT, so a power cut
    during the window is like one on any ext4.
  * `EBUSY` on the ro remount (a file opened for write elsewhere) leaves
    it rw; report it instead of failing.
* **SD wear.** All writes happen on demand and are small, except updates.
  Each atomic write costs a few extra metadata writes; acceptable at
  human pace. The system already `sync`s every 5 s (`/etc/resync`).
* **Concurrent edits.**
  * Main writes `config/*` (volume, device, mappings) and never the INI.
  * Scripts from Main's menu (`wifi.sh`, `cifs_mount.sh`, the `*_on/off`
    scripts, Update_All, Downloader) can run while MiSTerStation is
    hidden.
  * Rules: re-read a file just before writing it, write atomically, act
    only while MiSTerStation owns the screen, and refuse updates while a
    Downloader or Update_All process exists.
* **Clock at 1970 without an RTC.** TLS fails. Gate HTTPS on a synced
  clock (`adjtimex`).
* **Linux updates revert `/etc`.** Show it in the UI. Optionally re-apply
  the root password and the SSH/FTP state after a detected image change
  (`/MiSTer.version` differs from the last value seen); see the open
  questions.

# Proposed design

## Setting and gating

* No setting: the system menus are shown whenever MiSTer mode is active
  (the `MiSTer_fb` driver present), Batocera's behavior with no switch
  to turn it off, so a fresh install never needs Main's menu or scripts.
  This design first proposed a `MiSTerSystemMenus` setting, default
  `false`; it hid SYSTEM SETTINGS on every fresh install (no menu turned
  it on) and was removed on 2026-11-13. An `es_settings.cfg` that still
  holds it loads as before; the key is ignored and left out of the next
  save.
* They are compiled only with the cargo feature `mister-system`, which
  the DE10-Nano build enables (`mister-linux-update` implies it).
* Outside MiSTer mode `GuiMenu` is exactly ES's (or Batocera's). Showing
  the entries loads nothing: each screen reads what it needs when it
  opens.

## Modules (`src/app/mister/system/`)

| Module | Content | Deps |
|---|---|---|
| `mod.rs` | gating, `Worker` (thread + `eventfd` + result slot), `RootRw` guard (remount rw/ro), atomic file writer | `libc` |
| `ini.rs` | MiSTer.ini model: `ini_vars` table, Main-exact parser for display, format-preserving editor, section targeting, alt INI list | none |
| `net.rs` | `getifaddrs`, sysfs link state, rtnetlink listener, `dhcpcd.conf` editor, `SIGHUP`, hostname, `u-boot.txt` MAC editor, DNS | `libc` |
| `wpa.rs` | wpa_supplicant control client: request/reply, `ATTACH` events, scan parsing, SSID escaping, network CRUD, `SAVE_CONFIG`, first-time config writer | `std` |
| `dbus.rs` | minimal D-Bus client: auth, marshalling, calls, match rules, served objects | `std` |
| `bluetooth.rs` | BlueZ adapter and devices, discovery, `Agent1`, pair/trust/connect/remove, battery | `dbus.rs` |
| `services.rs` | SSH, FTP, Samba state, init-script renames, daemon start/stop, `samba.sh` password, `/etc/shadow` | `sha-crypt` |
| `storage.rs` | mounts list and `POLLPRI` watch, eject, `device.bin` switch, CIFS (`cifs_mount.ini` compatible) | `libc` |
| `time.rs` | timezone list and apply, `adjtimex` sync state, RTC write | `libc` |
| `power.rs` | init signals (reboot, halt), "restart MiSTer menu" | `libc`, `command.rs` |
| `info.rs` | system information collectors | `libc` |
| `update/db.rs` | `downloader.ini`, db zip and JSON, fingerprints | `rapid_json`, `miniz_oxide`, `md-5` |
| `update/install.rs` | file installer, Downloader store writer | same |
| `update/linux.rs` | Linux image update, u-boot write (feature `mister-linux-update`) | `sevenz-rust2` |

GUIs go in `src/app/guis/mister/`. They are built from the existing
`GuiSettings`, `OptionListComponent`, `SwitchComponent`, `TextEditComponent`
and `GuiMsgBox`, so they follow the theme like ES menus. They get
porting-style notes in `docs/porting/mister.md` and unit tests that use
fake roots: every path is injectable, as `cores.rs` does.

## Menu structure (Batocera-style, added to ES's MAIN MENU when enabled)

* **SYSTEM SETTINGS**
  * Information
  * Time zone · Sync clock now / Save to RTC
  * Storage: storage device (SD/USB) · Eject a drive · Network shares (CIFS)
  * Video output (MiSTer.ini): mode, PAL/NTSC modes, vsync adjust, scaling, HDR, VRR, HDMI range/DVI, analog output, picture, filters, OSD timeout/video off, boot core
  * Advanced: Services (SSH, FTP, Samba) · Security (root password, Samba password) · MiSTer.ini (alt INI, per-core sections, expert options, sanity check)
* **NETWORK SETTINGS**
  * Information: interfaces, IP, internet status
  * Hostname · MAC address
  * Ethernet: DHCP/static
  * Wi-Fi: enable · networks (scan, connect, forget) · country · hidden network · WPS
* **CONTROLLER & BLUETOOTH SETTINGS**
  * Pair a Bluetooth device · Device list (connect, disconnect, forget, battery) · Forget all
  * Bluetooth options (`bt_auto_disconnect`, `bt_reset_before_pair`)
  * Controller options (INI input group) · "Define buttons in MiSTer menu" (hands over to Main's OSD with F12)
* **UPDATES & DOWNLOADS**
  * Check for updates
  * Databases (enable or disable entries of `downloader.ini`)
  * Start update (wave 6)
  * Linux update (wave 7)
* **SOUND SETTINGS** (ES): System volume maps to the FIFO in MiSTer mode
* **QUIT** (ES): Restart system and Shutdown system map to init signals in MiSTer mode; adds "Restart MiSTer menu"

## Implementation waves

Each wave is parallelizable on disjoint files.

1. **Foundations and read-only** (no writes outside `/tmp`):
   * `mod.rs` (worker, `RootRw`, atomic writer)
   * `info.rs`
   * `ini.rs` parser and table, read-only
   * `net.rs` status and netlink
   * `power.rs`, including the QUIT fix
   * the volume mapping
   * the setting, the feature flag, and the System information page
2. **Settings writers on exFAT only**:
   * MiSTer.ini editor and menus
   * timezone
   * `u-boot.txt` MAC
   * storage list, eject, SD/USB switch
   * `time.rs` (RTC)
3. **Wi-Fi**: the `wpa.rs` client, first-time config, the network menus.
4. **Bluetooth**: `dbus.rs` (with a fuzzed unmarshaller), `bluetooth.rs`,
   pairing GUIs.
5. **Root-filesystem writers and services**: hostname, static IP, services
   on/off and daemon start/stop, root and Samba passwords, CIFS mounts.
6. **Updates**:
   * check (read-only, first);
   * then the file installer **and** Downloader-store compatibility,
     validated by differential tests against Downloader run on a PC with
     its `pc_launcher.py` on the same fixture tree.
7. **Linux image update** (feature `mister-linux-update`, opt-in,
   sacrificial-card testing).

# Open questions for the user

1. **Daemon binaries.** Is exec'ing a daemon or tool binary acceptable?
   This means `wpa_supplicant`, `sshd`, `proftpd`, `smbd`/`nmbd` and
   `smbpasswd`, run directly, never through a script. Without it:
   * Wi-Fi can only be configured when wpa_supplicant is already running
     with a control socket.
   * Services can only be enabled for the next boot.
   * Samba passwords apply only at the next boot.
2. **Downloader coexistence.** Should the native updater:
   * (a) write Downloader's store, so both can be used interchangeably
     (large and fragile);
   * (b) offer only "check for updates" and leave installation to
     Downloader;
   * (c) replace Downloader entirely, with the user never running it
     again?
3. **Linux image and u-boot updates.** In scope at all, given the
   bricking risk and the 64 MiB decompression window? Or only "update
   available" plus instructions?
4. **Settings lost on Linux updates** (root password, SSH/FTP state,
   `ntp.conf`). Should MiSTerStation keep its own copy under
   `/media/fat/misterstation/` and re-apply it after it detects a new
   `/MiSTer.version`? That writes to the read-only root once per Linux
   update.
5. **CIFS at boot.** Mount from MiSTerStation's own `--boot` start (no
   script edit, but only when MiSTerStation autostarts)? Or keep
   `cifs_mount.ini` plus `MOUNT_AT_BOOT` and the existing `user-startup.sh`
   hook managed by the script?
6. **Security defaults.** Should the menus nudge users to change the
   default password `1` and the shared SSH host keys, and to disable
   anonymous FTP write, like `security_fixes.sh` does? Or stay neutral?
7. **Scope of Main's own settings.** Keep joystick and keyboard mapping in
   Main's OSD (hand over with F12), or eventually write `*_v3.map` files?
   The second needs reverse-engineering Main's binary format.

[^main]: Main_MiSTer
[^kernel]: Linux-Kernel_MiSTer
[^image]: Linux_Image_creator_MiSTer
[^release]: MiSTer Linux release 260912
[^distribution]: Distribution_MiSTer
[^scripts]: Scripts_MiSTer
[^downloader]: Downloader_MiSTer
[^update-all]: Update_All_MiSTer
[^mr-fusion]: mr-fusion
[^sd-installer]: SD-Installer-Win64_MiSTer
[^mister-docs]: MiSTer documentation
[^dhcpcd]: dhcpcd 9.4.0
[^bluez]: BlueZ 5.61
[^hostap]: hostap 2.9
[^busybox]: BusyBox 1.33.1 init
[^batocera]: batocera-emulationstation
[^es]: EmulationStation platform.cpp
