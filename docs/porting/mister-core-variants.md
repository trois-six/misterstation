---
type: Porting Notes
title: "Porting notes: MiSTer core builds and RetroAchievements on MiSTer"
description: How MiSTerStation offers the builds of a system's core installed on the card (RetroAchievements, unstable, Dual SDRAM, Y/C, LLAPI, compatible cores such as the unified MSX core) per system and per game with a STANDARD FIRST or RETROACHIEVEMENTS FIRST preference, enables Update_All's RetroAchievements cores database with its MiSTer.ini line, installs odelot's RetroAchievements Main_MiSTer on request with a rollback, and detects that Main, with the owner's decisions, the costs, the deviations and the board check.
tags: [porting, mister, cores, retroachievements, mgl, update_all, degauss, msx]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T10:30:00Z }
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

The owner's decision of 2026-12-16 ("everything Degauss has"): three
linked MiSTer features, re-implemented from Degauss's documented
behaviour[^degauss] (its code is not used):

1. the builds of a system's core installed on the card, chosen per
   system and per game, with a global preference;
2. Update_All's RetroAchievements cores database offered in OPTIONAL
   DATABASES with the `MiSTer.ini` line it needs;
3. an installer, on request only, for odelot's RetroAchievements
   Main_MiSTer[^odelot] and its cores, with a rollback.

| Part | Code |
|---|---|
| Discovery, AUTO, explicit choice | `src/app/mister/core_variants.rs` |
| `<core>`, `minbuild`, a slot's own core | `src/app/mister/spec.rs` (`CompatCore`, `plan_on`) |
| The launch | `src/app/mister/launcher.rs` (`plan_with`, `GameChoice`) |
| The choice of a game, the preference | `src/app/file_data.rs` (`mister_choice`, `get_core_variant`) |
| EMULATOR SETTINGS, game options | `src/app/guis/gui_emulator_settings.rs`, `gui_system_options.rs` |
| The RetroAchievements database | `src/app/mister/system/update/{ua_catalog,catalog,mister_ini}.rs`, `guis/mister/{updates,optional_databases}.rs` |
| The installer | `src/app/mister/system/update/ra_main.rs`, `guis/mister/retro_achievements_main.rs` |
| The detection | `src/app/retro_achievements.rs` (`detect_mister_unlock`, `mister_main_candidates`) |
| Offline files | `tools/offline-update/prepare_offline_update.py --retroachievements` |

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

These are the layouts of Update_All's databases (Distribution and its
DB9 fork, the unstable nightlies, TheJesusFish's Dual RAM cores, the Y/C
builds, the LLAPI folder, the RetroAchievements cores) and the ones
Degauss documents[^degauss]. Each variant is the newest file of exactly
its name (`rbf_base_name`): `N64_80MHz` beside `N64` is another core, so
the reference written is pinned to the file when Main's prefix lookup
would pick a longer name (`mgl::pinned_reference_in`), which every launch
now does, AUTO included (Degauss: "a Turbo file cannot accidentally
replace it").

`<core>` children of `<mister>` declare the other cores running a
system's games (Degauss's compatible cores), each with its label,
optional set name (`same_dir`), `minbuild` and own slots. The shipped
`es_systems.cfg` declares: the unified MSX core for `msx` (from build
20261118, its own slots), Neo Geo Turbo V2 and Turbo
(`_Console/console_extra`, set name `NEOGEO_TURBO` in the Neo Geo's
folder) for `neogeo` and `neogeomvs`, N64 Turbo (80 MHz, `_Other`) for
`n64`, PSX 2X CPU (`_Other`) for `psx`, the 70 MHz build
(`_Computer/MacPPC7300`) for `macppc`.

A core the distribution renamed is found under both names
(`RENAMED_CORES`, every variant): the Power Macintosh 7300's 100 MHz
build was `MacPPC7300_OC_<date>.rbf` and is `MacPPC7300OC_<date>.rbf`
since December 2026. The current name is looked for first; an
`es_systems.cfg` with either name launches the file that is there. AUTO
keeps the 100 MHz build, the 70 MHz one when it is alone
(Degauss[^degauss-136]).

## Choosing

* EMULATOR SETTINGS, in MiSTer mode: CORE PREFERENCE first (STANDARD
  FIRST, the default, or RETROACHIEVEMENTS FIRST: `MiSTerCorePreference`
  in `es_settings.cfg`), then the systems whose core has two builds at
  least (or a chosen one gone). A system's menu: CORE VERSION (AUTO and
  the installed builds), `<system>.corevariant`. The main menu shows the
  entry on a MiSTer with such systems, without looking at the card.
