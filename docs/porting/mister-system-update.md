---
type: Porting Notes
title: "Porting notes: native MiSTer updater (src/app/mister/system/update)"
description: How MiSTerStation checks and installs Downloader's databases itself while keeping Downloader's store in Downloader's format, updates Main_MiSTer and the Linux image safely, and how it is validated against Downloader (waves 6 and 7 of the system integration).
tags: [porting, mister, system, updates, downloader, linux, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T17:00:00Z }
sources:
  - { id: study, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: foundations, resource: /porting/mister-system.md, title: "Porting notes: MiSTer system integration foundations" }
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

`src/app/mister/system/update/` is not an ES file. It is the native
updater of the system integration, waves 6 and 7 of the
[study](../research/mister-system.md)[^study]: MiSTerStation checks and
installs the cores, MRAs, Main_MiSTer, `menu.rbf` and every other file of
the databases listed in `downloader.ini`, and the Linux image, and keeps
**Downloader's local store in Downloader's own format**, so Downloader and
Update_All stay usable afterwards[^decisions]. Downloader is GPL-3.0: the
behavior and the file formats are re-implemented from its documentation
and from what it does to a card and to its store, checked by differential
tests against Downloader itself; no code is copied.

No GUI in this wave: the menus (wave "UPDATES & DOWNLOADS") call the APIs
below.

