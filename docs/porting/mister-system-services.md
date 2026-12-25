---
type: Porting Notes
title: "MiSTer services, security and network shares"
description: "How MiSTerStation turns SSH, FTP and Samba on or off, changes passwords and keys, mounts network shares, and keeps these settings across Linux updates."
tags: [porting, mister, system, services, ssh, ftp, samba, security, cifs, batocera]
status: draft
sources:
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
  - { id: scripts, resource: "https://github.com/MiSTer-devel/Scripts_MiSTer/tree/5005d03c43758b1a2cce61ae1a8c1d38b1fe34fa", title: "Scripts_MiSTer at 5005d03 (ssh_on/off.sh, ftp_on/off.sh, samba_on/off.sh, firewall_on.sh, security_fixes.sh, cifs_mount.sh 2.2.5, cifs_umount.sh 2.2.2)" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (linux.img: /etc/init.d, /etc/shadow, /etc/proftpd.conf, /etc/ntp.conf, /etc/ssh; linux/_samba.sh)" }
  - { id: busybox, resource: "https://github.com/mirror/busybox/blob/1_33_1/util-linux/mount.c", title: "BusyBox 1.33.1 mount.c (CIFS unc=, prefixpath=, ip= options; generic mount flags)" }
  - { id: cifs, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/smb/client/fs_context.c", title: "Linux 6.18 SMB client mount options (password comma escaping)" }
  - { id: shacrypt, resource: "https://www.akkadia.org/drepper/SHA-crypt.txt", title: "Unix crypt using SHA-256 and SHA-512 (Ulrich Drepper)" }
  - { id: keygen, resource: "https://man.openbsd.org/ssh-keygen.1", title: "ssh-keygen(1) (-A, -f prefix)" }
---

# Scope

The MiSTer's services (SSH, FTP, Samba, NTP), its passwords and keys, and
network shares, behind the SERVICES, SECURITY and NETWORK SHARES
[menus](mister-system-menus.md). MiSTer does this with scripts;
MiSTerStation does what they do without running them: it starts the services'
own programs, edits the same files and mounts the shares itself. It is built
on the [shared parts of the system integration](mister-system.md)[^foundations].

| File | Content |
|---|---|
| `services.rs` | SSH, FTP and Samba, now and at boot; firewall rules; NTP servers; how programs are run |
| `security.rs` | root and Samba passwords, SSH host keys, anonymous FTP, the security status |
| `cifs.rs` | `cifs_mount.ini`, mounting and unmounting shares, at boot too |
| `persist.rs` | the settings a Linux update resets, and the tasks of the first start after boot |

# Cost

| State | Cost |
|---|---|
| No menu open | none |
| First start after boot, nothing saved | one short thread, one failed `open`, one file in `/run` |
| First start after boot, settings saved | the same, plus reads of the few files concerned; writes only what differs |
| SERVICES or SECURITY open | about 100 names of `/proc/<pid>/comm` and a few small files |
| A change | one atomic write per file, and a read-write remount of `/` for `/etc` |

Two answers are cheaper than their obvious form. `ntpd` is looked for through
its pid file before `/proc` is scanned. The check of the default root
password (5,000 rounds of SHA-256, tens of milliseconds) runs again only when
root's hash changed.

SHA-256, SHA-512 and random numbers come from `ring`, already in the program
for TLS; the password hash itself is about 100 lines here instead of a crate
of 48 KB.

# Running programs

* A program is run by its absolute path, never through a shell, in its own
  session, with BusyBox init's `PATH` and nothing else in its environment.
  No descriptor of MiSTerStation is inherited.
* Everything here may block, so menus use a `Job`: a one-shot thread (128
  KiB of stack; musl's name resolver needs more than a worker's 64) whose
  result the menu takes. Dropping a `Job` does not wait: a mount from a
  server that does not answer cannot be interrupted, and closing a menu must
  not block the screen.
* The root is remounted through the shared counted guard, so two writers
  never remount it under each other.

# Services

From `ssh_on.sh`, `ssh_off.sh`, `ftp_on.sh`, `ftp_off.sh`, `samba_on.sh`,
`samba_off.sh`[^scripts] and the image's init scripts[^release]:

* **At boot** is a matter of the init script's name: `S50sshd`,
  `S50proftpd`, `S91smb`, with a leading `_` when off. Samba also needs
  `/media/fat/linux/samba.sh` (`_samba.sh` when off).
* **Firewall**: in `/media/fat/linux/iptables.up.rules`, when it exists, the
  lines of the service's ports are uncommented or commented. The rules are
  loaded again when the firewall hook is installed.
* **Start** does what the init scripts do: missing host keys are generated
  for SSH, the run directories created, the daemons started, and Samba's user
  set with `smbpasswd`.
* **Stop** ends every process of that name, SSH sessions included, and waits
  up to 3 s.
* **Turning SSH off asks for confirmation**: it may be the user's only way
  in. The functions refuse to do it without.
* **NTP servers** replace the `server` and `pool` lines of `/etc/ntp.conf`,
  and `ntpd` is restarted as `S49ntp` does.

# Security

From `security_fixes.sh`[^scripts] and the Linux image[^release]. SECURITY
shows the facts and what can be done, without alarm:

* **Default root password**: `1`, hashed with the stored setting, is compared
  with root's hash. Hashes follow the SHA-crypt specification[^shacrypt].
* **New root password**: only root's field changes in `/etc/shadow`, the
  previous file kept as `/etc/shadow-`. The date of the change is not
  written: with the clock at 1970 it would be day 0, which means "must
  change".
* **SSH host keys**: every MiSTer image has the same four keys, recognized by
  their fingerprints. New ones are generated aside with `ssh-keygen -A
  -f`[^keygen] and then renamed over the old ones, and `sshd` reloads.
* **Anonymous FTP** can write in the image's configuration. The fix denies
  writing to anonymous users, keeps their reading and leaves the other users
  alone.
* **Samba password**: the `SAMBA_PASS=` line of `samba.sh`. Spaces, quotes
  and the shell's special characters are refused, because the image's script
  passes the value unquoted.

# Network shares

From `cifs_mount.sh` 2.2.5 and `cifs_umount.sh` 2.2.2[^scripts], and BusyBox
`mount`[^busybox]. The settings stay in `cifs_mount.ini`, which the scripts
can still use.

* **INI**: `KEY=value` lines; unknown keys skipped; a quoted value ends at
  its closing quote; the last assignment wins; booleans are true only for
  exactly `true`; numbers fall back to the default unless all digits. The
  defaults are the scripts'. Saving rewrites only the changed keys.
* **Options**: `sec=none` without a user, else the user, password and
  domain, then `ADDITIONAL_MOUNT_OPTIONS`; the generic ones (`ro`,
  `noatime`...) become mount flags, as BusyBox does.
* **Server**: an IPv4 address, else a name given to the resolver, then to
  `nmblookup`.
* **Targets**: `BASE_PATH/LOCAL_DIR`. `|` separates several folders and `*`
  takes every folder of the share: one CIFS mount and bind mounts, or one
  mount per folder when `SINGLE_CIFS_CONNECTION` is off. Special folders
  (`config`, `linux`, `System Volume Information`) are left out. A folder
  already mounted is left as it is.
* **At boot**, when the INI asks for it, MiSTerStation mounts the shares on
  its first start: it waits for an address and a route on kernel events,
  within the INI's limits, then reloads the game lists. If the script's own
  boot entry is installed, MiSTerStation leaves the mount to it, and it never
  edits `user-startup.sh`.
* **Unmounting** goes in reverse order, lazily when a share is busy and the
  INI allows it. UNMOUNT ALL takes every CIFS mount.

# Differences from the scripts

Script behaviors that lose data or fail are fixed:

* `samba_on.sh` moves `_samba.sh` over an existing `samba.sh`, losing the
  password set in it: the existing file is kept.
* `S91smb` stops Samba with `SIGKILL`: `SIGTERM` here.
* `security_fixes.sh` deletes the host keys before making new ones, leaving
  none if that fails.
* A password with a comma is cut by `cifs_mount.sh`: commas are doubled, the
  kernel's escape[^cifs].
* An empty part in `LOCAL_DIR` would mount over `BASE_PATH` itself: skipped.
* Bind mounts of a share that is gone are found and unmounted with it; the
  script leaves them.

And some are done otherwise:

* `BOOT_START_DELAY_SECONDS` is not waited for, since the waits follow the
  network's events; `BOOT_LOG_PATH` is not written (the messages are in
  MiSTerStation's log); `NTP_INIT_SCRIPT` is not run (`ntpd` is restarted
  directly).
* `WAIT_FOR_SERVER` tries a TCP connection where the script uses `ping`.

# Settings kept across Linux updates

A Linux update replaces `/etc`
([what it keeps](mister-system.md#the-mister-linux-system)). What
MiSTerStation changed there is also written to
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

with a copy of `/etc/ntp.conf` next to it. On the first start after boot,
`reconcile` compares each item with the system:

* **Another Linux version**: the image was replaced. What differs is applied
  again, uploads denied before FTP starts. If something fails, the next boot
  tries again.
* **The same version**: the user changed the item by hand (`passwd`,
  `ftp_on.sh`...). The saved copy follows it.

Limits: reinstalling the very same release is not seen as an update; between
the reboot and MiSTerStation's first start, the new image's own settings
apply; the firewall hook is not kept, and the security page shows it.

**The root hash is on the SD card.** It is no more exposed there than in
`/etc/shadow`, which is in `linux.img` on the same card: whoever can read one
can read the other. Not keeping it would lose the password at every update
and protect nothing. What protects both is denying anonymous FTP and setting
passwords, which the security page shows.

[^foundations]: Porting notes: MiSTer system integration foundations
[^scripts]: Scripts_MiSTer at 5005d03 (ssh_on/off.sh, ftp_on/off.sh, samba_on/off.sh, firewall_on.sh, security_fixes.sh, cifs_mount.sh 2.2.5, cifs_umount.sh 2.2.2)
[^release]: MiSTer Linux release 260912 (linux.img: /etc/init.d, /etc/shadow, /etc/proftpd.conf, /etc/ntp.conf, /etc/ssh; linux/_samba.sh)
[^busybox]: BusyBox 1.33.1 mount.c (CIFS unc=, prefixpath=, ip= options; generic mount flags)
[^cifs]: Linux 6.18 SMB client mount options (password comma escaping)
[^shacrypt]: Unix crypt using SHA-256 and SHA-512 (Ulrich Drepper)
[^keygen]: ssh-keygen(1) (-A, -f prefix)