* A game's options (ADVANCED GAME OPTIONS), and the system's: CORE
  VERSION, `<system>["<file>"].corevariant`; AUTO is the system's choice
  (Degauss's "Use System Setting"). ADVANCED SYSTEM/GAME OPTIONS are
  offered for every MiSTer system for it.
* AUTO: the preferred build of the system's core, else the other one,
  else the first installed `<core>`; never an unstable build (Degauss's
  Default). Nothing installed: the system's reference as before (CORE IS
  MISSING).
* An explicit choice not installed: the launch fails before Main is asked
  (`CoreNotFound`, exit code 205: CORE IS MISSING), never another core
  (Degauss). The menus show it as `<LABEL> (NOT INSTALLED)`.
* A RetroAchievements build is launched under the set name `RA_<set>`
  (the game's set name, else the core's name: `RA_NES`, `RA_FDS`) with
  `same_dir="1"`, as Update_All's launchers do, so that `MiSTer.ini`'s
  `[RA_*]` section (Main matches a wildcard section against the set name)
  starts the RetroAchievements Main[^main-cfg][^main-user-io]; odelot's
  Main identifies the console from the core's own name, which the set
  name does not change.
* Main's favorites written from MiSTerStation keep the system's core (an
  MGL without choices, as for the Batocera core choice).

## MSX: Degauss's rules

Degauss 1.3.1[^degauss-131]: "MSX1 tapes and VHDs use the unified MSX
core even when a primary MSX1 Unstable build is saved for other media.
Older 1chipMSX builds no longer accept ROM launchers they cannot load."

* A `<slot>` naming its own `rbf` keeps it whatever is chosen (a variant
  or a Batocera core): `msx`'s `.cas` (F5) and `.vhd` (SC0) slots name
  `_Computer/MSX`.
* `minbuild="20261118"`: the unified core took the name `MSX` of the
  1chipMSX core, which loads only a VHD (`S,VHD`[^msx-old]); an older
  build installed fails the launch (CORE IS MISSING, its build named in
  the log) and is not offered as a `<core>`. `msx2`'s ROM slot carries it
  too.
* `msx2`'s VHD slot index was 1 (the unified core's Drive 1 floppy):
  both the 1chipMSX core (`S,VHD`) and the unified core (`SC0`)[^msx]
  mount it as index 0. Fixed.

## Cost

Nothing until EMULATOR SETTINGS or a game's options open, or a game is
launched in MiSTer mode. Each core folder is listed once and kept while
its modification time is unchanged (a file added or removed in a FAT or
exFAT folder changes it; a listing within 2 s of the folder's time is not
trusted, FAT keeping times to 2 s): one `stat` per folder and use.
Opening EMULATOR SETTINGS lists about ten folders for all systems
together (`_Console`, `_Computer`, `_Other`, `_RA_Cores/Cores`,
`_Unstable`, `_LLAPI`, the Dual SDRAM and Y/C folders that exist); a
launch lists the folder of the build it takes (AUTO with the preferred
build installed: the core's own folder, already listed by the launch's
check before). Memory: the names of those folders (a few KB). Estimate on
the DE10-Nano: 2 to 10 ms for the first opening (cold SD reads), under
1 ms afterwards; no thread, timer or start-up work (Degauss 1.3.1 caches
its search at start-up; here nothing is searched before it is needed).

# The RetroAchievements cores database

Update_All enables `theypsilon/RetroAchievementsDB_MiSTer` with its
section and a `mister_ini_add` of `[RA_*] main=MiSTer_RA`[^ua-model],
which OPTIONAL DATABASES left out (no `MiSTer.ini` edit). Now:

* `catalog::INI_EDITS` lists the reviewed edits (this one only); the
  reader of Update_All's files captures the literal targets of a
  database's `mister_ini_add` effects (in its actions and the functions
  they call) and offers it when they are exactly the reviewed ones; a
  change in Update_All's file takes it out again until reviewed. The
  frontends (`[MiSTer] main=`, which would replace MiSTerStation's Main)
  and the other per-core Mains (Physical CD, the ports) stay out.
* Adding it writes `downloader.ini`, then `[RA_*] main=MiSTer_RA` with the
  system menus' INI writer (`mister_ini::add`: an existing value replaced,
  a missing section added at the end, `MiSTer.ini.bak` kept, a file
  changed meanwhile refused); a failure takes the database back out.
  Update_All bug avoided: a `main=` naming another existing Main in that
  section (Degauss's `degauss/MiSTer_RA_Degauss`, which Degauss asks its
  users to put there[^degauss-ra]) is kept. The confirmation says what
  `MiSTer.ini` gets; then a message asks for the account in
  RETROACHIEVEMENT SETTINGS.
