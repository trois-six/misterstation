---
type: Research Report
title: "Start-up time and memory with a large library on the DE10-Nano"
description: "Board measurement of MiSTerStation's start in MiSTer mode (menu core, 1920x1080, carbon and art-book-next) from a one-game library to 12,600 games, cold and warm: first frame, system view usable, a 12,600-game list opened, RSS and peak, files and system calls against ES's behaviour, the memory held while a core runs, the comparison with Degauss's published figures, where the time goes, the ranked levers, those applied afterwards and the owner's decisions of 2026-12-14 (Batocera's loader pool, the system view's assets loaded visible first) and of 2026-12-15 (the game lists' images and the return from a core loaded visible first, with a profile of a list's opening), and the library index (lever 8), measured."
tags: [research, performance, startup, memory, gamelist, mister, de10-nano, exfat]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-15T22:30:00Z }
sources:
  - { id: es-system, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "ES SystemData.cpp (loadConfig, populateFolder, ThreadedLoading only above two cores)" }
  - { id: es-gamelist, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/Gamelist.cpp", title: "ES Gamelist.cpp (parseGamelist: a stat per entry unless ParseGamelistOnly)" }
  - { id: es-fs, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/FileSystemUtil.cpp", title: "ES FileSystemUtil.cpp (getDirContent, isHidden)" }
  - { id: es-vc, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/ViewController.cpp", title: "ES ViewController.cpp (preload: every game list view built at start)" }
  - { id: es-settings, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp", title: "ES Settings.cpp (ThreadedLoading off by default)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss", title: "Degauss README, \"Why Degauss\" (0.47 s to the first frame, 0.57 s to open 12,605 games, ~300 bytes a game, nothing resident)" }
  - { id: perf, resource: ./performance-baseline.md, title: "Performance baseline: the perf-stats harness and its frame log" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp (menu_key_get's 20 ms debounce, F9 on the press)" }
  - { id: bato-pool, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/ThreadPool.h", title: "Batocera ThreadPool.h (threadByCore = 2 by default; loadConfig's pool)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/video.cpp", title: "Main_MiSTer video.cpp (video_fb_enable's one queued console-mode write, video_cmd's synchronous fb_cmd1)" }
---

# Start-up time and memory with a large library on the DE10-Nano

> Part of the [research notes](index.md). Owner's request of 2026-12-14
> ("regarde le temps de démarrage"), set against Degauss's published
> figures[^degauss]. The measurement changed nothing in the program; the
> levers taken afterwards are measured in "Levers applied".

## Summary

* **First frame** (the loading screen): **0.95-1.1 s** after the launcher
  starts, warm, **1.5-1.9 s** cold (page cache dropped), whatever the
  library: it does not depend on the games. About half of it is the
  MiSTer screen hand-over with Main_MiSTer (F9, Main's mode, the menu
  core's probe), the rest the framebuffer pages, the fonts and the
  1080p loading screen.
* **System view usable** (the main loop's first frame), carbon:
  * 1 game: 1.4 s warm, 2.2 s cold;
  * 12,600 games over 10 systems, no gamelist: **2.1-2.3 s** warm,
    3.2 s cold; with scraped gamelists (9 MB of XML): **2.8 s** warm,
    **4.2 s** cold;
  * 12,600 games in one folder: 1.8-2.0 s warm (2.4 s with its gamelist),
    3.1 s cold (4.0 s);
  * the board's real library (94 systems, about 2,000 files and 744
    `.mra`): 2.6 s warm, 4.2 s cold.
  * art-book-next adds 0.2-0.5 s warm (its first frame alone 0.2 s).
* **Opening the 12,600-game list**: the list is on screen **0.24-0.53 s**
  after the key (carbon; 0.43-0.74 s art-book-next), the view transition
  ends 0.8-1.0 s after it. A 1,260-game list: 0.21-0.27 s.
* **Memory**: VmRSS 34 MB with one game, 40-60 MB with 12,600 games
  (peak 48-65 MB); the games cost about **0.5 KB each** without metadata
  and **1 KB each** with a scraped gamelist. **While a core runs**,
  MiSTerStation stays alive but drops its textures, fonts and screen
  buffers: **11.8 MB RSS** (1.8 MB anonymous) with one game, **25 MB**
  (14.8 MB anonymous) with 12,600 scraped games, which it keeps.
* **Files**: no file is opened or `stat`ed per game. The 12,600-game
  start reads the 10 folder listings (368 `getdents64`, 711 KB) and the
  10 gamelists (7.2 MB in 20 reads); ES would also `stat` every gamelist
  entry (12,600 `stat`s or more) and build every game list view at
  start.
* **Against Degauss** (0.47 s to the first frame, 0.57 s to open 12,605
  games): MiSTerStation's first frame is 2x slower, its usable system
  view 4-6x slower with 12,600 games, its list opening comparable (list
  drawn faster, transition included slower). The gap is mostly fixed
  cost (screen hand-over, 1080p loading screen, theme and system view),
  not the library: a persistent index like Degauss's would save about
  0.4-1.2 s warm and 1-2 s cold on 12,600 scraped games, never the fixed
  1.4 s, and it conflicts with "files read identical to ES" (owner's
  decision).
* **Levers applied afterwards** ("Levers applied"): the screen
  hand-over's waits (first frame about 0.1 s sooner warm, 0.2 s cold,
  the return from a core 0.23 s sooner) and the arcade databases read
  once (0.13 s of the loader's CPU on the board's library); the second
  core for the system loading (0.25-0.5 s with 12,600 scraped games)
  measured and left to the owner's decision.
* **The owner's decisions of 2026-12-14** ("Owner's decisions of
  2026-12-14"): Batocera's loader pool (four workers) and the system
  view's assets loaded visible first, the others in the background. With
  12,600 scraped games over ten systems the system view is usable
  **0.6 s sooner warm (2.62 -> 2.02 s) and 0.9 s sooner cold (4.07 ->
  3.18 s)**, the first frame unchanged, 0.8 MB more RSS; the board's
  real library (94 systems) 0.4 s sooner warm (1.83 -> 1.46 s) and
  0.5 s cold (3.29 -> 2.82 s). The first scrolls keep their frame times
  (the longest frame 170-200 ms as before, a few frames 20-30 ms
  longer while the background loads).
* **The owner's decision of 2026-12-15** ("Owner's decision of
  2026-12-15"): the same visible-first loading for the game lists'
  images and the return from a core. The return is **0.3 s sooner**
  (1.63 -> 1.34 s, the main thread's CPU 755 -> 474 ms: the system view's
  logos no longer rasterized again before the first frame). A list's
  opening (1.15 s with 12,600 scraped games) does not change: its images
  cost 14 ms and all show in the slide's first frame; 0.76 s of it is
  the metadata panel's text.
* **The library index** (lever 8, "The library index"): with 12,600
  scraped games the system view is usable **0.49 s sooner warm (2.48 ->
  1.99 s) and 0.43 s sooner cold (4.03 -> 3.61 s)**; the board's own
  library, mostly without gamelists, starts as before. A first start is
  the scan's; the index is then built in the background (1.5 s of CPU at
  the lowest priority, 52 frames per second with a held key against
  54-57). 5.6 MB of index for 7.5 MB of gamelists.

## Method

* **Board**: DE10-Nano, MiSTer Linux 6.18, menu core
  `misterstation-menu-ng-fix1.rbf` (the core loaded before, loaded again
  at the end), output 1920x1080, `--video fbdev --renderer software
  --resolution 1920 1080`, started through the shipped launcher
  (`/media/fat/Scripts/misterstation.sh` with `MS_DIR`/`MS_BIN`), like a
  user's start. Two Sinden light guns were plugged in: the Sinden
  driver's child process starts with MiSTerStation in every run (the
  board's normal state). The automatic update check waits 30 s after
  the main loop starts and never ran inside a measured window.
* **Builds**: main at `6c6af83d`, DE10-Nano release build with the
  shipped features (`mister-linux-update,music,ffmpeg`) and the same
  plus `perf-stats` (frame log[^perf]). Timings come from the
  `perf-stats` build; the shipped build was run on two scenarios to
  check it: ready 0.1-0.2 s earlier and 1.3-1.5 MB less RSS (the
  counting allocator and the frame log).
* **Home and libraries**: a scratch home on the SD card's exFAT
  (`/media/fat/misterstation-agent/startup-tmp`, removed afterwards),
  default settings but `ThemeSet`, `EnableSounds=false` and
  `audio.bgmusic=false` (a silent board), so Batocera's defaults hold
  (`ThreadedLoading` on, `PreloadUI` off, `TransitionStyle` `auto`,
  `SplashScreen` on). Libraries (each game a 16-byte file with a
  plausible name and the system's extension; systems copied from the
  board's real `es_systems.cfg` with their `<mister>` element, the path
  changed):

  | name | library |
  |---|---|
  | `altair` | one system, one 21-byte test program (the floor) |
  | `real` | the board's real `es_systems.cfg` (94 systems) on `/media/fat/games` and `_Arcade`, read only |
  | `lib10` | nes, snes, megadrive, gb, gbc, gba, mastersystem, pcengine, atari2600, n64: 1,260 games each (12,600), no gamelist |
  | `lib10g` | `lib10` with a gamelist per system (name, desc of 30-60 words, image path to a missing file, rating, date, developer, publisher, genre, players: 7.2 MB in all) |
  | `lib10go` | `lib10g` with `ParseGamelistOnly` |
  | `lib1` | one system (snes), 12,600 games in one folder, as Degauss's 12,605-game folder |
  | `lib1g` | `lib1` with its gamelist (7.2 MB) |

* **Runs**, under the board lock, per library and theme: one cold run
  (`sync; echo 3 > /proc/sys/vm/drop_caches` just before the launcher),
  then two warm runs. Each run: launcher started (`t0`), the ready flag
  `/tmp/emulationstation.ready` (Batocera's, written just before the
  main loop) and its `mtime`, wait for an idle process, `/proc/PID`
  status, io and `smaps_rollup`, then Return (the first system's list),
  idle again, status again, stop.
  * *main*: the frame log's `start_us` (`perf_stats::init`, first thing
    in `main`);
  * *first frame*: the frame log's first presented frame (the loading
    screen);
  * *ready*: the ready flag's `mtime`;
  * *usable*: the first presented frame after the ready flag (the
    system view, the main loop polling input from then on);
  * *list first*: from the key press (the key tool's mark minus its
    100 ms hold) to the first presented frame; *list settled*: to the
    last frame of that burst (the transition's end).
* **System calls**: a static armv7 `strace` 7.2 built with zig for the
  measurement (the board has none) on warm runs: `-f -c` (counts),
  `-f -tt -T` (timeline), `-f -e trace=%file,getdents64,read,close`
  (files). Traced runs are about 20 % slower and are used only for
  counts and order.
* **A game**: the shipped build, a copy of the board's
  `games/Altair8800/serialporttest.rom` (21 bytes) in the scratch home,
  the Altair 8800 core (no sound), launched from the list; snapshots 8 s
  and 18 s into the game; the menu core loaded back with `load_core`,
  MiSTerStation stopped. Once with only that system, once with it in
  front of `lib10g`'s ten systems.
* **ES's `stat` cost** on exFAT: a Python loop on the board listing the
  synthetic folders and `stat`ing every name (cold after a cache drop,
  then warm), its own per-call overhead (12,600 `stat`s of one cached
  path: 584 ms) subtracted.

## Results

### Start-up (seconds from the launcher)

Ranges are the two warm runs.

| run | main | first frame | ready | usable | list first | list settled | RSS / HWM (MB) | after the list (MB) | read from the card (MB) |
|---|---|---|---|---|---|---|---|---|---|
| altair carbon cold | 0.20 | 1.65 | 2.07 | 2.23 | - | - | 33.4 / 41.0 | - | 13.7 |
| altair carbon warm | 0.05 | 0.95-1.04 | 1.25-1.33 | 1.39-1.47 | - | - | 34.0 / 41.5-41.7 | - | - |
| real carbon cold | 0.22 | 1.56 | 4.04 | 4.22 | 0.26 | 0.89 | 44.7 / 52.4 | 46.0 / 53.3 | 24.4 |
| real carbon warm | 0.05 | 1.00-1.05 | 2.41-2.49 | 2.60-2.68 | 0.23-0.41 | 0.92-0.94 | 45.4 / 53.0 | 46.6 / 53.1-53.9 | - |
| lib10 carbon cold | 0.17 | 1.53 | 3.03 | 3.21 | 0.25 | 0.85 | 43.9 / 51.6 | 47.4 / 53.0 | 15.7 |
| lib10 carbon warm | 0.05 | 0.96-1.08 | 1.89-2.10 | 2.06-2.32 | 0.21-0.23 | 0.86-0.91 | 44.6 / 52.1-52.2 | 48.1 / 53.2-53.5 | - |
| lib10g carbon cold | 0.19 | 1.54 | 3.99 | 4.17 | 0.45 | 0.91 | 49.2 / 56.8 | 53.4 / 56.8 | 22.6 |
| lib10g carbon warm | 0.05 | 0.94-1.01 | 2.62-2.65 | 2.80-2.81 | 0.26-0.27 | 0.75-0.84 | 49.9 / 57.5 | 54.0-54.2 / 57.5 | - |
| lib10go carbon cold | 0.23 | 1.69 | 3.93 | 4.10 | 0.32 | 0.92 | 49.2 / 56.9 | 53.5 / 56.9 | 22.6 |
| lib10go carbon warm | 0.05 | 0.94-1.00 | 2.38-2.40 | 2.56-2.58 | 0.23-0.27 | 0.89-1.16 | 49.8-49.9 / 57.4-57.5 | 54.1-54.2 / 57.4-59.5 | - |
| lib1 carbon cold | 0.19 | 1.57 | 2.84 | 3.05 | 0.31 | 0.89 | 39.6 / 47.1 | 43.8 / 47.1 | 15.4 |
| lib1 carbon warm | 0.05 | 0.96-1.09 | 1.68-1.85 | 1.81-2.01 | 0.24-0.53 | 0.94-0.96 | 40.3 / 47.8-48.0 | 44.4 / 48.0-49.8 | - |
| lib1g carbon cold | 0.19 | 1.55 | 3.79 | 3.95 | 0.53 | 0.80 | 45.4 / 57.4 | 48.5 / 57.4 | 22.3 |
| lib1g carbon warm | 0.05 | 0.99-1.00 | 2.28-2.30 | 2.44 | 0.31-0.50 | 0.78-0.98 | 46.2 / 58.5-58.6 | 51.2 / 58.5-58.6 | - |
| altair art-book-next cold | 0.19 | 1.90 | 2.61 | 2.86 | - | - | 36.9 / 45.5 | - | 15.2 |
| altair art-book-next warm | 0.05 | 1.16-1.20 | 1.67-1.71 | 1.88-1.90 | - | - | 37.5-43.5 / 46.2-46.3 | - | - |
| real art-book-next cold | 0.19 | 1.77 | 4.41 | 4.62 | 0.11 | 0.49 | 51.4 / 56.7 | 52.7 / 56.7 | 25.3 |
| real art-book-next warm | 0.05 | 1.17-1.18 | 2.79-2.83 | 2.97-3.00 | 0.09-0.12 | 0.55-0.88 | 52.1 / 57.5-57.6 | 53.4 / 57.6-58.9 | - |
| lib10 art-book-next cold | 0.18 | 1.78 | 3.57 | 3.82 | 0.21 | 0.59 | 54.2 / 59.2 | 55.6 / 59.2 | 17.1 |
| lib10 art-book-next warm | 0.05 | 1.15-1.25 | 2.45-2.60 | 2.64-2.83 | 0.31-0.34 | 0.77-0.81 | 54.8 / 59.8 | 56.2 / 59.8 | - |
| lib10g art-book-next cold | 0.19 | 1.79 | 4.51 | 4.74 | 0.42 | 0.80 | 59.3 / 64.4 | 61.5 / 64.4 | 24.1 |
| lib10g art-book-next warm | 0.05 | 1.17-1.28 | 3.10-3.17 | 3.32-3.46 | 0.21-0.44 | 0.77-1.10 | 60.0 / 65.0 | 62.1-62.2 / 65.0-68.6 | - |
| lib10go art-book-next cold | 0.19 | 1.92 | 4.52 | 4.75 | 0.45 | 0.81 | 57.0 / 64.5 | 59.1 / 64.5 | 24.1 |
| lib10go art-book-next warm | 0.05 | 1.15-1.28 | 3.05-3.14 | 3.29-3.37 | 0.28-0.46 | 0.83-1.16 | 57.5-60.1 / 65.0-65.1 | 60.1-62.1 / 65.0-67.4 | - |
| lib1 art-book-next cold | 0.19 | 1.79 | 3.38 | 3.69 | 0.46 | 0.91 | 47.5 / 52.8 | 49.8 / 52.8 | 17.0 |
| lib1 art-book-next warm | 0.05 | 1.17-1.27 | 2.19-2.61 | 2.38-2.98 | 0.46-0.57 | 0.90-0.97 | 48.1-48.2 / 53.4-53.6 | 50.3-50.5 / 53.4-53.6 | - |
| lib1g art-book-next cold | 0.20 | 1.92 | 4.35 | 4.67 | 0.74 | 1.51 | 50.9 / 63.2 | 54.3 / 63.2 | 24.0 |
| lib1g art-book-next warm | 0.05 | 1.16-1.23 | 2.90-2.95 | 3.08-3.12 | 0.43-0.65 | 0.89-1.32 | 54.0 / 64.2-64.4 | 56.8 / 64.2-64.4 | - |
| shipped build, lib10g carbon cold | - | - | 3.82 | - | - | - | 47.8 / 55.4 | 51.8 / 55.4 | 20.8 |
| shipped build, lib10g carbon warm | - | - | 2.40-2.51 | - | - | - | 48.4-48.5 / 56.1-56.2 | 52.5 / 56.2-58.0 | - |
| shipped build, lib1 carbon cold | - | - | 2.80 | - | - | - | 38.3 / 46.0 | 42.4 / 46.0 | 13.6 |
| shipped build, lib1 carbon warm | - | - | 1.66 | - | - | - | 38.8-38.9 / 46.4-46.5 | 42.9 / 46.4-46.5 | - |

"list first" in `real` opens nes (264 files), in `lib10*` nes (1,260),
in `lib1*` the 12,600-game folder. The cold runs read 14-25 MB from the
card: the binary (24 MB, 20 MB shipped, paged in as used), the
resources, the theme, the gamelists.

### Opening the 12,600-game list

The first frame after the key builds the list view (lazily: Batocera's
`PreloadUI` is off) and draws it:

| run | key to the list drawn | main thread CPU in that frame | allocations |
|---|---|---|---|
| lib10 carbon (1,260 games) | 214-227 ms | 144-159 ms | 4,100-4,200 |
| lib10g carbon (1,260, gamelist) | 256-272 ms | 139-200 ms | 5,400-5,500 |
| lib1 carbon (12,600) | 241-527 ms | 163-352 ms | 26,700 |
| lib1g carbon (12,600, gamelist) | 310-500 ms | 189-394 ms | 28,100 |
| lib1 art-book-next (12,600) | 459-572 ms | 355-506 ms | 93,800 |

The view transition (`auto`) then runs to 0.8-1.0 s after the key at
the frame rate of the half-size motion frames; with the transition set
to instant, the list is final at "list drawn".

### Memory while a core runs

The shipped build, carbon, the Altair 8800 core running the test
program (MiSTerStation in the background, waiting on `/tmp/CORENAME`):

| state | one game: VmRSS / anonymous | 12,600 scraped games + the test game: VmRSS / anonymous | threads |
|---|---|---|---|
| system view, idle | 33.4 / 23.8 MB | 51.0 / 41.1 MB | 5 |
| list open | 35.0 / 25.2 MB | 52.6 / 42.4 MB | 5 |
| core running (8 s and 18 s in) | **11.8 / 1.8 MB** | **25.0 / 14.8 MB** | 3 |
| menu core back, idle | 33.1 / 22.9 MB | 49.2 / 38.7 MB | 5 |

`VmHWM` stays at the start's peak (41-59 MB). During the game the
system had 402-445 MB available of 489 MB. MiSTerStation does free its
caches at launch (ES's `window->deinit()`: textures, fonts, the
renderer's pages and the compositor released); what stays is the data
model (about 13 MB for 12,600 scraped games) and the 10 MB of the
binary's resident pages. The Sinden driver's child process (two guns
plugged) stays too and is not counted here.

### Files and system calls

Warm runs under `strace -f`, from the start to the ready flag (the
Sinden driver's child included):

| library | `open` | `statx` | `getdents64` (ROM folders) | `read` | gamelists read | per-game `open`/`stat` |
|---|---|---|---|---|---|---|
| lib10 | 430 | 709 | 419 (368, 711 KB) | 697 | - | 0 |
| lib10g | 442 | 709 | 419 (368, 711 KB) | 719 | 10 files, 7.2 MB in 20 reads | 0 |
| lib1 | 386 | 545 | 407 (356, 717 KB) | 625 | - | 0 |
| lib1g | 385 | 543 | 407 (356, 717 KB) | 625 | 1 file, 7.2 MB in 2 reads | 0 |
| real | 1,024 | 1,158 | 1,281 (1,230, 247 KB) | 722 | 91 `stat`ed | 0 |

Per system: the folder `stat`ed twice, `<path>/gamelist.xml` and
`<path>/theme.xml` (ES's own lookups), the MiSTer storages of the
system's `folder` (`/media/usbN`, `/media/network`, `/media/fat/cifs`).
The rest of the `open`s are not about the library: 210 `/proc/N/comm`
(two scans of the process table for Main's pid), sysfs and udev for
the input devices, `/media/fat/config/device.bin` (7 opens, Main's
mappings), the theme (55 files, 0.7 MB for carbon's ten systems) and
the resources. With an arcade system (the `real` library), the arcade
databases are read at start: `mamenames.xml`, `mamebioses.xml`,
`mamedevices.xml` and `arcaderoms.xml` (twice, see the levers), 11.8 MB
in all.

The whole run's counts (`strace -f -c`, `lib10g`, until stopped, list
not opened): 5,765 `clock_gettime64`, 1,491 `ioctl`, 1,119 `statx`,
1,083 `readlink` (973 failing: the canonical path lookups), 1,067
`read`, 621 `poll`, 612 `open`, 437 `getdents64`, 409 `ppoll`, 375
`futex`.

## Where the time goes

`lib10g`, carbon, warm (frame log; the order and the hand-over's detail
from the `strace -tt -T` timeline, about 20 % slower):

| from | to | what | time |
|---|---|---|---|
| launcher | `main` | bash, `setsid`, the static binary's first pages | 0.05 s (0.2 s cold) |
| `main` | first frame | settings, log, `collections` folder; the virtual keyboard (uinput, its event node); **the screen hand-over**: the process table scanned twice for Main's pid and Main's open devices read, F9 held 150 ms, Main's grab and mode waited for, the menu core probed (20 ms), `fb_cmd1` and a 100 ms settle; the console in graphics mode; the two UI pages and the rasterizer's write-combined window; the fonts; the 1080p loading screen | 0.9-1.0 s, of which about 0.4 s of the main thread's CPU and about 0.3 s of fixed sleeps |
| first frame | last system loaded | the threaded loader: per 1,260-game system about 95 ms with its gamelist, 35 ms without (folder listing, gamelist parse, the system's theme) | 1.2 s (0.4 s without gamelists) |
| last system | ready flag | the collections step (156 ms of main thread CPU for 12,600 games), the grouped systems, the view controller, the system view | 0.4 s |
| ready flag | system view on screen | the system view's first frame: 12 carousel entries' logos and the 1080p frame (500 ms of main thread CPU since the collections step) | 0.2 s |

The fixed part, from the one-game library: first frame 0.95-1.04 s,
usable 1.4-1.5 s (carbon). The library adds 0.6-0.9 s warm without
gamelists and 1.4 s with them for 12,600 games; ten systems cost about
0.2-0.4 s more than one with the same games (themes, logos, the
carousel). `ParseGamelistOnly` saves the folder scans: 0.24 s warm,
nothing measurable cold. Cold, the card adds 0.5-0.6 s before the first
frame (the binary) and 0.5-0.9 s after it.

## Against ES's behaviour

What ES does on the same library (by its code), and what MiSTerStation
does:

| step | ES (RetroPie, `d9efd746`) | MiSTerStation |
|---|---|---|
| systems loaded | in sequence on the DE10-Nano: ES threads only above two cores and with `ThreadedLoading` (off by default)[^es-system][^es-settings] | on a loader thread (Batocera's default and its two-core rule) |
| folder scan | `getDirContent`, then `isDirectory` (`stat`) for every entry not matching an extension[^es-system][^es-fs] | the same listing; the entry type from `getdents64` (`d_type`), no `stat` |
| gamelist | each entry `stat`ed (`exists`, unless `ParseGamelistOnly`)[^es-gamelist]: 12,600 `stat`s here | no `stat` for an entry the scan listed (a documented deviation, see the gamelist notes) |
| arcade names | `MameNames::init` reads `mamenames.xml`, `mamebioses.xml`, `mamedevices.xml` at every start | read on the first arcade or Neo Geo lookup only |
| game list views | every system's built at start (`ViewController::preload`)[^es-vc] | built on first open (Batocera's `PreloadUI` off) |

So MiSTerStation reads the files ES reads (es_systems.cfg, the folders,
the gamelists, the theme files) and fewer `stat`s. What ES's per-entry
`stat`s would cost here, measured on the board: about 17 µs a `stat`
with the directory entries cached (0.2 s for 12,600) and about 63 µs
after a cache drop (0.8 s), the same in 1,260-entry and 12,600-entry
folders (no quadratic lookup in the exFAT driver for names the listing
already read). What MiSTerStation does on top of ES at start is the
MiSTer platform's (screen hand-over, the menu core, input sysfs,
Main's mappings, the Sinden driver) and Batocera's (arcade databases
for arcade systems, the ready flag).

## Against Degauss

| | Degauss[^degauss] | MiSTerStation (this study) |
|---|---|---|
| launch to first frame | 0.47 s | 0.95-1.1 s warm, 1.5-1.9 s cold (the loading screen at 1080p) |
| launch to a usable menu | not given (0.47 s if its first frame is the menu) | 1.4 s (1 game) to 2.8 s (12,600 scraped games) warm; 2.2-4.2 s cold |
| open a 12,605 / 12,600-game folder | 0.57 s | list drawn after 0.24-0.53 s, transition over after 0.8-1.0 s (carbon) |
| library in memory | an index of about 300 bytes a game, on the card | about 0.5 KB a game (1 KB with scraped metadata) in RAM, rebuilt from the card at each start |
| while a game runs | exited | 11.8-25 MB RSS (1.8-14.8 MB anonymous) |
| screen | 352x240 for a 15 kHz CRT by default; larger framebuffers laid out from their size | 1920x1080 here |

Degauss's figures are its own, on a library and a screen it does not
describe in full; ours are 1080p with a theme. The largest differences
are not in the library's handling: a menu drawn at 352x240 without a
theme, started without a loading screen, and an index read instead of
folders and gamelists.

## Levers

Ranked by gain for a 12,600-game library, as estimated before any was
tried (see "Levers applied" for what was done and measured).

| # | lever | gain (estimated) | cost | rules |
|---|---|---|---|---|
| 1 | The screen hand-over's fixed waits: the 150 ms F9 hold, the 100 ms settle after `fb_cmd1`, the two process-table scans (one would do, or Main's pid kept) | 0.1-0.3 s on every start and every return from a core | small code, careful board tests (the waits guard against Main's late console-mode writes) | MiSTer platform: no ES behaviour involved |
| 2 | Gamelist parsing (75 µs a game with metadata against 30 without, on the loader thread): a faster parse of the metadata (kept as text until read, fewer allocations) | 0.3-0.5 s warm on 12,600 scraped games | medium | same files and values: free under "structure free" |
| 3 | The system view's first frame and the collections step (0.6 s of main thread CPU with 12 systems, 0.25 s with one): profile the logos' rasterization and the collections over 12,600 games, rasterize only what the first frame shows | 0.1-0.3 s | medium; needs a profile first | pixels identical; lazy loading allowed |
| 4 | Cold start: the 20 MB shipped binary and the resources paged in from the card (0.5-0.6 s before the first frame) | 0.1-0.3 s cold | build options (size-optimised profile for cold code, features), measured on the board | none |
| 5 | `arcaderoms.xml` (3.6 MB) read and parsed twice when an arcade system is present (the arcade asset filter and Batocera's arcade sets each load it) | 0.05-0.15 s with an arcade system | small: share one parse | same file |
| 6 | The loading screen itself (fonts and the 1080p logo before the first frame) | 0.1-0.2 s to the first frame, nothing to usable | small | ES shows it at the same point; the pixels must stay |
| 7 | `ParseGamelistOnly` (ES's option, users' choice) | 0.24 s warm | none | ES behaviour; already there |
| 8 | A persistent index of the library (Degauss's way) instead of the folder scans and gamelist parsing | 0.4-1.2 s warm, 1-2 s cold, for 12,600 scraped games; nothing on the fixed 1.4 s | large; invalidation when the card changes | **conflicts with "files read identical to ES"**: owner's decision |
| 9 | Exiting while a core runs (Degauss's way) | 11.8-25 MB back during play | a full start (1.4-2.8 s) at every return | conflicts with ES's behaviour (ES stays alive during a game); not recommended |

**The owner's decision on lever 8** (2026-12-14): a persistent index is
wanted as a cache only. MiSTerStation always works without it (the
folder scans and gamelist parsing as today stay the reference); when it
is missing or stale it is rebuilt automatically in the background, with
no visible effect on the UI while it is built (low CPU and I/O
priority, no stutter). Levers 1 to 5 are taken first. Implemented and
measured afterwards: "The library index (lever 8)" below.

## Levers applied

Owner's request of 2026-12-14: levers 1 to 5 first, each measured on the
board. Same board, menu core, theme (carbon), output and launcher as
above; a scratch home on the SD card's exFAT with the board's
`es_input.cfg` copied in (for the keys), its own `lib10g` (ten systems
of 1,260 games and their scraped gamelists, 7.4 MB of XML, made as
above) and one-game library. Builds: main at `85ffe322` (*before*) and
the levers (*after*), DE10-Nano release builds with `perf-stats`.
Interleaved rounds: in each, every case cold after a cache drop, then an
unmeasured warm start, then a measured warm start. Medians, the range in
parentheses, seconds from the launcher.

### Lever 1: the screen hand-over

What changed (`mister::framebuffer`, `mister::compositor`; the
[MiSTer porting notes](../porting/mister.md), "Deliberate choices"):

* F9 is released as soon as Main acted on it (the grab probe, polled
  every 5 ms while the key is down, sees the devices ungrabbed), at the
  latest after the 150 ms hold as before. Main acts on the press, after
  `menu_key_get`'s 20 ms debounce, and F9 has no key repeat[^main-menu]. A key Main
  does not act on at once (the OSD woken, a Scripts session that ends on
  the release) is held the whole 150 ms, as before.
* The 100 ms settle after the mode reads ours is skipped when no
  `fb_cmd1` was needed (the console mode Main set on F9 already is the
  size wanted: the menu core at its output size, the usual case) and the
  console-mode write was seen landing (`res_count` moved after our F9).
  Main's F9 queues one console-mode write and writes `fb_cmd1`
  synchronously (`video_cmd`)[^main-video], so a late write could only be that same
  mode, which the settle's check could not tell from ours; the poll's
  `fb_pages::mode_rewritten` takes the screen again if one comes.
* The hand-over's waits (the grab, `res_count`, the mode) poll every 5 ms
  instead of 25 ms; the menu core's detection reads its frame counter
  every 2 ms (100 ms at most, as before) instead of in 20 ms steps.
* The second scan of the process table (the check of Main's fds right
  after our F9) looks at the remembered Main first: one fd listing
  instead of every process's `comm`. A scan reads each `comm` with three
  system calls instead of six.
* Not done: the 100 ms steps while Main restarts after a core (Main has
  not opened our keyboard yet). An inotify `IN_OPEN` on our event node
  would wake at Main's `open`, but Main grabs the device just after
  opening it, so the grab probe could see the framebuffer shown for a
  moment: a settle would be needed, which gives back most of the 50 ms
  the average wait would save.

| case | before | after |
|---|---|---|
| one game, warm: first frame | 0.95 (0.91-1.07) | 0.86 (0.75-1.02) |
| one game, warm: system view usable | 1.30 (1.26-1.43) | 1.21 (1.12-1.43) |
| one game, cold: first frame | 1.63 (1.53-1.65) | 1.43 (1.38-1.61) |
| one game, cold: usable | 2.17 (2.06-2.18) | 1.96 (1.94-2.18) |
| `lib10g`, warm: first frame | 0.98 (0.93-0.98) | 0.90 (0.82-0.95) |
| `lib10g`, warm: usable | 2.71 (2.70-2.74) | 2.54 (2.51-2.75) |
| `lib10g`, cold: first frame | 1.63 (1.62-1.63) | 1.37 (1.34-1.45) |
| `lib10g`, cold: usable | 4.21 (4.18-4.23) | 3.93 (3.87-4.01) |
| return from a core | 1.65 (1.58-1.73) | 1.42 (1.32-1.53) |

Six rounds for the one-game library, three for the others. The first
round of the one-game library showed no gain (1.02 against 1.07 warm,
1.61 against 1.61 cold), every other round 0.05-0.2 s warm and 0.2 s
cold: Main's reaction to F9 varies with what its loop is doing. The
return from a core: the one-game library, the Altair 8800 test program
launched from the list (the Return key twice), the menu core loaded back
through `/dev/MiSTer_cmd` 6 s into the game, the time from that command
to MiSTerStation's first frame (Main's restart and the menu core's load
included, the same for both builds). The temporary marks of an
instrumented build put the hand-over (from the platform's creation to
the screen acquired) at 0.40-0.45 s with the lever, about 50 ms of it
the main thread's CPU.

### Lever 2: the gamelists (measured; the large gain is the owner's decision)

Where the loader's time goes (`lib10g`, warm, the temporary marks of an
instrumented build): each 1,260-game system takes 95-125 ms on the loader
thread, nearly all of it CPU (folder listing, gamelist, the system's
theme); the main thread meanwhile loads the collection systems (25-33 ms)
and then waits, drawing the loading screen when the system name changes.
On the DE10-Nano's two cores, ES's pool size (one worker per core but
one) gives one worker: the second core is idle for about 1.1 s.

The gamelist part, profiled on a PC (`examples/probe_gamelist_load`, one
system of 1,260 scraped games, `perf`): no single hot spot. The in-place
XML parse (`parse_tree`, `scan_until`, `load_buffer_impl`, `c_strlen`,
`push_node`) is about a fifth, the path helpers (`generic_path`, 7 %,
called several times an entry: the path and the image resolved, the tree
lookup, the hidden-file test) and `memchr` next, the metadata's
one-allocation store and `malloc` a few percent each. Shaving the path
helpers would save a few percent of the 60 ms a system's gamelist costs
on the board: not done.

The large gain is the second core. Batocera loads the systems on
`ThreadPool("loadConfig")`, whose default is two workers per core
(`threadByCore = 2`[^bato-pool]: four on the DE10-Nano). Measured with
the pool size set by an environment variable of a `perf-stats` build
(about 30 lines: `ThreadPool::with_threads_by_core` used by the system
loader; the 2-worker runs also had lever 4's read-ahead, which changed
nothing measurable):

| `lib10g` | 1 worker (today) | 2 workers | 4 workers (Batocera's) |
|---|---|---|---|
| warm: ready | 2.44 (2.37-2.65) | 2.04 (1.98-2.32) | 2.16 (2.06-2.23) |
| warm: usable | 2.54 (2.51-2.75) | 2.13 (2.08-2.46) | 2.30 (2.16-2.33) |
| cold: ready | 3.77 (3.73-3.86) | 3.41 (3.36-3.43) | 3.28 (3.19-3.35) |
| cold: usable | 3.93 (3.87-4.01) | 3.56 (3.52-3.58) | 3.44 (3.37-3.50) |
| `VmHWM` (MB, warm) | 58.4 (58.4-58.5) | 58.6 (58.5-58.6) | 58.7 (58.6-58.7) |

Not applied: the [app data notes](../porting/app-data.md) ("Threaded
loading") record the owner's decision of 2026-11-29 against a second
loader on the DE10-Nano (it raises the heap peak when two large
gamelists are parsed at once). With ten 0.75 MB gamelists the peak moved
by 0.3 MB; two 10 MB gamelists parsed at once would add about the
document of one. A new decision is the owner's: Batocera's pool size, or
two workers with the parse of a large gamelist kept to one worker at a
time.

### Lever 3: the system view and the collections (profiled, not changed)

The main thread after the last system loaded (`lib10g`, warm, the
temporary marks):

| step | wall | main thread CPU |
|---|---|---|
| `update_systems_list` (the automatic collections over 12,600 games) | 130 ms | 129 ms |
| `go_to_start` (the system view built: twelve carousel entries) | 317-387 ms | 312-385 ms |
| of which the twelve logos (each SVG rasterized when its image is set) | 265 ms | 10-27 ms a system logo, 81 ms carbon's favorites logo |
| of which the twelve entries' extras | 50 ms | 3-5 ms each |
| the first main-loop frame after the ready flag | 90-140 ms | |

With one system, `go_to_start` takes 147 ms (129 ms of CPU). ES builds
every logo when the system view is populated too (`ImageComponent(window,
false, false)`, not dynamic: loaded at once). Rasterizing only the logos
the first frame shows (carbon shows the selected one and its neighbours:
the favorites logo, last in the carousel, is one of them) would save
about 150 ms here, but the others must then be loaded when the carousel
first brings them in (a frame of 10-27 ms each in the scroll's first
steps, which ES never has) or on an idle frame after the first one: a
change of the carousel's loading left to its own study. Not changed.

### Lever 4: the cold start

The release profile already has `opt-level = 3`, fat LTO, one codegen
unit, `panic = "abort"` and `strip = true`. Cold, a start takes 181-188
major page faults and reads 14 MB (one game) to 23.5 MB (`lib10g`) from
the card, the binary's pages among them.

Tried: a `posix_fadvise(WILLNEED)` of the whole program file from a
short-lived thread at the start of `main`, so that the binary's pages
come in one sequential stream while the main thread waits on Main
(`lib10g`, cold, interleaved, four workers): usable 3.42 (3.41-3.50)
with it, 3.44 (3.37-3.50) without, the first frame 1.46 against 1.40:
no gain (the card read about as much either way, 23.8 against 23.5 MB).
Dropped. Not tried: a link order that groups the start-up's functions (a
symbol ordering file for lld), a size-optimised profile for cold code.

### Lever 5: the arcade databases

What the board's real library does (its `es_systems.cfg`, 94 systems,
the instrumented build's marks and an inotify count of the databases'
opens): the `arcade` system (744 `.mra` files in `_Arcade` and its
`_alternatives` folder) costs 0.6-0.7 s of the loader thread's CPU, warm,
nearly all of it the arcade databases. The `.mra` files ask whether they
are BIOS or device sets: some stems have an id's shape (`ASO`,
`megaforcu`), so the candidates' three files are read (3.7 MB). Then
what its gamelist leaves unnamed goes through MAME names: the folders
(`_alternatives`, `cores`, the 360 folders in `_alternatives`: `_APB`,
`_720_Degrees`...), listed in no database, and a few files some database
does list (`megaforcu` in `mamenames.xml`, `Batman` among
`gamesdb.xml`'s arcade games). So `mamenames.xml`, `arcaderoms.xml` (a
second time), `gamesdb.xml` are read and parsed. The planned "read
`arcaderoms.xml` once" alone would save one 3.6 MB read from the page
cache (about 10-15 ms): the parse is not shared, the candidates only scan
for `bios` and `device`.

What changed (`mame_names::known_ids`; the
[Batocera data notes](../porting/batocera-data.md), "Known ids"): two
Bloom filters made at build time from the bundled databases, the names
any lookup can find and the BIOS and device sets, checked first when the
files are the bundled copies. A name they rule out answers at once, as
the files answer for it: the folders no longer read anything, and the
`.mra` files no longer read the candidates. A name a database does list
still reads it, as before (`Batman` is named by `gamesdb.xml`).
`arcaderoms.xml` is now read once on this library (the candidates are
not read). On a library whose unnamed names are all unlisted (the
gamelist names the games, only folders left), no database is read.

The board's real library (both builds with lever 1 and one loader worker,
the instrumented marks; three interleaved rounds):

| real library | before | after |
|---|---|---|
| databases opened (inotify) | `arcaderoms.xml`, `mamebioses.xml`, `mamedevices.xml` twice; `mamenames.xml`, `gamesdb.xml` once | each once |
| bytes read by the process (`rchar`, warm) | 12.9 MB | 9.3 MB |
| the `arcade` system's load, warm (loader thread CPU) | 706 ms (705-708) | 576 ms (503-583) |
| the `arcade` system's load, cold (wall / CPU) | 1.39 s / 871 ms | 1.28 s / 761 ms |
| warm: ready | 2.27 (2.27-2.40) | 2.13 (2.03-2.24) |
| warm: usable | 2.41 (2.36-2.54) | 2.23 (2.13-2.38) |
| cold: usable | 4.03 (3.98-4.10) | 3.99 (3.98-4.00) |

A first filter of 24 bits a name gave about one false "maybe" in 100,000
names, and one of the board's 744 stems (`Arkanoid (W)`) was one: it read
the candidates again. Hence 32 and 48 bits a name (262 KB in the binary,
none of a million made-up names taken for listed on a PC).

### What the levers gave

| lever | state | gain measured on the board |
|---|---|---|
| 1, the screen hand-over | applied | first frame about 0.1 s sooner warm, 0.2 s cold; the return from a core 0.23 s sooner |
| 2, the gamelists | Batocera's pool size applied (owner's decision of 2026-12-14, see below); the parse itself has no single hot spot | 0.25-0.5 s with 12,600 scraped games (two or four workers) |
| 3, the system view and the collections | the logos and extras loaded visible first (owner's decision of 2026-12-14, see below); the collections not changed | with the pool: usable 0.6 s sooner warm, 0.9 s cold (12,600 scraped games) |
| 4, the cold start | read-ahead tried, no gain, dropped | none |
| 5, the arcade databases | applied (known-ids filters) | each database read once: 0.13 s of the loader's CPU, 3.6 MB of reads, ready 0.14 s sooner warm on the board's library |

## Owner's decisions of 2026-12-14

After the levers above, the owner decided:

1. the systems load on Batocera's pool (two workers per core), which
   replaces the decision of 2026-11-29 against a second loader;
2. the theme assets of the views load visible first: "load the visible
   asset(s) first (not only the logos) and load the others in the
   background, so that when the carousel moves the others are already
   loaded; if the user moves the carousel quickly and not everything is
   loaded yet, first load the assets needed for the view where the user
   is".

### Batocera's pool

Batocera's `ThreadPool(poolName, threadByCore = 2)` starts
`hardware_concurrency() * threadByCore` workers (`-threadByCore` when
negative); `loadConfig` creates `ThreadPool("loadConfig")` with the
default, one item per system plus `loadCollectionSystems`[^bato-pool].
Its view controller's theme reload uses the same default. Here:
`ThreadPool::with_threads_by_core(2)` for the system loader, four workers
on the DE10-Nano (the collection systems stay on the main thread: they
are `Rc`-based). See the [app data notes](../porting/app-data.md),
"Threaded loading".

The result does not depend on the number of workers: the systems keep
their file order, each is built from its own files, and the log is
written as if they were loaded one after the other (each worker holds
back its system's lines, written in file order as soon as the systems
before are done; a database read once for every system, the arcade
names or `es_features.cfg`, logs its reading at the first request in
that order). A test loads one library (twelve systems with gamelists, a
broken gamelist, an empty system, two arcade systems) with one, four
and eight workers and compares the systems, every game's metadata and the
log.

### The system view's assets

Where the cost is, from the profile above: building the system view
takes 317-387 ms with twelve carousel entries, the logos 265 ms of it
(each SVG parsed twice and rasterized: 10-27 ms, carbon's favorites
logo 81 ms), the entries' extras 50 ms (an SVG each, parsed). The
game list views are built when first opened (Batocera's `PreloadUI` is
off) and the fonts are shared: neither is in the start-up. Batocera's own
system view does this asynchronously: `SystemView::populate` pauses
`TextureLoader`, makes every logo an asynchronous dynamic texture and
queues it (`ensureTexture`), and `preloadExtraNeighbours` queues the
logos and extras of the two systems on each side of the cursor: its
first frame shows logos as they arrive.

What is done here (the [views notes](../porting/app-views.md), "Assets
loaded visible first", and the [resources notes](../porting/core-resources.md),
"Deferred images"):

* the logos and (in ES's view) the image extras are built with their
  files unread (`ImageComponent::set_deferred`);
* the first frame loads what it draws before drawing it, as ES loads it
  (the logos that can show inside the carousel, the extras ES draws): it
  is ES's first frame, pixel for pixel;
* after the first frame, the others go to ES's `TextureLoader` thread,
  nearest first; each update lays out what the loader read and queues
  the raster; the loading ends with the last asset (nothing runs after
  it, the loader thread waits as before);
* a cursor move puts the target's assets at the front of the queue;
  while the carousel moves, an asset not loaded yet is not drawn (it
  shows once loaded); at rest it is loaded before it is drawn.

Not changed: the game list views (built on first open), the fonts, the
sounds.

### Measured

Same board, menu core `misterstation-menu-ng-fix1.rbf`, carbon, 1920x1080
and launcher as above; a scratch home with the board's `es_input.cfg`.
Builds: main at `c35cd2b8` (*before*) and the two decisions (*after*),
DE10-Nano release builds with `perf-stats`. Five interleaved rounds (the
board's real library: three), in each, per case, cold after a cache drop,
an unmeasured warm start, then a warm start; medians, the range in
parentheses, seconds from the launcher. In each measured start, 0.3 s
after the ready flag, Right is held for 1 s (the carousel scrolls), then
tapped four times 0.25 s apart: "hold" and "taps" are the intervals
between presented frames from the later of the key and the first frame
of the system view, to 0.6 s after the key.

| case | before | after |
|---|---|---|
| `lib10g` warm: first frame | 0.81 (0.76-1.01) | 0.84 (0.82-0.99) |
| `lib10g` warm: ready | 2.47 (2.41-2.76) | 1.79 (1.73-1.90) |
| `lib10g` warm: usable | 2.62 (2.55-2.88) | 2.02 (1.92-2.18) |
| `lib10g` cold: first frame | 1.42 (1.41-1.47) | 1.36 (1.31-1.40) |
| `lib10g` cold: ready | 3.89 (3.87-3.91) | 2.93 (2.86-2.96) |
| `lib10g` cold: usable | 4.07 (4.05-4.09) | 3.18 (3.10-3.24) |
| one game, warm: usable | 1.21 (1.17-1.26) | 1.21 (1.19-1.35) |
| one game, cold: usable | 2.06 (2.01-2.10) | 2.04 (2.00-2.07) |
| board's real library, warm: ready | 1.67 (1.64-1.68) | 1.26 (1.21-1.29) |
| board's real library, warm: usable | 1.83 (1.78-1.84) | 1.46 (1.45-1.54) |
| board's real library, cold: ready | 3.13 (3.12-3.13) | 2.57 (2.55-2.65) |
| board's real library, cold: usable | 3.29 (3.28-3.37) | 2.82 (2.78-2.96) |
| board's real library, warm / cold: hold, longest frame (ms) | 168 / 169 | 170 / 168 |
| board's real library, warm: hold, 95th percentile (ms) | 151 (138-167) | 168 (166-185) |
| `lib10g` warm: hold, longest frame (ms) | 169 (139-201) | 198 (171-219) |
| `lib10g` warm: hold, 95th percentile (ms) | 147 (137-150) | 174 (164-199) |
| `lib10g` cold: hold, longest frame (ms) | 176 (152-203) | 170 (167-188) |
| `lib10g` cold: hold, 95th percentile (ms) | 150 (135-166) | 165 (158-169) |
| `lib10g` warm: taps, longest frame (ms) | 166 (148-174) | 155 (150-173) |
| `lib10g` cold: taps, longest frame (ms) | 171 (158-182) | 158 (149-167) |
| one game, warm / cold: hold, longest frame (ms) | 140 / 139 | 133 / 131 |
| `lib10g` warm: VmRSS / VmHWM (MB, idle after the scrolls) | 52.3 / 52.8 | 53.1 / 53.6 |
| one game, warm: VmRSS / VmHWM (MB) | 30.3 / 30.6 | 30.7 / 30.8 |

* The ready flag moves by the loader's pool and the system view's
  build; the first frame of the system view takes longer (0.23-0.3 s
  after the flag instead of 0.15-0.2: the logos it shows are loaded in
  it), the view is usable 0.6 s sooner warm, 0.9 s cold. With one game
  (one system and the automatic collections) there is little to defer.
* The scrolls: frames at 1080p take 100-170 ms on the board before and
  after; while the background loads (the first second), frames are
  20-30 ms longer at the 95th percentile (the loader thread on the
  second core, which the rasterizer shares), the longest frames as
  before.
* A first version loaded a deferred asset in the frame that met it, also
  while the carousel moved: the first scroll then had frames of
  0.2-0.45 s (its longest frame 234 ms cold, 200 warm, against 188 and
  170; one 395 ms frame), hence the rule that a moving carousel does not
  wait for a file.
* Memory: 0.4-0.8 MB more RSS (the pool's workers, their allocator
  arenas); the textures are the same once loaded, bounded by `MaxVRAM`
  as before.

### What the owner may decide

* While the carousel moves during the first second after start, a logo
  or extra not loaded yet is not drawn and appears when the loader has
  it (as Batocera does for all logos); at rest the view is always ES's.
  The alternative, loading it in the frame (ES's pixels at every frame),
  made the frames of the first scroll up to 0.45 s.
* The game list views' assets (built when a list is first opened) and the
  return from a core (every logo reloaded at once, as ES does) are not
  deferred (done afterwards: "Owner's decision of 2026-12-15").

## Owner's decision of 2026-12-15

The owner asked for the same approach, with the same mechanism (no second
one, no new thread), in two more places: the game list views opened for
the first time, and the return from a core.

### Where a list opening's time goes

Measured first, before any change (main at `4bee92aa`, the temporary
marks of an instrumented build: wall clock and the main thread's CPU per
step), the 12,600-game folder with its gamelist (`lib1g`, carbon's
detailed view, 1920x1080, warm):

| step (`getGameListView`) | wall | main thread CPU |
|---|---|---|
| the view type (`automatic`: the games scanned for a video) | 32 ms | 30 ms |
| `ISimpleGameListView` and the text list made | 18 ms | 8 ms |
| `populateList` (12,600 rows) | 113 ms | 100 ms |
| the metadata panel made (`initMDLabels`, `initMDValues`) | 108 ms | 62 ms |
| the first `updateInfoPanel` (the description's text set and laid out) | 192 ms | 100 ms |
| `onThemeChanged`: background, logo, extras, text list | 36 ms | 32 ms |
| `onThemeChanged`: the metadata labels | 138 ms | 78 ms |
| `onThemeChanged`: the metadata values | 40 ms | 20 ms |
| `onThemeChanged`: the description (its font, laid out again) | 286 ms | 140 ms |
| **the view built** | **963 ms** | **575 ms** |
| its first frame (both screens of the slide, see below) | about 170 ms | |

The images the view reads on the main thread while it is built (every
`TextureData::load`, timed): twelve, **14 ms** in all (the logo and
`logo2` SVGs parsed, 4 and 6 ms; `top.png`, the rating's stars, the
missing game image); their rasters at the size laid out (69 and 14 ms)
are made on ES's texture loader thread already, as ES's dynamic textures
are. The rest is the metadata panel's text (0.76 s of the 0.96 s) and the
list's rows. The wall clock runs ahead of the CPU by about 40 % on every
step: the Sinden driver's child (two guns plugged) and the loader pool
share the second core. The list shows 1.15 s after the key here, against
0.31-0.50 s for `lib1g` in the first measurement of this study (made
with other synthetic gamelists, before the work since); either way the
text is the lever, not the images.

### The game lists' images

What is done (the [views notes](../porting/app-views.md), "Game list
images loaded visible first", and the
[resources notes](../porting/core-resources.md), "Deferred images"):
with a RetroPie theme, a game list view's images (the theme's background,
logo and image extras, the selected game's media, the grid's tiles) are
built with their files unread and keep deferring until their first draw.
A frame loads what it shows before drawing it (the first frame of the
list is ES's); an image off the screen, hidden, or met while a view
transition moves (after its first frame) is not drawn and loads on ES's
texture loader thread from the view's updates; a file set after the
first draw (a cursor move) is loaded at once, as ES's. Batocera themes
are unchanged (`AsyncImages` already loads their images when drawn).

With MiSTer's menu core, the first frame of the `slide` into the list
records the page of both screens (the system view and the list), so the
whole list shows in it: its images are loaded there, as before. The
change then only spares what is never drawn: `md_thumbnail` and
`md_marquee` when the theme hides them (carbon's detailed view; ES reads
both for every selected game that has them), the grid's rows off its
area, the images of a view behind another. Without a page layer (a PC,
the Pi's GLES renderer), the `slide`'s first frame does not show the
list and reads none of its images; they load during the slide.

### The return from a core

ES's `Window::init` reloads every non-dynamic texture before the first
frame (`ResourceManager::reloadAll`): with the instrumented build,
`reloadAll` takes **272 ms** on the return to `ret` (the test game's
system in front of `lib10g`'s ten systems): the fonts' glyphs 51 ms, the
textures about 220 ms, nearly all of it the system view's logos and
extras (SVGs rasterized again), none of them on the screen (the return
shows the game's list). The rest of the return: Main's restart and the
menu core 0.56 s, the screen hand-over 0.32 s, the view rebuilt (ES's
`onFileChanged`) 0.04 s, the first frame 0.19 s.

What is done (the [resources notes](../porting/core-resources.md),
"Textures reloaded after a game"): `reload` leaves a texture read from a
file for later; it is loaded when it is first bound (an image draws it
only when it can show), or after the first frame on the loader thread,
the system view's logos around the selected system first. The fonts are
reloaded as before (they are on the screen).

### Measured (2026-12-15)

Same board, menu core `misterstation-menu-ng-fix1.rbf`, carbon, 1920x1080,
launcher and `perf-stats` builds as above; a scratch home with the
board's `es_input.cfg`. Builds: main at `4bee92aa` (*before*) and the
change (*after*). Four interleaved rounds of `lib1g` (each: a cold start
after a cache drop, then a warm start; once the system view is idle,
Return opens the list; 1.2 s later Down is held 2 s), and ten of
the return (`ret`: Return twice from the start, the Altair 8800 core
loaded, the menu core loaded back through `/dev/MiSTer_cmd` 7 s into the
game; the time from that command to MiSTerStation's first frame, Main's
restart included). Medians, the range in parentheses.

| case | before | after |
|---|---|---|
| `lib1g` warm: key to the list's first frame (ms) | 1154 (1129-1210) | 1161 (1143-1237) |
| `lib1g` warm: its main thread CPU (ms) | 660 (636-687) | 665 (624-735) |
| `lib1g` warm: key to the transition's end (ms) | 1700 (1424-1724) | 1697 (1650-1847) |
| `lib1g` cold: key to the list's first frame (ms) | 1190 (1142-1285) | 1192 (1151-1215) |
| `lib1g` warm: Down held, median / 95th percentile / longest frame (ms) | 111 / 122 / 471 | 111 / 121 / 465 |
| `lib1g` cold: Down held, median / 95th percentile / longest frame (ms) | 102 / 126 / 457 | 106 / 123 / 473 |
| `lib1g` warm: system view usable (s) | 2.55 (2.50-2.85) | 2.56 (2.47-2.59) |
| `lib1g` warm: VmRSS / VmHWM after the list (MB) | 48.9 / 56.5 | 48.8 / 56.5 |
| return from a core, eight runs of ten (s) | 1.63 (1.55-1.80) | 1.34 (1.19-1.59) |
| return from a core, all ten runs (s) | 1.66 (1.55-3.36) | 1.44 (1.19-3.23) |
| return: the main thread's CPU until its first frame (ms) | 755 (689-888) | 474 (370-626) |
| return: the last frame of the return effect (s) | 2.61 | 2.30 |
| return: VmRSS / VmHWM after it (MB) | 49.8 / 64.7 | 49.5 / 64.1 |

* The list: no change, as the profile foretold (14 ms of images, all of
  them in the slide's page). The longest frame of the held Down (about
  470 ms, both builds) is the list's first step after the transition.
* The return: about 0.3 s sooner (the textures not reloaded before the
  first frame), the effect over 0.3 s sooner; the system view's logos load
  on the loader thread during the return effect.
* Two runs of each build in ten took about 3.2 s: Main took 1.6 s more
  before MiSTerStation could take the screen back (after
  `CORENAME` read `MENU` again, in the screen hand-over); not in the code
  changed here.
* Memory: the same (the same textures once loaded).

### What the owner may decide

* The list's opening is the metadata panel's text (0.76 s of 0.96 s with
  long descriptions: the description laid out when its text is set, then
  again when the theme gives it its font) and the 12,600 rows (0.11 s),
  not its images: a lever of its own (laying the description out once,
  after the theme), outside this decision. *Decided and applied
  afterwards (owner, 2026-12-15)*: the metadata panel suspends the
  description's layout from the view's construction and while it themes
  it, and lays it out once at the end (`TextComponent::suspend_layout`;
  the layout depends only on the state it ends in, so the text, its size
  and its cache are the same). Not yet measured on the board.
* The fonts' glyphs (51 ms of the return) are still rebuilt at once; most
  are on the screen of the list returned to.

## The library index (lever 8)

Implemented as the owner decided on 2026-12-14 ("Levers", above): a cache
only, the folder scans and the gamelist reading staying the reference.
Design, format and validity rules: the
[library index notes](../porting/library-index.md). In short: one file per
system with a gamelist (`~/.emulationstation/cache/library`), made by
running the system's scan and gamelist reading with every input recorded
(folder listings, `stat`s, files read by size and modification time,
settings, recovery entries, arcade databases, the program, the home, the
`es_systems.cfg` entry) and used only while all of them give the same
answer again; the folders are listed again to check it, the gamelists only
`stat`ed. A system scanned at start, or whose files MiSTerStation changed,
is indexed again by a thread at `nice` 19 that starts once the screen has
rested for half a second (or the power saver's standby begins) and ends
with its queue.

### Measured (2026-12-15)

Same board, menu core `misterstation-menu-ng-fix1.rbf` (the official menu
loaded back at the end), carbon, 1920x1080, the shipped launcher; a
DE10-Nano release build of the change with `perf-stats`. Scratch homes on
the SD card's exFAT (`/media/fat/misterstation-agent/index-tmp`, removed
afterwards) with the board's `es_input.cfg`: `lib10g` (ten systems of
1,260 games copied from the board's `es_systems.cfg`, scraped gamelists:
7.5 MB of XML, made as above) and the board's real library (94 systems,
read only; three of them have a gamelist). `SaveGamelistsMode` "never" in
both homes; the settings file written whole before each start (so each
start shows the first system). Three cases: *scan* (`LibraryIndex` off:
the program as before), *index* (a valid index), *first start* (no
index: the start scans, the builder runs after it). Three interleaved
rounds (per case a cold start after a cache drop, an unmeasured warm
start, a warm start; the first starts: three cold, three warm); medians,
the range in parentheses, seconds from the launcher. One second after the
ready flag, Right is held 2.4 s: the main loop's frames per second and its
longest frame meanwhile (on the menu core the carousel moves in the
compositor's layers; the main loop still updates every frame).

| case | scan | index | first start |
|---|---|---|---|
| `lib10g` warm: first frame | 0.75 (0.72-0.75) | 0.71 (0.70-0.74) | 0.73 (0.71-0.75) |
| `lib10g` warm: ready | 2.32 (2.30-2.34) | 1.84 (1.81-1.90) | 2.35 (2.30-2.46) |
| `lib10g` warm: usable | 2.48 (2.45-2.49) | **1.99 (1.96-2.06)** | 2.49 (2.45-2.62) |
| `lib10g` cold: first frame | 1.45 (1.41-1.45) | 1.41 (1.40-1.44) | 1.46 (1.43-1.46) |
| `lib10g` cold: ready | 3.83 (3.72-3.89) | 3.41 (3.34-3.48) | 3.89 (3.78-3.92) |
| `lib10g` cold: usable | 4.03 (3.92-4.08) | **3.61 (3.52-3.69)** | 4.07 (3.98-4.11) |
| `lib10g` warm: loading (first frame to the last system loaded), wall / process CPU (ms) | 1127 / 1376 | 688 / 791 | - |
| `lib10g` cold: loading, wall / process CPU (ms) | 1802 / 1747 | 1444 / 1101 | - |
| board's library warm: usable | 1.73 (1.65-1.75) | 1.68 (1.65-1.69) | 1.77 (1.75-1.82) |
| board's library cold: usable | 3.65 (3.64-3.68) | 3.67 (3.62-3.71) | 3.67 (3.60-3.72) |
| `lib10g` warm: Right held, frames per second / longest frame (ms) | 56.7 / 54 (48-62) | 54.6 / 77 (65-80) | 52.0 / 69 (64-90) |
| `lib10g` cold: Right held, frames per second / longest frame (ms) | 53.3 / 77 (77-94) | 54.3 / 68 (56-83) | 52.4 / 71 (67-81) |
| `lib10g` warm: VmRSS / VmHWM after the start (MB) | 39.8 / 39.9 | 39.5 / 39.5 | 41.2 / 42.9 |
| board's library warm: VmRSS / VmHWM (MB) | 28.5 / 28.5 | 28.7 / 28.7 | 29.5 / 29.7 |

* **Start-up**: with 12,600 scraped games the system view is usable
  **0.49 s sooner warm and 0.43 s sooner cold**; the loading itself takes
  0.44 s less warm (0.36 s cold) and 0.6 s less CPU. The first frame does
  not change. The board's own library (most systems without a gamelist,
  three indexed) starts as before: its loading was 0.33 s warm already.
* **The index**: 5.6 MB for `lib10g` (about 440 bytes a game, against 7.5
  MB of gamelists), 0.30 MB for the board's library (its arcade system's
  `.mra` names: 165 KB). Cold, reading it costs about what the gamelists
  cost; the gain cold is the parse not done.
* **The first start** is the scan's (the builder no longer starts before
  the screen rests). The builder then runs 2.6-2.7 s on `lib10g`, 1.5-1.6
  s of CPU at `nice` 19 (0.15-0.3 s and 0.2 s of CPU on the board's
  library), starting 1.1-1.2 s after the ready flag. Meanwhile, a held key
  gives 52 frames per second against 54-57 without it, the longest frames
  in the same range (the held key's frames vary by 20-30 ms between
  runs). The heap peak is 3 MB higher while it builds (one system's tree
  and gamelist document), 1.3 MB of RSS stays afterwards (the allocator
  keeps freed pages).
* **First version, changed after these measurements**: the builder started
  as soon as the systems were loaded delayed a first start's usable view by
  0.2-0.4 s (the second core and the card shared with the system view's
  loading); an index for every system (also those without a gamelist)
  started the board's library 0.1 s later cold (94 more files to read)
  for nothing warm. Hence the start once the screen rests and the index
  for systems with a gamelist only.
* The scan's figures here are 0.4-0.8 s above this study's last
  measurement of `lib10g` ("Owner's decisions of 2026-12-14"); the program
  changed since (main at `037f22d4`), not studied here.

### What the owner may decide

* An option in a menu: Batocera and ES have no such thing; here
  `LibraryIndex` (on by default) exists in `es_settings.cfg` only, for
  troubleshooting.
* The folders are listed again at each start to check the index (a
  folder's modification time is not reliable on cards written by other
  systems): trusting the folders' times instead would spare the listing
  but miss games copied by some systems' FAT drivers.
* Compressing the index (about 3x smaller on descriptions) would trade the
  cold reads for decompression on the A9; not measured.

## Notes

* Every run took the board lock and waited while another agent's
  MiSTerStation ran; the scratch home, the libraries and the binaries
  were removed at the end and the menu core loaded before was left
  running.
* The synthetic library's 25,200 files were made by the board itself;
  making the 12,600-file folder on exFAT took about 12 minutes (each new name a
  linear search of the folder), listing and `stat`ing it did not.
* Nothing was written outside the scratch home: the real library's two
  gamelists were not touched (no metadata changed), the test game's
  play count went to the scratch copy's `gamelist.xml`.

[^es-system]: ES SystemData.cpp (loadConfig, populateFolder, ThreadedLoading only above two cores)
[^es-gamelist]: ES Gamelist.cpp (parseGamelist: a stat per entry unless ParseGamelistOnly)
[^es-fs]: ES FileSystemUtil.cpp (getDirContent, isHidden)
[^es-vc]: ES ViewController.cpp (preload: every game list view built at start)
[^es-settings]: ES Settings.cpp (ThreadedLoading off by default)
[^degauss]: Degauss README, "Why Degauss" (0.47 s to the first frame, 0.57 s to open 12,605 games, ~300 bytes a game, nothing resident)
[^perf]: Performance baseline: the perf-stats harness and its frame log
[^main-menu]: Main_MiSTer menu.cpp (menu_key_get's 20 ms debounce, F9 on the press)
[^bato-pool]: Batocera ThreadPool.h (threadByCore = 2 by default; loadConfig's pool)
[^main-video]: Main_MiSTer video.cpp (video_fb_enable's one queued console-mode write, video_cmd's synchronous fb_cmd1)
