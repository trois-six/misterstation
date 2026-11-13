---
type: Porting Notes
title: "Porting notes: MiSTer Wi-Fi and network configuration (wpa.rs, netconfig.rs)"
description: Native wpa_supplicant control client, first-time Wi-Fi configuration and daemon start, and the static IP, DNS and hostname writers of MiSTer Linux, with their APIs, threads, costs, deviations and what to validate on a DE10-Nano.
tags: [porting, mister, system, network, wifi, wpa_supplicant, dhcpcd, hostname]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-13T12:00:00Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (linux.img: /etc/dhcpcd.conf, /etc/hostname, /etc/hosts, /etc/network/interfaces, /etc/init.d/S41dhcpcd, /sbin/dhcpcd; linux/_wpa_supplicant.conf)" }
  - { id: image, resource: "https://github.com/MiSTer-devel/Linux_Image_creator_MiSTer/tree/f86912bf2b1889489f323874248811864fd45f81", title: "Linux_Image_creator_MiSTer at f86912b (create_img.sh, addon.tar: etc/network/interfaces)" }
  - { id: distribution, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/blob/ab7a78093e95ac61696559a3403204a92a16fa30/Scripts/wifi.sh", title: "Distribution_MiSTer Scripts/wifi.sh v2.3.0" }
  - { id: downloader, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/constants.py", title: "Downloader_MiSTer constants.py (FILE_Linux_user_files)" }
  - { id: hostap, resource: "https://w1.fi/cgit/hostap/tree/?h=hostap_2_9", title: "hostap 2.9 (wpa_supplicant config_file.c, ctrl_iface.c, ctrl_iface_unix.c, src/common/wpa_ctrl.c, src/utils/common.c)" }
  - { id: dhcpcd, resource: "https://github.com/NetworkConfiguration/dhcpcd/tree/v9.4.0/src", title: "dhcpcd 9.4.0 (dhcpcd.c signal handling, defs.h PIDFILE)" }
---

# Scope

Waves 3 (Wi-Fi) and the network part of wave 5 (root file system
writers) of the [system integration study](../research/mister-system.md)[^study],
on top of the [foundations](mister-system.md)[^foundations]. No
GUI: these are the backend APIs the network menus will call. Not ES files.

| File | Content |
|---|---|
| `src/app/mister/system/wpa.rs` | wpa_supplicant control client (`WpaCtrl`, `WpaRequest`), reply and event parsers, configuration file helpers, daemon start (`start`, `disable`), the Wi-Fi menu's worker (`WifiMonitor`) |
| `src/app/mister/system/netconfig.rs` | `dhcpcd.conf` editor (static IP, gateway, DNS), hostname and `hosts`, the writers (`apply_ip_settings`, `restore_dhcpcd_conf`, `apply_hostname`), dhcpcd reload, the `SystemOps` trait shared with `wpa.rs` |
| `tests/fixtures/mister-system/` | `dhcpcd.conf`, `hostname`, `hosts`, `etc-wpa_supplicant.conf` (from `linux.img` of release 260912), `_wpa_supplicant.conf` (the release's template), `wpa-*.txt` (control interface replies) |

`net.rs` (status, netlink) needed no addition: the Wi-Fi worker reuses
`NetlinkSocket`.

# Gating and cost

Feature `mister-system`, like the foundations. Nothing is opened, read,
spawned or allocated until a network menu calls these APIs.

| State | Threads | fds | Timers | Reads | SD writes |
|---|---|---|---|---|---|
| No network menu open | 0 | 0 | 0 | 0 | 0 |
| Wi-Fi menu open (`WifiMonitor`) | 1 worker, 64 KiB stack, asleep in `poll` (the only one of NETWORK SETTINGS) | control socket (4 KiB reply buffer), `eventfd`, netlink socket (8 KiB) | 0 | on open and after each burst of daemon or kernel events: `STATUS`, `LIST_NETWORKS`, `SIGNAL_POLL` (under 1 KB each, RAM), one `readdir` of `/sys/class/net`, the 200-byte configuration once; on open and after each burst of kernel events, the network status snapshot of NETWORK SETTINGS (`net::snapshot`, under 1 ms) | 0 |
| A scan | same | same | 0 | one `SCAN_RESULTS` (2 to 4 KB), parsed into a `Vec` kept while the menu is open | 0 |
| A network added, forgotten, or the country changed | same | same | 0 | | one `SAVE_CONFIG` (the daemon rewrites the 200-byte file: `.tmp` + `rename`) |
| Wi-Fi turned on the first time | same | same | 0 | | the first configuration (about 60 bytes), atomically; one `fork`/`exec` of `/usr/sbin/wpa_supplicant` |
| Static IP or hostname applied | the menu's worker | 0 | 0 | `dhcpcd.conf` (1.4 KB) or `hostname` + `hosts` | read-write remount of `/` (two `mount(2)` and a `sync`), 1 or 2 atomic writes in `/etc`, the same in `/media/fat/linux/`; one `SIGHUP` |

Measured or estimated time: requests to the daemon take well under a
millisecond (Unix datagrams, estimate); a static IP change is about 10 to
100 ms (remount, two `fsync`s on the SD card, estimate); starting the
daemon about 100 ms (estimate). No new crate; estimated code size +25 to
40 KB of armv7 code (the study budgets the wpa client within its
+150 to 250 KB total).

# APIs for the menus

## Wi-Fi menu: `WifiMonitor`

* `WifiMonitor::start(roots, ops, waker)`, on the GUI thread when the menu
  is pushed (opens the `eventfd` and the netlink socket, spawns the worker,
  returns at once). The worker connects to a running daemon and posts a
  first `WifiState`; it **never starts the daemon by itself**.
* `monitor.send(WifiCommand)`, from the GUI thread, never blocks: the
  command is queued (at most 32) and the worker woken through its
  `eventfd`. Commands: `Refresh`, `Scan`, `Enable { country }`, `Disable`,
  `Add(NewNetwork)`, `Connect(id)`, `Forget(id)`, `SetCountry(code)`,
  `Disconnect`, `Reconnect`.
* `monitor.take_net()`: the latest network status (`net::NetStatus`) of
  NETWORK SETTINGS, a first snapshot when the worker starts, then one
  after each burst of rtnetlink events. The worker already sleeps on the
  netlink socket for the Wi-Fi rows, so the screen has one thread and one
  netlink socket (it had a second worker, `NetMonitor`, with its own
  socket, for the same events).
* `monitor.take()` in the GUI's `update()`: the latest `WifiState`
  (interface, enabled at boot, daemon running, `Status`, `Signal`,
  configured networks, scan results, scanning, country, notices). Latest
  value wins; `notices` carries the last 8 one-time messages
  (`Connected`, `WrongKey`, `NotFound`, `AssocRejected`, `ScanFailed`,
  `NoInterface`, `Failed { action, error }`) numbered by `seq`, so the menu
  shows each once with `state.notices_after(last_seen)`.
* Dropping the monitor stops the worker without waiting for it
  (`Worker::stop_detached`): on its own thread, a pending connection
  attempt is settled (see below), unsaved changes are saved and the
  connection is detached, each request bounded by 2 s. Closing NETWORK
  SETTINGS therefore never blocks the UI thread, even when
  `wpa_supplicant` hangs. The closing thread is kept in `wpa::CLOSING`;
  `wpa::wait_closed()` joins it, and runs before a new `WifiMonitor`
  starts (two sessions never talk to the daemon at once, and the new one
  sees what the old one saved) and before a reboot or power-off
  (`mister::power`). Everything the closing worker uses is its own (the
  session, its sockets, the queue's `Arc`, the shared root write lock);
  its last posts reach no menu (the menu's pump key is gone).
* The worker sleeps in `poll` on the attached control socket (events),
  the command `eventfd` and the netlink socket (a dongle plugged in: `ifup`
  starts the daemon and the worker connects to it; an address from DHCP:
  `STATUS` shows it). It never wakes on a timer. The signal level is read
  on each event and on `Refresh` (the daemon has no signal event without
  `SIGNAL_MONITOR`).

Helpers for the menu: `strongest_per_ssid(&state.scan)` (one entry per
visible SSID, strongest first), `ScanResult::security()` (`Open`, `Psk {
sae }`, `Sae`, `Wep`, `Enterprise`, `Owe`; `is_supported()`,
`needs_key()`), `signal_quality(dBm)` (0 to 100), `NetworkKey::parse(text)`
(64 hex digits: raw PSK, else an 8 to 63 character passphrase),
`NewNetwork::for_scan_result(&result, key)`, `normalize_country`.

## Connection attempts

`Add` and `Connect` use `SELECT_NETWORK`, which disables every other
network in the daemon's memory. Saving in that state would keep only one
network enabled at the next boot, so the worker remembers the attempt:

* before: the networks enabled at that moment, and, for `Add`, the
  networks with the same SSID (the new one replaces them);
* `CTRL-EVENT-CONNECTED`: the replaced networks are removed, the others
  re-enabled with `ENABLE_NETWORK <id> no-connect`, then `SAVE_CONFIG`;
* `CTRL-EVENT-SSID-TEMP-DISABLED reason=WRONG_KEY`: an added network is
  removed again (the replaced one stays), the others re-enabled; nothing
  to save;
* `CTRL-EVENT-NETWORK-NOT-FOUND`: one `NotFound` notice; the attempt
  continues;
* the menu closes first: settled as a success (an added network is kept,
  for instance one configured before being in range).

`wifi.sh` does the same re-enabling (`WPA_REENABLE_IDS`)[^distribution].

## Synchronous functions (`wpa.rs`)

For other callers (system information, a boot-time re-apply), all
blocking and meant for a worker:

* `start(roots, ops, iface, country)`: makes sure the daemon runs with a
  control socket and returns a connection. Steps: the configuration saved
  when Wi-Fi was turned off is renamed back, else the first configuration
  is written atomically (`ctrl_interface=/run/wpa_supplicant`,
  `update_config=1`, `country=<CC>` when known: the template's and
  `wifi.sh`'s form[^release][^distribution]); a configuration without
  `ctrl_interface` gets it (inserted after the leading globals) and the
  daemon then running without a socket is stopped (`SIGTERM` to the pid of
  `/run/wpa_supplicant.<if>.pid` when `/proc/<pid>/comm` is
  `wpa_supplicant`, waited for with a `pidfd`, at most 3 s); when the
  socket does not answer `PING`, `/usr/sbin/wpa_supplicant` is exec'ed
  (no shell) with `/etc/network/interfaces`' arguments, `-s -B -P
  /run/wpa_supplicant.<if>.pid -i <if> -D nl80211,wext -c
  /media/fat/linux/wpa_supplicant.conf`[^image]. `-B` returns once the
  socket exists.
* `disable(roots, ctrl)`: `TERMINATE`, then the configuration renamed to
  `wpa_supplicant.conf.disabled` so `ifup` does not start the daemon at the
  next boot.
* `connect(roots, iface)`, `wireless_interfaces(roots)`,
  `set_country_in_file(roots, code)` (Wi-Fi off), `read_config`,
  `parse_config` (`ConfSummary`: `ctrl_interface`, `update_config`,
  `country`, network count), `set_global`.
* `WpaCtrl::open(socket)` and the `WpaRequest` commands: `ping`, `scan`
  (`FAIL-BUSY` is not an error), `scan_results`, `list_networks`,
  `status`, `signal_poll`, `add_network` (all `SET_NETWORK`s; a refused
  value removes the half-made network), `select_network`,
  `enable_network`, `remove_network`, `disconnect`, `reconnect`,
  `set_country`, `country`, `save_config`, `terminate`; `attach`,
  `detach`, `read_events`; `parse_event` for `CTRL-EVENT-*`.

## Network settings (`netconfig.rs`)

All blocking, on the network menu's worker:

* `read_ip_settings(roots, iface)` → `IpSettings { address, gateway, dns
  }` (address `None`: DHCP). `IpSettings::validate()` is also called by
  the writers.
* `apply_ip_settings(roots, ops, iface, &settings)` → `IpApplied {
  applied, previous }`: re-reads `/etc/dhcpcd.conf`, edits only the
  `static ip_address=`, `static routers=` and `static
  domain_name_servers=` lines of `interface <iface>` (a block is appended
  when missing, removed when it becomes empty, so going back to DHCP
  restores the original file), writes `/etc/dhcpcd.conf` inside one
  read-write window of `/`, then `/media/fat/linux/dhcpcd.conf`, then
  sends dhcpcd `SIGHUP`. Nothing is written when the values are already
  there. `previous` is the old file for the menu's "keep these settings?"
  revert: `restore_dhcpcd_conf(roots, ops, &previous)`.
* `apply_hostname(roots, ops, name)`: validates the name, writes
  `/etc/hostname` and the `127.0.1.1` line of `/etc/hosts` (other entries
  and aliases kept) in one read-write window, then their
  `/media/fat/linux/` copies, `sethostname(2)`, dhcpcd `SIGHUP` (the
  DHCP server learns the name through dhcpcd's `hostname` option).
  `current_hostname(roots)`.
* `Applied { changed, persisted_for_updates, root_left_writable,
  dhcpcd_reloaded }`: `root_left_writable` reports a refused read-only
  remount (`EBUSY`), `persisted_for_updates` false means the
  `/media/fat/linux/` copy failed (the change is live but a Linux update
  will undo it).
* `SystemOps`: `root_rw` (the services' `RootGuard` from `SystemRoot`, the same
  guard as the service writers'), `kill`, `terminate`, `set_hostname`, `run`
  (kept apart from the services' `Exec`: the daemons keep MiSTerStation's
  environment and session); `RealSystem` is the real one, tests
  use a fake (fake mount, recorded calls, a fake daemon started by `run`).

# MiSTer behaviors reproduced

* Persistence: `/media/fat/linux/wpa_supplicant.conf` (exFAT) is the only
  Wi-Fi file; Downloader's Linux updater copies `/media/fat/linux/{hostname,
  hosts, dhcpcd.conf}` back into each new image (`FILE_Linux_user_files`)[^downloader],
  so each `/etc` write is mirrored there. `resolv.conf` is not written:
  `/etc/resolv.conf` is a link to `/tmp/resolv.conf` that dhcpcd fills,
  and a copy would replace the link at the next update; static DNS goes
  through `static domain_name_servers=`.
* dhcpcd 9.4.0: `SIGHUP` is "reload config and rebind"[^dhcpcd]. Its pid
  file in master mode is `/var/run/dhcpcd/pid` (`PIDFILE` `RUNDIR
  "/%s%s%spid"` with empty names; the string is in `/sbin/dhcpcd` of the
  release)[^release]. The pid is signalled only when `/proc/<pid>/comm` is
  `dhcpcd`.
* Release `dhcpcd.conf`: dhcpcd's sample with `hostname` and `clientid`
  enabled by `create_img.sh`[^image]; the editor keeps every other line.
  dhcpcd reads options after `interface`, `ssid` or `profile` as part of
  that block, hence blocks at the end. An `ip_address` without `/len`
  reads with its classful prefix, as dhcpcd does.
* Control interface (hostap 2.9)[^hostap]: client socket bound before
  `connect` (here an abstract address, `wpa_ctrl.c` uses
  `/tmp/wpa_ctrl_<pid>-<n>`); replies up to 4096 bytes; while waiting for
  a reply, messages starting with `<` are events (`wpa_ctrl_request`);
  10 s reply timeout. Replies left over from a timed-out request are
  dropped before the next request.
* SSIDs: printed with `printf_encode` (`\"`, `\\`, `\e`, `\n`, `\r`, `\t`,
  `\xNN`), read back with `printf_decode` (also `\xN` and octal); written
  as hexadecimal (`SET_NETWORK <id> ssid <hex>`), like `wifi.sh`, so any
  byte works.
* Keys: `psk "<passphrase>"` (8 to 63 characters from space to `~`; the
  daemon finds the closing quote with `strrchr` and its file reader keeps
  `#` before the last quote, so quotes and `#` round-trip), or the raw PSK
  in hexadecimal. Open networks: `key_mgmt NONE`; hidden: `scan_ssid 1`;
  WPA3 offered by the scan: `key_mgmt WPA-PSK SAE` and `ieee80211w 1`,
  falling back to `WPA-PSK` when the daemon has no SAE.
* `SAVE_CONFIG` fails without `update_config=1` (the image's own
  `/etc/wpa_supplicant.conf` has none): the worker sets it with `SET
  update_config 1` and saves again.
* Country: `SET country <CC>` (the daemon sends the regulatory hint to the
  kernel, no `iw`), saved by `SAVE_CONFIG`; with Wi-Fi off, the `country=`
  line of the file is edited directly. Codes as `wifi.sh` accepts them
  (two letters, not `ZZ`)[^distribution].
* Configuration reading follows `wpa_config_get_line` (leading blanks,
  `#` comments outside the last quoted string, trailing blanks) and the
  `DIR=<dir> GROUP=<group>` form of `ctrl_interface`.

# Deviations from the study

* **Turned-off configuration name.** The study proposed renaming the file
  to `_wpa_supplicant.conf`. The release ships a template under that name
  and a Linux update copies `files/linux/*` over `/media/fat/linux/`, so
  the user's networks would be lost; `wpa_supplicant.conf.disabled` is
  used instead.
* **dhcpcd pid file.** The study named `/var/run/dhcpcd.pid` (the `-p` of
  `S41dhcpcd`, which is only `start-stop-daemon`'s and is never written);
  dhcpcd's own is `/var/run/dhcpcd/pid`.
* **Hostnames** must start with a letter and not end with `-` (the study's
  rule plus RFC 952's trailing hyphen).
* **WEP** networks (offered by `wifi.sh`) are listed but cannot be added:
  the menus only join open, WPA and WPA3 personal networks.

# Security

* No key is ever logged or printed: `NetworkKey`'s `Debug` is redacted,
  errors keep `SET_NETWORK <id> <name>` without the value.
* Every value is validated before it reaches a file or the daemon:
  interface names (`[A-Za-z0-9_.-]`, 15 characters), SSID length, key
  alphabet, country codes, IPv4 addresses (unicast, gateway in the subnet,
  at most 3 name servers), hostnames. No shell is ever involved.
* Keys are stored in clear text in `wpa_supplicant.conf`, as `wifi.sh` and
  the daemon do.

# Tests

32 unit tests (14 in `netconfig.rs`, 18 in `wpa.rs`), run on the host and
under `qemu-arm`:

* the release's `dhcpcd.conf`, `hostname`, `hosts`, `/etc/wpa_supplicant.conf`
  (read from `linux.img` of release 260912 with `debugfs`) and
  `_wpa_supplicant.conf` as fixtures; DHCP → static → DHCP gives the
  original file byte for byte;
* the control interface replies (`wpa-*.txt`) are written in the hostap
  2.9 format from its sources, **not recorded on a device**;
* a fake wpa_supplicant on a real Unix datagram socket (fake roots):
  request/reply, events before and after replies, timeouts, a daemon gone,
  each `SET_NETWORK`, the `update_config` retry, first-time start through a
  fake `exec`, restart of a daemon without socket, the menu worker end to
  end (status, scan by event, add with replace, wrong key, attempt pending
  at close, enable and disable, no adapter);
* the writers on a fake root with a fake mount: read-write window,
  `/media/fat/linux/` copies, `SIGHUP` only to a live dhcpcd, busy root,
  missing copy directory, nothing written for invalid values.

To validate on a DE10-Nano:

* the abstract-address reply path of the control socket;
* `ATTACH` events on scan, association, wrong key (`rtw88`, `rtw89`,
  `mt76`, `rtl8192cu` dongles), `SET country` without `iw`
  (`CTRL-EVENT-REGDOM-CHANGE`);
* `SAVE_CONFIG` on exFAT, and `ENABLE_NETWORK <id> no-connect` (2.9);
* the daemon started by MiSTerStation, then the dongle unplugged and
  plugged back (`ifdown`/`ifup` from udev while it was not started by
  `ifup`);
* the netlink wake-up when `ifup` starts the daemon on a hot-plugged dongle
  (the socket appears a few milliseconds after the link is up; the next
  link event, at association, connects the worker);
* dhcpcd `SIGHUP` re-applying a static address and DNS on `eth0` and
  `wlan0`, the new hostname announced, the copies surviving a Linux update.

[^study]: Native MiSTer Linux system integration
[^foundations]: Porting notes: MiSTer system integration foundations
[^release]: MiSTer Linux release 260912
[^image]: Linux_Image_creator_MiSTer
[^distribution]: Distribution_MiSTer Scripts/wifi.sh
[^downloader]: Downloader_MiSTer constants.py
[^hostap]: hostap 2.9
[^dhcpcd]: dhcpcd 9.4.0
