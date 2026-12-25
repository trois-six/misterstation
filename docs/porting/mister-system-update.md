---
type: Porting Notes
title: "MiSTer updater (src/app/mister/system/update)"
description: "How MiSTerStation updates a MiSTer (cores, Main_MiSTer, optional databases, the Linux image, the automatic check and updates from a USB drive) while staying compatible with Downloader and Update_All."
tags: [porting, mister, system, updates, downloader, linux, batocera]
status: draft
sources:
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue and splash screens" }
  - { id: dl-readme, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/README.md", title: "Downloader_MiSTer README (options)" }
  - { id: dl-dbs, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/custom-databases.md", title: "Downloader_MiSTer custom databases" }
  - { id: dl-archives, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/custom-databases-archives.md", title: "Downloader_MiSTer archives" }
  - { id: dl-filters, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/download-filters.md", title: "Downloader_MiSTer download filters" }
  - { id: dl-dropin, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/drop-in-databases.md", title: "Downloader_MiSTer drop-in databases" }
  - { id: dl-check, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/check.md", title: "Downloader_MiSTer check" }
  - { id: dl-pc, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/pc-launcher.md", title: "Downloader_MiSTer PC launcher" }
  - { id: dl-uninstall, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/uninstall.md", title: "Downloader_MiSTer uninstalling databases" }
  - { id: dl-remover, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/ini_section_remover.py", title: "Downloader_MiSTer ini_section_remover.py (database section removal)" }
  - { id: dl-config-reader, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/src/downloader/config_reader.py", title: "Downloader_MiSTer config_reader.py (implicit default database)" }
  - { id: ua-dbs, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/databases.py", title: "Update_All_MiSTer databases.py at UpdateAll_2026-12-10_22.45.44 (database catalog; GPL-3.0, read as data, saved as a test fixture)" }
  - { id: ua-screen, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/settings_screen_model.py", title: "Update_All_MiSTer settings_screen_model.py at UpdateAll_2026-12-10_22.45.44 (groups, descriptions, prompts, advisories; GPL-3.0, read as data, saved as a test fixture)" }
  - { id: ua-transitions, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/transition_service.py", title: "Update_All_MiSTer transition_service.py (renamed and removed database ids)" }
  - { id: ua-releases, resource: "https://github.com/theypsilon/Update_All_MiSTer/releases/tag/UpdateAll_2026-12-10_22.45.44", title: "Update_All_MiSTer release UpdateAll_2026-12-10_22.45.44 (update_all.pyz and its .sha256)" }
  - { id: ua-ini, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/b3be1812a827f94afa2b70018730f58da8eb3324/src/update_all/ini_repository.py", title: "Update_All_MiSTer ini_repository.py (downloader.ini writes)" }
  - { id: ua-doc, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/b3be1812a827f94afa2b70018730f58da8eb3324/src/update_all/downloader_ini_document.py", title: "Update_All_MiSTer downloader_ini_document.py (section text)" }
  - { id: ua-ini-files, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/ini_repository.py", title: "Update_All_MiSTer ini_repository.py at UpdateAll_2026-12-10_22.45.44 (SEPARATE_DB_INI_FILES, its own drop-in files and how it saves them)" }
  - { id: ua-config-reader, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/config_reader.py", title: "Update_All_MiSTer config_reader.py at UpdateAll_2026-12-10_22.45.44 (a database enabled when any file lists it, the artwork style from its db_url)" }
  - { id: ua-select-all, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/settings_screen.py", title: "Update_All_MiSTer settings_screen.py at UpdateAll_2026-12-10_22.45.44 (the packs' select-all switches, saved to update_all.json)" }
  - { id: release, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/releases/download/all_releases/linux_release_20260912.7z", title: "MiSTer Linux release 260912 (updateboot, linux.img)" }
  - { id: main-fpga, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/fpga_io.cpp", title: "Main_MiSTer fpga_io.cpp (app_restart, reboot)" }
  - { id: sinden-cores, resource: "https://github.com/trois-six/misterstation-sinden-cores/blob/main/README.md", title: "misterstation-sinden-cores README (the Sinden cores database)" }
  - { id: sinden-releasing, resource: "https://github.com/trois-six/sinden-ui/blob/master/driver.lock", title: "sinden-ui driver.lock (the driver's released binaries)" }
  - { id: bato-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (START LOCAL MEDIA UPDATE)" }
  - { id: bato-api, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp", title: "Batocera ApiSystem.cpp (canLocalUpdate, updateSystem)" }
  - { id: bato-upgrade, resource: "https://github.com/batocera-linux/batocera.linux/blob/8a4f764a8259955a06e1b3028a4a497e9f8f82e2/package/batocera/core/batocera-scripts/scripts/batocera-upgrade", title: "batocera-upgrade (--check-media-upgrade, --media-upgrade)" }
  - { id: bato-network-thread, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/NetworkThread.cpp", title: "Batocera NetworkThread.cpp (CheckUpdatesComponent, the UPDATE AVAILABLE notice)" }
  - { id: bato-watchers, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/watchers/WatchersManager.cpp", title: "Batocera WatchersManager.cpp (first check after 5 s, every 24 h, paused during games)" }
---

# Scope

`src/app/mister/system/update/` checks and installs the cores, MRAs,
Main_MiSTer, `menu.rbf` and every other file of the databases listed in
`downloader.ini`, and the Linux image. MiSTer users normally do this with
two scripts, Downloader and Update_All; the updater does it from the menus
and keeps **Downloader's local store in Downloader's own format**, so that
both scripts stay usable, before and after it.

Nothing here comes from ES. Downloader is GPL-3.0: its behavior and file
formats are re-implemented from its documentation and from what it does to
a card, and differential tests compare the two; no code is copied.

| File | Content |
|---|---|
| `mod.rs` | `Setup`, `run_check`, `run_update`, `UpdateTask` (worker thread and progress card), the run lock, the reboot |
| `config.rs` | `downloader.ini` and its drop-ins |
| `db.rs`, `filter.rs`, `paths.rs` | databases (validation, path and URL rules), download filters, target paths (SD card, external drives) |
| `store.rs`, `json.rs` | the local store, its 13 migrations and its fingerprints; JSON written as Python's `json.dumps` does |
| `importer.rs`, `check.rs` | the update; the read-only check |
| `fetch.rs`, `space.rs`, `clock.rs` | transfers and their verification, free space, the wait for a usable clock |
| `linux.rs` | the Linux image and bootloader (feature `mister-linux-update`) |
| `catalog.rs`, `ua_catalog.rs`, `catalog_source.rs` | the list of [optional databases](#optional-databases): the one in use, the reader of Update_All's files, its updates |
| `ini_edit.rs`, `ua_store.rs`, `mister_ini.rs` | the edits of `downloader.ini`, of Update_All's own files and of `MiSTer.ini` |
| `core_news.rs` | [CORE UPDATES](degauss-system-features.md#core-updates) |
| `sinden_driver.rs` | [the Sinden driver's program](#the-sinden-driver) |
| `ra_main.rs` | [the RetroAchievements Main_MiSTer](#the-retroachievements-main_mister) |
| `systems_catalogue.rs` | [the systems catalogue](mister.md#catalogue-updates-without-a-release) |
| `local.rs`, `release.rs` | [START LOCAL MEDIA UPDATE](#start-local-media-update) and the release it installs |
| `auto_check.rs` | the MiSTer part of the [automatic check](#automatic-check-for-updates) |

# Cost

The updater is free when unused: with no job there is no thread,
descriptor, timer or file read. A job is one thread
(`misterstation-update`, 512 KiB of stack) that ends with it.

| State | Memory | Reads | SD writes |
|---|---|---|---|
| Check | one database at a time, then the store with its files' hashes alone, if the fingerprints do not settle it ([memory](#memory)): 6.4 MB at the peak on x86-64 with Distribution installed | `downloader.ini`, the fingerprints, sometimes the store | 0 |
| Update | the databases and the whole store (13.2 MB at the peak on x86-64 for an installed Distribution), 64 KiB transfer buffers | each recorded file is `stat`ed; a file is hashed only when the store does not vouch for it | the new files through a temporary name, one atomic write for each store file |
| Linux update | about 70 MB: the 64 MiB LZMA2 dictionary and buffers | the archive once | the archive (126 MB), the unpacked files (400 MB), the bootloader (0.5 MB) |

Archives (cheats, up to 16 MB) are downloaded to `/tmp` and read with
seeks; Downloader holds them in memory.

The code is compiled with the `mister-system` feature, and `linux.rs` with
`mister-linux-update`, which adds `sevenz-rust2`. The updater adds about
0.5 MB to the binary and the Linux update 0.2 MB. `sevenz-rust2` is pinned
to the release that uses the same `lzma-rust2` as `chd` (the hashes of
RetroAchievements), so that the build has one LZMA crate.

# APIs for the menus

`UpdateTask::spawn(job, setup, ui_thread, on_done)` is the menus' entry
point. The job runs on its thread, shows Batocera's progress
card[^notifications] (database or archive, file, percentage) and posts its
result to the UI thread. `cancel()` stops it after the current read;
dropping a running task cancels and joins it.

* `run_check` gives each database's state (`UpToDate`, `UpdateAvailable`
  with the number of files whose hash differs, or `Failed`) and the Linux
  release when it differs from `/MiSTer.version`. It writes nothing.
* `run_update` takes the run lock, installs and saves the store. Its
  report lists the installed, removed and failed files, the failed
  databases, the files kept because of `overwrite: false`, the full
  partitions and the unused filter terms. A Linux release is only offered:
  installing it is a separate, confirmed step.
* `reboot_pending()` is true from the moment `MiSTer`, `menu.rbf` or any
  file marked `reboot` is about to be put in place, while the update still
  runs, until the system restarts. The launcher refuses to start a core
  meanwhile ([why](#main_mister-update)). `/tmp/misterstation_needs_reboot`
  keeps the state for a MiSTerStation started again before the reboot.
* `reboot_via_init()` syncs and asks BusyBox init to reboot, which unmounts
  the card first.

# Automatic check for updates

Batocera's `CheckUpdatesComponent`[^bato-network-thread], run by its
`WatchersManager`[^bato-watchers], tells the user that an update exists. So
does MiSTerStation: this check is one of the few network accesses it makes
on its own. It only checks and notifies, never downloads, and says nothing
when it fails. The schedule is in `app::update_check`, for every
installation; on MiSTer it runs `auto_check.rs`.

| | Batocera | MiSTerStation |
|---|---|---|
| Setting | `updates.enabled` in `batocera.conf`, on; CHECK FOR UPDATES in UPDATES & DOWNLOADS | the same key, on (in `es_settings.cfg` on a MiSTer); CHECK FOR UPDATES AUTOMATICALLY in UPDATES |
| First check | 5 s after the start | 30 s after: not during the loads of the first screen, and after a MiSTer's Wi-Fi and network time have come up |
| Next checks | every 24 h | the same; within 1 s when the user turns the setting on and a check is overdue |
| During a game | paused | not run; a due check runs once back |
| What is checked | `batocera-upgrade --check-upgrade` | MiSTer: the databases of `downloader.ini`, the Linux release, MiSTerStation's release and systems catalogue. Batocera: `batocera-config canupdate`, as its manual check. Elsewhere: MiSTerStation's release |
| Update found | a toast, no more checks | the same toast, naming what is new (`MISTERSTATION 0.2.0`, `SYSTEMS CATALOGUE REVISION 4`, two databases at most, `LINUX 261011`), no more checks until the next start; MiSTer's UPDATES menu shows the report |
| No network address | the script fails | nothing is asked; one check when an address comes up (a netlink socket, no polling), then the next scheduled one |
| Other failures | silent | silent, one debug line, the next check in 24 h. On MiSTer the check first waits up to 90 s for the network time |

**MiSTerStation's release** is GitHub's latest release of
`trois-six/misterstation`; only a later version than the running one is
reported. `MISTERSTATION_RELEASES_URL` replaces the address: a server, or
a file on the SD card or a USB drive. It is only reported: MiSTerStation
does not install itself over the network
([known limits](follow-ups.md)).

**The systems catalogue** needs no other request: the same answer lists the
release's assets, `mister-catalogue-<revision>.cfg` among them. A revision
newer than the one in use is reported, unless the release itself is newer
(that is what is reported then) or the user has an `es_systems.cfg` of
their own. SYSTEMS CATALOGUE checks the file and installs it.

A check is skipped while a check or an update started from the menu runs.
At exit it is cancelled and its thread joined for up to 2 s.

Waiting costs one `timerfd` in the main loop, with no thread. A check costs
what CHECK FOR UPDATES costs, plus about 5 KB from GitHub, once a day.

## Memory

A store is large: with Distribution installed, 4.9 MB of JSON holding
about 20,000 files. Parsed the ordinary way it takes 38 MB, which a
DE10-Nano cannot spend on a check that runs at every start. So:

* `json.rs` keeps each name once, short names inline, and makes every map
  and list at its exact size; a value takes 16 bytes on ARMv7.
* The text is parsed through a 16 KiB window as it is inflated or read,
  never held whole.
* The check loads the store with its files' hashes alone
  (`LocalStore::load_hashes`): the rest is read, validated and dropped.
  Such a store cannot be saved.

**The check runs in a child process** (`update_check::process`), started as
`/proc/self/exe --update-check`. Run on a thread, it left the resident
memory 7 to 8 MB higher for good: musl's allocator gives a group of blocks
back only when all are free, and the UI's allocations settle in the groups
the check just freed. With the child, what stays is under 1 MB. The child
writes its log lines, the report and the outcome on its standard output;
it dies with the thread that reads them. If it cannot start, the check runs
on the thread. On Batocera the check runs Batocera's script and needs no
child.

# Optional databases

Batocera's CONTENT DOWNLOADER installs optional content from a store. On
MiSTer the optional content is the community's databases, which Downloader
installs once `downloader.ini` lists them, and which Update_All offers in
its settings screen. OPTIONAL DATABASES in UPDATES
(`src/app/guis/mister/optional_databases.rs`) offers the same ones:

* **LIST IN USE**: BUILT IN, UPDATE_ALL or FILE, and its date;
* **UPDATE THE LIST** and **LOAD THE LIST FROM A FILE**
  ([below](#the-list-and-its-updates));
* **ADD A DATABASE**: [the user's own](#databases-of-the-users-own);
* **GAME ARTWORK DATABASES**: the artwork packs by system, for the MiSTer
  Artwork scraper ([artwork scrapers](degauss-artwork-scrapers.md));
* Update_All's databases, in its groups and order, each INSTALLED or NOT
  INSTALLED; then MiSTerStation's own (the
  [Sinden cores](#the-sinden-cores-database)); then OTHER DATABASES: those
  of `downloader.ini` the list does not know, NO LONGER IN UPDATE_ALL'S
  LIST or ADDED BY YOU.

Adding or removing a database edits `downloader.ini` after a confirmation,
which first says what the database needs. START UPDATE then installs its
files, or no longer updates them. Edits take the updater's run lock: none
is possible while an update, Downloader or Update_All runs.

## Catalog

The list in use (`catalog::load`) is the one saved by UPDATE THE LIST or
LOAD THE LIST FROM A FILE, else the built-in one
(`catalog_builtin.json`, made from Update_All's release
`UpdateAll_2026-12-10_22.45.44`[^ua-releases], 36 databases). Section names
and URLs are written exactly as Update_All writes them[^ua-ini][^ua-doc].
Titles, descriptions and requirements are Update_All's English texts,
untranslated, as Batocera's store descriptions are.

`ua_catalog.rs` reads the list from two of Update_All's source files,
`databases.py`[^ua-dbs] and `settings_screen_model.py`[^ua-screen].
Update_All publishes it in no other form. A strict reader
(`ua_catalog/python.rs`) parses their Python without evaluating anything
and refuses any form it does not know, so a change in Update_All gives a
clear error instead of a wrong list. A result with fewer than 10 databases
is refused too.

A database is offered when adding its section to `downloader.ini` is all
it takes. So these are not:

* the main database's forks and the other choices between several URLs;
* the packs of manuals and artwork: about 170 databases, some of several
  gigabytes. The artwork has a screen of its own;
* the databases for which Update_All also edits `MiSTer.ini` (Physical CD,
  the ARM ports...): their files alone would not work. One such edit is
  known and done (`catalog::INI_EDITS`): the
  [RetroAchievements cores](mister-core-variants.md) need
  `[RA_*] main=MiSTer_RA`, written and removed with the database;
* a database whose section depends on another setting (the wallpapers,
  filtered by the screen's shape). JTCORES and the Coin-Op Collection are
  written without a filter, Update_All's default;
* `distribution_mister`, which is never edited here, and
  `update_all_mister`.

Update_All also renames and removes databases[^ua-transitions]. Those, and
any that an earlier list offered, stay known as former databases: when
`downloader.ini` still lists one, the user can remove it. MiSTerStation
does not remove it by itself.

## The list and its updates

Both are done only when the user asks:

* **UPDATE THE LIST** asks GitHub for Update_All's latest release, then
  downloads the two files at its tag (4 MB at most each). Without a network
  address it fails at once; a clock not set yet, with which certificates
  cannot be checked, is waited for 10 s at most.
  `MISTERSTATION_UPDATE_ALL_RELEASES` and `MISTERSTATION_UPDATE_ALL_SOURCES`
  replace the two addresses (a server or a folder).
* **LOAD THE LIST FROM A FILE** needs no network: it reads the two files
  from an `update_all.pyz`[^ua-releases], found in an
  [offline update folder](#the-folder) or where Update_All keeps its own.

A list that cannot be read changes nothing and the reader's message is
shown. A valid one is saved in
`/media/fat/misterstation/optional_databases.json`, atomically, in a format
of MiSTerStation's. A saved list that cannot be read is ignored, and the
screen says why.

## Databases of the user's own

ADD A DATABASE takes a URL (then the database's id), a path on the card or
a drive, or one of the `.json` and `.json.zip` files found in the
[offline update folders](#the-folder). A file gives the id itself, since
Downloader requires the section to match the file's `db_id`[^dl-dbs]. The
id must be a section name `configparser` reads back unchanged, and the URL
one Downloader opens. A host on the LAN is allowed, as in Downloader.

## Editing rules

`ini_edit.rs` changes the text of `downloader.ini` in place and keeps every
other byte, line endings included:

* **Add**: the section goes at the end, after a blank line. Downloader runs
  `[distribution_mister]` implicitly as long as the file has no database
  section[^dl-config-reader], so the first section added is preceded by
  that one: the main database would be lost otherwise.
* **Remove**: the header and every line up to the next header go, as
  Downloader's `update.sh --uninstall` does[^dl-uninstall][^dl-remover]. A
  repeated section goes too; Downloader removes only the first, and the
  second would take over.
* **Refused**: `[MiSTer]`, `[DEFAULT]` and `[distribution_mister]`; a file
  Downloader itself would refuse; a database defined only in a drop-in file
  that belongs to the user or another tool (the screen names the file). The
  edited text is read again before it is written, and refused when it does
  not give the expected databases.
* **The files of a removed database stay on the card**, as with Downloader's
  updates; only its uninstaller deletes them. The confirmation says so.

## Update_All's own files

Update_All keeps four kinds of databases out of `downloader.ini`, in
drop-in files next to it[^ua-ini-files]: `downloader_bios_db.ini`,
`downloader_arcade_roms_db.ini`, `downloader_chipster6502_artworkdb.ini`
(artwork) and `downloader_ajgowans_manualsdb.ini` (manuals). It takes a
database for enabled when any file lists it, and reads the style of a box
pack from its URL[^ua-config-reader].

MiSTerStation does the same, so that a database enabled in either tool
shows enabled in the other, either can disable it, and running one after
the other neither duplicates nor drops an entry:

* such a database is added to Update_All's file for it, in Update_All's
  format, and removed from there and from `downloader.ini`. A file left
  empty is deleted;
* Update_All's store (`Scripts/.config/update_all/update_all.json`) has a
  *Select All* switch for each kind of pack, which enables every pack again
  at each run[^ua-transitions][^ua-select-all]. Removing a pack turns that
  switch off first, the only member changed; if the store cannot be
  written, the removal is refused;
* the style first proposed for an artwork pack is the one Update_All's
  store gives it. The style chosen here is not written to the store:
  Update_All reads it from the URL.

## The Sinden cores database

`trois-six/misterstation-sinden-cores`[^sinden-cores] rebuilds, every day,
the official cores for light gun games with the white border a Sinden light
gun needs, and publishes them as a Downloader database
(`misterstation_sinden_cores`). They go to
`_LightGun/<Core>-Sinden_<YYYYMMDD>.rbf`, a folder no other database uses.

They are installed like any optional database. The first time a Sinden is
found (`src/app/guis/mister/sinden_cores.rs`), a message box offers to add
the database, once (`SindenCoresOffered` in `es_settings.cfg`), unless
`downloader.ini` already lists it. YES only writes the section: plugging in
a gun never downloads cores. A light gun game started with a Sinden plugged
in uses the Sinden build of its core when it is installed
([MiSTer notes](mister.md)).

## The Sinden driver

The gun's driver is a program, `/media/fat/misterstation/sinden-driver`,
which MiSTerStation runs while a Sinden is plugged
([Sinden notes](sinden.md)). It is not in the release: the updater installs
it from `trois-six/sinden-ui`'s releases, named by `driver.lock` on that
repository[^sinden-releasing] (`sinden_driver.rs`).

* **When**: at the end of START UPDATE, if a Sinden was ever plugged here
  or the setting `SindenDriverInstall` is true; and when a Sinden is
  plugged while the program is missing
  ([Sinden notes](sinden.md#the-fetch)). Otherwise nothing is read.
* **How**: `driver.lock` gives the version, the file and its SHA-256. When
  the installed program prints that version, nothing more is done. Else
  the file (32 MiB at most) is downloaded as `sinden-driver.new`, its
  SHA-256 compared, run once with `--version`, then renamed over the
  program. The previous program stays until the new one has run.
* A failure does not fail the update. A new program restarts a running
  driver.
* `MISTERSTATION_SINDEN_DRIVER_LOCK` and
  `MISTERSTATION_SINDEN_DRIVER_RELEASES` replace the two addresses, with a
  local path or a `file://` URL if needed.

## The RetroAchievements Main_MiSTer

odelot's Main_MiSTer with RetroAchievements and its cores are not a
database. They are installed only when the user asks (RETROACHIEVEMENT
SETTINGS > MAIN_MISTER WITH RETROACHIEVEMENTS), from the network or an
offline update folder, each file pinned by size and MD5, in Update_All's
layout. Details: [core builds](mister-core-variants.md).

# START LOCAL MEDIA UPDATE

Batocera's UPDATES menu has START LOCAL MEDIA UPDATE[^bato-menu]: an update
read from a drive. On a MiSTer it is what makes installations without a
network complete: whatever the updater can fetch also installs from files
copied to the SD card or a USB drive. The user's side is in
[MiSTer](../MISTER.md).

## The folder

`misterstation-offline-update/`, at the root of the SD card, of a USB drive
or of a mounted share:

```text
misterstation-offline-update/
  mirror/<host>/<path>                     every file by its URL
  misterstation-<version>-mister.tar.gz    a MiSTerStation release (optional)
  misterstation-<version>-mister.tar.gz.sha256
```

`mirror/` holds what START UPDATE would download, each file at the path of
its URL (`local::mirror_path`: without scheme, port, query and fragment,
the host in lower case, the path percent-decoded). A URL that would leave
the mirror has no place in it and fails.

The other design was databases rewritten with `file://` URLs. A database's
URLs must be `http(s)`, and a rewritten database no longer matches its
fingerprint, so every run would process it again, Downloader's too. With a
mirror the databases keep their bytes and only the fetcher differs.

`tools/offline-update/prepare_offline_update.py` (Python 3.9 or later,
standard library only, shipped in the MiSTer release) fills the folder on a
computer that has the network, from a copy of `downloader.ini`: databases,
files, archives and the Linux release, each checked against its MD5 and
size. `--sinden-driver`, `--misterstation <tarball>`, `--catalogue`,
`--update-all` and `--retroachievements` add the rest. The folder holds every file of each
database; download filters apply on the MiSTer.

## The run

The run is START UPDATE's, with these differences:

* The folder must hold a database of `downloader.ini` or a release, else
  the run fails before anything is written. Databases that are not in the
  folder are left as they are and named at the end.
* The fetcher (`local::MirrorFetcher`) reads every URL from the mirror and
  never opens a socket. The clock does not matter.
* A missing file fails like a failed download, a corrupt one like a wrong
  download; the other files install.
* The Sinden driver's step runs when the folder has its `driver.lock`.
* LINUX UPDATE then reads its release from the same folder.

The menu row is always shown: knowing whether a folder exists means looking
at the drives, which waits until the user opens it. LOCAL MEDIA UPDATE then
lists the folders found and what each one holds.

## A MiSTerStation release

`release.rs` does what `resources/mister/install.sh` does over SSH, from the
tarball of `scripts/package-release.sh mister`:

* **Checked before anything is installed**: the tarball's SHA-256 against
  its `.sha256`, each file against the `SHA256SUMS` inside, regular files
  and folders only, none outside the top-level folder, at most 512 MiB
  unpacked, and a 32-bit ARM `misterstation`. It is unpacked to
  `/media/fat/misterstation/.offline-update.tmp`; a failure removes that
  folder and leaves the installation as it was.
* **Installed by renames**, the program last: `resources/`, `tools/`, the
  licences, `misterstation-menu.rbf` and `Scripts/misterstation.sh`.
* **`es_systems.cfg`** replaces the installed one only if the user never
  edited it, which its SHA-256, recorded at installation, tells. Otherwise
  it goes next to it as `es_systems.cfg.new`. An installed systems
  catalogue older than the release's is replaced, and kept as the previous
  one ([MiSTer notes](mister.md#catalogue-updates-without-a-release)).
* The new version runs from the next start: the menu offers to restart the
  MiSTer. Files that `resources/` no longer has are kept, as with
  `install.sh`.

## On a Batocera installation

Batocera's own behavior[^bato-menu][^bato-api][^bato-upgrade]
(`src/app/guis/gui_menu/batocera.rs`): the entry appears when
`batocera-upgrade --check-media-upgrade` finds a `boot.tar.xz` on a drive,
and runs `batocera-upgrade --media-upgrade --media`. Batocera bug fixed: it
could start a second `batocera-upgrade` while one ran, both writing
`/boot`; the entry says UPDATER IS ALREADY RUNNING. The MiSTer folder is
not used there.

# Downloader behaviors reproduced

From Downloader's documentation[^dl-readme][^dl-dbs][^dl-archives][^dl-filters][^dl-dropin][^dl-check]
and its observed results.

## Configuration

* `[MiSTer]` options: `base_path`, `base_system_path` (`/media/...`
  only), `storage_priority` (`prefer_sd`, `prefer_external`, `off` and its
  synonyms, or a path, which makes external (pext) entries fail),
  `allow_delete` (0, 1, 2), `allow_reboot` (0, 1, 2), `file_checking`
  (unknown values become `balanced` with a warning), `verbose`,
  `update_linux`, `downloader_timeout`, `downloader_retries`, `filter`,
  `minimum_system_free_space_mb` (512), `minimum_external_free_space_mb`
  (128), `http_proxy`. Values lose surrounding spaces and quotes; integers
  are Python's `int()` (with `_` separators), invalid ones keep the
  default; an invalid boolean refuses the file.
* Every other section is a database (`db_url`, `description`, `filter`);
  `[distribution_mister]` without `db_url` uses Distribution's. `DEFAULT`
  values apply to every section; without any database section, Distribution
  is added. A repeated section is skipped (warning); a repeated
  `[MiSTer]`, a repeated key or a line that is not `key = value` refuses
  the file, like `configparser`.
* Drop-ins: `downloader/*.ini` then `downloader_*.ini`, sorted, hidden
  files skipped, no `[MiSTer]` or `[distribution_mister]`; the first
  definition of a database wins.
* Filter of a database: its `default_options.filter` when the user set no
  global filter (or when it contains `[mister]`), the section's own filter
  over both, `[mister]` replaced by the global filter.

## Databases

* Mandatory `db_id` (lowercased, must match the section), `files`,
  `folders`, `timestamp`; `v` 0 or 1 (v0 `|path` entries become pext
  entries). Archives are renamed to Downloader's internal fields
  (`contents_file`, `internal_summary`, `target_folder_path`, `kind`), at
  the end of the description, as its store records them.
* Paths: relative, no `..`, no `linux/`, `screenshots/`, `savestates/`,
  `downloader/` (except `linux/gamecontrollerdb/...`, and `linux/glow`,
  `linux/lesskey`, `linux/pdfviewer` for Distribution), never `MiSTer.ini`
  and its alternatives, `MiSTer.new`, `downloader.ini`, `downloader_*.ini`;
  `MiSTer`, `menu.rbf`, `Scripts/update.sh` only for Distribution; files
  in `saves/` only with `overwrite: false`. URLs: `http`/`https`, not
  `localhost` or a private address. A file failing these is skipped.
* A file's URL is its `url`, else `base_files_url` plus the path quoted
  as `urllib.parse.quote` does.

## Processing

* Order: Distribution first, then the INI's order. The first database to
  claim a path owns it this run.
* `file_checking`: `balanced` becomes `fastest` when the store has a
  `last_successful_run`, no pext backup, and `previous_free_space.json`
  shows the same partitions with none grown (and no external one shrunk)
  by more than 128 KiB; else `exhaustive`. A store without
  `last_successful_run` forces `verify_integrity`.
* Skip: with `fastest`, a database whose transfer MD5, size and filter
  equal its fingerprint, whose external drives still hold the fingerprinted
  fragments and whose `not_overwritten` files still exist, is skipped
  without reading the store.
* Archives: a summary is taken from the store when its `summary_file` hash
  is unchanged, else downloaded (the stored one is the fallback). An
  archive with fewer than 60 files and less than 100 MB to install is not
  downloaded: its files are fetched one by one. Otherwise it is downloaded
  and the needed members extracted, or all of them when more than 70 % are
  needed (`extract_all_contents`), the filtered ones then removed. A member
  that does not come out right is fetched by URL when possible.
* Per file: missing on the card: fetched; recorded with the same hash: kept
  without reading it; else hashed: kept if equal, kept and noted in
  `not_overwritten` with `overwrite: false`, fetched otherwise. In
  `verify_integrity` every kept file is hashed.
* Space: sizes rounded up to the partition's block size are reserved per
  partition before any transfer; a partition left at or below its minimum
  fails the database (or archive).
* Transfers: retried `downloader_retries` times; MD5 and size verified;
  `tmp`/`backup` honored (`MiSTer` goes to `MiSTer.new`, the old one is
  copied to `.MiSTer.old`, then the rename).
* Removals: recorded entries the database (after its filter) no longer has,
  sorted by path; never a path another store claims (case-insensitively),
  never one whose `tangle` matches a file that failed this run (the
  previous core version stays); `allow_delete` 2 removes only `.rbf`, 0
  nothing. Empty folders are removed, longest first, unless claimed.
* Store: fingerprints of processed databases, removed archives, ownership
  taken from skipped or unconfigured databases (their fingerprint
  invalidated when the file was rewritten), installed files on the SD card
  or on their drive's store (`external`), folders, archive summaries and
  `filtered_zip_data`, empty external fragments dropped, `tags` kept only
  on archive entries. Every configured database gets a store entry. The
  fingerprint files are deleted before the store is written, then
  rewritten.
* Saved only when something changed: `downloader.json` (Python
  `json.dumps` text, members in Downloader's order), the fingerprints (each
  with `external_store_fingerprints`, the sorted MD5s of its external
  fragments' canonical JSON), each drive's `.downloader_db.json` and
  `.downloader_db_fingerprints.json` (removed from drives with nothing),
  `store_replica` copies, then `<stem>.last_successful_run`.
  `previous_free_space.json` is written after a run unless `fastest`
  (removed after failures in `balanced`).

## Main_MiSTer update

`MiSTer` is an ordinary Distribution file (`path: system`, `tmp`, `backup`,
`reboot`), with a trap: once it is replaced, the running Main's
`/proc/<pid>/exe` is a deleted file. At the next `load_core` its
`app_restart` cannot `exec` itself and falls through to a cold hardware
reset[^main-fpga]. So from that moment (`reboot_pending()`) nothing asks
Main to load a core, and the restart goes through init.

## Linux image update

`linux.rs` follows Downloader's Linux updater and the release's
`updateboot`[^release], with guards:

1. The release is offered when the last 6 characters of its version differ
   from `/MiSTer.version`.
2. **Refused**, with nothing written, unless: 80 MiB of memory are
   available; the card has room for five times the archive plus 64 MiB;
   `/media/fat` is the disk's first partition; the disk has a signed MBR and
   its bootloader partition (`p3` in the old layout, else `p2`) has the type
   `0xA2`. The kernel mounts the card itself, so `/proc/mounts` calls it
   `/dev/root`: the device numbers are compared, not the names.
3. The archive is downloaded to `/media/fat/linux.7z` (MD5, size), then
   unpacked to `/media/fat/linux.update` in one pass that also checks every
   CRC. Downloader tests then extracts, but the archive is solid: one pass
   halves the work. An error up to here removes both and has touched
   nothing installed.
4. The user's six files are copied into the new image, mounted through a
   loop device.
5. The files of `linux/` are replaced through temporary ones, the image
   waiting as `linux.img.new`, the previous kernel kept as
   `zImage_dtb.prev`.
6. The bootloader's saved environment is zeroed and `uboot.img` written to
   its partition, then read back past the cache and compared, with one
   retry.
7. The previous image is kept as `linux.img.prev`, the new one takes its
   place, and the caller restarts through init. `linux::remove_previous`
   frees the old image once the new one has booted.

`7za` is not needed; Downloader fetches it.

## Clock

The DE10-Nano has no RTC, and TLS certificates cannot be checked at 1970.
HTTPS waits, 90 s at most, for the clock to reach the release's date, on a
`timerfd` the kernel wakes when `ntpd` steps the clock.

## Concurrency

An update and a Linux update take `/tmp/misterstation-update.lock`
(`flock`) and refuse to run while Update_All, Downloader or `update.sh` runs
from Main's Scripts menu. The lock is released explicitly before the file
closes: a child process forked meanwhile shares the open file and would
hold it.

# Deviations

* Downloads always go to a temporary name (`._downloader_in_progress` or
  the entry's `tmp`), renamed once verified; Downloader writes a new file
  in place. Sizes are checked as well as MD5.
* Databases are processed one after the other. With Downloader's threads, a
  path claimed by two databases goes to whichever is processed first; here
  the INI's order decides. `downloader_threads_limit` is accepted and
  ignored.
* An archive whose description is invalid or whose processing fails keeps
  its stored entries; Downloader removes them.
* A store that cannot be parsed is replaced by an empty one, as Downloader
  does; a store from a newer Downloader (`migration_version` above 13) is
  refused instead of being used.
* The pext-bug backup (`downloader_backup_pext.json`) is honored (it forces
  `exhaustive`) but never written: old `|` paths are migrated.
* Downloader's logs, `--check` exit codes, uninstaller, certificate fixing
  and run signal file are not reproduced.
* Zip archives are read by [`core::utils::zip`](core-utils.md), which is
  stricter than Python's: each member must end at its recorded size with
  the right CRC, and replaces its destination only once complete, so a
  failed extraction leaves the previous file (Downloader truncates it
  first).
* The Linux update keeps the previous image and kernel, verifies the
  bootloader and refuses to start on an unexpected disk; Downloader's
  sequence is otherwise the same.

# Downloader bugs fixed

The updater runs as root and reads third-party databases, USB sticks and
network shares. What lets one of them write, truncate or delete files
outside what a database may install is a bug, fixed here (marked
`// Downloader bug fixed:` in the code). None changes anything for a
well-formed database.

* **Archives**: the target folder follows the path rules of the database's
  files, and only the files the summary lists are extracted. Downloader
  extracts every member, unchecked, under an unchecked folder.
* **`tmp` and `backup`** must be names next to the file, made from its own.
  Downloader takes any path, so a database can truncate, delete or replace
  any file, Main_MiSTer included.
* **Backups** are made of regular files only: a link at the path is
  replaced, never read.
* **Paths already on the card**, recorded files and folders, and those of a
  drive's store are validated like the ones fetched. An invalid one is
  never recorded, nor removed.
* **Files are never written through a symlink**: a link at a file's path is
  replaced. A `.downloader_db.json` on a USB stick linking to
  `linux/zImage_dtb` got the kernel overwritten.
* **Folders that are symlinks** (possible on ext4, NTFS and CIFS) are
  followed only when their real location is one where a database may install
  directly: on a storage the updater manages, at an allowed path. A drive
  whose `games/NES` links to another drive keeps working; one whose
  `games/X` links to `/media/fat/linux` no longer lets an update remove the
  kernel. The refusal is logged with the real location and the update goes
  on. It costs one `realpath` per folder and per run.
* **Sizes are bounded**: 64 MiB for a database, a summary, the JSON inflated
  from them and a drive's store; a download stops as soon as it passes its
  declared size. A document is also refused when its parsed values would
  take more than 64 MiB on ARMv7 (65 KB zipped can otherwise become 1.5 GB
  of values).
* **Addresses are checked when connecting**, redirects included, not only in
  the URL's text: a public name that resolves to a LAN address could
  otherwise make the board query its own network. Behind an HTTP proxy the
  proxy resolves the names and this check cannot apply. The user's own
  `db_url` may be any host or a local file.
* **The Linux image, kernel and bootloader** are accepted from
  Distribution's entry only, like `MiSTer` and `menu.rbf`. Downloader takes
  any database's `linux` entry.
* **`store_replica`** is written only where the database could install a
  file; Downloader writes it to any path the database names.
* **A store of the wrong shape** (`"files": []`, a `null` database) is
  repaired instead of failing the update after the files were installed.

# Checks against Downloader

The results recorded in `tests/fixtures/mister-system/update/expected/`
come from Downloader itself: a series of updates on a card, with every
file's MD5, the store and the fingerprints after each. `cargo test` compares
the updater with them. The live comparison, needed when a new Downloader
changes its behavior, runs both on two cards, compares files and stores,
then runs each on the other's card, which must change nothing:

```sh
git clone https://github.com/MiSTer-devel/Downloader_MiSTer /path/to/Downloader_MiSTer
DOWNLOADER_MISTER_DIR=/path/to/Downloader_MiSTer \
  cargo test --lib update::tests::differential -- --nocapture
# record the expected results again:
DOWNLOADER_MISTER_DIR=... DOWNLOADER_RECORD=1 cargo test --lib update::tests::differential
```

It uses Downloader's PC launcher[^dl-pc], which cannot exercise storage
priority. The 7z reader is checked on a real Linux release with:

```sh
MISTER_LINUX_RELEASE=/path/linux_release_20260912.7z \
MISTER_LINUX_RELEASE_EXTRACTED=/path/extracted/files/linux \
  cargo test --release --features mister-linux-update --lib update::linux -- --nocapture
```

The built-in list of databases is made again from the files saved in
`tests/fixtures/mister-system/update-all/` with
`MISTERSTATION_REGENERATE_CATALOG=1 cargo test --lib ua_catalog`.

[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^dl-readme]: Downloader_MiSTer README (options)
[^dl-dbs]: Downloader_MiSTer custom databases
[^dl-archives]: Downloader_MiSTer archives
[^dl-filters]: Downloader_MiSTer download filters
[^dl-dropin]: Downloader_MiSTer drop-in databases
[^dl-check]: Downloader_MiSTer check
[^dl-pc]: Downloader_MiSTer PC launcher
[^dl-uninstall]: Downloader_MiSTer uninstalling databases
[^dl-remover]: Downloader_MiSTer ini_section_remover.py (database section removal)
[^dl-config-reader]: Downloader_MiSTer config_reader.py (implicit default database)
[^ua-dbs]: Update_All_MiSTer databases.py at UpdateAll_2026-12-10_22.45.44 (database catalog; GPL-3.0, read as data, saved as a test fixture)
[^ua-screen]: Update_All_MiSTer settings_screen_model.py at UpdateAll_2026-12-10_22.45.44 (groups, descriptions, prompts, advisories; GPL-3.0, read as data, saved as a test fixture)
[^ua-transitions]: Update_All_MiSTer transition_service.py (renamed and removed database ids)
[^ua-releases]: Update_All_MiSTer release UpdateAll_2026-12-10_22.45.44 (update_all.pyz and its .sha256)
[^ua-ini]: Update_All_MiSTer ini_repository.py (downloader.ini writes)
[^ua-doc]: Update_All_MiSTer downloader_ini_document.py (section text)
[^ua-ini-files]: Update_All_MiSTer ini_repository.py at UpdateAll_2026-12-10_22.45.44 (SEPARATE_DB_INI_FILES, its own drop-in files and how it saves them)
[^ua-config-reader]: Update_All_MiSTer config_reader.py at UpdateAll_2026-12-10_22.45.44 (a database enabled when any file lists it, the artwork style from its db_url)
[^ua-select-all]: Update_All_MiSTer settings_screen.py at UpdateAll_2026-12-10_22.45.44 (the packs' select-all switches, saved to update_all.json)
[^release]: MiSTer Linux release 260912 (updateboot, linux.img)
[^main-fpga]: Main_MiSTer fpga_io.cpp (app_restart, reboot)
[^sinden-cores]: misterstation-sinden-cores README (the Sinden cores database)
[^sinden-releasing]: sinden-ui driver.lock (the driver's released binaries)
[^bato-menu]: Batocera GuiMenu.cpp (START LOCAL MEDIA UPDATE)
[^bato-api]: Batocera ApiSystem.cpp (canLocalUpdate, updateSystem)
[^bato-upgrade]: batocera-upgrade (--check-media-upgrade, --media-upgrade)
[^bato-network-thread]: Batocera NetworkThread.cpp (CheckUpdatesComponent, the UPDATE AVAILABLE notice)
[^bato-watchers]: Batocera WatchersManager.cpp (first check after 5 s, every 24 h, paused during games)