* Removing it removes the line when it still holds `MiSTer_RA`, and the
  section when nothing else is left (`mister_ini_del`[^ua-ini]).
* `retroachievements.cfg`: Update_All downloads odelot's template when
  the file is missing[^ua-ra]. Not here (no network for an edit of the
  list): the file is written by RETROACHIEVEMENT SETTINGS with the account
  (`write_mister_config`, the fork's other keys at their defaults).
* Offline: the database's files come through START LOCAL MEDIA UPDATE
  like every database (`prepare_offline_update.py --ini` with the
  section).

# odelot's RetroAchievements Main_MiSTer

RETROACHIEVEMENT SETTINGS > MAIN_MISTER WITH RETROACHIEVEMENTS (MiSTer
mode, `mister-system`): STATUS, the `[RA_*]` Main, INSTALL FROM THE
INTERNET, INSTALL FROM <drive> for each offline folder holding the
release, ROLL BACK when MiSTerStation installed it. Nothing happens
until the user confirms.

* What: release v1.19.0 (2026-12-22, Degauss 1.3.6 bundles
  it[^degauss-136]) as
  `MiSTer_RA` beside the official `MiSTer`, its 15 cores in
  `_RA_Cores/Cores`, their launchers `_RA_Cores/<Core>.mgl` (when
  missing), `achievement.wav`, `retroachievements.cfg` from the release
  only when missing, and `[RA_*] main=MiSTer_RA`: Update_All's layout
  (its database holds the same files[^ra-db]). The release's own
  instructions copy its `MiSTer` over the official Main; this does not.
* Pinned: each file's size and MD5 (`ra_main::PINS`), checked before
  anything is replaced; the cores and Main land through temporary names
  and renames; a file missing or different installs nothing.
* Network (only when asked): the GitHub release downloads, through the
  updater's fetcher (Downloader's timeouts, `http_proxy`); no address:
  NO NETWORK at once; a clock not set waited for 10 s, then said.
* Offline: an offline update folder on the SD card or a drive, its
  `mirror/` (as `prepare_offline_update.py --retroachievements` fills it)
  or `retroachievements/` with the files under their release names.
* v1.19.0 adds the hardcore mode of the Saturn, the 32X and the Mega
  CD[^odelot], with new builds of these three cores; the twelve others,
  the sound and the configuration template are v1.18.0's. HARDCORE MODE
  (RETROACHIEVEMENT SETTINGS) writes `hardcore=1` in
  `retroachievements.cfg` for every core. STATUS shows the release
  installed; installing again upgrades it.
