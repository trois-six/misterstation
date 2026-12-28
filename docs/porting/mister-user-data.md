---
type: Porting Notes
title: "Support file and backup on MiSTer"
description: "What the support file and the backup of the user's data hold on a MiSTer, how secrets stay out of the first, and how to restore the second."
tags: [porting, mister, system, support, backup, privacy, storage, batocera]
status: draft
sources:
  - { id: b-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (CREATE A SUPPORT FILE, BACKUP USER DATA)" }
  - { id: b-backup, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBackupStart.cpp", title: "Batocera 43.1 GuiBackupStart.cpp, GuiBackup.cpp" }
---

# Scope

Two of Batocera's tools[^b-menu] on a MiSTer. Batocera runs its scripts for
them ([Batocera installation](batocera-installation.md)); a MiSTer has none,
so MiSTerStation does the work itself. Neither uses the network, and neither
costs anything until the user asks.

| File | Content |
|---|---|
| `src/app/mister/system/support.rs` | the support file |
| `src/app/mister/system/backup.rs` | the backup |
| `src/app/guis/mister/support.rs`, `backup.rs` | their menus |
| `src/core/utils/zip/writer.rs` | the zip writer |

# Support file

INFORMATION > CREATE A SUPPORT FILE writes `misterstation-support.zip` at
the root of Main's storage, where a computer shows it at once. The next one
replaces it.

| In the archive | Content |
|---|---|
| `report.txt` | versions, memory, load, framebuffer, drives, installed cores |
| `logs/` | `es_log.txt`, the one before it, the kernel's messages |
| `settings/` | `es_settings.cfg`, `es_systems.cfg`, `es_input.cfg`, `MiSTer*.ini`, `downloader*.ini` |
| `input.txt` | the controllers the kernel sees |

**Secrets are hidden twice.** First, in the settings files, the value of
each setting whose name says password, token, user, account, server or the
like. Then all these values are looked for in every file of the archive,
with the names and keys of the Wi-Fi networks, the network share's account
and the credentials of RomM and of the music services, whose own files are
never copied. Logins and tokens inside addresses, and MAC addresses, are
hidden too. A value of less than four characters is hidden in its own
setting only: looked for everywhere, it would blank ordinary words.

The names of the games and of the folders stay: they are often what a report
is about. Each file is cut to its last megabyte.

# Backup

STORAGE > BACKUP USER DATA has Batocera's screen[^b-backup]: TARGET DEVICE
and START. The devices are the USB drives and the network shares, without
the one Main uses as its storage.

**Copied**: `saves`, `savestates`, `config` and `_@Favorites`; `MiSTer*.ini`
and `downloader*.ini`; `linux/user-startup.sh`; MiSTerStation's settings,
collections, theme options and accounts; every system's gamelist, wherever
its games are.

**Not copied**: the games, the themes, the artwork, the music and the
caches, which are big or can be downloaded again; the Wi-Fi key and the
network share's password.

The backup is a plain folder, `misterstation-backup/`, that keeps the
MiSTer's folders (`misterstation-backup/media/fat/saves/...`). An archive
would have to be written whole each time, and could not be read on a
computer file by file.

* **Only the changes are copied.** A file with the same size and date is
  the same. A MiSTer without a clock gives every file a date in 1970, and
  saves always have the same size: with such a date, the contents are
  compared.
* **The version a file replaces is kept once**, in `previous/`: a save
  damaged since the last backup does not take the good one with it. A file
  deleted from the card stays in the backup.
* **A drive pulled out leaves no half file**: each one is written under
  another name, then renamed, and the drive is flushed at the end.
* The room is checked before writing. A file that fails does not stop the
  others: the message at the end counts them and names the first.

**To restore**, copy the content of `misterstation-backup/media/fat` onto
the card with a computer, or over the network. There is no entry for it:
MiSTerStation would write its own settings over the restored ones when it
stops.

The backup holds the user's accounts, as `es_settings.cfg` does. It is as
private as the card.

[^b-menu]: Batocera GuiMenu.cpp
[^b-backup]: Batocera 43.1 GuiBackupStart.cpp, GuiBackup.cpp
