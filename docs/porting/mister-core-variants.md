---
type: Porting Notes
title: "MiSTer core builds and RetroAchievements on MiSTer"
description: "How MiSTerStation offers the builds of a core installed on the card (standard, RetroAchievements, unstable, Dual SDRAM...), per system and per game, and installs what RetroAchievements need on a MiSTer."
tags: [porting, mister, cores, retroachievements, mgl, update_all, degauss, msx]
status: draft
sources:
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/v1.3.4/README.md", title: "Degauss README: installed core launchers, RetroAchievements and Unstable cores, Core Preference, Dual SDRAM, Turbo builds (PolyForm Noncommercial: behaviour only)" }
  - { id: degauss-131, resource: "https://github.com/giancarloerra/Degauss/releases/tag/v1.3.1", title: "Degauss 1.3.1 release notes: cached core-variant search, MSX1 tapes and VHDs on the unified MSX core, older 1chipMSX builds" }
  - { id: degauss-ra, resource: "https://github.com/giancarloerra/Degauss/blob/v1.3.4/support/ra-main/README.md", title: "Degauss RA Main notes: [RA_*] main= selection, odelot's v1.18.0" }
  - { id: degauss-136, resource: "https://github.com/giancarloerra/Degauss/releases/tag/v1.3.6", title: "Degauss 1.3.6 release notes: RA Main 1.19.0, the renamed Power Macintosh 7300 core" }
  - { id: odelot, resource: "https://github.com/odelot/Main_MiSTer/releases/tag/v1.19.0", title: "odelot's RetroAchievements Main_MiSTer v1.19.0 (GPL-3.0) and its required cores" }
  - { id: ua-model, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d5/src/update_all/settings_screen_model.py", title: "Update_All settings screen: the RetroAchievements cores database and its mister_ini_add [RA_*] main=MiSTer_RA" }
  - { id: ua-ra, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/master/src/update_all/retroachievements_service.py", title: "Update_All retroachievements_service.py (retroachievements.cfg)" }
  - { id: ua-ini, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/master/src/update_all/mister_ini_edits.py", title: "Update_All mister_ini_edits.py (mister_ini_add, mister_ini_del)" }
  - { id: ra-db, resource: "https://raw.githubusercontent.com/theypsilon/RetroAchievementsDB_MiSTer/db/db.json.zip", title: "Update_All's RetroAchievements cores database (MiSTer_RA, _RA_Cores)" }
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/cfg.cpp", title: "Main_MiSTer cfg.cpp (ini_get_section: wildcard sections, setname)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/user_io.cpp", title: "Main_MiSTer user_io.cpp (main= restart into another Main, orig_name and core_name)" }
  - { id: msx, resource: "https://github.com/MiSTer-devel/MSX_MiSTer/blob/026270cb/MSX.sv", title: "Unified MSX core CONF_STR (SC0 VHD, S1 DSK, F3 ROM, F5 CAS)" }
  - { id: msx-old, resource: "https://github.com/MiSTer-devel/MSX-old_MiSTer/blob/master/MSX.sv", title: "1chipMSX core CONF_STR (S,VHD only)" }
---

# Scope

A system's core often exists in several builds. This page covers three
linked features, which follow Degauss's documented behaviour[^degauss]:

1. choosing the build, for a system or a game;
2. Update_All's RetroAchievements cores database, in OPTIONAL DATABASES;
3. the installation, only when asked, of odelot's Main_MiSTer with
   RetroAchievements[^odelot] and its cores, with a way back.

| Part | Code |
|---|---|
| Finding the builds, AUTO, a choice | `src/app/mister/core_variants.rs` |
| `<core>`, `minbuild`, a slot's own core | `src/app/mister/spec.rs` (`CompatCore`, `plan_on`) |
| The launch | `src/app/mister/launcher.rs` (`plan_with`, `GameChoice`) |
| A game's choice, the preference | `src/app/file_data.rs` (`mister_choice`, `get_core_variant`) |
| The menus | `src/app/guis/gui_emulator_settings.rs`, `gui_system_options.rs` |
| The cores database | `src/app/mister/system/update/{ua_catalog,catalog,mister_ini}.rs`, `guis/mister/{updates,optional_databases}.rs` |
| The installer | `src/app/mister/system/update/ra_main.rs`, `guis/mister/retro_achievements_main.rs` |
| The detection | `src/app/retro_achievements.rs` (`detect_mister_unlock`, `mister_main_candidates`) |

# Core builds

## What is found

With `_Console/NES` as the system's core (the `rbf` of its `<mister>`):

| Id | Label | File |
|---|---|---|
| `standard` | STANDARD | `_Console/NES_<date>.rbf`; a MiSTer-DB9 build `NES_<date>_<hash>_DB9.rbf` too |
| `ra` | RETROACHIEVEMENTS | `_RA_Cores/Cores/NES.rbf` |
| `unstable` | UNSTABLE <date> | the newest `_Unstable/NES_unstable_<date>_<hash>.rbf` |
| `dualsdram` | DUAL SDRAM | `_Console (Dual SDRAM)/NES_<date>.rbf`, else `_Console/NES_DualSDRAM_<date>.rbf` |
| `dualsdram-unstable` | DUAL SDRAM UNSTABLE <date> | `_Unstable/NES_DualSDRAM_unstable_<date>_<hash>.rbf` |
| `yc` | Y/C | `_YCConsole/NESYC2_<date>.rbf`, else `NESYC_<date>.rbf` |
| `llapi` | LLAPI | `_LLAPI/NES_LLAPI_<date>.rbf` |
| a `<core>`'s `rbf` | its `label` | that file, at its `minbuild` or newer |

These are the folders of Update_All's databases. Each build is the newest
file of *exactly* that name: Main looks a core up by the beginning of its
name, and would take `N64_80MHz` for `N64`. When it would pick another
file, the MGL names the right one in full (`mgl::pinned_reference_in`).

The `<core>` children of `<mister>` declare other cores that run the same
games, each with its label, and optionally its set name, `minbuild` and
slots. The shipped `es_systems.cfg` has, among others, the unified MSX core
for `msx`, Neo Geo Turbo and Turbo V2 (set name
`NEOGEO_TURBO`), N64 Turbo (80 MHz), PSX 2X CPU, and the 70 MHz Power Macintosh 7300. This replaces Degauss's
`degauss-user.toml`.

A core that the distribution renamed is found under both names
(`RENAMED_CORES`): the 100 MHz Power Macintosh is `MacPPC7300OC` or
`MacPPC7300_OC`[^degauss-136].

## Choosing

* **EMULATOR SETTINGS** has CORE PREFERENCE (STANDARD FIRST, the default,
  or RETROACHIEVEMENTS FIRST), then the systems whose core has at least two
  builds. Each has CORE VERSION: AUTO and the builds installed.
* **ADVANCED GAME OPTIONS** has CORE VERSION for one game, where AUTO means
  the system's choice.
* **AUTO** takes the preferred build, else the standard or
  RetroAchievements one, else the first `<core>` installed. It never takes
  an unstable build.
* **A chosen build that is not installed** fails with CORE IS
  MISSING before Main is asked: another core never replaces it silently.
  The menus show it as NOT INSTALLED.
* **A light gun game with a Sinden plugged in** takes the core's Sinden
  build whatever was chosen, since only that one draws the border
  ([light guns](mister.md#light-gun-games)).
* **Main's favorites** written from MiSTerStation keep the system's own
  core.

The choices are saved as `MiSTerCorePreference`, `<system>.corevariant` and
`<system>["<file>"].corevariant`.

**A RetroAchievements build** runs under the set name `RA_<name>`
(`RA_NES`), as with Update_All's launchers. The section `[RA_*]` of
`MiSTer.ini` matches it and starts the Main that has
RetroAchievements[^main-cfg][^main-user-io]. `same_dir` keeps the games
folder.

## MSX

The unified MSX core took the name `MSX` from an older core (1chipMSX)
that loads only a hard disk image[^msx-old]. So:

* `minbuild="20261118"` refuses an older `MSX` build, which would start and
  load nothing; the log names the build found;
* a `<slot>` may name its own core and keeps it whatever is chosen: tapes
  (`.cas`) and hard disks (`.vhd`) of `msx` always use the unified
  core[^degauss-131];
* hard disks are index 0 in both cores; index 1 is a floppy drive of the
  unified core[^msx].

## Cost

Nothing is searched at start, only when these menus open or a game is
launched. Each core folder is listed once and kept while its modification
time does not change: then one `stat` per folder. A listing made less than
2 s after a change is not trusted, since FAT keeps times to 2 s. Estimated
on the DE10-Nano: 2 to 10 ms the first time, under 1 ms afterwards.

# The RetroAchievements cores database

Update_All adds a line to `MiSTer.ini` with this database:
`[RA_*] main=MiSTer_RA`[^ua-model]. MiSTerStation does the same, for this
database only.

* `catalog::INI_EDITS` lists the edits accepted. The database is offered
  only while Update_All's file asks for exactly that edit. The databases
  that would replace the main Main (other frontends), or set one for other
  cores, are not offered.
* **Adding** writes `downloader.ini`, then the line, with
  `MiSTer.ini.bak`. If the second fails the first is undone. A `main=`
  that already names another existing Main is kept, where Update_All
  replaces it: Degauss's users have one[^degauss-ra].
* **Removing** takes the line out when it still names `MiSTer_RA`, and the
  section when it is empty[^ua-ini].
* `retroachievements.cfg` is written by RETROACHIEVEMENT SETTINGS with the
  account. Update_All downloads a template instead[^ua-ra]; adding a
  database does not use the network here.

# The Main_MiSTer with RetroAchievements

RETROACHIEVEMENT SETTINGS > MAIN_MISTER WITH RETROACHIEVEMENTS shows the
state, and has INSTALL FROM THE INTERNET, INSTALL FROM a drive that holds
the files, and ROLL BACK.

* **What is installed**: odelot's release v1.19.0, as `MiSTer_RA` beside
  the official `MiSTer`, never over it; its 15 cores in
  `_RA_Cores/Cores`, their launchers, the sound, a
  `retroachievements.cfg` when there is none, and the `[RA_*]` line. This
  is the layout of Update_All's database[^ra-db].
* **Checks**: the size and MD5 of each file are in the program
  (`ra_main::PINS`). A missing or different file installs nothing.
* **Without a network**: the files come from an offline update folder on
  the card or a drive, filled by
  `prepare_offline_update.py --retroachievements`, or a
  `retroachievements/` folder with the release's files.
* **ROLL BACK** puts back the Main and the `[RA_*]` value found at the
  first install (`misterstation/retroachievements-main.txt` records them),
  or removes `MiSTer_RA` when there was none. The cores stay.
* **HARDCORE MODE** writes `hardcore=1` in `retroachievements.cfg`, for
  every core.
* **Cost**: nothing until the screen opens. An installation reads and
  writes 62 MB; over Wi-Fi it takes 102 s on a DE10-Nano.

# Detection

The menu runs the official Main, and the other one starts only with an
`RA_` core. So the detection looks for rcheevos' marker in the running
Main, then in every Main that a `main=` line of `MiSTer.ini` names. It
reads each binary once per session, about 150 ms on the DE10-Nano, behind
the busy popup, and again after an update, an installation or a rollback.

# Differences from Degauss

* AUTO falls back to a `<core>` when the system's own core is not
  installed.
* One list, CORE VERSION, instead of two (family and version).
* Only the newest unstable build is offered.
* Degauss prepares its search at start; here nothing is searched before it
  is needed.

[^degauss]: Degauss README: installed core launchers, RetroAchievements and Unstable cores, Core Preference, Dual SDRAM, Turbo builds (PolyForm Noncommercial: behaviour only)
[^degauss-131]: Degauss 1.3.1 release notes: cached core-variant search, MSX1 tapes and VHDs on the unified MSX core, older 1chipMSX builds
[^degauss-ra]: Degauss RA Main notes: [RA_*] main= selection, odelot's v1.18.0
[^degauss-136]: Degauss 1.3.6 release notes: RA Main 1.19.0, the renamed Power Macintosh 7300 core
[^odelot]: odelot's RetroAchievements Main_MiSTer v1.19.0 (GPL-3.0) and its required cores
[^ua-model]: Update_All settings screen: the RetroAchievements cores database and its mister_ini_add [RA_*] main=MiSTer_RA
[^ua-ra]: Update_All retroachievements_service.py (retroachievements.cfg)
[^ua-ini]: Update_All mister_ini_edits.py (mister_ini_add, mister_ini_del)
[^ra-db]: Update_All's RetroAchievements cores database (MiSTer_RA, _RA_Cores)
[^main-cfg]: Main_MiSTer cfg.cpp (ini_get_section: wildcard sections, setname)
[^main-user-io]: Main_MiSTer user_io.cpp (main= restart into another Main, orig_name and core_name)
[^msx]: Unified MSX core CONF_STR (SC0 VHD, S1 DSK, F3 ROM, F5 CAS)
[^msx-old]: 1chipMSX core CONF_STR (S,VHD only)