* Rollback: the `MiSTer_RA` replaced is kept as `MiSTer_RA.previous`;
  `misterstation/retroachievements-main.txt` records, at the first install,
  the `[RA_*]` value found and whether a `MiSTer_RA` was there. ROLL BACK
  puts the previous Main back, or removes `MiSTer_RA` when there was none
  (an identical one, Update_All's, stays), and the line as it was. The
  cores stay. An upgrade over the Main of an earlier release this
  installer pinned (`Pins::earlier`) does not keep that one: the rollback
  still gives what the first install found.
* Cost: nothing until the screen opens (four `stat`s, `MiSTer.ini`, one
  `stat` per drive); an install reads about 62 MB (the 1 MB zip in
  memory, the cores streamed to the card) and writes them.

# Detection

`detect_mister_unlock` looked only at the running Main. With the RA Main
selected by `[RA_*]`, the menu runs the official Main, and the RA Main
starts only with an `RA_` core: the detection now checks the running
Main, then every Main a `main=` line of `MiSTer.ini` names (a relative
name under Main's root, existing files only) for rcheevos' marker, and
is reset after an update, an install, a rollback (the next opening of
RETROACHIEVEMENT SETTINGS looks again). Cost: one read of each binary
found (1.5 MB for MiSTer_RA) behind the busy popup, once per session or
change.

# Deviations

* AUTO falls back to a `<core>` when the system's core is not installed
  (Degauss: "Automatic keeps the ordinary core preferred when it is
  installed").
* One CORE VERSION list instead of Degauss's two (launch core family and
  version): the families are its entries (DUAL SDRAM UNSTABLE for the
  unstable Dual SDRAM build).
* Only the newest unstable build is offered (Degauss lists each matching
  build); the unstable folder holds one per core.
* No `degauss-user.toml`: `<core>` children of `es_systems.cfg` declare
  other cores.
* A light gun game launched while a Sinden is plugged takes the core's
  Sinden build when installed, whatever build is chosen (the Sinden needs
  its border; no RetroAchievements build has one).

# Tests

`core_variants/tests.rs` (every layout, pinning, AUTO, explicit choice,
compatible core and `minbuild`, the folder cache), `launcher.rs`
(`core_variants_go_into_the_mgl`,
`msx1_tapes_and_hard_disks_use_the_unified_msx_core`), `spec.rs`,
`gui_emulator_settings/tests.rs` (CORE VERSION, CORE PREFERENCE, a game's
choice), `ua_catalog/tests.rs` (`a_reviewed_mister_ini_edit_is_offered`),
`ini.rs` and `mister_ini.rs` (the line added and removed as Update_All
does, another Main kept), `ra_main/tests.rs` (install from a folder,
rollback, a missing or different file, the mirror, the tool's table),
`retro_achievements/tests.rs` (`the_mains_mister_ini_selects_are_checked_too`).

# Board check

2026-12-16, DE10-Nano, official Main 20261203 and `menu.rbf`, the build
of this change in a scratch home (the board left as found afterwards):

* **Plain Main**: RETROACHIEVEMENT SETTINGS found no rcheevos marker
  (148 ms cold, one binary; 48 ms later), no HARDCORE MODE row.
* **EMULATOR SETTINGS**: CORE PREFERENCE alone (only standard builds on
  the card); after the install, the systems with games and an RA build
  listed (NES, SNES, Mega Drive, Master System...), NES's CORE VERSION
  AUTO / STANDARD / RETROACHIEVEMENTS.
* **Install from the network** (Wi-Fi): 102 s for the release and the 15
  cores (62 MB), every file at its pinned MD5, `[RA_*] main=MiSTer_RA`
  appended, `retroachievements.cfg` from the release (none before).
* **Detection after it**: `/media/fat/MiSTer_RA has rcheevos in 170 ms (2
  checked)`; HARDCORE MODE shown.
* **The file written on closing the menu**: switching HARDCORE MODE (with
  RetroAchievements off, so no login) changed `hardcore=0` to `1` and
  nothing else (the template's last line got its final newline).
* **A core load**: with RETROACHIEVEMENTS FIRST, a game launched AUTO on
  `_RA_Cores/Cores/NES` as `RA_NES` (`same_dir`); Main restarted as
  `/media/fat/MiSTer_RA` (`/proc/<pid>/exe`, `CORENAME` `RA_NES`), and
  back on the menu core as the official `MiSTer`. The board's games are
  all light gun games, which take the Sinden builds while its Sindens are
  plugged: the game was a blank NROM image in the scratch home.
* **An achievement unlocked**: needs a RetroAchievements account (the
  owner's credentials in `retroachievements.cfg`): not tried.
* **Offline install** from `misterstation-offline-update/retroachievements`
  on the SD card: INSTALL FROM CARTE SD offered, Main installed, the cores
  already there kept (their MD5 checked).
* **Rollback** (twice): `MiSTer_RA` removed, `MiSTer.ini` back to the same
  bytes (MD5), the state file removed; the detection then found the plain
  Main again.

[^degauss]: Degauss README
[^degauss-131]: Degauss 1.3.1 release notes
[^degauss-136]: Degauss 1.3.6 release notes
[^degauss-ra]: Degauss RA Main notes
[^odelot]: odelot's RetroAchievements Main_MiSTer
[^ua-model]: Update_All settings screen
[^ua-ra]: Update_All retroachievements_service.py
[^ua-ini]: Update_All mister_ini_edits.py
[^ra-db]: Update_All's RetroAchievements cores database
[^main-cfg]: Main_MiSTer cfg.cpp
[^main-user-io]: Main_MiSTer user_io.cpp
[^msx]: Unified MSX core
[^msx-old]: 1chipMSX core
