---
type: Porting Notes
title: "Porting notes: Degauss's system features (INI profiles, core updates, S-Video colour, command line diagnostics)"
description: How MiSTerStation re-implements the system side of the Degauss MiSTer frontend from its documented behaviour with stock Main_MiSTer (the INI profile chosen as Main chooses it with a 15 second way back, what changed in the cores with the network only on request, the command line diagnostics that write nothing), and what S-Video and composite colour needs from the menu core.
tags: [porting, degauss, mister, mister-ini, updates, cores, s-video, composite, diagnostics, cli]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T17:00:00Z }
sources:
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/v1.3.4/README.md", title: "Degauss README v1.3.4: Core Updates, INI profiles, FAQ (S-Video), The command line (PolyForm Noncommercial: behaviour only)" }
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/cfg.cpp", title: "Main_MiSTer cfg.cpp at ac2e102 (cfg_get_name, yc_parse)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/user_io.cpp", title: "Main_MiSTer user_io.cpp at ac2e102 (altcfg)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/menu.cpp", title: "Main_MiSTer menu.cpp at ac2e102 (the INI choice and its shortcuts)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/video.cpp", title: "Main_MiSTer video.cpp at ac2e102 (set_yc_mode)" }
  - { id: main-yc, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/yc.txt", title: "Main_MiSTer yc.txt at ac2e102 (the MENU entries)" }
  - { id: menu, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/tree/fa0127c77c2ddb80e3aaf77fb73fb2c725f2e879", title: "Menu_MiSTer, release 20261203 (menu.sv, sys/sys_top.v)" }
  - { id: crt, resource: /porting/mister-crt.md, title: "Porting notes: MiSTer display rows and CRT output (phase 1)" }
---

# Scope

Four items of the owner's Degauss parity decision, from its README[^degauss]
(its code is not used):

| Item | Where | Code |
|---|---|---|
| INI profile switching | SYSTEM SETTINGS > VIDEO & AUDIO > PROFILE IN USE | `system/ini_profile.rs`, `system/ini.rs` (`AltInis`, `write_altcfg`), `guis/mister/ini_settings.rs`, `guis/gui_rotation_preview.rs` |
| What changed in the cores | UPDATES > CORE UPDATES | `system/update/core_news.rs`, `guis/mister/core_updates.rs` |
| S-Video and composite colour | nothing to change in MiSTerStation | [below](#s-video-and-composite-colour) |
| Command line diagnostics | `misterstation --check-install`... | `src/app/diagnostics.rs` |

# INI profiles

A profile is `MiSTer.ini` or an alternative INI, as Main names them. The
choice is Main's own: `altcfg()`, four bytes (`34 99 BA`, then the
alternative's number) at physical address `0x1FFFFF04`, which Main reads
each time it starts[^main-user-io]. Main and MiSTerStation cannot
disagree, since there is one record.

* PROFILE IN USE names the INI Main reads and lists the others. Choosing
  one asks first, writes the number and reloads the official menu core:
  Main restarts and reads that INI, as after its own OSD's choice. The
  cores launched next, and the return to the menu, use it.
* **A way back.** Once the menu is up again, "KEEP THIS INI PROFILE?"
  counts down from 15 seconds; B, REVERT or no answer selects the previous
  profile the same way. A profile whose picture the screen cannot show is
  undone without seeing it.
* When Main does not restart, the previous number is written back.
* Refused while an update runs, and when Main or its menu was replaced
  (Main would cold-reset the board).
* No INI file is written. The choice lasts until the power is turned off,
  as in Main: its record is in memory.

## The list of alternatives

`AltInis` follows Main's rules, which changed with Main 20261203[^main-cfg]:

| Main | Alternatives |
|---|---|
| 20261203 and later | 1 to 3: the first three `MiSTer_*.ini` of the root, by name; 4 to 63: the `.ini` files of the `INI` folder |
| older | the first three `MiSTer_*.ini` in directory order, then sorted |

The installed Main's version is read only when the two rules give
different lists.

# Core updates

UPDATES > CORE UPDATES. Two different facts are kept apart, as Degauss
does: what an update **installed here**, and what the databases **list**.

* **INSTALLED BY THE UPDATES**: START UPDATE (and START LOCAL MEDIA
  UPDATE) records each core it puts in place, with the build it replaced
  and the date. No network.
* **REFRESH** reads the databases of `downloader.ini`, with its filters,
  and installs nothing. It is the only use of the network here, on
  request. It is a job of the updater: progress, CANCEL, never beside an
  update. Without a network it says so at once, and databases read from
  the card (`file://`, a path) are still read.
* **NEW OR CHANGED LISTINGS** compares the list with the last complete one
  the user saw. Leaving the screen makes the shown one the reference.
* **UPDATES AVAILABLE**: a listed core whose build differs from the one on
  the card.
* **ALL CORES**: by Main's folder, with the cores no database lists.

Each list is sorted by build date (latest first) or by name, and can be
limited to one database. The date is the one in the file's name; a core
without one shows none.

Rules kept from Degauss:

* a partial, failed or cancelled reading is not saved and never becomes
  the reference; the databases that failed are named;
* a database that is new, or whose address or filter changed, is not
  compared: its cores are not "new";
* a damaged reference file is said and starts a new comparison; the lists
  stay usable.

A core without a date in its name is compared by content: the hash the
Downloader store holds for it, else the file's MD5.

Files, in `/media/fat/misterstation/`, written only by an update that
installed a core, a complete REFRESH, or leaving the screen with a new
list: `core-updates-installed.txt` (bounded), `core-updates-list.txt`,
`core-updates-seen.txt`. A clock that was not set records no date.

## Cost

Nothing until the screen opens: no file read, no thread. The screen then
reads the three files, `downloader.ini`, the Downloader store and Main's
core folders on the background worker. An update adds one small file
write, and only when it installed a core. Not measured on the DE10-Nano
yet.

# S-Video and composite colour

Read from the sources; nothing was tried on a television.

Main computes the colour subcarrier from the video timing it measures,
unless `yc.txt` holds an entry for the core and its refresh rate
(`MENU_59.8`)[^main-video]. A wrong entry means no colour, or false ones.
That is what Degauss fixed in its Main: "older Menu colour-clock
overrides" in `yc.txt`[^degauss].

* **Stock Main and official menu core: not concerned.** `yc.txt` still has
  `MENU_59.8` and `MENU_50.2`, made for the menu's former 20 MHz video
  clock[^main-yc]. Since the release 20261203 the menu's clock is 100 MHz
  and its refresh rates are 60.09 and 50.08 Hz[^menu], so Main looks for
  `MENU_60.1` and `MENU_50.1`, finds neither, and computes the right value.
* **CRT OUTPUT** ([notes](mister-crt.md)[^crt]) uses that path
  (`fb_terminal=2`, `vga_scaler=0`): the framebuffer goes through the
  menu's own timing and its Y/C encoder.
* **`vga_scaler=1` gives no colour with a stock core**: `sys_top.v` sends
  the scaler's picture to the analog port after the Y/C encoder[^menu].
  Degauss's FAQ setup for S-Video (`vga_scaler=1`, a 13.5 MHz
  `video_mode`, `fb_hscale=2`) relies on its own Main: `fb_hscale` does
  not exist in the official one.

So MiSTerStation has nothing to correct. What its **own menu core** needs,
for the CRT output's phase 2 (its repository, not this one):

1. Y/C kept in the build (`MISTER_DISABLE_YC` not defined), and the
   analog framebuffer reader placed before `yc_out`, on `CLK_VIDEO`.
2. A refresh rate that rounds to none of `yc.txt`'s MENU entries (59.8,
   50.2, 60.0, 59.9 interlaced), or a clock equal to the one the entry
   was made for: 20 MHz for the first two, 27.03 MHz for the others.
   480i is the case to watch: standard 480i is 59.94 Hz, so
   `MENU_59.9i` applies and is wrong at 100 MHz. That entry needs either
   a 27.03 MHz `CLK_VIDEO`, or a correction in `yc.txt` upstream.
3. `CLK_VIDEO` well above the subcarrier (100 MHz is).
4. A test with `vga_mode=svideo` and `cvbs`, NTSC and PAL, on a
   television: fine detail at 640 pixels a line can still show coloured
   stripes, which no clock fixes.

# Command line diagnostics

Over SSH, also while MiSTerStation or a core runs:

| Command | What it prints |
|---|---|
| `--version`, `-V` | the version |
| `--check-install` | the configuration files, the systems file in use, the theme; on a MiSTer: Main, the Linux image, the menu cores, the INI in use, `fb_terminal`, the start at boot, a pending restart |
| `--list-systems` | each system with a folder, its folders and its core's file; then the systems without a folder |
| `--audit` | every system loaded: games, images, folders; then the problems |
| `--report --system NAME` | one system in detail |
| `--dry-run-launch --system NAME [--game FILE]` | the MGL a launch would write, or the file it would load; the first game without FILE |

The exit status is 0, 1 when something is wrong, 2 for a wrong command
line. `--home` counts as at a normal start.

They run before anything of the normal start: no log file, screen,
framebuffer, input device, network or command to Main. File writes are
refused for the whole process (`file_system_util::forbid_writes`), so a
broken `es_settings.cfg` or gamelist is reported, not copied aside.
They print names, paths and versions; the only setting printed is the
theme's name. `tests/cli_diagnostics.rs` runs the program and compares
the home folder before and after, with a password in the settings that
must not be printed.

`--dry-run-launch` plans the launch with the code a real one uses
(`Launcher::plan`), the game's and system's core choices included, and
the check that the core is installed. Light guns are not looked for: a
light gun game shows its plain launch. In EmulationStation mode it prints
the `<command>` with its placeholders, some of which write files when
they are replaced.

# Deviations from Degauss

| Degauss | MiSTerStation | Why |
|---|---|---|
| INI profile shortcuts on the pad (B and a direction) | none of its own; Main's menu has the same ones[^main-menu] | the 15 second way back covers the lost picture, and the buttons stay ES's |
| Core Updates: game counts and artwork by core, title search, letter jump | left out | the systems view shows the games; the lists are split by folder and database |
| Core Updates as a place of its own | under UPDATES | beside the updater it belongs to |
| `--render`, `--screen`, `--layout`, `--bench` | left out | they draw Degauss's own screens; ours are checked by `tools/theme-sweep` and `scripts/profile-screens.sh` |
| `--import-favorites` | left out | it writes; favorites are ES's, in the gamelists |
| `--config`, `--systems` | `--home` | ES's option for the same need |
| `--audit` checks artwork packs | counts the gamelists' images | our artwork is in the gamelists |

An update made by the Downloader or Update_All scripts is not in INSTALLED
BY THE UPDATES (they keep no such record); its cores still show in the
other lists. Neither Degauss nor MiSTerStation shows a core's change
notes: the databases hold none.

# To check on a DE10-Nano

* PROFILE IN USE: to an alternative and KEEP; a core then uses it; to one
  the screen cannot show, and the return after 15 seconds; the same choice
  shown in Main's OSD.
* CORE UPDATES: REFRESH with and without a network, CANCEL, its duration
  and memory; the screen's opening time with a full card.
* The diagnostics over SSH while a game runs, and `--audit`'s duration.
* S-Video and composite with CRT OUTPUT, on a television.

[^degauss]: Degauss README v1.3.4
[^main-cfg]: Main_MiSTer cfg.cpp
[^main-user-io]: Main_MiSTer user_io.cpp
[^main-menu]: Main_MiSTer menu.cpp
[^main-video]: Main_MiSTer video.cpp
[^main-yc]: Main_MiSTer yc.txt
[^menu]: Menu_MiSTer, release 20261203
[^crt]: Porting notes: MiSTer display rows and CRT output (phase 1)