| File | Content |
|---|---|
| `mod.rs` | [`Setup`](#apis-for-the-menus), `run_check`, `run_update`, `UpdateTask` (worker thread and progress card), run lock, reboot advice and `reboot_via_init`, `reboot_pending` |
| `config.rs` | `downloader.ini`, drop-ins, `effective_filter`, `section_headers`, `read_text` |
| `catalog.rs` | the list of optional databases OPTIONAL DATABASES offers: the built-in one, the cache, MiSTerStation's own ([below](#catalog)) |
| `ua_catalog.rs` | Update_All's catalog read from its `databases.py` and `settings_screen_model.py` (`ua_catalog/python.rs`: the strict reader of their Python; [below](#what-is-offered)) |
| `catalog_source.rs` | UPDATE THE LIST, LOAD THE LIST FROM A FILE, the database files of ADD A DATABASE ([below](#the-list-and-its-updates)) |
| `ini_edit.rs` | a database section added to or removed from `downloader.ini` ([below](#optional-databases)) |
| `db.rs` | databases: validation, v0 migration, archive field names, path and URL rules, `calculate_url` |
| `filter.rs` | download filters |
| `paths.rs` | target paths: base, system and pext entries, storage priority, connected drives |
| `store.rs` | the local store: load, 13 migrations, write operations, views, save, fingerprints, external drives' stores |
| `importer.rs` | the update (processing, transfers, extraction, removals, store application) |
| `check.rs` | check for updates (read-only) |
| `fetch.rs` | transfers (HTTP(S) and local files), MD5 and size verification |
| `json.rs` | JSON with insertion order and Python's `json.dumps` output (zip archives: the shared `core::utils::zip`, see below) |
| `space.rs` | free space reservation and the `balanced` snapshot |
| `clock.rs` | the wait for a usable clock before HTTPS |
| `linux.rs` | the Linux image and bootloader update (feature `mister-linux-update`) |
| `sinden_driver.rs` | the Sinden light gun driver's program installed and updated ([below](#the-sinden-driver)) |
| `local.rs` | START LOCAL MEDIA UPDATE: the offline update folders, the mirror fetcher, the plan of a local run ([below](#start-local-media-update)) |
| `release.rs` | a MiSTerStation release tarball installed from an offline update folder ([below](#a-misterstation-release)) |
| `auto_check.rs` | the automatic check for updates' MiSTer check ([below](#automatic-check-for-updates)) |
| `tests.rs` | end-to-end and differential tests |

# Gating, build and cost

* Compiled with the `mister-system` feature (and in tests), like the
  foundations[^foundations]. `linux.rs` needs `mister-linux-update`
  (implies `mister-system`, adds `sevenz-rust2`); its tests run in every
  test build with a zip-based extractor, the 7z reader itself only with the
  feature.
* Nothing runs by itself, except the automatic check for updates
  ([below](#automatic-check-for-updates)), on by default. A check or an
  update is one thread
  (`misterstation-update`, 512 KiB stack) that lives for the job; when no
  job runs there is no thread, file descriptor, timer or file read.

| State | Threads | RAM (estimate) | Reads | SD writes |
|---|---|---|---|---|
| No job | 0 | 0 | 0 | 0 |
| Check | 1 | one database at a time (Distribution: 88 KB zipped, 325 KB of JSON, about 1 MB parsed), then the store with its files' hashes alone if the fingerprints do not settle it ([memory](#memory)): 6.4 MB at the peak on x86-64 with an installed Distribution | `downloader.ini`, fingerprints, sometimes the store | 0 |
| Update | 1 | the databases plus the whole store (an installed Distribution with its archive summaries: 13.2 MB at its parse's peak on x86-64, 13.0 MB kept), 64 KiB transfer buffers, 32 KiB inflate window, a 16 KiB parse window | each recorded file is `stat`ed; a file is hashed only when the store does not vouch for it | the new files (through a temporary name), the store (one atomic write each for `downloader.json`, `downloader_fingerprints.json`, external stores), `previous_free_space.json` |
| Linux update | 1 | about 70 MB: the 64 MiB LZMA2 dictionary and buffers | the archive once | archive (126 MB), staging (400 MB), image swap (renames), u-boot (0.5 MB raw) |

Archives (cheats up to 16 MB) are downloaded to `/tmp` and read with seeks,
not held in memory as Downloader does.

## Binary size

Measured on `armv7-unknown-linux-musleabihf` with the release profile
(`cargo zigbuild --release --no-default-features`, stripped). Until the
menus call the updater, LTO removes it from the binary; the figures below
come from a build where `main` references `run_check`, `run_update` and
`linux::update` (not committed):

| Build | Size | Delta |
|---|---|---|
| no feature | 6,588,760 B | |
| `mister-system` (updater not referenced) | 6,591,864 B | |
| `mister-system`, updater referenced | 7,091,704 B | +499,840 B (no new crate: `ureq`, `md5`, `flate2`, `crc32fast` were linked; the check alone is about +190 KB) |
| `mister-linux-update`, everything referenced | 7,303,880 B | +212,176 B more (`sevenz-rust2` 0.20 without default features, `lzma-rust2`, and `linux.rs`) |

`sevenz-rust2` is pinned to 0.24.0, the release that decodes with
`lzma-rust2` 0.22, the version `chd` (RetroAchievements CHD hashes) uses:
one LZMA crate in the build instead of 0.16 and 0.22 (0.24 also brings
0.21's hardening against malformed archives and its path traversal fix;
it needs Rust 1.93). The DE10-Nano binary (`--no-default-features
--features mister-linux-update,music`, stripped) went from 12,127,432 to
12,127,320 bytes (`.text` +256 bytes): the second copy cost almost
nothing after link-time optimization. A synthetic release (330 MB
under `files/linux/`, LZMA2 + BCJ2, built with 7-Zip) unpacks with the
same MD5s as 7-Zip's (`unpacks_a_real_release`).

The store's write operations and the JSON map's are `#[inline(never)]`:
inlined into the store application they cost about 55 KB more.

# APIs for the menus

All blocking functions run on the update thread; `UpdateTask` is the only
entry point the GUIs need.

* `UpdateTask::spawn(Job::Check | Job::Update, Setup::system(),
  Some(window::ui_thread()), Some(on_done))`: starts the job. Progress
  goes to a Batocera progress card created through the `UiThread`
  (`create_async_notification`): title = the database or archive being
  processed, text = the file, bar = percentage of the files to transfer;
  the card closes when the task ends[^notifications]. `on_done(&TaskResult)`
  runs on the UI thread (posted with `UiThread::post`); `take()` gives the
  result once finished. `cancel()` stops after the current read; dropping a
  running task cancels it and joins it.
* `run_check(&Setup, fetcher, &dyn Progress, &cancel) -> CheckReport`:
  per database `UpToDate`, `UpdateAvailable { changed_files }` (entries
  whose stored hash differs; the card is not read) or `Failed`, plus the
  Linux release when it differs from `/MiSTer.version`; `status()` is
  Downloader's `UP_TO_DATE` / `UPDATE_AVAILABLE` / `FAILED`. Writes
  nothing.
* `run_update(...) -> UpdateOutcome { report, reboot, linux }`: takes the
  run lock, installs, saves the store. `report` lists installed, removed
  and failed files, failed and skipped databases, files kept because of
  `overwrite: false`, full partitions, unused filter terms, warnings.
  `reboot` is Downloader's reboot calculation with `allow_reboot`:
  `Reboot`, `Recommended` (then `/tmp/MiSTer_downloader_needs_reboot` is
  written, as Downloader does) or `None`. `linux` offers the Linux release
  (installing it is a separate, confirmed step).
* `run_core_list(...)` (`Job::CoreList`): reads the databases for CORE
  UPDATES, installs nothing; `core_news(&Setup, fresh)` is what the screen
  shows, `core_news::mark_seen` makes a list the next reference.
  `run_update` records the cores it installed
  (`core_news::record_installed`). See
  [Core updates](degauss-system-features.md#core-updates).
* `reboot_via_init()`: `sync()`, `kill(1, SIGTERM)`; BusyBox init runs
  `rcK` and unmounts before rebooting (study, "Power").
* `reboot_pending()`: true from the moment `MiSTer`, `menu.rbf` (any
  file with `reboot: true`) is about to be put in place, while the update
  still runs (the importer's `Progress::reboot_needed`), or once a Linux
  image was installed, until the system restarts. It was only set when
  the whole update had succeeded (quality review H5): a core launched
  during the update, after `MiSTer` was replaced, cold-reset the board.
  `/tmp/misterstation_needs_reboot` keeps it for a MiSTerStation process
  started again before the reboot (one `stat`, at the first call).
* `linux::update(&LinuxSetup, &Release, fetcher, &SevenZip, &RealSystem,
  progress, cancel)`: the Linux update (see [below](#linux-image-update)).
  `linux::remove_previous` frees the kept image once the new one booted.
* `config::read`, `check::current_linux_version`, `linux_offer`,
  `reboot_advice`: helpers for the menus (database list, versions).
* `catalog::CATALOG`, `ini_edit::place`, `ini_edit::add_database`,
  `ini_edit::remove_database`: OPTIONAL DATABASES ([below](#optional-databases)).
* `Setup::with_local(folder)`, `local::find_sources`: START LOCAL MEDIA
  UPDATE ([below](#start-local-media-update)); `UpdateOutcome::local`,
  `not_in_folder` and `misterstation` report it.

# Automatic check for updates

Feature Y12, Batocera's `CheckUpdatesComponent`[^bato-network-thread]
run by its `WatchersManager`[^bato-watchers], decided by the owner on
2026-11-29[^decisions] (an exception to the air-gap rule's "no network
access on its own"). The schedule is `app::update_check` (every
installation); on MiSTer it runs `auto_check.rs`.

## Behavior

| | Batocera | MiSTerStation |
|---|---|---|
| Setting | `updates.enabled` in `batocera.conf`, `1` as shipped; CHECK FOR UPDATES in UPDATES & DOWNLOADS | the same key, `1` by default (`es_settings.cfg` on MiSTer, `batocera.conf` on a Batocera installation); MiSTer: CHECK FOR UPDATES AUTOMATICALLY in UPDATES, applied when the menu closes |
| First check | 5 s after the start | 30 s after the main loop starts (deviation: not during the first screen's loads on the DE10-Nano, and after a MiSTer's Wi-Fi, DHCP and network time at boot) |
| Next checks | every 24 h | every 24 h; turned on, an overdue check runs within 1 s |
| During a game | paused | not run: the UI thread is blocked, a due check runs once back |
| What is checked | `batocera-upgrade --check-upgrade` (43.1: `batocera-config canupdate`) | MiSTer: the databases of `downloader.ini` and the Linux release (`run_check`, no progress card), MiSTerStation's release and, from the same answer, a newer systems catalogue; Batocera installation: `batocera-config canupdate` as the manual check; elsewhere: MiSTerStation's release |
| Update found | the toast `\uF019  UPDATE AVAILABLE: <lines>`, no more checks | the same toast (`<what>`: `MISTERSTATION 0.2.0` or `SYSTEMS CATALOGUE REVISION 4`, the databases' ids, two at most, else `3 DATABASES`, `LINUX 261011`, comma-separated; Batocera's lines on a Batocera installation), no more checks until the next start; MiSTer's UPDATES menu shows the report as after CHECK FOR UPDATES (summary and each database's state) |
| No network | the script fails | no network address: nothing is asked, one debug line; one retry when an address comes up (a netlink route socket in the main loop's wait until then), then the next scheduled check |
| Other failures | silent | silent (one debug line): no internet, a clock too far behind for TLS (on MiSTer `run_check` first waits up to 90 s for the network time), a server; the next check in 24 h |
| Thread | the watchers' thread, waking every second | a short-lived `update-check` thread per check (512 KiB stack), never the UI thread or the shared background worker; the MiSTer and release checks run in a child process the thread waits for (`/proc/self/exe --update-check`, see "Memory"); the wait is a `timerfd` in the main loop's wait |

MiSTerStation's release: GitHub's latest release of
`trois-six/misterstation` (`api.github.com/repos/.../releases/latest`,
drafts and pre-releases left out), its `tag_name` compared by its numbers
with the running version (`CARGO_PKG_VERSION`); only a later one is
reported. `MISTERSTATION_RELEASES_URL` replaces the address (a server,
or a path or `file://` on the SD card or a USB drive, for tests and
air-gapped checks). It is only reported: installing MiSTerStation from
the UI is not implemented ([follow-ups](follow-ups.md)).

The systems catalogue (MiSTer only): the release's description lists its
assets, so the catalogues it carries (`mister-catalogue-<revision>.cfg`
with its `.sha256`, the highest revision, as SYSTEMS CATALOGUE picks it:
`systems_catalogue::latest_asset`) are known with no other request.
`SYSTEMS CATALOGUE REVISION <n>` is reported when that revision is newer
than the catalogue the systems load (`catalogue::choose`; read only when
the release has a catalogue), the release itself not newer than the
running MiSTerStation, and the systems load a catalogue (a revision
known: not `es_systems_custom.cfg`, which wins over every catalogue, nor
a file of the user's without one). The catalogue's `min-misterstation`
and `catalogue-format` are inside the file, which the check does not
download: a newer release is reported instead (a catalogue added to a
release never needs a newer MiSTerStation than that release:
[development notes](../development.md#release-packaging)), and SYSTEMS
CATALOGUE checks both before installing. Nothing is downloaded or
installed: the user installs it from SYSTEMS CATALOGUE
([MiSTer notes](mister.md#catalogue-updates-without-a-release)). The
check's child process reads the catalogue under its `HOME`, which the
launcher sets to MiSTerStation's home.

A check is skipped (the next in 24 h) while a check or an update started
from the menu runs. At exit the check's waits and transfers are
cancelled and its thread joined for up to 2 s.

## Cost

| State | Threads | Descriptors | Reads, network | SD writes |
|---|---|---|---|---|
| Off | 0 | 0 | one settings lookup at start | 0 |
| On, waiting | 0 (SDL: `wait_fds`' helper thread, shared) | 1 `timerfd` | 0 | 0 |
| Waiting for an address | 0 | the `timerfd` and 1 netlink socket | the route messages, drained | 0 |
| Checking (MiSTer) | 1, for the check, and its child process | the transfers' (the child's), a pipe | as CHECK FOR UPDATES (above), plus about 5 KB from GitHub | 0 |
| Checking (elsewhere) | 1, for the check, and its child process (none on Batocera: its script is one) | the transfer's, a pipe | about 5 KB from GitHub, or Batocera's script | 0 |

The check costs what CHECK FOR UPDATES costs, once a day, plus the
`exec` of the binary already in the page cache; nothing of it stays in
MiSTerStation's memory.

### Memory

Measured on the DE10-Nano on 2026-12-03, the first version of the check
raised MiSTerStation's peak resident memory (VmHWM) by 45 to 50 MB at
every start (carbon: 53-56 MB before, 98-106 MB after; carbon-batocera:
90-94 MB, 145-147 MB), the board having network and Distribution
installed. On the PC, with Distribution's real `db.json.zip` (88 KB, 325
KB of JSON) and a store as an installed Distribution leaves it (4.9 MB of
JSON, 0.9 MB zipped: 1,916 database files and 18,716 from its archive
summaries, with their folders and archive descriptions), the check's
thread peaked at 46.6 MB of heap (x86-64, the counting allocator of
`perf-stats`):

| Where | x86-64 |
|---|---|
| The store's values, parsed whole (a copy of every name in each map's hash index, maps and lists grown by doubling, a 72-byte `Json` per value) | 38.5 MB |
| The store's text, inflated whole before parsing | 4.9 MB |
| Distribution's database, parsed | 3.4 MB |

What changed (the same reports, results, errors and log lines; the
update and CHECK FOR UPDATES share all but the last point):

* `json.rs`: a map keeps each name once, short names (up to 10 bytes on
  armv7, 22 on 64-bit: `hash`, `size`, `tags`, `arc_id`...) inline; maps
  of 8 members or fewer (a file's description) have no index, larger
  ones index positions by the names' hash without copying them; every
  map and list is made at its exact size (a large one keeps the list it
  was read into, cut to size, instead of a copy); a `Json` is 16 bytes
  on armv7 (48 before) and 32 on x86-64 (72): a map is a list and an
  optional boxed index (`values_stay_small` pins it). The
  update's whole store now peaks at 13.2 MB on x86-64 while it is parsed
  (43.4 MB with its text before) and keeps 13.0 MB.
* The text is parsed through a 16 KiB window as it is inflated
  (`json::parse_reader`, `store::parse_single_member`) or read from the
  file: a store's or a database's text is never held whole. The
  reader's own errors (a zip member's CRC, checked at its end) still win
  over the document's, as when the text was read first.
* A drive's store is taken into the loaded store instead of copied.
* The check loads the SD card's store with its files' hashes alone
  (`LocalStore::load_hashes`, `json::Keep::StoreFileHashes`): the other
  members of each `dbs.<db>.files.<path>` description are read,
  validated and counted against the memory limit, then dropped. The
  check compares nothing else of them; the migrations rename files and
  set their `path`, never a hash; drives' stores stay whole (their
  fingerprints hash them). Such a store cannot be saved (an assertion).
  It peaks at 5.2 MB while it is parsed and keeps 5.0 MB (x86-64).

After: the same check peaks at 6.4 MB on x86-64 (`measure_real_check`
on the real files; the synthetic store of `check_peak_heap_is_bounded`,
2,000 + 20,000 files: 6.1 MB); the synthetic store takes 4.7 MB on
armv7 under qemu-arm (the heap's bytes as asked of musl's allocator,
its headers and rounding on top). Expected on the board: the check's
peak about 5 MB of heap, against 45-50 MB of VmHWM before, so VmHWM
back within a few MB of its level without the check (to be measured on
the board). `check_peak_heap_is_bounded` (feature `perf-stats`, in
`just guard`'s `alloc` guard) fails past 8 MiB on 64-bit targets and 6
MiB on 32-bit ones, so the memory cannot grow back unnoticed.

#### What a check left resident: the child process

Measured on the DE10-Nano on 2026-12-05 (1920x1080, software renderer,
`/proc/<pid>/smaps` and the perf-stats live heap; runs `mem-main6c*`),
the check ended with MiSTerStation's resident memory 7 to 8 MB higher
for good, on every theme, while its live heap had grown by 0.3 MB:

| Theme | RSS at rest before the check | 15 s after it | with the check off | live heap before / after |
|---|---|---|---|---|
| carbon | 28.7 MB | 36.4 MB | 28.8 MB | 16.9 / 17.2 MB |
| knulli | 33.8 MB | 42.4 MB | 33.7 MB | 21.7 / 22.1 MB |
| carbon-batocera | 55.7 MB | 63.9 MB | | 42.5 / 42.9 MB |

The mappings that grew were twenty or so of the allocator's groups (64
KB to 1.1 MB each): musl's mallocng, the DE10-Nano's allocator, gives a
group back only once all its blocks are free, and the UI's allocations
after the check (its notice among them) took blocks in the groups the
check had freed. The same rest then raised each later peak: carbon's
VmHWM 61.8 MB with the check, 54.5 MB without.

So the MiSTer and release checks run in a child process
(`update_check::process`): the check thread starts `/proc/self/exe
--update-check <plan> <log level>` (the running binary, even replaced on
disk by an update), which runs the plan's check and writes, one record a
line on its standard output, its log lines (logged again by
MiSTerStation, at their level), the MiSTer report for the UPDATES menu
and the outcome; the thread reads them and waits for the child, which
dies with the thread (`PR_SET_PDEATHSIG`) and is killed at exit. A child
that cannot start leaves the check on the thread. Batocera's check runs
its script and stays on the thread. Outcomes, report, log lines and
schedule are unchanged.

On the board, two passes each (the same log line, `update available:
DISTRIBUTION_MISTER, MISTERSTATION_SINDEN_CORES, LINUX 261203`; RSS 15 s
after the check, after the carousel and after the game list, then
VmHWM, MiB):

| Theme | check on the thread | check in a child | check off |
|---|---|---|---|
| carbon | 36.5 / 44.1 / VmHWM 60.1-60.4 | 29.6 / 37.3-37.5 / VmHWM 53.6-53.7 | 28.8 / 37.4 / 53.3 |
| knulli | 41.3-42.0 / 60.6-60.7 / VmHWM 84.6-84.7 | 35.1 / 53.5-54.2 / VmHWM 74.3-78.1 | 33.9 / 53.4 / 74.1 |
| carbon-batocera | 63.5-63.7 / 83.0-83.1 / VmHWM 100.2-100.3 | 56.8-57.0 / 76.6-76.8 / VmHWM 92.5-93.3 | |

What stays (under 1 MB) is the notice the check shows.

# Optional databases

Batocera's CONTENT DOWNLOADER installs optional content from a store; on
MiSTer the optional content is the community's databases that Downloader
installs once `downloader.ini` lists them: the catalog Update_All offers
in its settings screen. UPDATES (and UPDATES & DOWNLOADS) has an
OPTIONAL DATABASES entry at the top of its DATABASES group
(`src/app/guis/mister/optional_databases.rs`):

* **LIST IN USE**: BUILT IN, UPDATE_ALL or FILE, with Update_All's
  release date (from its tag) and when the list was updated or loaded
  (left out when the clock was not set then).
* **UPDATE THE LIST**, **LOAD THE LIST FROM A FILE** ([below](#the-list-and-its-updates)).
* **ADD A DATABASE**: the user's own ([below](#databases-of-the-users-own)).
* **GAME ARTWORK DATABASES**: the MiSTer Game Artwork Databases by system
  (boxes with their style, screenshots, title screens), added as
  Update_All writes them, for the MiSTer Artwork scraper
  ([Degauss's artwork sources](degauss-artwork-scrapers.md)).
* Update_All's databases, in Update_All's groups and order (the sections
  of its main menu: OTHER CORES, TOOLS & SCRIPTS, EXTRA CONTENT), each
  with what it adds and INSTALLED or NOT INSTALLED; then MISTERSTATION
  (the Sinden cores); then OTHER
  DATABASES, the databases of `downloader.ini` itself that the list does
  not offer and that are not Update_All's: NO LONGER IN UPDATE_ALL'S LIST
  (with REPLACED BY and the new title for a renamed one) or ADDED BY YOU.

A adds a database to `downloader.ini` after a confirmation (which says
first what the database needs, as Update_All asks before enabling it), or
removes an installed one after a confirmation; START UPDATE then installs
its files (or no longer updates them). The DATABASES list of the update
screen is reloaded after a change. Nothing changes while a check or an
update runs (the entry is not selectable, a database selected says so),
and an edit takes the updater's run lock, so it is refused while
Downloader or Update_All runs.

## Catalog

`catalog.rs` holds the list in use (`catalog::load`): the one saved by
UPDATE THE LIST or LOAD THE LIST FROM A FILE, else the built-in one. Each
entry is a section name and `db_url` exactly as Update_All writes them
(`[<db_id>]`, `db_url = <url>`)[^ua-ini][^ua-doc], its title, the
description of Update_All's settings screen[^ua-screen], what it needs
(the confirmation Update_All shows before enabling it, its lines joined:
a blank line is a paragraph, a line that neither ends a sentence nor is
followed by a capital or a digit goes on with the next, the maintainer's
line left out) and its group; the id is
the lowercased section name (Downloader's id). The titles, descriptions
and confirmations are Update_All's English (uppercased), like the
descriptions of Batocera's store, which come untranslated from its
server.

The built-in list (`src/app/mister/system/update/catalog_builtin.json`,
in the cache's format) is Update_All's release
`UpdateAll_2026-12-10_22.45.44` (commit `69ac49d5`) read by the same
reader: its test regenerates it from the release's two files saved in
`tests/fixtures/mister-system/update-all/<tag>/`
(`MISTERSTATION_REGENERATE_CATALOG=1 cargo test --lib ua_catalog`), and
fails when the file and the fixtures disagree. It offers 36 databases (35 before the RetroAchievements cores, 2026-12-16).
Since the table of `b3be1812` it replaced: NDS4MiSTer (`nds4mister`, the
experimental hybrid Nintendo DS core) is new in Update_All's Hybrid Cores;
Zaparoo Core is offered (see below); Dinierto's GBA borders
(`Dinierto/MiSTer-GBA-Borders`) left Update_All,
which offers to uninstall them with an advisory[^ua-screen] (here: a
former database, kept visible when installed); the descriptions are
Update_All's current ones.

One entry is MiSTerStation's own, not Update_All's (`catalog::OWN`,
static), in the MISTERSTATION group after Update_All's: its Sinden cores
database[^sinden-cores] ([below](#the-sinden-cores-database)).

| Section (as written) | `db_url` | Adds |
|---|---|---|
| `misterstation_sinden_cores` | `https://raw.githubusercontent.com/trois-six/misterstation-sinden-cores/db/db.json.zip` | Official cores with a Sinden border (`_LightGun/`) |

Besides the list, it is offered once, when the gun manager first finds a
Sinden and `downloader.ini` does not list it
([below](#the-sinden-cores-database), `SindenCoresOffered`).

Until 2026-12-18 a second entry offered the V4L2/UVC kernel modules of a
Sinden's camera for the stock kernel (`misterstation_kernel_modules`,
installed under `linux_modules/`, offered when the camera was first seen,
fetched on a plug, and the only database confined to one folder). Driver
0.4.0 captures the camera over usbfs and needs no module: the owner's
decision of 2026-12-18 removed the entry, its offer and its plug-time
fetch, with no migration ([Sinden notes](sinden.md), "No camera modules
any more"). A `[misterstation_kernel_modules]` section left in a
`downloader.ini` is shown under OTHER DATABASES as the user's own and can
be removed there; its files are left on the card, as for any removed
database.

`jtcores` is written without a filter (Update_All's default without beta
cores: the database's own default filter applies), the Coin-Op Collection
without one too (Update_All's `public` releases). `bios_db` and
`arcade_roms_db` are written where Update_All keeps them, in its own
drop-in files `downloader_bios_db.ini` and `downloader_arcade_roms_db.ini`
([below](#update_alls-own-files)). Update_All's
mirrors (`mysticalrealm`, `andi_br`: the same list at other addresses)
are not used.

### What is offered

`ua_catalog.rs` reads Update_All's `databases.py`[^ua-dbs] and
`settings_screen_model.py`[^ua-screen] with a strict reader of their
Python (`ua_catalog/python.rs`: tokens, statements by indentation, the
expression grammar; nothing evaluated, nothing else accepted). Only these
forms are read, and any other where they are read is an error:

* `databases.py`: the string constants (`DB_ID_X = '...'`), each
  attribute of `AllDBs.__init__` exactly `self.NAME = Database(db_id=<a
  string or a constant>, db_url='...', title='...')`, `changed_db_ids()`
  and `removed_db_ids()` (one `return {...}` of strings, constants and
  `ALL_DB_IDS['NAME']`), `_old_ini_variables_to_db_ids` and the two pack
  prefixes (`MANUALS_DB_ID_PREFIX`, `ARTWORK_DB_ID_PREFIX`).
* `settings_screen_model.py`: the dict `settings_screen_model()` builds
  (its `items`: the menus) and `_main_menu()`'s, walked from the main
  menu: a main menu entry leading to a menu (`"type": "navigate"` in its
  actions) is a group, its title the group's; the entries of that menu and
  of the menus they lead to (Hybrid Cores from Other Cores, the
  wallpapers' settings from Extra Content) belong to it; an entry whose
  description starts with `{<variable>:enabled}` is a database, its
  variable the database's id or its old INI variable
  (`_old_ini_variables_to_db_ids`); a database entry of the main menu
  itself (JTCORES) joins the group that follows it.

A database is offered when Update_All enables it with its section alone:

* one `Database` for its id (not one URL picked among several in
  Update_All's menus: the main distribution's forks, `names_txt`,
  `arcade_names_txt`);
* not a pack (the manuals `ajgowans/manualsdb-*` and artwork
  `chipster6502/artworkdb-*`: about 170 databases, some of several
  gigabytes, with a selection of their own; the artwork packs have
  theirs, GAME ARTWORK DATABASES, see
  [Degauss's artwork sources](degauss-artwork-scrapers.md); the manuals
  are a later feature);
* no `MiSTer.ini` edit when it is enabled: `mister_ini_add` in its `ok`
  or `toggle` actions, or in a function they call at any depth (the
  frontend Degauss, Physical CD and the
  ports with a `MiSTer.ini` entry: Maldita Castilla, Sonic Mania, Duke3D,
  Quake, NBlood, 3S-ARM, MiSTer DVD): `downloader.ini` alone would install
  files Main_MiSTer is not set up to use. Except a reviewed edit
  (`catalog::INI_EDITS`, the owner's decision of 2026-12-16): the
  RetroAchievements cores (`theypsilon/RetroAchievementsDB_MiSTer`,
  `[RA_*] main=MiSTer_RA`), offered while Update_All's file writes exactly
  that line (the literal targets of its `mister_ini_add` effects); adding
  it writes the line, removing it removes it (see the
  [core builds notes](mister-core-variants.md)). Zaparoo Core
  (`ZaparooProject/Zaparoo_MiSTer`) is offered: Update_All enables it with
  its section alone, its frontend (Zaparoo as MiSTer's menu, which edits
  `MiSTer.ini`) being another setting, not offered;
* a description that depends on no other setting than a trailing
  `({variant})`, dropped (JTCORES' beta cores and the Coin-Op releases,
  whose defaults write no filter: written without one); Ranny Snice's
  wallpapers depend on the screen shape, for which Update_All always
  writes a `filter`: not offered.

Not offered either: `distribution_mister` (never edited here) and
`update_all_mister` (Update_All's own files; no entry in its menus). Every
database of `AllDBs` that is not offered is kept as Update_All's
(`managed`, the packs by their prefixes): never listed under OTHER
DATABASES.

What a database needs is the first confirmation in its `ok` then `toggle`
actions: a `"ui": "confirm"` dict, or a call to a function of the file
with the database's variable as an argument, whose confirmation text is
the argument it puts in `"text"` (`_try_toggle_with_user_dependency`'s
third) or its own literal text (`_roms_copyright_notice`). A function
called without the variable (MiSTer Extensions' question about Zaparoo)
says nothing about the database.

A list that offers fewer than 10 databases, or an `AllDBs` of fewer than
20, is refused: the files changed in a way the reader no longer
understands.

### Former databases

Update_All renames ids (`changed_db_ids()`: `atrac17/Coin-Op_Collection`
to Coin-Op Collection's, `uberyoji_mister_boot_roms` to its `_mgl` id,
rewritten in `downloader.ini` by its next run) and removes others
(`removed_db_ids()`: deleted from `downloader.ini` by its next run when
their URL matches)[^ua-transitions]; its `DB_ID_*` constants also name ids
that have no database any more (`mrext/tapto`). These, and every database
a previous list offered and the new one does not (with its last title),
are the former databases: kept in the list, and shown under OTHER
DATABASES as NO LONGER IN UPDATE_ALL'S LIST when `downloader.ini` lists
them, so that they can be removed (MiSTerStation does not remove them by
itself; Update_All's own run still does). The built-in list starts with
Dinierto's GBA borders, which the table of `b3be1812` offered.

## The list and its updates

Only on the user's request: nothing is read from the network or the
drives on its own.

* **UPDATE THE LIST** (`catalog_source.rs`): the latest Update_All
  release (`https://api.github.com/repos/theypsilon/Update_All_MiSTer/releases/latest`:
  drafts and pre-releases left out), its tag checked (letters, digits, `.`,
  `_`, `-`), then its two files at that tag
  (`https://raw.githubusercontent.com/theypsilon/Update_All_MiSTer/<tag>/src/update_all/`),
  4 MB at most each, through the updater's fetcher (Downloader's timeouts
  and `http_proxy` of `downloader.ini`). Without a network address it
  fails at once (NO NETWORK); a clock not set yet (no RTC, no time server
  reached: certificates cannot be checked) is waited for 10 s at most,
  then said. `MISTERSTATION_UPDATE_ALL_RELEASES` and
  `MISTERSTATION_UPDATE_ALL_SOURCES` replace the two addresses (another
  server, or a folder: a path or `file://`), as the tests do.
* **LOAD THE LIST FROM A FILE**: an `update_all.pyz` (Update_All's
  program: a zip of its sources, an asset of each release; Update_All's
  launcher keeps one at `Scripts/.config/update_all/update_all.pyz`), the
  one in each `misterstation-offline-update` folder of the SD card or a
  drive ([below](#start-local-media-update);
  `prepare_offline_update.py --update-all` puts the latest there) and
  Update_All's own, picked in a list; its two files and its commit
  (`commit.py`) read from the zip. No network.
* Either way the files are parsed first: a failure keeps the list in use
  and says so (UPDATE_ALL'S LIST HAS CHANGED IN A WAY THIS MISTERSTATION
  CANNOT READ, with the reader's message: the file, the line and what was
  found). Only a valid catalog is saved, merged with the list in use (the
  former databases carried over), and the screen says how many databases
  it offers, the new ones and those gone.
* **The cache**: `/media/fat/misterstation/optional_databases.json`
  (MiSTerStation's folder, next to its program and `.emulationstation/`),
  written atomically (`atomic::write_atomic`: temporary file, `fsync`,
  `rename`). Its format is MiSTerStation's, JSON, one database per line:
  `format` (1; another version is not read), `source` (`kind`: `release`
  with `tag`, `published`, or `file` with `name`, `commit`; `at`: seconds
  since the epoch when the clock was plausible, else `null`),
  `databases` (`id`, `url`, `title`, `description`, `requires`, `group`),
  `managed`, `managed_prefixes`, `former` (`id`, `title`, `replaced_by`).
  A cache that cannot be read (not JSON, another format, an invalid entry,
  over 1 MB) is not used: the built-in list is, and SAVED LIST says why.
* **No clock assumption**: the dates shown are the release's (its tag)
  and the one recorded only when the clock was plausible (2026 or later,
  `clock::MIN_PLAUSIBLE`); nothing depends on the clock's value.

## Databases of the user's own

ADD A DATABASE offers ENTER ITS URL and the database files (`.json`,
`.json.zip`) at the top of each `misterstation-offline-update` folder of
the SD card and the drives:

* **By URL** (the on-screen keyboard): an `http(s)` URL, then the
  database's id; or a path on the card or a drive (or `file://`), whose
  file gives the id.
* **From a file**: the file's `db_id` is read (16 MB at most, JSON or a
  zipped JSON) and becomes the section, as Downloader requires (a section
  and its database's `db_id` must match, without case)[^dl-dbs].
* **Checked as Downloader reads them** (`ini_edit::custom_database`): the
  id a section name `configparser` reads back as it is (printable ASCII,
  no space, none of `[ ] ; # = : \ " '`, 255 characters at most), not
  `[MiSTer]`, `[DEFAULT]` or `[distribution_mister]`; the URL an `http`
  or `https` URL with a host (any host: a database the user chose may be
  on the LAN, as Downloader allows), or an absolute path; `file://` is
  written as its path, the only local form Downloader opens (it reads a
  `db_url` that does not start with `http` as a file); the file named
  `.json` or `.zip`, the types Downloader opens.
* Then the same confirmation, run lock and edit as Update_All's
  databases. The database is shown under OTHER DATABASES as ADDED BY YOU
  (any database of `downloader.ini` that neither the list nor Update_All
  knows: one added by hand too), removed the same way.

## Editing rules

`ini_edit.rs` changes the text of `downloader.ini` in place and keeps
every other byte:

* **Add**: `[<section>]` then `db_url = <url>` (Update_All's text for a
  new section)[^ua-doc], appended at the end after a blank line (none in
  an empty file, no second one when the file ends with a blank line), a
  missing final newline added first, with the file's line endings (CRLF
  when its first line ends so).
* **Implicit default kept**: with no database section in `downloader.ini`
  (a missing file, or only `[MiSTer]`), Downloader runs
  `[distribution_mister]` implicitly, with `[DEFAULT]`'s `db_url` or
  Distribution's, and stops doing so as soon as a database section
  appears[^dl-config-reader]. Adding a database then writes that section
  first, with the URL Downloader used, so the main database is not lost;
  a missing file is created that way (Update_All, which starts from an
  empty document, also writes `[distribution_mister]`, enabled by
  default).
* **Remove**: as Downloader's `update.sh --uninstall`
  does[^dl-uninstall][^dl-remover], the header line and every line up to
  the next header (keys, continuation lines, comments, blank lines) go;
  comments above the header belong to the previous section and stay.
  Every header of that id goes, a repeated one too (Downloader removes
  only the first, and the repeated section, skipped until then, would
  take over: the database would stay). Removing the last database brings
  the implicit `[distribution_mister]` back, as with Downloader; the
  screen says so.
* **Ids** match without case (`configparser`'s section ids are the
  lowercased names); headers are found as `configparser` finds them
  (`config::section_headers`): an indented `[x]` continuing a value is
  not a header.
* **Refused** (the file is left as it is and the error shown):
  `[MiSTer]`, `[DEFAULT]` and `[distribution_mister]`; a file Downloader
  would refuse (`config::read_text`: repeated keys, a line that is not
  `key = value`, a repeated `[MiSTer]`, an invalid value, a bad drop-in);
  a database already listed; removing one only another drop-in lists
  (`downloader/*.ini`, `downloader_*.ini` other than
  [Update_All's own](#update_alls-own-files): those files belong to the
  user or another tool and are not `downloader.ini`; the screen shows it
  INSTALLED and names the file). The edited text is read again before
  anything is written (with the edited drop-in in place of the one on
  the card, `config::read_text_with`): a database set other than the
  expected one is refused.
* **Write**: `downloader.ini` and Update_All's own drop-in files only,
  atomically (`atomic::write_atomic`: temporary file, `fsync`, `rename`);
  never anything else, except `MiSTer.ini`'s reviewed line of the
  RetroAchievements cores, through the system menus' INI writer
  (`update::mister_ini`, with `MiSTer.ini.bak`), and one switch of
  Update_All's store ([below](#update_alls-own-files)). Bytes that are
  not UTF-8 are kept.
* **Files of a removed database** stay on the card: neither Downloader's
  update nor the native updater deletes the files of a database
  `downloader.ini` no longer lists (their records stay in the store;
  ownership moves when another database installs the same path). Only
  Downloader's `update.sh --uninstall` deletes them[^dl-uninstall]. The
  confirmation says so: "ITS FILES STAY ON THE CARD, UPDATES NO LONGER
  CHANGE THEM".

## Update_All's own files

What Update_All does (release `UpdateAll_2026-12-10_22.45.44`, read in
its sources):

* **Where**: it keeps four kinds of databases out of `downloader.ini`, in
  drop-in files of its own next to it (`SEPARATE_DB_INI_FILES`)[^ua-ini-files]:
  `downloader_bios_db.ini` (`bios_db`), `downloader_arcade_roms_db.ini`
  (`arcade_roms_db`), `downloader_chipster6502_artworkdb.ini` (the MiSTer
  Game Artwork Databases, `chipster6502/artworkdb-*`: boxes,
  `-screenshots`, `-titles`) and `downloader_ajgowans_manualsdb.ini` (the
  manuals, `ajgowans/manualsdb-*`). Downloader reads them as any drop-in
  (`downloader_*.ini`, after `downloader/*.ini`, a database already
  defined earlier, `downloader.ini` first, being skipped with a
  warning)[^dl-dropin].
* **Format**: each section `[<id>]` then `db_url = <url>` (the boxes'
  URL ends with their style, `_box2d`, `_box3d` or `_mixrbv2.json.zip`;
  `arcade_roms_db` may have `filter = !hbmame`), one blank line between
  sections, a final newline; the file is deleted when no section is
  left.
* **Enabled**: a database is enabled in Update_All when `downloader.ini`
  or any drop-in lists it (`fill_config_with_database_sections`); the
  style of an enabled box pack is read from its `db_url`, overriding the
  styles of its store[^ua-config-reader].
* **Its saves**: from its settings, it puts each enabled database of
  these kinds in its file (keeping a definition it finds, setting
  `db_url`), removes a disabled one from it, and removes their sections
  from `downloader.ini` (moving them to its file when enabled); it keeps
  the sections of its files it does not manage, and leaves a database
  defined only in a drop-in that is not its own where it is. It never
  writes these databases to `downloader.ini`.
* **Select all**: its *Select All* switches of the packs
  (`chipster6502_artwork_dbs_general_selector`, `..._screenshots_...`,
  `..._titles_...`, `ajgowans_manuals_dbs_general_selector`) are kept in
  its store, `Scripts/.config/update_all/update_all.json` (older
  versions: `update_all.json.zip`, read when the `.json` is missing; it
  always writes the `.json`). With a switch on, each run enables again
  every database of that kind not enabled
  (`from_select_all_artwork_to_adding_new_artwork_dbs`)[^ua-transitions];
  its screen turns the switch off when one of them is
  disabled[^ua-select-all].

What MiSTerStation does (`ini_edit.rs`, `ua_store.rs`), so that a
database enabled in either tool shows enabled in the other, either tool
can disable it, and running one after the other neither duplicates nor
drops an entry:

* **Read**: OPTIONAL DATABASES and GAME ARTWORK DATABASES read
  `downloader.ini` and every drop-in as Downloader does; a database whose
  winning definition is in Update_All's own file for it is INSTALLED and
  removable (`Place::UpdateAll`), as one of `downloader.ini`.
* **Add**: such a database is appended to Update_All's file for it (the
  file there in any case, else created), as Update_All writes it (after
  one blank line, with the file's line endings); `downloader.ini` is not
  touched (the implicit `[distribution_mister]` stays: Downloader looks
  only at `downloader.ini`'s sections for it). Update_All's next save
  keeps it (enabled: listed) and writes nothing else for it.
* **Remove**: its sections go from Update_All's file and from
  `downloader.ini` (where MiSTerStation wrote the packs before
  2026-12-18, or a hand edit), Update_All's file first; the file's
  trailing blank lines are dropped and a file left without a section is
  deleted, as Update_All saves it. A pack's *Select All* switch of its
  kind is turned off first in `update_all.json` when it is on (the only
  member changed: the store is read with the updater's JSON reader,
  member order kept, and written back as Python's `json.dump` writes it;
  a zipped-only store is written as `update_all.json`, which Update_All
  reads first); a store that cannot be read or written refuses the
  removal before anything changed. No store (Update_All never ran) is
  left alone.
* **Styles read**: GAME ARTWORK DATABASES' style picker starts on the
  style Update_All gives a pack (`artwork_style_for`): its member of
  `chipster6502_artwork_db_styles` (lowercase ids), else
  `chipster6502_artwork_default_style`, else `box2d`, values that are not
  one of its styles skipped as its `fill_config_with_local_store` does
  (`ua_store::artwork_styles`, read once each time the screen opens, on
  the menus' worker; no store: 2D). An installed pack shows the style of
  its `db_url`, which wins in Update_All too.
* **Not done**: the style of a box pack is not written to Update_All's
  store (`chipster6502_artwork_db_styles`): Update_All reads it from the
  `db_url` while the pack is enabled, which is all its saves need; the
  style it would offer for a pack disabled here is its own.

## The Sinden cores database

`trois-six/misterstation-sinden-cores`[^sinden-cores] rebuilds the
official cores MrLightgun's driver ships Sinden builds of (NES, SNES,
Genesis, MegaDrive, MegaCD, SMS, Atari7800, PSX, PSX_DualSDRAM, Saturn,
Saturn_DS, InputTest) every day with the white border a Sinden light gun
needs, and publishes them as a Downloader database: id
`misterstation_sinden_cores` (it never changes), the cores installed to
`_LightGun/<Core>-Sinden_<YYYYMMDD>.rbf`, a folder no other database uses,
each file carrying Distribution's filter tags for its core plus
`lightgun` and `sinden`.

The owner's decisions: these cores are installed and updated by the same
system as the other cores (this updater, Downloader, Update_All), through
`downloader.ini` like every optional database; a gun being plugged in
never downloads the cores or updates anything (the Sinden driver's
program alone is fetched when missing, the owner's decision of
2026-11-27: [Sinden notes](sinden.md)); at
plug-in MiSTerStation otherwise only uses what is installed.

* **Offer** (`src/app/guis/mister/sinden_cores.rs`): in MiSTer mode, the
  first time the gun manager finds a Sinden (at startup or plugged in
  later), `downloader.ini` is read once on the background worker; if the
  database is not listed, a message box asks once whether to add it
  ("A SINDEN LIGHT GUN IS CONNECTED. ADD MISTERSTATION SINDEN CORES TO
  DOWNLOADER.INI? ..."). YES adds the section exactly as OPTIONAL
  DATABASES does (`ini_edit::add_database`, under the run lock, after
  the same "an update is running" check), and the cores arrive with the
  next START UPDATE (or Downloader, Update_All). The offer is remembered
  in `es_settings.cfg` (`SindenCoresOffered`) whatever the answer, and
  also when the database is listed already (nothing is asked then); an
  unreadable `downloader.ini` asks nothing and is tried again at the next
  Sinden. Declined, the database stays in OPTIONAL DATABASES.
* **Use**: a light gun game launched while a Sinden is plugged in loads
  the core's Sinden build when it is installed (see the
  [MiSTer notes](mister.md), "Light gun games").

## The Sinden driver

The Sinden light gun's driver is the `sinden-driver` program, which
MiSTerStation runs while a Sinden is plugged ([Sinden notes](sinden.md));
on a MiSTer it is `/media/fat/misterstation/sinden-driver`, next to
MiSTerStation (`resources/mister/install.sh`'s folder). The updater
installs and updates it (`sinden_driver.rs`), not a database: its
binaries are published on `trois-six/sinden-ui`'s releases, named by
`driver.lock` on that repository's default
branch[^sinden-releasing].

* **When**: as the last step of an update (`run_update`, START UPDATE),
  after the databases, only when the setup asks for it
  (`Setup::with_sinden_driver`, called by the update screen on the UI
  thread): a Sinden was ever plugged here (its configuration's folder
  `~/.emulationstation/sinden/` exists, `core::sinden::ever_seen`) or the
  setting `SindenDriverInstall` (in `es_settings.cfg`, no menu row) is
  true. Otherwise nothing is read or fetched: free when unused. A check
  (`run_check`) does not look at it.
* **Steps**: `driver.lock` is read (`https://raw.githubusercontent.com/trois-six/sinden-ui/master/driver.lock`:
  `version`, `tag`, and per target `file` and `sha256`; the
  `armv7-unknown-linux-musleabihf-cortex-a9` target, NEON on, the
  DE10-Nano's; names that are not plain names and a SHA-256 that is not
  64 hex digits are refused). When the installed program's `--version`
  prints that version (`sinden-driver X.Y.Z`), nothing more. Else
  `https://github.com/trois-six/sinden-ui/releases/download/<tag>/<file>`
  is downloaded next to the program as `sinden-driver.new` (at most
  32 MiB, its SHA-256 computed on the way, mode 0755, `fsync`ed), its
  SHA-256 compared, `sinden-driver.new --version` run, which must print
  the version, then renamed over the program (atomic) and the folder
  synced: **the previous program stays in place until the new one ran**;
  any failure removes `sinden-driver.new` and keeps it.
* **After**: the outcome is logged (`MiSTer: Sinden driver 0.2.0
  installed`, `... is up to date`, or the error) and returned
  (`UpdateOutcome::sinden_driver`); its failure does not fail the update.
  A new program restarts a running driver (`core::sinden::restart`, on
  the UI thread when the update ends). The update screen shows nothing
  more.
* **Overrides** (tests, a release not published yet):
  `MISTERSTATION_SINDEN_DRIVER_LOCK` and
  `MISTERSTATION_SINDEN_DRIVER_RELEASES` replace the two URLs: a local
  path or a `file://` URL works (the fetcher reads files), e.g. a copy of
  a release (`driver.lock` and `<tag>/<file>`) on the SD card for a test
  on the board. sinden-ui is public (since 2026-11-26): the default URLs
  need no token.
* **On a plug** (the owner's decision of 2026-11-27): when a Sinden is
  plugged and the program is missing (or cannot run), `core::sinden`
  asks `sinden_provision` for it, **once per plug**, instead of waiting
  for START UPDATE: the same step (`driver.lock`, SHA-256, size bound,
  `--version`, atomic rename), on a thread of its own
  (`sinden-provision`: not the shared background worker, which loading
  screens wait on), never on the UI thread, with `downloader.ini`'s
  timeout and proxy. It does not wait for the network: with no address
  and no clock it fails at once; with an address and no clock yet (no RTC,
  a cold boot) the background job waits for it with `clock::wait_until_usable`
  (90 s at most, cancelled at exit) before fetching; otherwise it fails at
  the 15 s connect timeout, and the Sinden stays disabled (one warning, no popup, no
  retry, no timer; a replug or the next start tries again). Success logs
  `Sinden: ready (...)`, shows one toast (SINDEN
  LIGHTGUN: DRIVER INSTALLED), starts the driver and makes the Sinden
  active without a restart. It handles only `/media/fat/misterstation/sinden-driver`: a
  program chosen with `MISTERSTATION_SINDEN_DRIVER` or `SindenDriverPath`
  is never written. The cores' database is not downloaded on a plug: its
  offer only writes `downloader.ini`. Nothing else is needed: driver
  0.4.0 and later capture the camera over usbfs, on any kernel.
* **Cost**: with a Sinden seen, one small HTTPS read (`driver.lock`)
  and one `--version` run per update; a download of about 1 MB when a
  release is new. On a plug with the program missing: the same, once, on
  the background worker; nothing at all with the program there.

## The RetroAchievements Main_MiSTer

Not a database: odelot's RetroAchievements Main_MiSTer v1.18.0 and its
15 cores, installed only when the user asks (RETROACHIEVEMENT SETTINGS >
MAIN_MISTER WITH RETROACHIEVEMENTS, `update::ra_main`) from the network
or an offline update folder (`mirror/`, filled by
`prepare_offline_update.py --retroachievements`, or `retroachievements/`
with the files under their release names), every file pinned by size and
MD5, in Update_All's layout (`MiSTer_RA`, `_RA_Cores`, `[RA_*]
main=MiSTer_RA`), the previous `MiSTer_RA` kept for ROLL BACK. Details
in the [core builds notes](mister-core-variants.md).

## Cost of the optional databases

Free when unused: nothing is read until OPTIONAL DATABASES opens (the
built-in list is a 20 KB text in the program, parsed only then; the two
entries of MiSTerStation's own are static). Opening reads the cache (one
`open`, about 20 KB) or parses the built-in text, then `downloader.ini`
and its drop-ins once on the background worker (as the update screen's
opening already does); an edit reads them twice
in memory (before and after the edit) and writes `downloader.ini` once,
under the run lock. No thread, timer or descriptor of its own. On the
DE10-Nano: a few milliseconds of SD reads per action (estimate, to be
measured on the board). The Sinden offer adds one function pointer the
gun scan calls when it finds a new Sinden; once the offer was made, that
call is one settings lookup; before, it reads `downloader.ini` once on the
background worker (estimate: a few milliseconds, to be measured).
UPDATE THE LIST (only when asked) is three HTTPS reads (about 5 KB, 65 KB
and 270 KB) and a parse of about 330 KB of Python on the background
worker: the tokens and the settings screen's tree are held only during the
parse (estimate on the DE10-Nano: a few MB for well under a second, to be
measured on the board); LOAD THE LIST FROM A FILE reads the same two
files from a 1.2 MB zip. No thread, timer or descriptor of its own.


# START LOCAL MEDIA UPDATE

Batocera's UPDATES menu has START LOCAL MEDIA UPDATE[^bato-menu]: the
update read from a drive instead of the network. On MiSTer it is the
air-gap rule of the project: everything the updater can fetch also
installs from files the user copies to the SD card or a USB drive, from
the menu (before, only a hand-edited local `db_url` in `downloader.ini`
did, and only for the database file: its files still came from the
network).

## The folder

`misterstation-offline-update/` at the root of the SD card, of a USB
drive or of a mounted share (`local::FOLDER`):

```text
misterstation-offline-update/
  mirror/<host>/<path>                     every file by its URL
  misterstation-<version>-mister.tar.gz    a MiSTerStation release (optional)
  misterstation-<version>-mister.tar.gz.sha256
```

* `mirror/` holds what START UPDATE would download, each file at the path
  of its URL (`local::mirror_path`): the scheme, the userinfo, the port,
  the query and the fragment are dropped, the host is lowercased, the path
  percent-decoded:
  `https://raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip`
  is
  `mirror/raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip`.
  A URL whose path would leave the mirror (`..`, `\`, a NUL, an empty
  path) or whose host is not a plain name (an IPv6 literal: FAT refuses
  its colons) has no place and fails.
* The databases keep their own URLs: their bytes are the ones Downloader
  downloads, so their MD5s, sizes and fingerprints, and the store written
  from them, are Downloader's. The files of a database, its archives,
  their summaries and members, Distribution's Linux release (its `linux`
  entry) and the Sinden driver (`driver.lock` and its release,
  [above](#the-sinden-driver)) are all found the same way, with no other
  configuration.
* Why this layout rather than databases rewritten to `file://` URLs: the
  path rules refuse non-`http(s)` URLs in a database (and should), a
  rewritten database would no longer match its fingerprint (every run
  would reprocess it, Downloader's too), and a mirror by URL needs no
  change to the importer: only the fetcher differs.

## The run

`run_update` with `Setup::local` (`Setup::with_local`) is START UPDATE's
run, the source aside:

1. The run lock and `downloader.ini` (with its drop-ins), as online.
2. `local::plan`: the folder must exist (a removed drive fails here:
   `<folder> is not there`) and hold a database of `downloader.ini` or a
   release (`<folder> holds no database of downloader.ini and no
   MiSTerStation release`); nothing is written before. The databases
   whose file is in the mirror run, in the INI's order; the others are
   left as they are (their store entries untouched, as for a database
   removed from the INI) and listed in `UpdateOutcome::not_in_folder`.
3. No wait for the clock and no network: the fetcher is
   `local::MirrorFetcher`, which reads every `http(s)` URL from the mirror
   and any other source (a `db_url` that is a path on the card, a
   `file://` URL) as a local file, like `NetFetcher`. It never opens a
   socket, so a wrong clock (1970, no RTC, no NTP) changes nothing.
4. The importer as online: path rules, MD5 and size of every file,
   temporary names and renames, archives, removals, the store and its
   fingerprints, the restart flag and advice. A file missing from the
   folder fails like a failed download (`<url>: not in the offline update
   folder (<path>)`, in the report's failed files and warnings), a corrupt
   one like a wrong download (MD5 or size mismatch); the other files
   install.
5. The Sinden driver's step, when a Sinden was seen (as online) and the
   folder has its `driver.lock`.
6. The release, when the folder has one ([below](#a-misterstation-release)).
7. The Linux release Distribution offers is installed by LINUX UPDATE as
   online (every safeguard, the final confirmation), from the same folder:
   the update screen keeps the folder with the release
   (`UpdatesBackend::linux_start(release, local, done)`).

A cancel stops after the current read, as online.

## A MiSTerStation release

`release.rs` does what `resources/mister/install.sh` does over SSH, from
the tarball of `scripts/package-release.sh mister` (one top-level folder,
`SHA256SUMS` inside, `<tarball>.sha256` beside it):

* The folder's release is the greatest name of the form
  `misterstation*.tar.gz` (`local::find_release`).
* Checks before anything is installed: `<tarball>.sha256` must exist and
  match the tarball's SHA-256 (computed while unpacking); the gzip CRC and
  each tar header's checksum; only regular files and folders (a link, a
  device, an absolute path, `..`, or a member outside the top-level
  folder refuses the release); at most 512 MiB unpacked; every file
  listed in `SHA256SUMS` with its SHA-256 and every listed file present;
  `misterstation` an ARM 32-bit ELF program (the Raspberry Pi's release
  or a host build is refused). GNU long names and pax `path` records are
  read (resources have paths over 100 bytes).
* Unpacked to `/media/fat/misterstation/.offline-update.tmp` (the same
  file system as every destination); a failure removes it and changes
  nothing installed.
* Installed by renames, after a `sync()`: `resources/`, `tools/`, the
  licences (`LICENSE`, `LICENSES/`, the third-party notices) in
  `licenses/` next to MiSTerStation as `install.sh` puts them,
  `misterstation-menu.rbf` when the release has one,
  `mister/misterstation.sh` as `/media/fat/Scripts/misterstation.sh`,
  `mister/es_systems.cfg` as `.emulationstation/es_systems.cfg`, or as
  `es_systems.cfg.new` when the user edited the one there (install.sh's
  rule: a file whose SHA-256 is the one recorded in
  `es_systems.cfg.installed.sha256` when a release installed it is not
  edited and is replaced; without the record it counts as edited; a
  release's file put in place is recorded and a stale
  `es_systems.cfg.new` removed), and the
  program `misterstation` last; then `sync()`. Then, when a systems
  catalogue is installed (`mister-catalogue/es_systems.cfg`) and the
  release's `catalogue-revision` is newer than its own (or it has none),
  the release's replaces it, the installed one kept as the previous one
  ([MiSTer notes](mister.md#catalogue-updates-without-a-release)); the
  restart question then says so. `install.sh` and
  `SHA256SUMS` are not installed. The running process keeps its file: the
  new version runs from the next start, so the menu offers to restart
  MiSTer (RESTART MISTER NOW?; MiSTerStation comes back at boot when it
  was installed with `--autostart`). Files `resources/` no longer has are
  kept, as with `install.sh` (`cp -r`).

## The menu

UPDATES (and UPDATES & DOWNLOADS) has START LOCAL MEDIA UPDATE after START
UPDATE (`src/app/guis/mister/updates.rs`), always shown: whether a folder
exists is only known by looking, which waits for the user. It opens LOCAL
MEDIA UPDATE, loaded on the background worker: one row per folder found,
the SD card first, then the USB drives and shares of `/proc/self/mounts`
(`storage::mounted_drives`), labelled SD CARD, USB DRIVE USB0 or NETWORK
SHARE CIFS, with what the folder holds (the databases of `downloader.ini`
it has, the release's file name) or NOTHING FOR THIS MISTER; NO UPDATE
FOLDER FOUND when there is none. A row asks Batocera's REALLY UPDATE FROM
LOCAL MEDIA?; YES starts the run as START UPDATE does (progress card, the
screen showing UPDATING... and CANCEL, the picker closed). At the end, as
START UPDATE, plus NOT IN THE UPDATE FOLDER, LEFT AS THEY ARE (the
databases of `not_in_folder`), and for a release MISTERSTATION <NAME> IS
INSTALLED: IT RUNS FROM THE NEXT START (with a line when the user's
`es_systems.cfg` was kept) and RESTART MISTER NOW?, or MISTERSTATION WAS
NOT UPDATED with the reason.

## On a Batocera installation

Batocera's own behavior[^bato-menu][^bato-api][^bato-upgrade], in
`src/app/guis/gui_menu/batocera.rs` and `batocera/update.rs`: when the
UPDATES & DOWNLOADS menu is built, `batocera-upgrade --check-media-upgrade`
runs (it looks for a `boot.tar.xz` at the root of a drive mounted under
`/media`, or in its `batocera/` folder); with an exit code 0, START LOCAL
MEDIA UPDATE follows START UPDATE. It asks REALLY UPDATE FROM LOCAL
MEDIA?, then runs `batocera-upgrade --media-upgrade --media` on the
updater's thread and card (no network check), with the same end as START
UPDATE (UPDATE IS READY / REBOOT TO APPLY, then APPLY UPDATE). Batocera
bug fixed: Batocera started a second `batocera-upgrade` while one ran
(two writers of `/boot`); the entry says UPDATER IS ALREADY RUNNING then,
as START UPDATE does. The MiSTer folder above is not used there.

## Preparing the folder on a computer

`tools/offline-update/prepare_offline_update.py` (shipped in the MiSTer
release as `tools/prepare_offline_update.py`; Python 3.9 or later, the
standard library only) fills the folder from a computer that has the
network: the databases of a copy of `downloader.ini` (Distribution alone
without one), every file, archive, summary and archive member they name
(the members are optional: the MiSTer fetches them one by one only for a
small update of an archive) and Distribution's Linux release, each
checked against its MD5 and size, the files already there with the right
MD5 kept; `--sinden-driver` and `--misterstation <tarball>` add the
others, `--update-all` Update_All's latest `update_all.pyz` (checked
against its release's `.sha256`) for OPTIONAL DATABASES' LOAD THE LIST
FROM A FILE. The URL mapping is `local::mirror_path`'s (both tested on the
same cases). The user guide is in [MiSTer](../MISTER.md), "Offline
updates". Download filters are applied on the MiSTer: the folder holds
every file of each database.

## Cost

Free when unused: one entry in a menu; no folder is looked for until
START LOCAL MEDIA UPDATE opens. Opening reads `downloader.ini` and
`/proc/self/mounts` on the background worker, then one `stat` per drive
and, for each folder found, its listing and one `stat` per database of
`downloader.ini` (estimate on the DE10-Nano: a few milliseconds with the
card and one USB drive, to be measured on the board). The run is START
UPDATE's (one thread for its duration), reading the drive instead of the
network; a release adds one pass over the tarball (about 40 MB read,
unpacked to the card, its SHA-256 computed on the way: estimated 10 to
20 s on the DE10-Nano with a USB 2 drive, to be measured) and the
renames.

# Downloader behaviors reproduced

From Downloader's documentation[^dl-readme][^dl-dbs][^dl-archives][^dl-filters][^dl-dropin][^dl-check]
and its observed results.

## Configuration

* `[MiSTer]` options: `base_path`, `base_system_path` (`/media/...`
  only), `storage_priority` (`prefer_sd`, `prefer_external`, `off` and its
  synonyms, or a path, which then makes pext entries fail), `allow_delete`
  (0, 1, 2), `allow_reboot` (0, 1, 2), `file_checking` (unknown values
  become `balanced` with a warning), `verbose`, `update_linux`,
  `downloader_timeout`, `downloader_retries`, `filter`,
  `minimum_system_free_space_mb` (512), `minimum_external_free_space_mb`
  (128), `http_proxy`. Values lose surrounding spaces and quotes; integers
  are Python's `int()` (with `_` separators), invalid ones keep the
  default; an invalid boolean refuses the file.
* Every other section is a database (`db_url`, `description`, `filter`);
  `[distribution_mister]` without `db_url` uses Distribution's. `DEFAULT`
  values apply to every section; without any database section,
  Distribution is added. A repeated section is skipped (warning), a
  repeated `[MiSTer]`, a repeated key or a line that is not `key = value`
  refuses the file, like `configparser`.
* Drop-ins: `downloader/*.ini` then `downloader_*.ini`, sorted, hidden
  files skipped, no `[MiSTer]` or `[distribution_mister]`, the first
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
  `localhost` or a private address (an IPv4-mapped IPv6 one included);
  the addresses a name resolves to are checked again when the transfer
  connects, at every redirect too (not behind an HTTP proxy, which
  resolves the names itself). A file failing these is skipped.
* A file's URL is its `url`, else `base_files_url` plus the path quoted
  as `urllib.parse.quote` does.

## Processing

* Order: Distribution first, then the INI's order. The first database to
  claim a path owns it this run.
* `file_checking`: `balanced` becomes `fastest` when the store has a
  `last_successful_run`, no pext backup, and `previous_free_space.json`
  shows the same partitions with no partition grown (and no external one
  shrunk) by more than 128 KiB; else `exhaustive`. A store without
  `last_successful_run` forces `verify_integrity`.
* Skip: with `fastest`, a database whose transfer MD5 and size, and
  filter, equal its fingerprint, whose external drives still hold the
  fingerprinted fragments and whose `not_overwritten` files still exist,
  is skipped without reading the store.
* Archives: a summary is taken from the store when its `summary_file`
  hash is unchanged, else downloaded (the stored one is the fallback); an
  archive with fewer than 60 files and less than 100 MB to install is not
  downloaded: its files are fetched one by one; otherwise it is downloaded
  (verified) and the needed members extracted, all of them when more than
  70 % are needed (`extract_all_contents`), the filtered ones then
  removed. A member that does not come out right is fetched by URL when
  possible.
* Per file: missing on the card: fetched; recorded with the same hash:
  kept without reading it; else hashed: kept if equal, kept and noted in
  `not_overwritten` with `overwrite: false`, fetched otherwise. In
  `verify_integrity` every kept file is hashed.
* Space: sizes rounded up to the partition's block size are reserved per
  partition before any transfer; a partition left at or below its minimum
  fails the database (or archive).
* Transfers: retried `downloader_retries` times; MD5 and size verified;
  `tmp`/`backup` honored (`MiSTer` goes to `MiSTer.new`, the old one is
  copied to `.MiSTer.old`, then the rename).
* Removals: recorded entries the database (after its filter) no longer
  has, sorted by path; never a path another store claims
  (case-insensitively), never one whose `tangle` matches a file that
  failed this run (the previous core version stays); `allow_delete` 2
  removes only `.rbf`, 0 nothing. Empty folders are removed, longest
  first, unless claimed.
* Store application: fingerprints of processed databases, removed
  archives, ownership taken from skipped or unconfigured databases (their
  fingerprint invalidated when the file was rewritten), installed files on
  the SD card or on their drive's store (`external`), folders, archive
  summaries and `filtered_zip_data`, empty external fragments dropped,
  `tags` kept only on archive entries. Every configured database gets a
  store entry. The fingerprint files are deleted before the store is
  written, then rewritten.
* Saved only when something changed: `downloader.json` (Python
  `json.dumps` text, members in Downloader's order), the fingerprints
  (each with `external_store_fingerprints`, the sorted MD5s of its
  external fragments' canonical JSON), each drive's `.downloader_db.json`
  and `.downloader_db_fingerprints.json` (removed from drives with
  nothing), `store_replica` copies, then `<stem>.last_successful_run`.
  `previous_free_space.json` is written after a run unless `fastest`
  (removed after failures in `balanced`).

## Main_MiSTer update

`MiSTer` is an ordinary Distribution file (`path: system`, `tmp`,
`backup`, `reboot`). The trap of the study: after the rename, Main's
`/proc/<pid>/exe` is a deleted file, its `app_restart` `execl` fails and it
falls through to a cold hardware reset on the next `load_core`[^main-fpga].
So after an update with `reboot_pending()`, nothing may ask Main to load a
core (the MiSTer launcher must refuse, see the integrator notes), and the
restart goes through init.

## Linux image update

`linux.rs`, feature `mister-linux-update`. The steps, from Downloader's
Linux updater and the release's `updateboot`[^release], with guards:

1. Offered by Distribution (`distribution_mister`) only, when its
   `linux` version's last 6 characters differ from `/MiSTer.version`
   (`linux_offer`; the other databases' `linux` entries are ignored, see
   [the fixed bugs](#downloader-bugs-fixed)); a release whose URL is not
   valid for a database file is not offered.
2. **Refused** (nothing written) unless: `MemAvailable` ≥ 80 MiB, free
   space ≥ archive + 4 × archive + 64 MiB, `/media/fat` mounted from
   `<disk>p1`, `<disk>` and the u-boot partition (`p3` when it exists,
   old layout, else `p2`) block devices, the MBR signed and that
   partition's type `0xA2`. After the download the real unpacked size is
   checked again, and with `uboot.img` known, the partition's size. The
   kernel mounts `/media/fat` itself (`root=/dev/mmcblk0p1`, the root file
   system being the loop-mounted `linux.img`), so `/proc/mounts` names its
   source `/dev/root`: a source of another name counts as `<disk>p1` when
   the mount's device number (`st_dev`) is that partition's (`st_rdev`).
   Found on the board on 2026-12-18: comparing the name alone refused
   LINUX UPDATE on every MiSTer (BOOT DISK: NOT MET, `found /dev/root`).
3. Download to `/media/fat/linux.7z` (MD5, size); one pass of the 7z
   reader verifies every member's CRC and unpacks `files/linux/*` to
   `/media/fat/linux.update` (Downloader runs `7za t` then `7za x`; the
   archive is solid, so one pass halves the decompression). Errors remove
   the staging folder and the archive; nothing installed was touched.
4. The six user files are copied into the new image through a native loop
   mount (`LOOP_CTL_GET_FREE`, `LOOP_SET_FD`, `mount(2)`, `umount2`,
   `LOOP_CLR_FD`); every error after `LOOP_SET_FD` still clears the loop
   device (one leaked it before, quality review L5).
5. Then: `linux.img` → `linux/linux.img.new`, `zImage_dtb` kept as
   `zImage_dtb.prev`, the other files replace `linux/`'s through temporary
   files, `gamecontrollerdb/` kept.
6. Bootloader: sector 1 of the disk (saved environment) zeroed, then
   `uboot.img` written to its partition, `O_SYNC`, `fsync`, buffer cache
   dropped (`BLKFLSBUF`), read back and compared; one retry each.
7. `linux.img` kept as `linux.img.prev`, `linux.img.new` renamed to
   `linux.img`, folder synced, `/tmp/downloader_needs_reboot_after_linux_update`
   written; the caller restarts through init.

`7za` is never fetched (Downloader downloads `7za.gz` from SD-Installer).

## Clock

The DE10-Nano has no RTC: HTTPS waits (90 s at most) until the clock is
at or after the release date, sleeping on a `timerfd` with
`TFD_TIMER_CANCEL_ON_SET` that the kernel wakes when `ntpd -g` steps the
clock. `clock::status` also reports `adjtimex`'s synchronization and RTC
presence.

## Concurrency

`run_update`, and the Linux update (`with_run_lock`), take
`/tmp/misterstation-update.lock` (`flock`) and refuse while a process
whose command line contains `update_all`, `downloader` or `/update.sh`
runs (Update_All or Downloader launched from Main's Scripts menu). The
Linux update took no lock before (quality review M13), so it could write
`linux/` and u-boot while Downloader did. The lock is released by
unlocking before the close: a child process forked meanwhile by another
thread shares the open file until its `exec`, and closing our descriptor
alone left the lock held, the next run refused as "Another update".

# Deviations

* Downloads always go to a temporary name (`._downloader_in_progress` or
  the entry's `tmp`), renamed once verified; Downloader writes a new file
  in place. Sizes are checked as well as MD5. Archives go to `/tmp`, not
  to memory.
* Databases are processed one after the other. With Downloader's threads,
  a path claimed by two databases goes to whichever is processed first
  (databases without archives usually); here the INI order decides.
* An archive whose description is invalid or whose processing fails keeps
  its stored entries; Downloader removes them with the database's other
  stale entries.
* A store that cannot be parsed is replaced by an empty one, as Downloader
  does; a store from a newer Downloader (`migration_version` above 13) is
  refused instead of being used.
* The pext-bug backup (`downloader_backup_pext.json`) is honored (it
  forces `exhaustive`) but never written: old `|` paths are migrated.
* Downloader's logs, `--check` exit codes, uninstall, `store_replica`
  options from the INI (only database defaults are supported, as in
  Downloader), certificate fixing and the run signal file are not
  reproduced. The `downloader_threads_limit` option is accepted and
  ignored (one thread).
* Zip archives (databases, summaries, archives) are read by the shared
  `core::utils::zip` (`Options::PYTHON`: names decoded like Python's
  `zipfile`, CP437 unless flagged UTF-8; encrypted members refuse the
  archive), which keeps the strictest rules of the program's three former
  readers: a member must end at its recorded size with the right CRC-32
  (also when empty), `\` separates path components like `/` when
  extracting (Python on Linux keeps it in the name; Downloader's archives
  have none), the central directory is bounded (32 MiB), ZIP64 archives
  are read, and a member is written to a new file renamed over its
  destination once complete and checked, so one whose extraction fails
  or is cancelled leaves no partial file and the file it would have
  replaced untouched (Downloader truncated it first). See
  [core utilities](core-utils.md).
* Linux update: the previous image and kernel are kept (`.prev`), the
  bootloader write is verified, and the update refuses to start without
  memory, space or the expected disk layout; Downloader's
  `linux.img.new` + `rsync` + `updateboot` + `mv` sequence is otherwise
  the same.

# Downloader bugs fixed

The updater runs as root and reads third-party databases, USB sticks and
network shares, so what lets one of them write, truncate or delete files
outside what a database may install is a bug, fixed here (marked
`// Downloader bug fixed:` in the code). None changes anything for a
well-formed database.

* An archive's `target_folder_path` follows the path rules of the
  database's files (`./` is the base; `linux/`, absolute paths and `..`
  are refused, as is a folder whose files would be refused), and an
  `extract_all_contents` archive only extracts the files its summary
  lists with a valid path (Downloader extracted every member, unchecked,
  under an unchecked folder).
* A file's `tmp` and `backup` must be file names next to the file, made
  from its own (`<name>.<suffix>` or `.<name>.<suffix>`), at a path where
  the database may install a file (Distribution's `MiSTer.new` and
  `.MiSTer.old` for its `MiSTer` are the only exceptions); Downloader took
  any path relative to the drive, so a database could truncate and delete
  any file (`tmp` with a wrong hash) or replace one with the file it
  updates (`backup`): a top-level entry of a third-party database naming
  `MiSTer` as its `backup` had its own file copied over Main_MiSTer.
  Only Distribution's `MiSTer` uses them (checked on Distribution, the
  JT cores, the arcade ROMs and the BIOS databases in 2026-11).
* The file a download replaces is backed up only when it is a regular
  file: a link at its path is replaced, never read (Downloader copied what
  a link planted there pointed to into the backup).
* Paths already on the card with the right hash are validated like the
  ones fetched (Downloader recorded them unchecked); invalid folders are
  neither created nor recorded; recorded files and folders whose path is
  invalid (absolute, `..`, `linux/`, another database's `MiSTer`...),
  from the store or from a drive's store, are never removed.
* Files are never written through a symlink: temporary and backup files
  replace a link at their path (`O_EXCL`), archive members are written to
  a new file (`O_EXCL`) renamed over a link at their path, and store
  files replace the link (a `.downloader_db.json` on a USB stick linking
  to `linux/zImage_dtb` had the kernel overwritten).
* Folders that are symbolic links are followed only when the real
  location stays where a database may install (owner decision).
  exFAT and FAT, the usual formats of the card and of USB sticks, cannot
  hold links; ext4 and NTFS drives and CIFS shares can, and Downloader
  followed them wherever they led: a drive with `games/X ->
  /media/fat/linux` and its own `.downloader_db.json` listing
  `games/X/zImage_dtb` had an update remove (or replace) the kernel. A
  drive whose `games/NES` links to another folder or drive is still used
  as that folder (storage priority finds it, `is_dir` follows the link),
  but every file or folder the updater writes, replaces, creates or
  removes (downloads with their temporary and backup files, archive
  members, `extract_all_contents` folders, database folders, store
  replicas, obsolete files and folders, also those of a drive's store) is
  first located for real: the links of its folders are resolved (the
  last component, the file itself, is never followed: a link there is
  replaced, above). It must land on a storage the updater manages (the
  SD card, `/media/usb0` to `usb5`, `/media/fat/cifs`, the connected
  drives and the base paths; the most specific root wins, so
  `/media/fat/cifs/linux` is the share's `linux/`), at a path a database
  could install there directly (the rules above, without Distribution's
  exceptions: `MiSTer`, `menu.rbf` or `linux/pdfviewer` are only reached
  by their own path). Otherwise it is refused and logged with its real
  location (`Not removing "<path>": its real location "<real>" is not a
  path a database may install.`; a dangling or looping link is refused
  too), and the update goes on with the other files; a refused folder is
  not recorded. `games/X -> /media/usb1/games/X` or
  `/media/fat/games/X` keep working. Cost without links: one `realpath`
  per folder and per run (cached), compared with the path itself; the
  storage roots are resolved at the first check. Measured on the
  development machine (x86-64, release, warm cache): 20,000 files in 500
  folders checked twice each (write and removal) take 2.2 to 2.6 ms,
  against 15.3 ms for the one `is_file` per file an update already does;
  on the DE10-Nano this is estimated at the same ratio, a fraction of the
  existence checks and nothing next to the transfers (to be measured on
  the board). A link changed while the update runs is a small race, as
  for the archive members.
* Database and summary transfers, and the JSON a zipped one inflates to,
  are refused past 64 MiB, a drive's store file too; downloads stop as
  soon as they pass their declared size (Downloader compared it at the
  end, after filling `/tmp` or the card). A JSON document is refused once
  its parsed values would take more than 64 MiB on armv7 (256 MiB on
  64-bit targets), estimated from the parser's allocations: 64 MiB of
  `[0,0,...` (65 KB zipped) became about 1.5 GB of values. Real
  documents take about 3 times their text on x86-64 since 2026-12
  (an installed Distribution's store: 4.9 MB of JSON, 13 MB parsed;
  8 times before, see [memory](#memory)), less on armv7. The text is
  parsed as it is read or inflated, never held whole: a zipped member's
  inflated size is checked before (its declared size, then the inflater
  stops there), and the reader's errors (CRC, a truncated member, a
  file past its limit) win over the document's, as before.
* A database's files, archives, summaries and Linux release are fetched
  from public addresses only, checked on what their names resolve to when
  connecting, redirects included: the URL rule only reads the text, so a
  public name pointing to a LAN address, DNS rebinding or a redirect got
  past it and a database could have the board send blind GETs to its
  LAN. Behind an HTTP proxy the proxy resolves the names and the check
  cannot apply; the user's own `db_url` may still be any host or a local
  file.
* The Linux image, kernel and bootloader are only offered from
  Distribution's `linux` entry (`distribution_mister`, the id Update_All's
  alternative main databases use too), as `MiSTer` and `menu.rbf` are
  only accepted from it. Downloader takes any database's `linux` entry
  (it only gives up when several have one), so a third-party database
  could install its own kernel, root file system and u-boot with one
  confirmation. A user who wants a Linux release from another database
  now installs it by hand.
* A database's `store_replica` is only written at a path on the SD card
  where the database could install a file; Downloader wrote a copy of
  the store to any absolute path the database named (lowercased: on the
  case-insensitive card, `/media/fat/linux/zimage_dtb` is the kernel).
* A store of the wrong shape (`"files": []`, `"external": 5`, a `null`
  database, here or on a drive) is repaired: those members start empty,
  as an unreadable store does, instead of failing the update after the
  files were installed.

# Tests

`cargo test` runs about 60 tests of the module:

* `catalog.rs`: unique, lowercase and non-reserved ids, section names a
  header can hold, `https` URLs to `.json` / `.json.zip`, lookups without
  case.
* `ini_edit_tests.rs`, on `tests/fixtures/mister-system/update/downloader_ini`
  (`downloader.ini` with comments, `[MiSTer]`, a continuation line
  holding `[continued]`, and the expected `added.ini`,
  `removed_middle.ini`, `removed_last.ini`): add at the end (LF, CRLF, no
  final newline, a final blank line), the implicit Distribution written
  first (missing file, only `[MiSTer]`, `[DEFAULT]`'s `db_url`), removal
  in the middle and at the end (any case, CRLF, no final newline), add
  then remove, the last database removed, repeated sections, drop-in
  databases (listed, not removable, taking over), reserved sections and
  files Downloader refuses left untouched, non-UTF-8 bytes kept, every
  catalog database added and removed, each time read back through
  `config::read`. On `tests/fixtures/mister-system/update/update_all_files`
  (`downloader.ini` and `downloader_chipster6502_artworkdb.ini` as
  Update_All writes them, and the expected artwork file after an
  addition, a removal in the middle and at the end): Update_All's packs
  listed and removable, added and removed in its file byte for byte as it
  saves it, the file deleted with its last section and created with the
  first, a pack also in `downloader.ini` removed from both, a pack of
  another tool's drop-in refused, CRLF and trailing blank lines, the BIOS
  and arcade ROMs files.
* `ua_store.rs`: the switch of each kind of pack; only that member of
  `update_all.json` turned off, byte for byte as Update_All writes the
  rest; no store, a switch already off and an unreadable store leave the
  file alone.
* `src/app/guis/mister/updates.rs`
  (`optional_databases_are_added_and_removed`): the screen on a fake
  backend: states and descriptions, the confirmations (what a database
  needs, files kept), an add and a removal reloading both menus, a
  drop-in database explained, nothing changed while an update runs.
* `catalog.rs` (`the_sinden_cores_database_is_listed`): the Sinden cores
  database's id, URL and category.
* `src/app/guis/mister/sinden_cores.rs`: the offer on a fake backend:
  asked once and remembered as soon as asked, YES adds the section with
  the database's URL, NO is not asked again, a database listed already
  (a drop-in included) is not offered, an unreadable `downloader.ini`
  asks at the next Sinden, nothing added while an update runs.
* `local.rs`: the mirror paths (decoding, the parts dropped, every path
  that would leave the mirror), the fetcher (a missing file named, local
  `db_url`s), the release found by its name. `run_tests.rs`: a local
  update installs the same files and the same store as the online one,
  with no network and no clock (`a_local_update_installs_what_the_network_would`);
  a removed folder and an empty one fail before anything is written; a
  database not in the folder is named, a missing and a corrupt file fail
  while the others install; a cancelled run installs nothing; a release
  alone is installed without touching the store; the folders are found
  on the card and on the mounted drives only.
* `release.rs`: a release installed as `install.sh` does (long names, the
  user's `es_systems.cfg` kept), and refused with nothing changed: no
  `.sha256`, a changed byte, a truncated tarball, the Pi's program, a file
  `SHA256SUMS` does not list, a link, `..`, an absolute path, two
  top-level folders; a cancel; pax paths.
* `src/app/guis/mister/updates.rs`
  (`a_local_media_update_picks_a_folder_then_runs_from_it`): the entry,
  nothing looked for before it opens, NO UPDATE FOLDER FOUND, the rows,
  Batocera's question, the run started from the folder, the end's
  messages, and LINUX UPDATE reading the same folder.
  `src/app/guis/gui_menu/batocera/tools_tests.rs`
  (`local_media_update_asks_then_runs_the_media_upgrade`): Batocera's
  entry following `--check-media-upgrade`, its question, `--media-upgrade
  --media`, and a second updater refused.
* `tools/offline-update/test_prepare_offline_update.py` (`just
  test-tools`): the PC tool on the fixture server's folder: databases,
  files and archives mirrored, files kept on a second run, a missing Linux
  release and a corrupt file failing, Distribution without an INI, a
  release copied with its checksum, the Sinden driver checked.
* `sinden_driver.rs`: `driver.lock` read and checked (the DE10-Nano's
  target, plain names, the SHA-256's form); a first install, up to date
  (only the lock read), an update; a wrong SHA-256 and a program that
  does not run (or prints another version) keeping the previous one and
  leaving no `sinden-driver.new`; no lock; a local sinden-ui (`file://`
  lock, a release folder) with a real program run. `run_tests.rs`
  (`an_update_installs_the_sinden_driver_when_asked`): no step without
  the setup's request, the program installed by `run_update` with it.

* `json.rs`: the same values and errors (offsets included) read one byte
  at a time as whole, surrogate escapes across the window, the reader's
  errors winning, maps small and indexed with holes, compaction and
  every name colliding, a store keeping its files' hashes alone and
  failing at the same memory limit; `store.rs`
  (`a_check_loads_the_same_hashes`): `load_hashes` and `load` give the
  same databases, names, hashes, warnings and drives' fragments for a
  current store, a version 10 one (migrations 11 to 13) and a version 0
  one; a check's store is never saved; a zip member's CRC and a JSON file
  past its limit win over the document. `mem_tests.rs` (feature
  `perf-stats`): `check_peak_heap_is_bounded` (see [memory](#memory)),
  and `measure_real_check` (ignored) measures the check on a real
  `db.json.zip` and store (`UPDMEM_DATA`).
* units: JSON (Python output, order, escapes), INI (configparser
  rules, drop-ins), databases and paths rules, filters, target paths,
  store migrations from version 0, write operations, save and reload with
  an external drive, free space, clock, check, real locations through
  folder links (another drive, the card, the share, `linux/`, `/etc`,
  dangling, looping, chained and relative links);
* `tests.rs` serves `tests/fixtures/mister-system/update/server` as
  `http://fixture.mister.test/` through an in-process HTTP proxy (with
  `CONNECT`) and runs five steps: a fresh install (Distribution-like
  database with `MiSTer`, `menu.rbf`, pext and system entries, an
  `overwrite: false` file, three archives: 61 palettes extracted from a
  zip with a zipped summary, selective cheats with an inline summary, two
  fonts fetched one by one; and a second database), an update (new
  `MiSTer` with its backup, a core renamed with a `tangle`, a removed file
  and folders, a changed palette, a removed cheat, `overwrite: false`
  kept), a `!cheats` filter, an unchanged run and a removed database.
  After each step, every file's MD5, the store and the fingerprints are
  compared with Downloader's results recorded in
  `tests/fixtures/mister-system/update/expected/` (paths normalized to
  `<CARD>`);
* `linux.rs` runs the whole Linux update on a fake disk (an MBR'd file
  and partition files declared block devices), checks each refusal leaves
  everything untouched, the old layout, and the bootloader read-back.
* the zip reader's tests (stored and deflated members, corruption,
  single-member JSON, Python-like path sanitizing) moved with it to
  `core::utils::zip`.

## Differential tests against Downloader

```sh
# a Downloader_MiSTer checkout (Python 3.9 or later on the PATH)
git clone https://github.com/MiSTer-devel/Downloader_MiSTer /path/to/Downloader_MiSTer
DOWNLOADER_MISTER_DIR=/path/to/Downloader_MiSTer \
  cargo test --lib update::tests::differential -- --nocapture
# to re-record the expected results from Downloader:
DOWNLOADER_MISTER_DIR=... DOWNLOADER_RECORD=1 cargo test --lib update::tests::differential
```

The test builds Downloader's `downloader.zip` from the checkout's `src/`,
runs its PC launcher[^dl-pc] (`src/pc_launcher.py` copied next to the card, with
`DOWNLOADER_SOURCE`, `PC_LAUNCHER_NO_WAIT=1`, `HTTP_PROXY` pointing at the
fixture proxy) and the updater with the same overrides as the launcher
(`storage_priority = off`, `exhaustive`, no reboot, no Linux, no space
checks) on two cards, step by step, and requires the same files and the
same store; then each runs on the other's card and must change nothing.
Validated with Downloader 2.4 at `5d07713`.

The real 7z reader is checked on a real release with:

```sh
MISTER_LINUX_RELEASE=/path/linux_release_20260912.7z \
MISTER_LINUX_RELEASE_EXTRACTED=/path/extracted/files/linux \
  cargo test --release --features mister-linux-update --lib update::linux -- --nocapture
```

## To validate on a DE10-Nano

* A check and an update against the real Distribution database with an
  existing Downloader store, then Downloader run from the Scripts menu
  must report nothing to do (and the reverse).
* External drives: `prefer_sd` with `games/NES` on a USB drive (the
  PC launcher cannot exercise storage priority), and a disconnected drive.
* `MiSTer` replaced, `.MiSTer.old` written, restart through init with Main
  running, and no `load_core` before it.
* The clock wait on a cold boot without RTC.
* The Sinden driver's step: with a Sinden plugged once, START UPDATE
  installs `/media/fat/misterstation/sinden-driver` (from sinden-ui's
  release, or with `MISTERSTATION_SINDEN_DRIVER_LOCK` and
  `MISTERSTATION_SINDEN_DRIVER_RELEASES` pointing at a copy on the card),
  the next update says it is up to date, and a plugged gun's driver is
  restarted on the new program.
* START LOCAL MEDIA UPDATE, with the network unplugged and the clock at
  1970 (`date -s @0`): a folder prepared on a PC with
  `prepare_offline_update.py --ini downloader.ini --misterstation
  <release> --sinden-driver` on a USB drive; LOCAL MEDIA UPDATE lists it
  (and an SD card folder), the update installs what an online update would
  (Downloader then reports nothing to do once the network is back), the
  release is installed and runs after RESTART MISTER, LINUX UPDATE reads
  the release from the drive; the drive pulled out during the run fails
  that run cleanly; the time to open the picker and to install a release.
* The automatic check for updates (board steps):
  1. Online, `updates.enabled` absent from `es_settings.cfg`: start
     MiSTerStation; 30 s later `misterstation.log` shows `Update check:
     checking (MiSTer)`; with a database behind, the UPDATE AVAILABLE
     toast names it, and UPDATES shows UPDATES AVAILABLE and each
     database's state without a manual check. `top -H` shows one
     `update-check` thread during the check, none after.
  2. Up to date (after START UPDATE, then a restart): no toast; the log
     says `no update found`; `ls -l /proc/$(pidof misterstation)/fd`
     shows one `anon_inode:[timerfd]`.
  3. Off: CHECK FOR UPDATES AUTOMATICALLY off, close the menu, restart:
     no `Update check` line, no `timerfd` in the descriptors; turned on
     again, a check within a second of closing the menu.
  4. Offline at start (Wi-Fi off, cable out): one `no network address`
     debug line, no toast, no thread; then plug the cable: one check as
     the address comes up (log), then nothing more until the next day.
  5. Address but no internet (router unplugged from its uplink): the
     check fails silently (debug line), the UI never stalls (menus,
     launching a core), no retry until the next day.
  6. Clock at 1970 (no RTC, no NTP server reachable): the check waits up
     to 90 s on its thread, then fails silently; the UI stays responsive.
  7. A game launched during the 30 s: the check runs after the return to
     MiSTerStation, not during the game.
  8. `MISTERSTATION_RELEASES_URL=/media/usb0/latest.json` holding
     `{"tag_name":"v9.0.0"}` with the network unplugged but an address
     (a direct cable): the toast says `MISTERSTATION 9.0.0`.
* The Linux update on a sacrificial card, both partition layouts: peak
  memory with Main idle on the menu core, the loop mount of the new image,
  the u-boot read-back through `BLKFLSBUF`, the boot after the restart.
  Done once on the owner's card (new layout, 2026-12-19, with a backup of
  the card's files, the u-boot partition and its first MiB): 260912 to
  261203 from START UPDATE's offer, BOOT DISK met once `/dev/root` was
  understood (above), `zImage_dtb.prev` and `linux.img.prev` kept, the
  u-boot partition equal to the release's `uboot.img`, the saved
  environment cleared, and the board booted the new kernel after RESTART.
  Peak memory and the old layout are still to measure.
* Done on 2026-12-18 (the owner's card): the Sinden driver's step above
  (0.2.3 replaced with 0.4.1, then up to date, the running driver
  restarted); the update itself (Distribution and the Sinden cores: 410
  files added, 151 updated, 67 removed, among them ten Distribution
  files of `games/` it no longer lists, as Downloader removes them).

[^study]: Native MiSTer Linux system integration
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^foundations]: Porting notes: MiSTer system integration foundations
[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^dl-readme]: Downloader_MiSTer README (options)
[^dl-dbs]: Downloader_MiSTer custom databases
[^dl-archives]: Downloader_MiSTer archives
[^dl-filters]: Downloader_MiSTer download filters
[^dl-dropin]: Downloader_MiSTer drop-in databases
[^dl-check]: Downloader_MiSTer check
[^dl-pc]: Downloader_MiSTer PC launcher
[^release]: MiSTer Linux release 260912 (updateboot, linux.img)
[^main-fpga]: Main_MiSTer fpga_io.cpp (app_restart, reboot)
[^sinden-cores]: misterstation-sinden-cores README (the Sinden cores database)
[^sinden-releasing]: sinden-ui driver.lock (the driver's released binaries)
[^bato-menu]: Batocera GuiMenu.cpp (START LOCAL MEDIA UPDATE)
[^bato-api]: Batocera ApiSystem.cpp (canLocalUpdate, updateSystem)
[^bato-upgrade]: batocera-upgrade (--check-media-upgrade, --media-upgrade)
[^bato-network-thread]: Batocera NetworkThread.cpp (CheckUpdatesComponent, the UPDATE AVAILABLE notice)
[^bato-watchers]: Batocera WatchersManager.cpp (first check after 5 s, every 24 h, paused during games)
[^ua-dbs]: Update_All_MiSTer databases.py (database catalog)
[^ua-screen]: Update_All_MiSTer settings_screen_model.py (groups, descriptions, prompts, advisories)
[^ua-ini]: Update_All_MiSTer ini_repository.py (downloader.ini writes)
[^ua-doc]: Update_All_MiSTer downloader_ini_document.py (section text)
[^ua-ini-files]: Update_All_MiSTer ini_repository.py at UpdateAll_2026-12-10_22.45.44 (SEPARATE_DB_INI_FILES, its own drop-in files and how it saves them)
[^ua-config-reader]: Update_All_MiSTer config_reader.py at UpdateAll_2026-12-10_22.45.44 (a database enabled when any file lists it, the artwork style from its db_url)
[^ua-select-all]: Update_All_MiSTer settings_screen.py at UpdateAll_2026-12-10_22.45.44 (the packs' select-all switches, saved to update_all.json)
[^ua-transitions]: Update_All_MiSTer transition_service.py (renamed and removed database ids)
