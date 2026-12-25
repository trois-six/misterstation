---
type: Porting Notes
title: "MiSTer Wi-Fi and network configuration (wpa.rs, netconfig.rs)"
description: "How MiSTerStation joins Wi-Fi networks and sets a static address, DNS servers and the host name on a MiSTer, without scripts."
tags: [porting, mister, system, network, wifi, wpa_supplicant, dhcpcd, hostname]
status: draft
sources:
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (linux.img: /etc/dhcpcd.conf, /etc/hostname, /etc/hosts, /etc/network/interfaces, /etc/init.d/S41dhcpcd, /sbin/dhcpcd; linux/_wpa_supplicant.conf)" }
  - { id: image, resource: "https://github.com/MiSTer-devel/Linux_Image_creator_MiSTer/tree/f86912bf2b1889489f323874248811864fd45f81", title: "Linux_Image_creator_MiSTer at f86912b (create_img.sh, addon.tar: etc/network/interfaces)" }
  - { id: distribution, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh", title: "Distribution_MiSTer Scripts/wifi.sh v2.3.0" }
  - { id: downloader, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/constants.py", title: "Downloader_MiSTer constants.py (FILE_Linux_user_files)" }
  - { id: hostap, resource: "https://w1.fi/cgit/hostap/tree/?h=hostap_2_9", title: "hostap 2.9 (wpa_supplicant config_file.c, ctrl_iface.c, ctrl_iface_unix.c, src/common/wpa_ctrl.c, src/utils/common.c)" }
  - { id: dhcpcd, resource: "https://github.com/NetworkConfiguration/dhcpcd/tree/v9.4.0/src", title: "dhcpcd 9.4.0 (dhcpcd.c signal handling, defs.h PIDFILE)" }
---

# Scope

The backend of NETWORK SETTINGS: Wi-Fi, and the network files of MiSTer
Linux. It is built on the
[shared parts of the system integration](mister-system.md)[^foundations] and
is not a port of an ES file.

| File | Content |
|---|---|
| `src/app/mister/system/wpa.rs` | wpa_supplicant's control client, its configuration file, the start of the daemon, the Wi-Fi menu's worker (`WifiMonitor`) |
| `src/app/mister/system/netconfig.rs` | `dhcpcd.conf` (static address, gateway, DNS), the host name, the reload of dhcpcd |

Wi-Fi is driven through wpa_supplicant's control socket, and the files are
edited directly: no shell, no script, no `iw`.

# Cost

Nothing is opened, read or started until NETWORK SETTINGS opens.

| State | Cost |
|---|---|
| NETWORK SETTINGS open | one worker (64 KiB of stack), asleep in `poll`, with the control socket, a netlink socket and an `eventfd`; no timer. After each burst of events: three requests of less than 1 KB to the daemon and one network snapshot, under 1 ms |
| A scan | one reply of 2 to 4 KB, kept while the menu is open |
| A network added or forgotten, the country changed | the daemon rewrites its file (about 200 bytes) |
| A static address or a host name | a read-write remount of `/`, one or two atomic writes in `/etc` and the same in `/media/fat/linux/` |

# The Wi-Fi menu's worker

`WifiMonitor` runs all the requests. The menu sends commands, which never
block, and takes the latest state: interface, connection, signal, known
networks, scan results, country, and one-time notices such as a wrong key.
The network status of the whole page (`take_net`) comes from the same
worker, so the page has one thread and one netlink socket.

* It never starts the daemon by itself, only when the user turns Wi-Fi on.
* It wakes on the daemon's events, on the kernel's (a dongle plugged in, an
  address from DHCP) and on commands. The daemon has no event for the signal
  level, which is therefore read with the other events.
* **Closing the menu never waits**: the worker settles a pending connection,
  saves and detaches on its own thread, each request bounded by 2 s.
  `wpa::wait_closed()` joins it before the menu opens again and before a
  reboot, so two sessions never talk to the daemon at once.

## Connection attempts

`SELECT_NETWORK` tries one network and disables all the others in the
daemon's memory. Saved in that state, only one network would be left at the
next boot. So the worker remembers which were enabled:

* **connected**: the others are enabled again, a network of the same name
  replaced by the new one is removed, and the configuration saved;
* **wrong key**: the network just added is removed, the others are enabled
  again;
* **not found**: a notice, and the attempt goes on;
* **the menu closed first**: treated as a success. The network is kept, for
  instance one configured before being in range.

`wifi.sh` does the same[^distribution].

## Turning Wi-Fi on and off

`start` makes sure the daemon runs with a control socket. The first time, it
writes a minimal `/media/fat/linux/wpa_supplicant.conf` in the form of the
release's template[^release]; a configuration without `ctrl_interface` gets
it and the daemon is restarted. The daemon is started with the arguments of
`/etc/network/interfaces`[^image].

`disable` stops the daemon and renames the file to
`wpa_supplicant.conf.disabled`, so `ifup` does not start it at the next
boot. The name `_wpa_supplicant.conf`, MiSTer's template, was rejected: a
Linux update writes its own file there, and the user's networks would be
lost.

# Address, DNS and host name

* `apply_ip_settings` edits only the `static ip_address=`, `static routers=`
  and `static domain_name_servers=` lines of `interface <name>` in
  `/etc/dhcpcd.conf`. The block is appended when missing and removed when
  empty, so going back to DHCP restores the original file byte for byte. The
  previous file is returned, for the menu's "keep these settings?" question.
* `apply_hostname` writes `/etc/hostname` and the `127.0.1.1` line of
  `/etc/hosts`, and calls `sethostname(2)`. A host name starts with a letter
  and does not end with `-`.
* Each file written in `/etc` is copied to `/media/fat/linux/`, from where a
  Linux update puts it back in the new image[^downloader]. The result tells
  the menu when that copy failed, or when the root stayed writable.
* `resolv.conf` is never written: it is a link to a file dhcpcd fills, and a
  copy would replace the link at the next update. Static DNS servers go
  through `dhcpcd.conf`.
* dhcpcd then receives `SIGHUP`, "reload config and rebind"[^dhcpcd]. Its
  pid file is `/var/run/dhcpcd/pid`; the `/var/run/dhcpcd.pid` named in
  `S41dhcpcd` is never written. A process is signalled only when its name is
  `dhcpcd`.

# Formats

From hostap 2.9[^hostap] and dhcpcd 9.4.0[^dhcpcd]:

* Control interface: replies up to 4096 bytes; messages starting with `<`
  that arrive before a reply are events. A reply left over from a request
  that timed out is dropped before the next one.
* SSIDs are printed with `printf_encode` escapes (`\"`, `\\`, `\e`, `\n`,
  `\r`, `\t`, `\xNN`) and written in hexadecimal, so any byte works.
* Keys: a passphrase of 8 to 63 characters from space to `~`, or 64
  hexadecimal digits. Open networks: `key_mgmt NONE`; hidden ones:
  `scan_ssid 1`; WPA3: `key_mgmt WPA-PSK SAE` with `ieee80211w 1`, falling
  back to `WPA-PSK` when the daemon has no SAE.
* `SAVE_CONFIG` fails without `update_config=1`, which the image's own
  configuration lacks: the worker sets it and saves again.
* Country: `SET country <CC>`, two letters but not `ZZ`, as in
  `wifi.sh`[^distribution]; with Wi-Fi off, the `country=` line of the file
  is edited.
* `dhcpcd.conf`: options after `interface`, `ssid` or `profile` belong to
  that block, hence blocks at the end. An address without `/len` gets its
  classful prefix.

# Differences from `wifi.sh`

* WEP and enterprise networks are listed but cannot be joined: only open,
  WPA and WPA3 personal networks can.

# Security

* No key is ever logged: errors name the command without its value.
* Every value is validated before it reaches a file or the daemon (interface
  names, SSID lengths, keys, countries, addresses with the gateway in the
  subnet and at most 3 name servers, host names).
* Keys are stored in clear text in `wpa_supplicant.conf`, as `wifi.sh` and
  the daemon do.

[^foundations]: Porting notes: MiSTer system integration foundations
[^release]: MiSTer Linux release 260912 (linux.img: /etc/dhcpcd.conf, /etc/hostname, /etc/hosts, /etc/network/interfaces, /etc/init.d/S41dhcpcd, /sbin/dhcpcd; linux/_wpa_supplicant.conf)
[^image]: Linux_Image_creator_MiSTer at f86912b (create_img.sh, addon.tar: etc/network/interfaces)
[^distribution]: Distribution_MiSTer Scripts/wifi.sh v2.3.0
[^downloader]: Downloader_MiSTer constants.py (FILE_Linux_user_files)
[^hostap]: hostap 2.9 (wpa_supplicant config_file.c, ctrl_iface.c, ctrl_iface_unix.c, src/common/wpa_ctrl.c, src/utils/common.c)
[^dhcpcd]: dhcpcd 9.4.0 (dhcpcd.c signal handling, defs.h PIDFILE)
