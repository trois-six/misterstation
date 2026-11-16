---
type: Porting Notes
title: "Porting notes: MiSTer services, security, network shares and persistence (src/app/mister/system)"
description: Backend APIs of the MiSTer system menus for SSH, FTP and Samba, the root and Samba passwords, the neutral security page, CIFS shares from cifs_mount.ini and the settings re-applied after Linux updates (wave 5 of the system integration, without the network configuration).
tags: [porting, mister, system, services, ssh, ftp, samba, security, cifs, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-16T13:08:46Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: scripts, resource: "https://github.com/MiSTer-devel/Scripts_MiSTer/tree/5005d03c43758b1a2cce61ae1a8c1d38b1fe34fa", title: "Scripts_MiSTer at 5005d03 (ssh_on/off.sh, ftp_on/off.sh, samba_on/off.sh, firewall_on.sh, security_fixes.sh, cifs_mount.sh 2.2.5, cifs_umount.sh 2.2.2)" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (linux.img: /etc/init.d, /etc/shadow, /etc/proftpd.conf, /etc/ntp.conf, /etc/ssh; linux/_samba.sh)" }
  - { id: busybox, resource: "https://github.com/mirror/busybox/blob/1_33_1/util-linux/mount.c", title: "BusyBox 1.33.1 mount.c (CIFS unc=, prefixpath=, ip= options; generic mount flags)" }
  - { id: cifs, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/smb/client/fs_context.c", title: "Linux 6.18 SMB client mount options (password comma escaping)" }
  - { id: shacrypt, resource: "https://www.akkadia.org/drepper/SHA-crypt.txt", title: "Unix crypt using SHA-256 and SHA-512 (Ulrich Drepper)" }
  - { id: keygen, resource: "https://man.openbsd.org/ssh-keygen.1", title: "ssh-keygen(1) (-A, -f prefix)" }
  - { id: perf-baseline, resource: /research/performance-baseline.md, title: "Performance baseline (wave 6, phase A)" }
  - { id: proc-array, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/proc/array.c", title: "Linux 6.18 fs/proc/array.c (proc_task_name, do_task_stat)" }
---

# Scope

Wave 5 of the [system integration study](../research/mister-system.md)[^study],
without the network configuration (hostname, static IP, DNS, MAC), which
has its own notes. The owner's decisions apply[^decisions]: services are
started and stopped by running their own binaries, never a script;
settings lost by Linux updates are copied under `/media/fat/linux/` and
re-applied at boot; CIFS shares are mounted by MiSTerStation from the
existing `cifs_mount.ini`; the security page is neutral and disabling SSH
asks for confirmation.

No GUI yet: these are the APIs the menus of a later wave call. They build
on the [foundations](mister-system.md)[^foundations] (`Roots`,
`RootRw`, the atomic writer, `net`, `info`).

| File | Content |
|---|---|
| `services.rs` | the environment (`Host`, `RootWriter`, `Exec`, `Job`), `/proc` scan, SSH/FTP/Samba on/off at boot and start/stop now, firewall rule edits, NTP servers |
| `security.rs` | SHA-crypt (`$5$`/`$6$`), `/etc/shadow`, Samba password, SSH host keys, anonymous FTP, the security status |
| `cifs.rs` | `cifs_mount.ini`, mount table, `mount(2)` arguments, mount/unmount as the scripts do, boot mount, status |
| `persist.rs` | the saved copy under `/media/fat/linux/`, its re-application after a Linux update, the boot tasks |

# Gating and cost

Everything is in the `mister-system` feature with the foundations, and the
menus only exist when `system::enabled()`. Nothing here runs by itself:

| State | Threads | Reads | Writes |
|---|---|---|---|
| Setting off, or no menu open | 0 | 0 | 0 |
| First start after boot, nothing ever saved | 1 short `Job` | one failed open of `misterstation.conf` (plus `cifs_mount.ini` when it exists) | `/run/misterstation.started` (tmpfs) |
| First start after boot, settings saved | 1 short `Job` | `misterstation.conf` (under 200 B), `/MiSTer.version` (6 B), and only for the saved items `/etc/shadow`, two `stat`s, both `ntp.conf`, `/etc/proftpd.conf` (about 3 KB; plus one `/proc` scan when it is fixed again) | only what differs |
| Services or security page open | the menu's worker | about 100 `/proc/<pid>/comm` (RAM, one read each) and the `stat` of the daemons found, a few `stat`s, `/etc/shadow`, `samba.sh`, 4 host `.pub` keys, `proftpd.conf`; one SHA-crypt of `1` (5000 SHA-256 rounds, tens of ms, estimate) the first time, then only when root's hash changed | 0 |
| Network shares page open | the menu's worker | `/proc/self/mounts` (1 to 2 KB), `cifs_mount.ini`, `/proc/filesystems`, `user-startup.sh` | 0 |
| User applies a change | a `Job` | the target file again | one atomic write per file; a root read-write window only for `/etc` |

Binary size: SHA-256/512 and the random salt come from `ring`, already
linked through ureq's rustls; it is now also a direct dependency
(`default-features = false`), which adds no code. SHA-crypt is about 100
lines here instead of the `sha-crypt` crate (+48 KB measured by the
study). Nothing calls these modules yet, so the ARM build does not contain
them (LTO); once the menus call everything, the estimate is +40 to 70 KB
of armv7 code.

# Performance (wave 6)

Group I of the [performance baseline](../research/performance-baseline.md)[^perf-baseline];
the results are the same as before (tests compare both ways).

* **Process scans read `comm`, not `stat`** (`services::processes_named`,
  `for_each_process`). Finding the daemons read and parsed every
  `/proc/<pid>/stat` (about 250 bytes the kernel builds from many task
  fields; `read_to_string`: open, `statx`, four reads, close: 7 system
  calls and 2 allocations per process). Now each `/proc/<pid>/comm` is
  read once into a stack buffer (open, read, close) and `stat` is read
  only for the processes whose name matches, for their parent pid. Both
  files print the same name (`proc_task_name` without escaping)[^proc-array], and the
  name is checked again in `stat`. `any_process_named` (whether one
  runs) stops at the first match. In the `mister-menus` scenario (three
  scans, SERVICES, SECURITY and DATE & TIME, of about 900 processes on
  the PC): system calls on `/proc/<pid>/*` 17,469 -> 8,113 (`statx`
  2,491 -> 0, reads 9,958 -> 2,703), bytes read 202 KB -> 30 KB, and no
  allocation per process. DE10-Nano (about 100 processes): about 400
  system calls and 200 allocations fewer per SERVICES or SECURITY
  opening and per service toggle (1-3 ms, estimate).
* **`ntpd_running` uses `ntpd`'s pid file** (`time.rs`): `S49ntp` starts
  `ntpd -p /var/run/ntpd.pid`; when the pid in it is an `ntpd` (its
  `comm`), two small reads answer; otherwise (no file, stale pid, an
  `ntpd` started otherwise) the `comm` scan runs as before. DATE & TIME
  then reads 2 files instead of about 100 when ntpd runs (the usual
  case).
* **The default root password check is remembered**
  (`security::verify_default_root_password`): SHA-crypt of `1` against
  root's hash (5,000 SHA-256 rounds, tens of ms on the DE10-Nano,
  estimate) ran at every SECURITY opening; the answer is kept for the
  last hash seen (one entry, about 60 bytes, only once SECURITY was
  opened), so it runs again only when the hash changes.
* Reviewed, unchanged: the stop wait (`terminate`) probes
  `/proc/<pid>` every 50 ms for at most 3 s on a `Job` while a service
  stops (bounded, on its own thread); `reload_sshd` and `restart_ntpd`
  already try the pid files first.

# Environment and threads

* `Host { roots, root, exec, mounts }`: `Host::system()` is the real
  system; tests build one on a fake tree. Every path goes through
  `Roots::map`.
* `RootWriter`: `SystemRoot` is the shared, reference-counted
  `root_rw::acquire_root()`, so menus and the network agent's writers
  never remount the root under each other. `Host::with_root(f)` holds it
  for the time of `f`; a failed read-only remount afterwards is logged,
  not an error of the change.
* `Exec`: `SystemExec` runs a binary by its absolute path, never a shell:
  `setsid`, working directory `/`, `PATH=/sbin:/usr/sbin:/bin:/usr/bin`
  (BusyBox init's) and nothing else in the environment, standard input
  from `Cmd::stdin` or `/dev/null`, output to `/dev/null` unless
  captured, umask 022 or the one asked (077 for `sshd`/`ssh-keygen`, as
  `S50sshd`), every descriptor above 2 marked close-on-exec
  (`close_range(CLOSE_RANGE_CLOEXEC)`, else `fcntl`): the child's set-up
  between `fork` and `exec` is `core::sys::process::daemon_child_on_exec`,
  the only `pre_exec` of the program, which makes only async-signal-safe
  system calls. Daemons fork, so `run` returns when their first process
  exits. Signals go through `core::sys::process::kill` (rustix).
* `MountSys`: `mount(2)` (a bind mount with no type and no data, as
  before), `umount2(2)` (both through `rustix`), `getaddrinfo` (IPv4), a TCP probe
  of ports 445/139, and `wait_network` (an rtnetlink socket and `poll`,
  no timer).
* `Job<T>`: a one-shot thread (`misterstation-<name>`, 128 KiB stack: process
  starts and musl's resolver need more than a worker's 64 KiB), a result
  slot read with `take()` in `update()`, and the menu's `Waker`. Dropping
  it does not wait: a `mount(2)` on an unreachable server cannot be
  interrupted, and popping a menu must not block the GUI.

Every function of these modules blocks; menus call them from a `Job` or
their worker, never on the GUI thread.

# APIs for the menus

## Services (`services.rs`)

* `states(&roots)` → `Vec<ServiceState>` for SSH, FTP, Samba (one `/proc`
  scan): `installed` (daemon binary), `boot_script` (`Enabled` `S..`,
  `Disabled` `_S..`, `Missing`), `enabled_at_boot` (Samba also needs
  `samba.sh`), `processes`.
* `set(host, service, on, confirmed)`: what `*_on.sh`/`*_off.sh` do.
  `set_enabled_at_boot`, `start`, `stop` separately.
* `needs_confirmation(service, on)`: true for SSH off; without
  `confirmed`, `set`, `set_enabled_at_boot` and `stop` return
  `ServiceError::ConfirmationRequired` and change nothing.
* `ntp_servers(&roots)`, `set_ntp_servers(host, &[..])` (validated names,
  `server <name> iburst` lines replacing the `server`/`pool` lines where
  the first one was), `restart_ntpd`. SYSTEM SETTINGS > DATE & TIME >
  NTP SERVERS edits them (see the [menus notes](mister-system-menus.md)).
* SSH and FTP at boot and the NTP servers are saved for Linux updates
  (`persist`); Samba lives on the SD card already.

## Security (`security.rs`)

* `status(&roots)` → `SecurityStatus { root_password, samba_password,
  host_keys, anonymous_ftp, services }`, with `PasswordCheck` `Default`
  (still `1`), `Changed`, `Empty`, `Unknown`.
* `set_root_password(host, pw)` (1 to 128 characters, no control
  character), `set_samba_password(host, pw)`, `regenerate_host_keys(host)`,
  `disable_anonymous_ftp_write(host)` (saved for Linux updates, see
  below).
* `sha_crypt`, `hash_password`, `verify`, `fingerprint` are public for
  tests and other callers.

## Network shares (`cifs.rs`)

* `status(&roots)` → `CifsStatus { config, ini_found, kernel_support,
  mounts, script_boot_mount }`, `mounted(&roots)`. NETWORK SHARES' UNMOUNT ALL runs `unmount_all`.
* `CifsConfig::load/parse/get/set/save`: the raw values of the 22 keys;
  `save` rewrites only the changed keys as `KEY="value"` on the line that
  set them, or appends them.
* `mount_shares(host, &config, boot)`, `unmount_shares(host, &config)`,
  `unmount_all(host)` → `MountReport { mounted, already, failed, ok }`
  (for an unmount, `mounted` lists what was unmounted); errors before any
  mount are `CifsError`.
* `mount_at_boot(host)`: the boot mount, `None` when not asked or when the
  script's own boot entry does it.

## Persistence and boot (`persist.rs`)

* `Job` keeps its result for one `take`; its unused `is_done` flag was
  removed (2026-11-16 review, DEAD-6).
* `start_boot_tasks(waker)`: on the first start since boot
  (`/run/misterstation.started`), a `Job` runs `reconcile` then
  `cifs::mount_at_boot`. `BootReport::shares_mounted()` tells the app to
  reload its game lists, built before the shares were there.
* `reconcile(host)`: see below. `record_service`, `record_root_hash`,
  `record_ntp` are called by the setters above.

# MiSTer behaviors reproduced

## Services

From `ssh_on.sh`, `ssh_off.sh`, `ftp_on.sh`, `ftp_off.sh`, `samba_on.sh`,
`samba_off.sh`[^scripts] and the image's init scripts[^release]:

* On at boot is the init script's name: `S50sshd`, `S50proftpd`, `S91smb`
  versus `_S...`, renamed on the root remounted read-write only when it
  was read-only. Samba also renames `samba.sh` ↔ `_samba.sh` on the SD
  card (`S91smb` exits without `samba.sh`).
* When `/media/fat/linux/iptables.up.rules` exists, the lines containing
  `--dport <port> ` (22; 21; 137, 138, 139, 445) are uncommented by
  removing one leading `#`, or commented by making their leading `#`s a
  single one (the scripts' `sed`). When the firewall hook
  `/etc/network/if-pre-up.d/iptables` exists, its effect is reproduced:
  `/usr/sbin/iptables-restore` with the rules on its standard input.
* On: rename, rules, start. Off: stop, rename, rules.
* Start, as the init scripts: SSH needs `/usr/bin/ssh-keygen`, runs
  `ssh-keygen -A` only when a host key is missing (root read-write), then
  `/usr/sbin/sshd`, umask 077, and creates `/var/lock/sshd`; FTP creates
  `/var/run/proftpd` and `/var/log/wtmp`, then runs `/usr/sbin/proftpd`
  (a non-zero status is a failure); Samba needs `/etc/samba/smb.conf`,
  creates its run directories, runs `smbd -D` and `nmbd -D`, then what
  `samba.sh` does: `smbpasswd -a -s <SAMBA_USER>` with the password twice
  on its standard input. Daemons already running are left alone.
* Stop: every process whose `comm` is the daemon's (`killall sshd` also
  ends the SSH sessions), then up to 3 s for them to exit.
* NTP restart as `S49ntp`: the pid of `/var/run/ntpd.pid` (else any
  `ntpd`), then `/usr/sbin/ntpd -g -p /var/run/ntpd.pid`.

## Security

From `security_fixes.sh`[^scripts] and release 260912[^release]:

* The default password check hashes `1` with the stored setting and
  compares (`openssl passwd -5 -salt`). SHA-crypt follows Drepper's
  specification[^shacrypt]: 16-character salts, `rounds=` clamped to
  1000..=999999999 and written back when given; checked against the
  specification's vectors and the image's own root hash.
* `/etc/shadow`: only root's second field changes; the file must have 9
  fields per line and a root line; the old file is written to
  `/etc/shadow-` first, both mode 0600, atomically. The new hash is
  `$5$` with a random salt from the system generator, verified before
  writing. The last-change field is kept: with no clock (1970), `passwd`
  writes day 0, which means "must change".
* Shared host keys: the SHA-256 fingerprints of the four keys of the
  image (RSA `eDrKAiW7…`, as `security_fixes.sh` checks, plus ECDSA,
  ED25519, DSA). Regeneration runs `ssh-keygen -A -f <prefix>`[^keygen]
  into `/etc/ssh/.misterstation-keygen/etc/ssh`, then renames each new
  key over the old one and removes the old keys of other types (the
  shared DSA key), then sends `SIGHUP` to the listening `sshd` (its pid
  file, else the `sshd` whose parent is init).
* Anonymous FTP: the image's `proftpd.conf` lets anonymous users write
  (`<Limit WRITE> AllowAll` in `<Anonymous ~ftp>`). The fix turns those
  `AllowAll` into `DenyAll`, keeping anonymous read and the server-wide
  limits, then `SIGHUP`s the `proftpd` master. The choice is saved for
  Linux updates (`anonymous_ftp_write=deny`).
* Samba password: the last `SAMBA_PASS=` line of `samba.sh` (else
  `_samba.sh`), read as a shell word (quotes, escapes; a `$` expansion
  makes it unknown). Writing replaces that line with
  `SAMBA_PASS='<password>'`, indentation kept, and runs `smbpasswd` when
  `smbd` is running. Passwords are limited to printable ASCII without
  spaces, quotes, backslash, dollar, backquote, `*`, `?` or `[`: the
  image's `samba.sh` passes the value through an unquoted
  `echo $SAMBA_PASS`.

## Network shares

From `cifs_mount.sh` 2.2.5 and `cifs_umount.sh` 2.2.2[^scripts], and
BusyBox `mount`[^busybox]:

* INI parsing (`load_cifs_ini`): `KEY=value` lines, key and value trimmed
  of spaces and tabs, a trailing CR dropped, `#` keys and unknown keys
  skipped, a value starting with `"` or `'` cut at the next same quote
  (text after it ignored), the last assignment wins. Booleans are true
  only for exactly `true`; numbers fall back to the default unless all
  digits. Defaults are the scripts': share `MiSTer`, `LOCAL_DIR=cifs`,
  `BASE_PATH=/media/fat`, `SINGLE_CIFS_CONNECTION=true`, special
  directories `config|linux|System Volume Information`, timeouts 45, 30,
  5 and 60 s, `RESTART_NTP_AFTER_BOOT_MOUNT=auto`,
  `LAZY_UNMOUNT_ON_BUSY=true`.
* Options: `sec=none` without a user, else `username=`, `password=`,
  `domain=`; then `ADDITIONAL_MOUNT_OPTIONS`. As BusyBox, generic options
  (`ro`, `noatime`, `sync`...) become `mount(2)` flags, `defaults`, `auto`,
  `_netdev`... are dropped, the others are passed on, followed by
  `unc=\\<host>\<share>`, `prefixpath=<dir>` for a deeper source, and
  `ip=<address>` unless given.
* Server: an IPv4 literal (the script's regular expression) is used as
  is; a name goes to `getaddrinfo`, then `nmblookup` with the firewall
  opened for UDP from port 137 (`iptables -C`, `-I`, then `-D`) when
  `iptables -L` works. `WAIT_FOR_SERVER` (forced at boot) retries each
  second up to `SERVER_WAIT_TIMEOUT_SECONDS` (0: no limit).
* Targets: `BASE_PATH/LOCAL_DIR`; with `|` or `*` and a single connection,
  `/tmp/cifs_mount` (reused when it is the same share) plus bind mounts;
  without it, one CIFS mount per directory (`<source>/<dir>`). `*` lists
  the directories (not dot names, not the special ones) of the share, or
  of `BASE_PATH` without a single connection, sorted. A target that is
  already a mount point is left as is.
* Boot: an IPv4 address (not loopback or link-local) within
  `NETWORK_READY_TIMEOUT_SECONDS`, then a default route within
  `DEFAULT_ROUTE_READY_TIMEOUT_SECONDS`, both waited for on rtnetlink
  events; with two interfaces, `DUAL_INTERFACE_SETTLE_SECONDS`; after the
  mount, `ntpd` is restarted when `RESTART_NTP_AFTER_BOOT_MOUNT` is
  `true`, or `auto` with two interfaces.
* Unmount: the configured directories (with `*`, every CIFS mount under
  `BASE_PATH` but the special directories), last first, each until it is
  no longer a CIFS mount, lazily (`MNT_DETACH`) when busy and allowed;
  then the CIFS mounts under `/tmp/cifs_mount*`. `unmount_all` is
  `--all` (`umount -a -t cifs`, last first).
* `/proc/self/mounts` octal escapes are decoded (`System\040Volume...`).

## Deviations

Script behaviors fixed rather than copied (ES bugs are fixed too):

* `samba_on.sh` moves `_samba.sh` over an existing `samba.sh`, losing the
  password set in it: an existing `samba.sh` is kept. With neither file,
  one is created with the default password (`SAMBA_PASS` single-quoted,
  `printf` with quoted expansions).
* `S91smb` stops Samba with `SIGKILL`: `SIGTERM` here, like the others.
* `cifs_mount.sh` passes a password with a comma as it is, which cuts
  it: commas are doubled (the kernel's escape[^cifs]).
* An empty `|` part of `LOCAL_DIR` would mount over `BASE_PATH` itself:
  skipped.
* A stale `/tmp/cifs_mount` is unmounted with its bind mounts under
  `BASE_PATH`, found by their mount source; the script looks for them by
  a source `/proc/mounts` never shows, so it leaves them on the old share.
* `BOOT_START_DELAY_SECONDS` is not slept: the event-driven waits cover
  it, and the share is there sooner. `BOOT_LOG_PATH` is not written (the
  ES log has the messages); `NTP_INIT_SCRIPT` is not run (`ntpd` is
  restarted directly).
* With an IPv4 literal and `WAIT_FOR_SERVER`, the script `ping`s; here a
  TCP connection to port 445 (then 139) is tried, within a second each.
* `iptables -L -n` instead of `-L`, so the check does no DNS lookup.
* MiSTerStation never edits `user-startup.sh` (no script): it mounts the
  shares itself on its first start after boot. Games launched before it
  starts do not see them; when the script's managed boot block (or its
  `S99cifs_mount` service) is there, MiSTerStation leaves the boot mount
  to it.
* Host keys are generated before the old ones are removed
  (`security_fixes.sh` deletes them first, leaving none if `ssh-keygen`
  fails).

# Settings kept across Linux updates

`/media/fat/linux/misterstation.conf`:

```
# MiSTerStation: system settings a Linux update resets,
# applied again when MiSTerStation starts after one.
linux_version=260912
root_hash=$5$...
ssh=off
ftp=on
ntp=yes
anonymous_ftp_write=deny
```

plus `/media/fat/linux/ntp.conf`, a copy of `/etc/ntp.conf`. Only what
MiSTerStation changed is listed. `reconcile` compares each listed item
with the system:

* `/MiSTer.version` differs from `linux_version`: the image was replaced.
  Every item that differs is applied again in one read-write window of the
  root: root's hash, anonymous FTP uploads denied again when the new
  `proftpd.conf` allows them (before FTP is started, so a `proftpd`
  started then reads the fixed file; a running one gets `SIGHUP`), SSH/FTP
  at boot and now (as `*_on.sh`/`*_off.sh`), `ntp.conf` with an `ntpd`
  restart. Then `linux_version` is updated, unless something failed (the
  next boot tries again).
* Same version: an item that differs was changed by hand (`passwd`,
  `ftp_on.sh`, anonymous uploads allowed again in `proftpd.conf`...); the
  saved copy follows it, so a later update applies the user's latest
  choice.
* Reinstalling the very same release is not seen as an update.
* The root hash on the SD card is no more exposed than `/etc/shadow`,
  which is in `linux.img` on the same card: the root file system is that
  image, loop-mounted from the exFAT partition, and the password change
  writes the same hash into it. Whoever can read `linux/` (Samba, FTP as
  root, anonymous FTP if its home reaches the card) can read both. The
  2026-11-09 security review (S28) suggested keeping the hash off the
  card while anonymous FTP is on; that would lose the password at every
  Linux update and protect nothing, since `linux/linux.img` stays
  readable. What protects it is denying anonymous FTP, which the security
  page reports; the owner kept the hash on the card (2026-11-09) and made
  that denial survive Linux updates instead (`anonymous_ftp_write=deny`).
  Between the update's reboot and MiSTerStation's first start, the new
  image's `proftpd` allows anonymous uploads again, as it does for the
  other items.
* The firewall hook is not kept (the decision lists the root password,
  SSH/FTP and NTP; anonymous FTP was added after the security review);
  the security page shows it again after an update.

# Tests

58 unit tests, on the host and under `qemu-arm`:

* fixtures from release 260912 (`tests/fixtures/mister-system/release-260912/`):
  `/etc/shadow` (root `1`), `/etc/ntp.conf` and `/etc/proftpd.conf`
  without their comment text, the four shared host public keys,
  `linux/_samba.sh`'s assignments; `tests/fixtures/mister-system/cifs_mount.ini`
  exercises the INI rules;
* SHA-crypt against Drepper's vectors (`openssl passwd`) and the image's
  hash; base64; shell words;
* a fake MiSTer (`services::tests::Fixture`): fake `/etc`, `/proc` with
  processes, a fake root mount counting remounts, `FakeExec` recording
  commands and starting or killing fake daemons, `FakeMount` keeping a
  `/proc/self/mounts` as the kernel would (bind mounts show their
  origin's source);
* every script behavior above, the confirmation rule, a Linux update
  undone (anonymous uploads denied again included), manual changes
  adopted, a failed re-application retried;
* `SystemExec` runs real binaries (`/bin/cat` with shell metacharacters on
  its standard input, `/usr/bin/env` showing init's environment only).

To check on a DE10-Nano:

* `sshd`, `proftpd`, `smbd`/`nmbd` started from MiSTerStation outlive it
  and keep working after it exits or launches a core;
* `smbpasswd -s` from a non-terminal; `iptables-restore` from standard
  input; `ssh-keygen -A -f <prefix>` with the image's OpenSSH, and the
  generation time of an RSA key;
* `SIGHUP` to `sshd` loads the new host keys; `SIGHUP` to `proftpd`
  reloads its configuration;
* the root remount with Main running, and `/etc/shadow` after a reboot;
* `mount(2)` of CIFS with kernel 6.18: the `unc=`/`ip=`/`prefixpath=`
  data, the default `vers=`, a comma in a password, the source shown in
  `/proc/self/mounts` (compared with the configured one to reuse
  `/tmp/cifs_mount`);
* `nmblookup` output with the image's Samba; the boot mount on Wi-Fi and
  Ethernet together;
* a real Linux update followed by MiSTerStation's first start.

[^study]: Native MiSTer Linux system integration
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^foundations]: Porting notes: MiSTer system integration foundations
[^scripts]: Scripts_MiSTer at 5005d03
[^release]: MiSTer Linux release 260912
[^busybox]: BusyBox 1.33.1 mount.c
[^cifs]: Linux 6.18 SMB client mount options
[^shacrypt]: Unix crypt using SHA-256 and SHA-512
[^keygen]: ssh-keygen(1)
[^perf-baseline]: Performance baseline (wave 6, phase A)
[^proc-array]: Linux 6.18 fs/proc/array.c
