---
type: Research Report
title: "Inventory of Batocera EmulationStation features for MiSTerStation"
description: "Exhaustive inventory of the user-facing features Batocera's EmulationStation fork has and RetroPie ES d9efd746 lacks, classified as generic, system integration or Batocera-only, with data formats, DE10-Nano costs, zero-cost-when-off designs, the ES defaults to keep, an implementation order in parallel waves and each feature's port status (audit of 2026-11-29)."
tags: [research, batocera, features, roadmap, performance]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-23T05:45:55Z }
sources:
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52
    title: batocera-emulationstation at 703116c6a
  - id: batocera-menu
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp
    title: Batocera GuiMenu.cpp (main menu tree)
  - id: batocera-settings
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp
    title: Batocera Settings.cpp (setting keys and defaults)
  - id: batocera-api
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp
    title: Batocera ApiSystem.cpp (system integration scripts)
  - id: batocera-http
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/services/HttpServerThread.cpp
    title: Batocera HttpServerThread.cpp (web API)
  - id: batocera-features
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/CustomFeatures.cpp
    title: Batocera CustomFeatures.cpp (es_features.cfg)
  - id: batocera-wiki
    resource: https://wiki.batocera.org
    title: Batocera wiki
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
  - id: es-menu
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiMenu.cpp
    title: RetroPie ES GuiMenu.cpp
  - id: es-settings
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp
    title: RetroPie ES Settings.cpp
  - id: report
    resource: /research/batocera/report.md
    title: What MiSTerStation could take from Batocera's EmulationStation fork
  - id: features
    resource: /features.md
    title: MiSTerStation features
  - id: main-mister
    resource: https://github.com/MiSTer-devel/Main_MiSTer
    title: Main_MiSTer
  - id: follow-ups
    resource: /porting/follow-ups.md
    title: Open porting follow-ups
---

# Inventory of Batocera EmulationStation features for MiSTerStation

* Subject: Batocera's ES fork[^batocera-es], HEAD `703116c6a` (2026-10-28).
* Baseline: RetroPie ES `d9efd746`[^es], which MiSTerStation ports 1:1[^features].
* Goal: every user-facing feature Batocera has and RetroPie lacks, so it can
  be **re-implemented from its behavior** (not copied) on top of the 1:1 ES
  behavior. Anything that changes what ES does by default goes behind a
  setting whose default is ES's behavior.
* Out of scope: the theme format extensions (new elements, properties,
  storyboards, bindings, subsets, custom views). A separate theme-format
  inventory covers them; this document only names the features that depend
  on them and marks them **[theme]**.
* Bug fixes and performance changes are in the earlier
  [report](report.md)[^report]; they are not repeated here.
* `file:line` references are into the Batocera tree unless marked `RP:`.
  The detailed per-area notes this inventory was built from were checked
  against both trees; nothing was run on hardware, so every DE10-Nano cost
  is an **estimate**.

## Port status (audit of 2026-11-29)

Every row below carries a **Status** column, from an audit of the code,
its tests and the porting notes on 2026-11-29 (not from the planned
file names):

* **ported**: implemented as Batocera behaves (with the owner's
  decisions, such as defaults that follow the installation), wired into
  the UI or the launcher, with tests. A note says where a class B
  feature applies (a Batocera installation, emulator mode).
* **partial**: some of it is missing, or the code exists but is not
  reachable from the UI or the launcher; the note says what is missing.
* **not ported**: nothing of it in the port.
* **n/a**: not applicable on the targets, or not taken by the owner's
  decision or the row's own plan; the note gives the reason.
* **untested on hardware**: ported, but its behavior was never tried on
  a real device (DE10-Nano, Raspberry Pi, the Batocera cabinet, a real
  pad, gun, NFC reader or web service), as the porting notes say.

Every partial and not ported feature has an entry with its planned fix
in the [porting follow-ups](../../porting/follow-ups.md)[^follow-ups].

| Area | Section | ported | partial | not ported | n/a | untested on hardware | Total |
|---|---|---|---|---|---|---|---|
| Infrastructure | 2 | 15 | 1 | 0 | 0 | 0 | 16 |
| Menu structure, UI and developer settings | 3 | 23 | 4 | 0 | 2 | 0 | 29 |
| Metadata and gamelists | 4 | 21 | 1 | 0 | 0 | 0 | 22 |
| `es_systems.cfg` and the system model | 5 | 13 | 0 | 0 | 1 | 0 | 14 |
| Collections and system list | 6 | 13 | 0 | 0 | 0 | 0 | 13 |
| Sorting, filtering, search | 7 | 13 | 0 | 0 | 0 | 0 | 13 |
| Navigation and buttons | 8 | 10 | 0 | 0 | 0 | 0 | 10 |
| Game list views and display | 9 | 12 | 2 | 0 | 0 | 0 | 14 |
| Game menu, metadata editor, multi-disc | 10 | 7 | 0 | 0 | 0 | 0 | 7 |
| UI modes | 11 | 2 | 0 | 0 | 1 | 0 | 3 |
| Emulators, options and launching | 12 | 11 | 0 | 0 | 0 | 2 | 13 |
| Libretro / configgen emulator options | 13 | 15 | 1 | 1 | 1 | 0 | 18 |
| Save states | 14 | 5 | 0 | 0 | 0 | 1 | 6 |
| Netplay | 15 | 5 | 0 | 0 | 0 | 0 | 5 |
| RetroAchievements | 16 | 6 | 0 | 0 | 0 | 1 | 7 |
| Media viewers | 17 | 4 | 2 | 0 | 0 | 0 | 6 |
| Scrapers and media | 18 | 27 | 2 | 0 | 2 | 3 | 34 |
| Input | 19 | 18 | 1 | 0 | 0 | 2 | 21 |
| Audio and music | 20 | 9 | 1 | 0 | 0 | 0 | 10 |
| Screensaver, video, power | 21 | 14 | 2 | 0 | 1 | 0 | 17 |
| Overlays and popups | 22 | 10 | 0 | 0 | 0 | 0 | 10 |
| Accessibility and localization | 23 | 3 | 1 | 0 | 0 | 1 | 5 |
| Scripting events | 24 | 4 | 0 | 0 | 0 | 0 | 4 |
| Web API, remote control, online content | 25 | 5 | 1 | 0 | 0 | 1 | 7 |
| System integration | 26 | 13 | 7 | 0 | 5 | 26 | 51 |
| **Total** | | **278** | **26** | **1** | **13** | **37** | **355** |

## 0. How to read this document

### 0.1 Classes

| Class | Meaning |
|---|---|
| **G** | Generic frontend feature: works with ES-style `<command>` launching and/or with MiSTer cores (MGL / `load_core`). Implemented in MiSTerStation itself. |
| **S** | System integration (network, Wi-Fi, Bluetooth, updates, services, storage, audio output, display, power, system info...). Batocera does it through `/usr/bin/batocera-*` scripts. MiSTerStation needs a native MiSTer backend; only the user-visible behavior is described here. |
| **B** | Batocera-only, no sensible equivalent (tied to RetroArch/libretro, Batocera's `configgen` launcher, its daemons, or hardware the targets don't have). The reason is given. |

A row marked `G/S` is G for its frontend part and S for a backend it needs.
Counts use the first letter.

### 0.2 Columns

Every inventory table uses the same columns:

* **#**: stable ID (area letter + number), used by the waves in section 27.
* **Feature**: what it does for the user, in our words.
* **Batocera**: where it lives (files, menu path), its settings. `ST:` is a
  `Settings::` key (`es_settings.cfg`), `SC:` a `SystemConf::` key
  (`batocera.conf`), with Batocera's default.
* **Data / deps**: files read or written, formats, libraries, network.
* **Cl**: class.
* **ES default**: `add` = purely additive, ES unchanged when unused;
  otherwise the setting (and the ES value it must default to).
* **Cost (on) · off**: estimated DE10-Nano cost when used, then how it is
  made free when unused. "Lean" marks a design that departs from Batocera's
  implementation to fit the budget (behavior unchanged).
* **Port**: MiSTerStation files touched; `(new)` for new modules.
* **Status**: the port's state from the audit of 2026-11-29 (see "Port
  status" above): ported, partial, not ported, n/a or untested on
  hardware, with what is missing or the reason. Section 26's tables have
  the same column after **Cl**.

### 0.3 Cost model (estimates until measured)

| Operation on the DE10-Nano | Estimate |
|---|---|
| Sequential SD read | ~20 MB/s |
| `stat` / `open` on a cold exFAT dentry | 0.2-1 ms |
| `fork`+`exec` of a shell script | 5-15 ms CPU, ~1-3 MB transient RSS |
| TLS handshake (`ring`) | ~30 ms CPU |
| JPEG 1920x1080 decode | ~150 ms; RGBA result 8.3 MB |
| MP3 / Ogg decode at 44.1 kHz stereo | 5-8 % of one A9 core |
| An idle thread | ~16-64 KB resident (stack is virtual) |
| A 1 Hz timer wake | negligible CPU, but it defeats the PowerSaver's "sleep until input" |
| XML DOM parse (pugixml-style) | ~10-20 MB/s, 3-4x the file size in RAM |

### 0.4 The "free when unused" rule

`CLAUDE.md` requires every addition to be free when unused: nothing loaded,
parsed, allocated, polled or spawned until the user enables or opens it, no
idle threads or timers, event-driven rather than polling. The standard
patterns used in the "off" half of the cost column:

| Pattern | Meaning |
|---|---|
| **gate-setting** | A `bool`/string setting read when the feature would act; when off, the code path is not entered and no state exists. |
| **gate-open** | State is built when the screen is opened and dropped when it closes (menus, viewers, editors). |
| **gate-file** | The feature exists only if its data file exists (e.g. `es_features.cfg`); one `stat` at the moment it is first needed, never a scan. |
| **lazy-once** | Loaded on first use, then cached (and dropped under memory pressure where it is large). |
| **event** | Driven by an fd in the main `poll` (inotify, netlink, socket, timerfd armed only while visible), never a periodic wake. |
| **feature-flag** | Compiled only with a Cargo feature (C libraries, heavy code). |

## 1. Summary

### 1.1 Counts

| Area | Section | G | S | B | Total |
|---|---|---|---|---|---|
| Infrastructure | 2 | 16 | 0 | 0 | 16 |
| Menu structure, UI and developer settings | 3 | 27 | 0 | 2 | 29 |
| Metadata and gamelists | 4 | 22 | 0 | 0 | 22 |
| `es_systems.cfg` and the system model | 5 | 13 | 0 | 1 | 14 |
| Collections and system list | 6 | 13 | 0 | 0 | 13 |
| Sorting, filtering, search | 7 | 13 | 0 | 0 | 13 |
| Navigation and buttons | 8 | 10 | 0 | 0 | 10 |
| Game list views and display | 9 | 14 | 0 | 0 | 14 |
| Game menu, metadata editor, multi-disc | 10 | 7 | 0 | 0 | 7 |
| UI modes | 11 | 3 | 0 | 0 | 3 |
| Emulators, options and launching | 12 | 13 | 0 | 0 | 13 |
| Libretro / configgen emulator options | 13 | 0 | 0 | 18 | 18 |
| Save states | 14 | 5 | 0 | 1 | 6 |
| Netplay | 15 | 0 | 0 | 5 | 5 |
| RetroAchievements | 16 | 7 | 0 | 0 | 7 |
| Media viewers | 17 | 6 | 0 | 0 | 6 |
| Scrapers and media | 18 | 32 | 0 | 2 | 34 |
| Input | 19 | 14 | 1 | 6 | 21 |
| Audio and music | 20 | 10 | 0 | 0 | 10 |
| Screensaver, video, power | 21 | 14 | 0 | 3 | 17 |
| Overlays and popups | 22 | 9 | 1 | 0 | 10 |
| Accessibility and localization | 23 | 5 | 0 | 0 | 5 |
| Scripting events | 24 | 4 | 0 | 0 | 4 |
| Web API, remote control, online content | 25 | 7 | 0 | 0 | 7 |
| System integration | 26 | 0 | 36 | 15 | 51 |
| **Total** | | **277** | **27** | **1** | **13** | **37** | **355** |

(Counts are re-derived from the tables; section 28 lists the RetroPie
features Batocera removed, which the port keeps and are not counted.)

### 1.2 The largest items

| Item | Why it is large |
|---|---|
| Emulator/core choice + `es_features.cfg` option engine (§12) | New `es_systems.cfg` schema, per-system/per-game config store, a data-driven menu generator, and a delivery path for the values (tags, MGL, MiSTer.ini) that Batocera leaves to `configgen` |
| Scraper media pipeline (§18) | 15 media types, per-engine source choices, streaming downloads, 3 new engines, background multi-threaded scraping, hashing |
| Collections, filters and search (§6, §7) | ~12 new automatic collections, genre and arcade-board collections, dynamic filter collections (`.xcc`), 15 new filter dimensions, text and global search |
| Game list display (§9) | Name decorations (flags, tags, icons), folder modes, new view type, per-system view customization |
| Web API (§25) | HTTP server, 27 routes, JSON serialization of the library, remote input |
| Localization (§23) | gettext-style catalogs for ~1,300 strings, plural rules, RTL, CJK fonts; touches every UI string |
| Background music (§20) | Audio decoding (MP3/Ogg/FLAC/MOD), playlist logic, ID3 parsing, ducking |
| Save states (§14) | Layout description file, repository scan, picker GUI; on MiSTer limited to view/delete |
| System integration (§26) | 51 features; each S item needs a MiSTer backend designed by the MiSTer-internals research |

### 1.3 Batocera defaults that would change ES (keep ES's)

Batocera changes many RetroPie defaults or behaviors. Each one is either kept
at ES's value or put behind a setting defaulting to ES:

| Behavior | Batocera | Port default (ES) |
|---|---|---|
| Confirm button | south (`b`) | east (`a`), `InvertButtons=false` |
| `es_input.cfg` input names | `pageup`, `l2`, `joystick1up`, `hotkey`... | ES names; Batocera names only through an alias layer |
| Gamelist buttons (X, Y, Select, long presses) | Batocera map | ES map (§8) |
| System view Select | quick-access menu | ES (screensaver when `ScreenSaverControls`) |
| `EnableSounds` | false | true |
| `PowerSaverMode` | `default` waking every 40 ms | Batocera's since 2026-11-11 (`default`, its 40 ms wake-up) |
| `TransitionStyle` | `auto` | `fade` |
| `ThreadedLoading` | true | false |
| `StartupSystem` | `lastsystem` | `""` |
| `CollectionSystemsAuto` | `all,favorites` | `""` |
| `SortAllSystems` / `SortSystems` | true / `manufacturer` | false / `""` |
| `UIMode_passkey` | `aaaba` | `uuddlrlrba` |
| `Scraper`, `ScraperResizeWidth` | ScreenScraper, 640 | TheGamesDB, 400 |
| `MaxVRAM` | 128-512 by RAM | ES's 80/100 |
| `MonitorID` | -1 | 0 |
| Settings file layout | `<config>` root, only non-defaults | ES layout |
| Scripting | async, renamed events | ES sync, ES names |
| Gamelist write location | next to ROMs | ES (`~/.emulationstation/gamelists`) |
| Extensions | case-insensitive, comma lists | ES (case-sensitive) |
| Media folders in ROM dirs | skipped by the scanner | scanned (ES) |
| Hidden games | hidden in Full mode | ES (shown in Full mode) |
| Folders | `never` shown, folders first, `..` entry | ES (`always`, mixed, no `..`) |
| Multi-disc members | hidden | shown (ES) |
| Clock, controller activity, battery, network icon, volume overlay, connect toasts, music, song titles | on | off |
| On-screen keyboard | on | off (ES text popup) |
| Play count / last played | only when exit code is 0 | always (ES) |
| Debug keys Ctrl-G/T/I | always active | only with `--debug` (ES) |
| Fallback fonts | bundled Droid/Pyeojin/Vazirmatn/Rubik | ES chain (DejaVu, FreeMono, Droid from `/usr/share/fonts`); MiSTerStation: Batocera's chain with Batocera-format themes (subsets of Batocera's files), ES's with RetroPie themes |
| English UI strings | reworded | ES's exact strings |
| Quit menu | no RESTART ES, no QUIT ES on Linux, always confirms | ES entries and `ConfirmQuit` |
| `SaveGamelistsMode` | replaced by a bool | ES's three modes |
| Scraper batch | background, auto-accept | ES's GuiScraperMulti with "user decides" |
| Scraped media location | `<rom dir>/images/` | `~/.emulationstation/downloaded_images/` |

### 1.4 Batocera designs too heavy for the targets (lean redesigns)

| Batocera design | Cost | Lean design (same behavior) |
|---|---|---|
| Volume overlay polls the ALSA mixer every 40 ms on the UI thread (`VolumeInfoComponent`, `CHECKVOLUMEDELAY`) | 25 wakes/s forever | ALSA `snd_ctl` event fd in the main `poll` (the port already has `alsa_ctl.rs`); on MiSTer, react to our own volume commands only |
| PowerSaver `default` mode returns a 40 ms timeout | 25 wakes/s idle | Keep ES's PowerSaver; overlays that animate request frames only while visible |
| `WatchersManager` thread waking every second (battery 5 s, network 5 s + `fork` of `batocera-planemode`, pad battery 15 s + `fork` of `batocera-padsinfo`, update check 24 h) | 1 thread, 1 Hz, forks | No watcher thread: netlink route socket for IP changes, `power_supply` uevents (netlink) for batteries, a timerfd armed only while an indicator is visible, the update check on a timerfd (30 s after the start, then every 24 h) while it is enabled, on a thread of its own for each check |
| HTTP server always started (listener + 2 pool threads) | 3 threads, a port | Off by default (`WebApi=false`); when on, one non-blocking listener in the main `poll`, requests served on the UI thread or one worker |
| Background scraper coordinator spins without sleeping (`ThreadedScraper.cpp:188-190`) | one core at 100 % | Workers block on their HTTP reads; results go through a channel woken by an eventfd |
| `game-selected` event forks scripts on every cursor move | fork+exec per move | Only when the event directory is non-empty (one `stat` at startup, inotify to refresh); debounce |
| Sort by file creation date stats inside the comparator | n log n stats | Read the date once per file before sorting |
| HAS/MISSING MEDIA filters stat every media path at every list rebuild | stats x media types x games | Cache existence per game, invalidated by inotify on the media folders or by edits |
| Language/region detection on index build writes metadata | rewrites every gamelist on exit | Detect in memory only; persist only from the explicit "redetect" tool |
| `MameNames` (3.5 MB XML) loaded whenever a gun/wheel icon or filter is evaluated, for any system | ~12-15 MB peak, ~6-8 MB resident | Load only for arcade lookups; gun/wheel/trackball/spinner flags from a compact pre-built table, lazy-once |
| CJK fallback font file loaded per font size on ARM | up to 4 MB x sizes | One shared mmap per file (report B8) |
| PDF pages rendered by `pdftoppm` into `/tmp` (tmpfs = RAM on MiSTer) | 1-3 s/page, RAM | Render one page at a time at screen size into an SD-backed cache dir, delete on close |
| `es_features.cfg` (~1 MB) parsed at startup, feature lists copied per emulator/core/system | MBs of RAM | gate-file; parse lazily when an options menu opens; share feature definitions by index |
| `/systems/x/games` web route: MD5 of every path per lookup | O(n) MD5 per request | Stable per-session ids (index), MD5 only for compatibility routes |
| Preview thumbnails cached on disk for 24 h | SD writes per search | Memory-only previews (ES behavior) |
| `getKnownSystemNames()` / `loadSystem(name)` re-parse `es_systems.cfg` per call | full parse per call | Parse once, keep the names |
| Scraper "missing media" queue build stats ~10 paths per game | tens of thousands of stats | Run off the UI thread and reuse the directory listing of each media folder (one `readdir` per folder) |
| Netplay/cheevos indexing at startup | full ROM reads at boot | Never at startup by default; explicit action only |

## 2. Infrastructure shared by many features

These are not features a user names, but most features below need them.
They come first in the waves (§27).

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| A1 | Second key=value store for system-level keys (`SystemConf`): `global.*`, `<system>.*`, `<system>["<rom file>"].*`, with value cascade game → system → global, `auto`/empty falls through | `es-core/src/SystemConf.cpp`; `FileData::getCurrentGameSetting` (`FileData.cpp:1834-1847`); on non-Batocera builds it already falls back to `es_settings.cfg` | flat `batocera.conf`; port: keep everything in `es_settings.cfg` as `<string>` entries, no new file | G | add | One map lookup per get. · Off: keys absent, nothing stored | `src/core/settings.rs`, `src/core/system_conf.rs` (new) | **ported** |
| A2 | Per-system overrides of global settings (`<sys>.FavoritesFirst`, `.ShowHiddenFiles`, `.FolderViewMode`, `.sort`, ...) with "" = use global | `SystemData.cpp:2085-2139`, `GuiMenu.cpp:3643-3934` | `es_settings.cfg` keys | G | add | Lookup per list build, not per frame. · Off: absent keys | `src/core/settings.rs`, `src/app/system_data.rs` | **ported** |
| A3 | Configurable directory layout (`emulationstation.ini`: `root`, `saves`, `music`, `themes`, `screenshots`, `padtokey`, `decorations`, `manual`, `config`...) | `es-core/src/Paths.cpp:38-205` | `emulationstation.ini` `key=path` next to the binary or in `~/.emulationstation` | G | add (defaults = ES paths) | 1-3 stats + one small read at startup. · Off: file absent, 1-3 stats (lean: one `stat` in the ES home only) | `src/core/platform.rs`, `src/app/es_main.rs` | **ported** |
| A4 | Settings menu framework: group headers, rows with a description line, submenu rows with an arrow, text-entry rows bound to a key (password masking), file-browser rows, one-line switch/option helpers, tabs, "close all" button | `es-app/src/guis/GuiSettings.cpp` (458 lines vs 70) | none | G | add (ES menus keep their look) | Built when a menu opens. · gate-open | `src/app/guis/gui_settings.rs`, `src/core/components/menu_component.rs`, `src/core/components/component_tab.rs` (new) | **ported** |
| A5 | Stacked toasts: any thread posts a message; popups stack top-center, slide and fade; icons from a glyph font | `Window.cpp:295-431`, `GuiInfoPopup.cpp` | FontAwesome-style icon font (122 KB) | G | add (ES's single `GuiInfoPopup` kept for ES callers; the collection edit messages are toasts too, per the owner's [decision](../decisions.md) "Remaining Batocera features") | One small texture per visible toast; frames requested only while animating. · Off: empty queue, font not loaded | `src/core/window_impl.rs`, `src/app/guis/gui_info_popup.rs` | **ported** |
| A6 | Async progress cards (title, text, percent bar) top-right, for scraper, hasher, installer, updater | `Window.cpp:1138-1226`, `AsyncNotificationComponent.cpp` | none | G | add | Redraw only on progress change. · Off: no card, no lock taken per frame (lean: Batocera locks a mutex every frame) | `src/core/window_impl.rs`, `src/core/components/async_notification_component.rs` (new) | **ported** |
| A7 | "Please wait" busy popup that runs a slow call off the UI thread and calls back on completion | `es-app/src/guis/GuiLoading.h` (23 uses) | none | G | add | One short-lived thread per use (lean: a shared worker). · gate-open | `src/app/guis/gui_loading.rs` (new), `src/core/window.rs` (`defer`) | **ported** |
| A8 | Post-to-UI-thread queue that wakes the PowerSaver | `Window.cpp:1228-1273` | none | G | add | Already `window::defer`; needs a wake fd for worker threads. · Off: none | `src/core/window.rs`, `src/core/power_saver.rs` | **ported** |
| A9 | Gamepad file/folder picker (filters: images, manuals, video, files, directory; Y parent, X reset) | `es-app/src/guis/GuiFileBrowser.cpp` | `readdir` per folder | G | add | One `readdir` per navigation. · gate-open | `src/app/guis/gui_file_browser.rs` (new) | **ported** |
| A10 | Long-press input helper (500 ms hold → second action) | `es-core/src/MultiStateInput.cpp` | none | G | add | A timestamp per watched button; checked only while a button is held. · Off: views not using it are unchanged | `src/core/multi_state_input.rs` (new) | **ported** |
| A11 | HTTP client extensions: stream to file (`.tmp` + rename), POST bodies, request/response headers, Retry-After, status codes | `es-core/src/HttpReq.cpp:308-614` | port uses `ureq` + `ring` | G | add | Bounded buffers; streaming keeps RAM flat. · Off: unused code paths | `src/core/http_req.rs` | **ported** |
| A12 | Web image component: downloads an image URL with a cache lifetime | `WebImageComponent.cpp` | `~/.emulationstation/tmp/<host>/...` | G | add | One download per image. · gate-open; lean: memory-only unless a lifetime is asked | `src/core/components/web_image_component.rs` (new) | **ported** |
| A13 | Background download/install queue with notifications (themes, bezels, store packages) | `ContentInstaller.cpp` | worker thread while active | G | add | One thread while the queue is non-empty, exits when empty. · Off: no thread | `src/app/content_installer.rs` (new) | **ported** |
| A14 | New command-line options: `--video <file> [--videoduration n]` (boot video then exit), `--exit-on-reboot-required`, `--no-startup-game`, `--splash-image <path>`, `--fullscreen`, `--anti-aliasing` | `main.cpp:81-213, 374-446` | ready flag `/tmp/emulationstation.ready` stops the boot video | G | add (ES options kept, incl. `--no-confirm-quit`, `--scrape` that Batocera removed) | None until given. · Off: none | `src/app/es_main.rs` | **ported** |
| A15 | Ready flag file written when the UI is up (`/tmp/emulationstation.ready`) for boot scripts | `ApiSystem::setReadyFlag` (`ApiSystem.cpp:2325`) | one empty file in `/tmp` | G | setting `WriteReadyFlag=false` | One write at startup. · Off: none | `src/app/es_main.rs` | **ported** |
| A16 | Themable splash/loading screen with per-step progress text, and a per-game launch splash [theme] | `Splash.cpp`, `Window.cpp:937-980`; `ST:SplashScreenProgress`, `AlternateSplashScreen` | `<theme>/splash.xml`, `gamesplash.xml` | G | setting `ThemedSplash=false` (ES loading screen) | One frame per progress step (as ES). · Off: ES path | `src/core/window_impl.rs`, `src/core/splash.rs` (new) | **partial**: SplashScreenProgress setting never read; splash text glow, rounded corners, linear smoothing and {game:...} bindings not rendered |

## 3. Menu structure, UI and developer settings

Batocera reorganizes the main menu[^batocera-menu]: GAME SETTINGS,
CONTROLLER & BLUETOOTH SETTINGS, USER INTERFACE SETTINGS, GAME COLLECTION
SETTINGS, SOUND SETTINGS, NETWORK SETTINGS, SCRAPER, UPDATES & DOWNLOADS,
SYSTEM SETTINGS (with FRONTEND DEVELOPER OPTIONS), QUIT. RetroPie's
OTHER SETTINGS is split up[^es-menu]. Because the port must keep ES's menus,
the Batocera entries are **added** next to ES's, never moved: a single
setting (`MenuLayout=es|batocera`, default `es`) could later switch to
Batocera's grouping without changing any key. Menu-only entries cost nothing
until opened (gate-open).

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| M1 | Main-menu icons per entry and a product/version footer | `GuiMenu.cpp:262-302`, theme `iconGames`, `iconUI`... [theme] | `version.info`/`about.info` | G | add (footer text stays "EMULATIONSTATION V...") | None. · Off: ES footer | `src/app/guis/gui_menu.rs` | **ported** |
| M2 | Full-screen menus and menu font scale, theme font scale, "force small screen theming" | `GuiMenu.cpp:932-954`; `ST:FullScreenMenu`, `MenuFontScale`, `FontScale`, `ForceSmallScreen`; `Renderer.cpp:1176-1215` | none | G | add (unset = ES) | Fonts re-rasterized at the new size once. · Off: unset | `src/core/renderer/mod.rs`, `src/core/resources/font.rs`, `src/app/guis/gui_settings.rs` | **partial**: MENU/THEME FONT SCALE, FULL SCREEN MENUS, FORCE SMALL SCREEN rows only in a Batocera installation's developer menu; FontScale applied only there |
| M3 | Kid/kiosk main menu shows INFORMATION and UNLOCK USER INTERFACE MODE (passkey popup) | `GuiMenu.cpp:217-221, 373-396` | none | G | setting `KidMenuLayout=es` (ES: SOUND + QUIT) | None. · gate-setting | `src/app/guis/gui_menu.rs`, `src/app/views/ui_mode_controller.rs` | **ported** |
| M4 | QUICK ACCESS menu (SELECT on the system view): next song, add/remove song from favorites, launch screensaver, view user manual, plane mode, then quit entries | `GuiMenu.cpp:4747-4927`, `SystemView.cpp:511-515` | needs §20 music, §17 PDF | G | setting `SystemViewSelect=es` (ES: screensaver if `ScreenSaverControls`) | gate-open | `src/app/guis/gui_menu.rs`, `src/app/views/system_view.rs` | **ported** |
| M5 | FAST SHUTDOWN SYSTEM (shutdown without saving gamelists) | `GuiMenu.cpp:4904-4908`, `main.cpp:848` | none | G | add | None. · Off: none | `src/app/guis/gui_menu.rs`, `src/app/es_main.rs` | **ported** |
| M6 | UI SETTINGS > GAME LAUNCH TRANSITION (fade, fast fade, slide, fast slide, instant) | `GuiMenu.cpp:4192`; `ST:GameTransitionStyle=auto` | none | G | add, default = ES launch animation | None. · Off: ES animation | `src/app/guis/gui_menu.rs`, `src/app/views/view_controller.rs` | **ported** |
| M7 | LIST TRANSITION adds "fade & slide" and "auto" | `GuiMenu.cpp:4191`; `ST:TransitionStyle` | none | G | default `fade` (ES) | None. · Off: ES values | `src/app/views/view_controller.rs` | **ported** |
| M8 | GAME MEDIAS DURING FAST SCROLLING (load media while scrolling instead of the letter overlay) | `GuiMenu.cpp:4194`; `ST:ScrollLoadMedias=false` | none | G | add (false = ES) | On: image decodes during scrolls (CPU heavy on the A9). · Off: ES | `src/core/components/i_list.rs`, `src/app/views/gamelist/*` | **ported** |
| M9 | VSYNC switch in the menu (ES has only `--vsync`) | `GuiMenu.cpp:711`; `ST:VSync` | none | G | add | None. · Off: none | `src/app/guis/gui_menu.rs`, `src/core/renderer/mod.rs` | **ported** |
| M10 | ANTI-ALIASING (MSAA 2/4) for GL renderers | `GuiMenu.cpp:714-725`; `ST:AntiAliasing=0` | GL only | G | add (0) | GPU only; not offered by the software renderer. · Off: none | `src/core/backend/*` | **partial**: ANTI-ALIASING row and --anti-aliasing store AntiAliasing, but no GL backend requests multisample buffers: the value has no effect |
| M11 | FPS LIMIT (25-144) | `GuiMenu.cpp:727-739`, `main.cpp:832-843`; `ST:FpsLimit=0` | none | G | add (0) | Saves CPU on the A9 when animating. · Off: none | `src/app/es_main.rs`, `src/core/window_impl.rs` | **ported** |
| M12 | SHOW FRAMERATE also shows font/texture VRAM, cached RAM, texture count, queue size in a framed box | `Window.cpp:470-492, 731-746` | none | G | add (off, as ES) | Rebuilt every 250 ms only when on. · Off: ES | `src/core/window_impl.rs` | **ported** |
| M13 | LOG LEVEL (default, disabled, warning, error, debug) | `GuiMenu.cpp:812-835`; `ST:LogLevel` | none | G | add | None. · Off: none | `src/core/log.rs`, `src/app/guis/gui_menu.rs` | **ported** |
| M14 | CLEAR CACHES (deletes ES tmp, temp and PDF temp dirs) | `GuiMenu.cpp:921-930` | `~/.emulationstation/tmp` | G | add | One recursive delete when run. · gate-open | `src/app/guis/gui_menu.rs` | **ported** |
| M15 | VRAM LIMIT slider (ES has the key) and RAM-scaled default | `GuiMenu.cpp:705-708`; `ST:MaxVRAM` | none | G | add slider; default stays ES 80/100 | None. · Off: none | `src/app/guis/gui_menu.rs` | **ported** |
| M16 | PRELOAD UI ELEMENTS ON BOOT | `GuiMenu.cpp:1119-1122`; `ST:PreloadUI=false` | none | G | add (false) | On: all views built at boot (seconds, MBs). · Off: lazy (ES) | `src/app/views/view_controller.rs` | **ported** |
| M17 | PRELOAD METADATA MEDIA ON BOOT (drop media paths whose file is missing) | `MetaData.cpp:158-160, 223-225`; `ST:PreloadMedias=false` | up to 4 stats per game | G | add (false) | On: 4 stats x games at boot (minutes on SD for 20k games). · Off: none | `src/app/meta_data.rs`, `src/app/gamelist.rs` | **ported** |
| M18 | ASYNC IMAGE LOADING / OPTIMIZE IMAGES VRAM USE / OPTIMIZE VIDEO VRAM USAGE / USE FILESYSTEM CACHE switches | `GuiMenu.cpp:1152-1169`; `ST:AsyncImages`, `OptimizeVRAM`, `OptimizeVideo`, `UseFileCache` | none | G | add; ES behavior when off (OptimizeVRAM is report B6) | Performance aids; see report B6 and §21. · Off: ES | `src/core/resources/*`, `src/core/video/*`, `src/core/utils/file_system_util.rs` | **partial**: ASYNC IMAGES, OPTIMIZE VRAM/VIDEO, FILESYSTEM CACHE ported; OptimizeVRAM does not size SVG rasterization by the requester's maximum size (mMaxSize) |
| M19 | THREADED LOADING menu switch (ES key, no menu) | `GuiMenu.cpp:1146-1149` | none | G | default false (ES) | None. · Off: ES | `src/app/guis/gui_menu.rs` | **ported** |
| M20 | DIRECTORY DEPTH TO INDEX (global and per system) | `GuiMenu.cpp:1131-1143`; `ST:IndexDirectoryDepth=0` | none | G | add (0 = unlimited = ES) | On: fewer dirs scanned (saves SD I/O). · Off: ES | `src/app/system_data.rs` | **ported** |
| M21 | QUICK JUMP LETTER (L2/R2 previous/next letter) | `GuiMenu.cpp:1007-1011`; `ST:QuickJumpLetter=false` | none | G | add | None. · Off: none | `src/app/views/gamelist/i_simple_game_list_view.rs` | **ported** |
| M22 | HIDE EMULATIONSTATION WHEN RUNNING A GAME (keep process, hide window) | `GuiMenu.cpp:1019-1025`; `ST:HideWindow`, `HideWindowFullReinit` | SDL window hide | G | add (false) | Keeps textures resident during the game (RAM). On MiSTer the port already releases the framebuffer. · Off: ES deinit | `src/app/file_data.rs`, `src/core/window_impl.rs` | **partial**: HIDE MISTERSTATION row only drops the launch splash: the window is still deinitialized at every launch; HideWindowFullReinit unused |
| M23 | ACCESS GAME OPTIONS WITH NORTH BUTTON | `GuiMenu.cpp:1055-1062`; `ST:GameOptionsAtNorth=false` | none | G | add | None. · Off: none | `src/app/views/gamelist/i_simple_game_list_view.rs` | **ported** |
| M24 | CONTROL EMULATIONSTATION WITH FIRST JOYSTICK ONLY | `Window.cpp:220-232`; `ST:FirstJoystickOnly=false` | needs §19 player assignment | G | add | One compare per input. · Off: none | `src/core/window_impl.rs` | **ported** |
| M25 | ENABLE PUBLIC WEB API ACCESS | `GuiMenu.cpp:797-810`; `ST:PublicWebAccess=false` | §25 | G | add | see §25 | `src/app/guis/gui_menu.rs` | **ported** |
| M26 | GAMELIST VIEW STYLE values come from the theme's views (incl. custom views) [theme] | `GuiMenu.cpp:4150-4186` | theme | G | add (ES list when the theme has no custom views) | None. · Off: ES | `src/app/guis/gui_menu.rs` | **ported** |
| M27 | THEME CONFIGURATION / per-system VIEW CUSTOMIZATION screens; per-theme memory of subset choices (`themesettings/<theme>.cfg`), reset of theme choices on theme change [theme] | `GuiMenu.cpp:3377-4072, 5673-5809` | `<user>/themesettings/<theme>.cfg` | G | add | One small file per theme switch. · Off: none | `src/app/guis/gui_theme_configuration.rs` (new) | **ported** |
| M28 | COMPLETE QUIT MENU (Windows only) | `ST:ShowOnlyExit` | Windows | B | n/a | Windows-only option. | — | **n/a**: Windows-only option (ShowOnlyExit); no Windows target |
| M29 | RETROARCH MENU DRIVER | `SC:global.retroarch.menu_driver` | RetroArch | B | n/a | RetroArch only. | — | **n/a**: RetroArch menu driver, RetroArch only; not offered in MiSTer mode |

## 4. Metadata and gamelists

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| D1 | New metadata keys: `family`, `arcadesystemname`, `lang`, `region`, `tags`, `crc32`, `md5`, `cheevosHash`, `cheevosId`, `id` (attribute), `gametime`, `multidisk`, `emulator`, `core`, `genres` (ids, in memory), media `fanart`, `titleshot`, `manual`, `magazine`, `map`, `bezel`, `boxback`, `cartridge`, `boxart`, `wheel`, `mix`, plus `<scrap name date/>` | `MetaData.cpp:30-101, 162-180` | `gamelist.xml` child elements | G | add (written only when set) | Lean: sparse storage (Batocera keeps an index byte per key plus a vector of set values), so unset keys cost ~0; with ES's map a set key costs ~40-80 B. · Off: nothing stored | `src/app/meta_data.rs`, `src/app/gamelist.rs` | **ported** |
| D2 | `players` as a range ("1-4", "2+") and empty defaults for developer/publisher/genre | `MetaData.cpp:83`, `FileData.cpp:2087-2111` | `<players>` | G | keep ES types and "unknown" defaults; parse ranges only where filters/collections need them | Trivial. · Off: ES | `src/app/meta_data.rs`, `src/app/file_filter_index.rs` | **ported** |
| D3 | Folder metadata accepts the full key set | `MetaData.cpp` (`visibleForFolder`) | `<folder>` | G | add (ES folder table kept; extra keys only if set) | None. · Off: ES | `src/app/meta_data.rs` | **ported** |
| D4 | Unknown gamelist elements and attributes survive a rewrite | `MetaData.cpp:190-243, 320-327` | any tag | G | ES bug fix (report A4) | Memory only for entries that have unknown tags. · n/a | `src/app/gamelist.rs`, `src/app/meta_data.rs` | **ported** |
| D5 | `<hash>` migrated to `crc32` | `MetaData.cpp:271-279` | | G | add | Trivial. | `src/app/meta_data.rs` | **ported** |
| D6 | Genre ids and a localized hierarchical genre tree (151 genres, parent/child, names in 6 languages); GENRES multi-select in the editor | `Genres.cpp`, `resources/genres.xml` (38 KB), `Gamelist.cpp:228`, `GuiMetaDataEd.cpp:~155, ~445` | bundled XML (MIT) | G | add (ES free-text genre row kept; GENRES is an extra row) | On: parse 38 KB once (~5 ms), a map lookup per game at load (~1 µs), ~40 B/game. · Off: lazy-once, only when a genre filter/collection/editor row is used | `src/app/genres.rs` (new), `src/app/gamelist.rs`, `src/app/guis/gui_meta_data_ed.rs` | **ported** |
| D7 | User tags (FINISHED, IN PROGRESS, DROPPED, ON HOLD, SLOW, NOT WORKING, BUGGY, LIKED, DISLIKED) with icons; TAGS editor row, filter, list icons | `FileTag.cpp:1-48` | `<tags>` comma list | G | add | None unless set. · Off: none | `src/app/file_tag.rs` (new), `src/app/guis/gui_meta_data_ed.rs` | **ported** |
| D8 | Language/region detection from file-name tags (`(USA)`, `[J]`, `_E_`), with per-system defaults | `LangParser.cpp:144-200`, `FileData.cpp:1568-1580` | none | G | add; lean: in memory, never marks the gamelist dirty (Batocera rewrites every gamelist) | ~2-5 µs per name when an index or flag is first needed. · Off: never computed | `src/app/lang_parser.rs` (new), `src/app/file_data.rs` | **partial**: Detection runs only for region flags and REDETECT; the LANGUAGE and REGION filters index stored metadata only (Batocera detects from file names at index time) |
| D9 | Per-game emulator/core override | `FileData.cpp:1439-1534` | `SC:<sys>["<rom>"].emulator/.core` (port: `es_settings.cfg`, or `gamelist.xml` like Batocera's Windows build) | G | add | None. · Off: ES `<command>` | `src/app/file_data.rs` | **ported** |
| D10 | Play time per game (`gametime`, sessions of 10 s or more), GAME TIME sort, display in the detail view [theme] | `FileData.cpp:785-799`, `FileSorts.cpp:65-66` | `<gametime>` seconds | G | add (written only after a played session) | Two clock reads per launch. On MiSTer the launcher already waits for `CORENAME=MENU`, so the duration is known. · Off: none | `src/app/file_data.rs`, `src/app/mister/launcher.rs`, `src/app/file_sorts.rs` | **ported** |
| D11 | Content hashes (`crc32`, `md5`) cached in metadata; developer tool FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS | `FileData.cpp:1605-1670`, `ThreadedHasher.cpp` | `utils/ZipFile` (zip inner file); pure-Rust `md-5`, `crc32fast`, `miniz_oxide` | G | add | Reads whole ROMs: ~6 s per 128 MB on SD. · Off: never at startup; explicit action or scraper option only | `src/app/hasher.rs` (new) | **ported** |
| D12 | Extended local art: `videos/` folder, `<name>.png/.jpg` without suffix, a `.png` ROM as its own image; found paths cached in metadata | `FileData.cpp:168-235, 332-427`; `ST:LocalArt` | up to ~6 stats per media lookup | G | under ES's `LocalArt` (false) | On: stats at list/view time (cache per game). · Off: ES | `src/app/file_data.rs` | **ported** |
| D13 | Crash-safe per-game recovery journal: each change writes one small XML; replayed at load if the main gamelist size matches; cleared after a full save | `Gamelist.cpp:150-160, 242-346, 486-489` | `~/.emulationstation/recovery/<sys>/<rel>.xml` | G | setting `GamelistJournal=false` (ES modes kept) | One small SD write per change; one `stat` per system at boot (lean: one `readdir` of `recovery/` at boot, not one per system). · Off: none | `src/app/gamelist.rs` | **ported** |
| D14 | Gamelist lookup and write next to the ROMs first | `SystemData.cpp:1402-1418` | `<rompath>/gamelist.xml` | G | setting `GamelistLocation=es` | One extra `stat` per system at boot when on. · Off: ES | `src/app/system_data.rs` | **ported** |
| D15 | Dot-files listed in a gamelist are forced hidden | `Gamelist.cpp:225-226` | | G | setting (off) | None. · Off: ES | `src/app/gamelist.rs` | **ported** |
| D16 | Pack gamelists: drop entries and media references whose file is gone, keep `gamelist.xml.old` | `Gamelist.cpp:527-638` | | G | add (explicit) | One recursive listing per system when run. · gate-open | `src/app/gamelist.rs` | **ported** |
| D17 | CLEAN GAMELISTS & REMOVE UNUSED MEDIA: removes missing entries, relinks media by naming convention, adds missing ROMs, **deletes** unreferenced media | `Gamelist.cpp:640-857` | `images/`, `videos/`, `manuals/`, `downloaded_*`, `media/` | G | add (explicit, confirmation) | Full walk + many stats per system, once. · gate-open | `src/app/gamelist.rs`, `src/app/guis/gui_menu.rs` | **ported** |
| D18 | RESET GAMELISTS USAGE DATA (gametime, playcount, lastplayed) | `Gamelist.cpp:492-525` | | G | add | One pass + rewrite when run. · gate-open | `src/app/gamelist.rs` | **ported** |
| D19 | UPDATE GAMELISTS: rescan and reload all systems from the UI (fires `update-gamelists`) | `GuiMenu.cpp:3233-3265`, `ViewController.cpp:1390-1458` | | G | add | Same as startup load. · gate-open | `src/app/views/view_controller.rs`, `src/app/guis/gui_menu.rs` | **ported** |
| D20 | PARSE GAMELISTS ONLY menu switch (ES key) | `GuiMenu.cpp:981-985` | | G | add | None. | `src/app/guis/gui_menu.rs` | **ported** |
| D21 | REDETECT ALL GAMES' LANG/REGION (persists D8) and RESET FILE EXTENSIONS (clears D24 keys) | `GuiMenu.cpp:891-917` | | G | add | One pass when run. · gate-open | `src/app/guis/gui_menu.rs` | **ported** |
| D22 | SAVE METADATA ON EXIT switch | `GuiMenu.cpp:975-979`; `ST:SaveGamelistsOnExit` | | G | keep ES's `SaveGamelistsMode` (on exit / always / never) and expose it | None. | `src/app/guis/gui_menu.rs` | **ported** |

## 5. `es_systems.cfg` and the system model

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| D23 | `<manufacturer>`, `<release>` (year), `<hardware>` system tags, used for system sorting, navigation bar and theme variables [theme] | `SystemData.cpp:1140-1143, 1614-1630` | `es_systems.cfg` | G | add | None. | `src/app/system_data.rs` | **ported** |
| D24 | Per-system hidden file extensions (FILE EXTENSIONS in view customization) | `FileData.cpp:1063-1100`; `ST:<sys>.HiddenExt` | | G | add | One compare per item per list build. · Off: key absent | `src/app/file_data.rs`, `src/app/system_data.rs` | **ported** |
| D25 | System groups: `<group>` makes child systems folders of a group system (virtual if undefined), with generated description and logo; ungroup per system; hide single-system groups | `SystemData.cpp:472-648`; `ST:<sys>.ungroup`, `HideUniqueGroups=true` | `es_systems.cfg` | G | add (only with `<group>`) | One folder object per child. · gate-file (no `<group>` → no code path) | `src/app/system_data.rs`, `src/app/views/view_controller.rs` | **ported** |
| D26 | `es_systems_custom.cfg` override and `es_systems_*.cfg` overlays that replace or append systems | `SystemData.cpp:808-871, 1333-1348` | extra XML files | G | add | One `readdir` of `~/.emulationstation` at boot (lean: glob only the ES home). · Off: files absent | `src/app/system_data.rs` | **ported** |
| D27 | Extension lists with commas, matched case-insensitively | `SystemData.cpp:1145-1152` | | G | setting `CaseInsensitiveExtensions=false` | None. · Off: ES | `src/app/system_data.rs` | **ported** |
| D28 | HIDDEN SYSTEMS (systems displayed multi-select), show their games in collections | `SystemData.cpp:89-90`, `GuiCollectionSystemsOptions.cpp:24-70`; `ST:HiddenSystems`, `HiddenSystemsShowGames` | | G | add | Lean: skip the scan of hidden systems unless their games feed collections (Batocera still scans them). · Off: empty | `src/app/system_data.rs`, `src/app/guis/gui_collection_systems_options.rs` | **ported** |
| D29 | SHOW EMPTY SYSTEMS (Full mode) | `ST:LoadEmptySystems=false` | | G | add | Empty systems' views built lazily. · Off: ES | `src/app/system_data.rs` | **ported** |
| D30 | Scanner skips media folders (`images`, `videos`, `manuals`, `media`, `downloaded_*`, dot-folders...) | `SystemData.cpp:381-416` | | G | setting `SkipMediaFolders=false` (required when media are stored in ROM folders, §18) | Saves I/O when on. · Off: ES | `src/app/system_data.rs` | **ported** |
| D31 | Per-system statistics (visible/total, favorites, hidden, plays, played, play time, most played, last played) as theme bindings [theme] | `SystemData.cpp:1486-1565, 2257-2326` | | G | add | One pass per system, cached until invalidated. · lazy-once (only if the theme asks) | `src/app/system_data.rs` | **ported** |
| D32 | Extended platform list and a table of 62 arcade boards | `PlatformId.cpp:9-300` | | G | add | Static tables. | `src/app/platform_id.rs` | **ported** |
| D33 | Merged arcade ROM database: display names, BIOS/device hiding, vertical flag | `MameNames.cpp:~40-95`, `resources/arcaderoms.xml` (3.5 MB, 53k entries) | bundled XML | G | add as an alternative data file; ES's `mamenames.xml`/`mamebioses.xml`/`mamedevices.xml` stay the default | Parse peak ~12-15 MB, resident ~6-8 MB (like ES's files). · lazy-once, arcade systems only (Batocera loads it for any system) | `src/core/mame_names.rs` | **ported** |
| D34 | Lightgun/wheel/trackball/spinner game database (2,952 games) feeding icons, filters, collections and launch flags | `MameNames.cpp:~97-245`, `resources/gamesdb.xml` (211 KB) | bundled XML | G | add | Lean: compact pre-built table (~100 KB) and one lookup per game cached; Batocera substring-scans per evaluation. · lazy-once | `src/core/mame_names.rs`, `src/app/file_data.rs` | **ported** |
| D35 | "imageviewer" pseudo-system whose items are images/videos/PDFs opened in the viewers | `SystemData.cpp:1160-1176`, `ViewController.cpp:546-571` | | G | add (only if declared) | gate-file | `src/app/system_data.rs`, §17 | **ported** |
| D36 | Batocera-only scan hardcodes (wiiu `content/meta`, vpinball `roms`) | `SystemData.cpp:381-416` | | B | n/a | Emulator-specific folder layouts with no MiSTer or generic meaning. | — | **n/a**: Batocera-only hard-coded scan folders (wiiu content/meta, vpinball roms) with no MiSTer or generic meaning |

## 6. Collections and system list

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| C1 | New automatic collections: 2 players, 4 players, never played, arcade (all arcade-platform games), vertical, lightgun, wheel, trackball, spinner | `CollectionSystemManager.cpp:34-115, 976-1100` | theme folders `auto-*` [theme] | G | add (enabled through ES's `CollectionSystemsAuto`, default "") | One pass over all games + one entry (~150-250 B; lean: share metadata, report B10) per member, per enabled collection. · Off: not populated | `src/app/collection_system_manager.rs` | **ported** |
| C2 | Automatic collection "retroachievements" (games with a cheevos id) | same, `:45, :1039` | needs §16 | G | add | As C1. · Off: not populated | `src/app/collection_system_manager.rs` | **ported** |
| C3 | One automatic collection per top-level genre (grouped under PER GENRE, hidden when empty) | `:63-96` | needs D6 | G | add | As C1 per genre. · Off: not populated | `src/app/collection_system_manager.rs` | **ported** |
| C4 | One automatic collection per arcade board (CPS1, CPS2, Neo Geo, Naomi...) from `arcadesystemname` | `:99-111` | needs D1 (scraped) | G | add | As C1. · Off: not populated | `src/app/collection_system_manager.rs` | **ported** |
| C5 | Dynamic collections: a saved filter (systems, text, genre, family, players, publisher/developer, rating, year, favorites, kid, played, lang, region, cheevos, vertical, lightgun, wheel, trackball, spinner, has/missing media, tag) evaluated over all games; create from the collection settings or from the current filters | `FileFilterIndex.cpp:1142-1320`, `GuiGamelistOptions.cpp:603-660` | `~/.emulationstation/collections/<name>.xcc` (XML `<filter>`) | G | add | One pass per dynamic collection; lean: evaluate over the systems directly instead of materializing "all games". · Off: no `.xcc`, nothing | `src/app/collection_system_manager.rs`, `src/app/file_filter_index.rs`, `src/app/guis/gui_gamelist_filter.rs` | **ported** |
| C6 | Custom collection files with paths relative to the ROM root, `#` comments | `:333-360, 1167-1190` | `custom-<name>.cfg` | G | read both forms; keep writing ES's absolute paths unless `PortableCollections=true` | None. | `src/app/collection_system_manager.rs` | **ported** |
| C7 | Add to / remove from favorites and any custom collection from the game menu, with a toast | `GuiGameOptions.cpp:286-363`, `CollectionSystemManager.cpp:671-760` | | G | add (ES's Y edit mode kept) | None. | `src/app/guis/gui_game_options.rs` (new) | **ported** |
| C8 | Delete a custom or dynamic collection | `:1605-1631`, `GuiGamelistOptions.cpp:663` | removes the file and the `CollectionSystemsCustom` entry | G | add | None. | `src/app/collection_system_manager.rs` | **ported** |
| C9 | Group custom collections: three states (unthemed only, never, always) | `ST:UseCustomCollectionsSystemEx` | | G | add; "" behaves like ES's `UseCustomCollectionsSystem=true` | None. | `src/app/collection_system_manager.rs` | **ported** |
| C10 | "Create from theme": collections the theme declares in `collections.info` [theme] | `:1371-1381` | theme file | G | add | One small read when the menu opens. · gate-open | `src/app/guis/gui_collection_systems_options.rs` | **ported** |
| C11 | SORT SYSTEMS: alphabetical, manufacturer, hardware, hardware+year, subgroup, release date; collections last | `:172-310, 398-466`; `ST:SortSystems` | needs D23 | G | default `""` (ES order, and ES's `SortAllSystems` kept) | One sort at load. · Off: ES | `src/app/collection_system_manager.rs`, `src/app/system_data.rs` | **ported** |
| C12 | START ON SYSTEM gains "last system"; START ON GAMELIST | `ViewController.cpp:59-125`; `ST:StartupSystem`, `LastSystem`, `StartupOnGameList` | `LastSystem` written at exit | G | default `""` (ES) | One setting write at exit when on. · Off: ES | `src/app/views/view_controller.rs` | **ported** |
| C13 | Collection settings screen reorganized (automatic / per genre / arcade boards, editable vs dynamic, grouped systems, systems displayed, show empty systems...) | `GuiCollectionSystemsOptions.cpp` | | G | add entries; ES options kept (random collection, parenthesis, double press, screensaver collection, sort all) | gate-open | `src/app/guis/gui_collection_systems_options.rs` | **ported** |

## 7. Sorting, filtering and search

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| F1 | New sorts: file creation date, game time, system + release year, release year + system (asc/desc), with icons | `FileSorts.cpp:42-74` | | G | add | Lean: dates read once per file before sorting (Batocera stats twice per comparison). · Off: not selected | `src/app/file_sorts.rs` | **ported** |
| F2 | Sort remembered per system | `SystemData.cpp:81, 1681-1685`; `ST:<sys>.sort` | | G | setting `RememberSortPerSystem=false` | One setting per system. · Off: ES (session only) | `src/app/system_data.rs`, `src/app/guis/gui_gamelist_options.rs` | **ported** |
| F3 | Unicode-aware case-folding compare and search folding (accents, CJK) | `StringUtil.cpp:666` | | G | setting `UnicodeSort=false` (changes order) | ~2x the cost of a byte compare. · Off: ES | `src/core/utils/string_util.rs` | **ported** |
| F4 | SHOW FAVORITES ON TOP (global and per system) | `FileData.cpp:1166-1176`; `ST:FavoritesFirst=false` | | G | add | One partition per sort. · Off: ES | `src/app/file_data.rs` | **ported**: global SHOW FAVORITES ON TOP row in every mode: Batocera's GAMELIST OPTIONS and ICONS rows end USER INTERFACE SETTINGS on a Batocera installation and ES's UI SETTINGS elsewhere (RetroPie, MiSTer), see the [menu notes](../../porting/app-guis-menu.md); per system in VIEW CUSTOMIZATION |
| F5 | SHOW FOLDERS FIRST | `ST:ShowFoldersFirst` | | G | default false (ES sorts folders with games) | As F4. | `src/app/file_data.rs` | **ported**: SHOW FOLDERS FIRST row in every mode: Batocera's GAMELIST OPTIONS and ICONS rows end USER INTERFACE SETTINGS on a Batocera installation and ES's UI SETTINGS elsewhere (RetroPie, MiSTer), see the [menu notes](../../porting/app-guis-menu.md) (global only, as Batocera) |
| F6 | Text filter in a game list (Y, or FILTER GAMES BY TEXT): case-insensitive substring, `a,b` = OR, pinyin match for Chinese | `ISimpleGameListView.cpp:262-266, 441-469`, `FileFilterIndex.cpp:645-705` | needs the OSK (P6) on pads | G | add (button per §8) | O(n) per apply, not per frame. · Off: none | `src/app/file_filter_index.rs`, `src/app/views/gamelist/i_simple_game_list_view.rs` | **ported** |
| F7 | Global quick search from the system view (filters the "all" collection) | `SystemView.cpp:336-387` | | G | add (button per §8) | Lean: search the systems directly when "all" is not enabled instead of building it. · Off: none | `src/app/views/system_view.rs`, `src/app/collection_system_manager.rs` | **ported** |
| F8 | FIND SIMILAR GAMES: relevance search (exact, prefix, substring, words, Jaro-Winkler) in a temporary list | `GuiGameOptions.cpp:205-228`, `FileFilterIndex.cpp:557-800`, `ViewController.cpp:845-860` | | G | add | O(n) string work once (~50-100 ms for 20k games). · gate-open | `src/app/file_filter_index.rs`, `src/app/views/view_controller.rs` | **ported** |
| F9 | New filter dimensions: family, tag, language, region, year, players (ranges), rating stars, already played, has achievements, vertical, lightgun, wheel, trackball, spinner, has/missing media per type; hierarchical genre (Batocera's normalized genre ids by default, per the owner's [decision](../decisions.md) "Remaining Batocera features"; gamelists unchanged) | `FileFilterIndex.cpp:26-50, 203-445, 760-845` | needs D1, D6-D8, D34 | G | add (ES dimensions kept, incl. hidden) | Index built lazily (Batocera; ES builds at boot). Lean: media existence cached per game. · Off: dimension not indexed until opened | `src/app/file_filter_index.rs`, `src/app/guis/gui_gamelist_filter.rs` | **ported** |
| F10 | Favorites-only toggle (long Select) | `ISimpleGameListView.cpp:139-158` | | G | add (button per §8) | One filter apply. | `src/app/views/gamelist/i_simple_game_list_view.rs` | **ported** |
| F11 | Active filter summary row and `{system:filter}` bindings [theme] | `FileFilterIndex.cpp:1365-1412` | | G | add | None. | `src/app/guis/gui_gamelist_options.rs` | **ported** |
| F12 | ENABLE GAME FILTERING menu switch (ES's `ForceDisableFilters`) | `GuiMenu.cpp:966-973` | | G | add | None. | `src/app/guis/gui_menu.rs` | **ported** |
| F13 | Hidden games hidden in all modes unless SHOW HIDDEN FILES (global and per system) | `FileData.cpp:1040-1060, 1212-1240` | | G | setting `HideHiddenGamesInFullMode=false` | None. · Off: ES | `src/app/file_data.rs`, `src/app/file_filter_index.rs` | **ported** |

## 8. Navigation and buttons

Batocera remaps the game list buttons. The port keeps ES's map and offers
Batocera's as `GamelistButtonLayout=es|batocera` (default `es`). Long
presses on buttons ES leaves unused (long A, long Select, L3, L2/R2) can be
offered in the ES layout too, each behind its own switch.

| Input | Batocera | RetroPie |
|---|---|---|
| A short / long | launch / game menu (G-1) | launch / — |
| X short / long | save states or game menu / toggle favorite | random game / — |
| Y short / long | text search / random game | favorite or collection edit / — |
| Select short / long | game list options / favorites-only | options / — |
| L3, R3 | save states, next song | — |
| L2/R2 | previous/next system or letter | — |
| Right stick | system volume | — |

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| N1 | Batocera game list button layout (table above) | `ISimpleGameListView.cpp:176-330, 681-727` | needs A10 | G | `GamelistButtonLayout=es` | A per-frame check only while a button is held. · Off: ES | `src/app/views/gamelist/i_simple_game_list_view.rs` | **ported** |
| N2 | Long-press A opens the game menu | `:181-213` | needs G-1 | G | setting (off) | As N1. | same | **ported** |
| N3 | Jump-to-letter offered under any sort (switches to name sort), Unicode/Hangul initials, display name instead of sortname | `GuiGamelistOptions.cpp:92-145, 505-555` | | G | ES logic kept; Unicode letter set behind F3 | None. | `src/app/guis/gui_gamelist_options.rs` | **ported** |
| N4 | Random game among the displayed entries (menu entry, long Y) | `GuiGamelistOptions.cpp:83-90`, `ISimpleGameListView.cpp:471-481` | | G | add menu entry; button per N1 | None. | same + `i_simple_game_list_view.rs` | **ported** |
| N5 | System view: L2/R2 by one, quick select jumps by manufacturer/hardware group, B opens a side navigation bar (letter / manufacturer / hardware / decade) | `SystemView.cpp:282-334, 376-608` | needs D23, C11 | G | add (B does nothing in ES's system view) | gate-open for the bar. | `src/app/views/system_view.rs` | **ported** |
| N6 | Random system only among visible game systems | `SystemData.cpp:1457-1472` | | G | ES bug fix candidate (random could land on a hidden/empty system) | None. | `src/app/system_data.rs` | **ported** |
| N7 | F5 reloads resources, themes and views | `ViewController.cpp:920-933` | | G | setting `F5Reload=false` (ES: Ctrl-R in debug) | None. | `src/app/views/view_controller.rs` | **ported** |
| N8 | Back from a grouped child system returns to the group; collection folders reopen inside the bundle | `ViewController.cpp:233-345`, `ISimpleGameListView.cpp:216-252` | part of D25 | G | add (only with groups) | None. | `src/app/views/view_controller.rs` | **ported** |
| N9 | Right stick changes the system volume, R3/L3 skip to the next song | `ViewController.cpp:894-970`; `ST:RightStickVolume=true` | needs §20 | G | default false | None. · Off: none | `src/app/views/view_controller.rs` | **ported** |
| N10 | Theme/mouse actions on elements (launch, search, favorite, random, video, manual, map, savestates, cheevos) [theme] | `ISimpleGameListView.cpp:740-854`, `SystemView.cpp:1574-1633` | | G | add (theme opt-in) | None. | `src/app/views/*` | **ported** |

## 9. Game list views and display

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| V1 | "gamecarousel" game list view (carousel of game images + detail panel) [theme] | `CarouselGameListView.cpp`, `CarouselComponent.cpp` | theme view | G | add (only if the theme defines it); done | Like the system carousel: items made lazily around the cursor (dropped beyond 16), images loaded in the background. · Off: not built | `src/app/views/gamelist/carousel_game_list_view.rs`, `src/core/components/carousel_component.rs`, see [views notes](../../porting/batocera-views.md) | **ported** |
| V2 | View style and grid size per system (`<sys>.defaultView`, `<sys>.gridSize`, `DefaultGridSize` 1x1-7x7) | `GuiGamelistOptions.cpp:27-36, 202-235` | | G | add | None. | `src/app/views/view_controller.rs`, `src/app/guis/gui_gamelist_options.rs` | **ported** |
| V3 | Automatic view selection honors the theme's default and custom views [theme] | `ViewController.cpp:718-830` | | G | add (ES heuristic when the theme says nothing) | Same scan as ES. | `src/app/views/view_controller.rs` | **ported** |
| V4 | Name decorations: favorite star glyph, folder glyph, region flag, tag icons, gun/wheel/trackball/spinner/cheevos/savestate/manual icons, sort annotations (`[genre]`, `[year]`, rating stars, `[hh:mm:ss]`...) | `GameNameFormatter.cpp:1-269`; `ST:ShowFlags`, `ShowTags`, `Show*IconOnGames`, `ShowCheevosIcon`, `ShowSaveStates`, `ShowManualIcon` (+ per system) | icon font; flag-icons SVGs (MIT) | G | done with Batocera's defaults for `batocera` themes; a RetroPie theme keeps ES's names and takes only the decorations Batocera leaves off by default (region flag, tags, save state, manual), when turned on (owner decision) | Per list populate: string building, ~10-50 ms for 5k entries on the A9; nothing per frame; one flag image per flag shown. · Off: ES text path, icon fonts not loaded | `src/app/views/gamelist/game_name_formatter.rs`, `src/app/components/text_list_component.rs`, see [views notes](../../porting/batocera-views.md) | **ported**: decorations drawn; global SHOW TAGS ICONS, SHOW REGION FLAG and icon switches in every mode: Batocera's GAMELIST OPTIONS and ICONS rows end USER INTERFACE SETTINGS on a Batocera installation and ES's UI SETTINGS elsewhere (RetroPie, MiSTer), see the [menu notes](../../porting/app-guis-menu.md) (SHOW TAGS ICONS shows what applies with a RetroPie theme), per system in VIEW CUSTOMIZATION |
| V5 | SHOW FILENAMES INSTEAD (global and per system) | `SystemData.cpp:2085-2099`; `ST:ShowFilenames` | | G | add | None. | `src/app/file_data.rs` | **ported**: global SHOW FILENAMES INSTEAD row in every mode: Batocera's GAMELIST OPTIONS and ICONS rows end USER INTERFACE SETTINGS on a Batocera installation and ES's UI SETTINGS elsewhere (RetroPie, MiSTer), see the [menu notes](../../porting/app-guis-menu.md); per system in VIEW CUSTOMIZATION |
| V6 | Folder modes: always / never (flatten) / only folders with several games | `FileData.cpp:1071-1132, 1212-1250`; `ST:FolderViewMode` | | G | default `always` (ES) | "never": recursive listing per build; lean: cache the flattened list per system. · Off: ES | `src/app/file_data.rs` | **ported**: global SHOW FOLDERS row in every mode: Batocera's GAMELIST OPTIONS and ICONS rows end USER INTERFACE SETTINGS on a Batocera installation and ES's UI SETTINGS elsewhere (RetroPie, MiSTer), see the [menu notes](../../porting/app-guis-menu.md); per system in VIEW CUSTOMIZATION |
| V7 | ".." parent-folder entry ("Back to X") | `ISimpleGameListView.cpp:856-895`; `ST:ShowParentFolder` | | G | default false | None. | `src/app/views/gamelist/basic_game_list_view.rs` | **ported**: global SHOW '..' PARENT FOLDER row in every mode: Batocera's GAMELIST OPTIONS and ICONS rows end USER INTERFACE SETTINGS on a Batocera installation and ES's UI SETTINGS elsewhere (RetroPie, MiSTer), see the [menu notes](../../porting/app-guis-menu.md); per system in VIEW CUSTOMIZATION |
| V8 | Folder breadcrumb text ("A > B > C") [theme] | `FileData.cpp:87-116` | | G | add (theme opt-in) | None. | `src/app/views/gamelist/i_simple_game_list_view.rs` | **ported** |
| V9 | Folder preview: "This folder contains N games, including..." and a thumbnail mosaic when a folder has no description | `DetailedContainer.cpp:653-780` | | G | setting `FolderPreview=false` | Child list + thumbnails per cursor move onto a folder. · Off: ES | `src/app/views/gamelist/detailed_game_list_view.rs` | **ported** |
| V10 | Per-game theme overlay files (`<extras>/<rom>.xml`, `<crc32>.xml`) [theme] | `DetailedContainer.cpp:780-835` | | G | add (theme opt-in) | Up to 4 stats per cursor change; lean: one `readdir` of the extras folder per system. · Off: theme without extras | `src/app/views/gamelist/detailed_game_list_view.rs` | **ported** |
| V11 | System info text counts filtered visible games ("N GAMES" / "N COLLECTIONS") | `SystemView.cpp:700-730` | | G | keep ES text; counts option `SystemInfoCountsVisible=false` | None. | `src/app/views/system_view.rs` | **partial**: Displayed (filtered) game count done; Batocera's collection and item variants of the info text and the theme's systemInfoCountOnly (parsed, never read) missing |
| V12 | New detailed-view elements (`md_flag`, `md_gametime`, `md_fanart`, `md_manual`, `md_cheevos`...) and `{game:}` / `{system:}` / `{random:}` bindings [theme] | `DetailedContainer.cpp:45-515`, `SystemRandomPlaylist.cpp` | | G | add (theme opt-in) | Only for elements the theme uses. | theme-format inventory | **partial**: md_* elements and game/system/random bindings done; {global:cheevos} and {global:cheevosUser} always false/empty, {global:ip} unresolved |
| V13 | Folder-level system view counts and grouped-system logos | `SystemData.cpp:578-616` | part of D25 | G | add | None. | `src/app/system_data.rs` | **ported** |
| V14 | Directory listing cache warmed when a system is focused (makes D12, F9, V10 affordable) | `FileSystemUtil.cpp ~1700-1800`; `ST:UseFileCache` | RAM ∝ listings | G | add (internal) | One `readdir` per media folder per system focus; RAM ~50-100 B per entry. · Off: not built | `src/core/utils/file_system_util.rs` | **ported** |

## 10. Game menu, metadata editor, multi-disc

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| G-1 | Per-game menu: GAME MEDIA (manual, magazine, map, full-screen video, all media, achievements), GAME (save states or launch, netplay, find similar, delete), NFC/Zaparoo, COLLECTIONS, OPTIONS (scrape, pad-to-key, advanced game options, edit metadata); marquee as title | `GuiGameOptions.cpp:32-468` | entries appear only when their feature is available | G | add (opened per §8; ES's metadata entry stays in the list options) | One `stat` per media path on open. · gate-open | `src/app/guis/gui_game_options.rs` (new) | **ported** |
| G-2 | Metadata editor: file-browser rows for media paths, copy of outside files next to the gamelist, GENRES/TAGS/emulator/core rows, keeps favorite/hidden/empty media on scrape | `GuiMetaDataEd.cpp` | needs A9, D6, D7, D9 | G | add rows; ES rows kept | gate-open | `src/app/guis/gui_meta_data_ed.rs` | **ported** |
| G-3 | Delete game also deletes multi-disc members and directory games | `FileData.cpp:963-992` | | G | ES deletion kept (with ES's shared-media check, which Batocera dropped); members behind `DeleteMultiDiskContent=false` | One `unlink` per file. | `src/app/views/gamelist/basic_game_list_view.rs`, `src/app/file_data.rs` | **ported** |
| G-4 | Game list options regrouped (NAVIGATION, COLLECTION, VIEW OPTIONS, OPTIONS) with text filter, reset filters, random game, view customization, advanced system options | `GuiGamelistOptions.cpp:38-280` | | G | add entries; ES entries kept (system screensaver, collection edit, new random games, metadata edit) | gate-open | `src/app/guis/gui_gamelist_options.rs` | **ported** |
| G-5 | Hide multi-disc members: files referenced by `.cue`/`.ccd`/`.gdi`/`.m3u` are removed from the list; empty folders removed; result cached in `<multidisk>` with the file mtime | `SystemData.cpp:178-293`, `FileData.cpp:816-961`; `ST:RemoveMultiDiskContent` | reads each sheet once | G | default false | First scan: one read per sheet (KB each); then one `stat` per sheet per boot. Lean: keep the cache in memory/journal rather than marking every gamelist dirty. · Off: no read, no stat | `src/app/system_data.rs`, `src/app/file_data.rs` | **ported** |
| G-6 | Multi-disc aware hashing (hash the first referenced file of an `.m3u`) | `ScreenScraper.cpp:262-302` | needs G-5 | G | add | As D11. | `src/app/hasher.rs` (new) | **ported** |
| G-7 | SCRAPE entry directly in the game menu (scrape one game or folder, merge and save at once) | `GuiGameOptions.cpp:366-394` | §18 | G | add | One scrape. · gate-open | `src/app/guis/gui_game_options.rs` | **ported** |

## 11. UI modes

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| U1 | UNLOCK USER INTERFACE MODE menu entry (passkey popup), in addition to ES's in-view listener | `GuiMenu.cpp:390-396` | | G | add (ES listener kept; ES passkey `uuddlrlrba`) | None. | `src/app/views/ui_mode_controller.rs`, `src/app/guis/gui_menu.rs` | **ported** |
| U2 | Kid mode: long X opens save states; theme `md_kidgame` [theme] | `ISimpleGameListView.cpp:202-212` | | G | with N1 | None. | `src/app/views/gamelist/i_simple_game_list_view.rs` | **ported** |
| U3 | "Basic" UI mode (exists in code, hidden in the list) | `UIModeController.h:52` | | G | add only if the user wants it (open question) | None. | `src/app/views/ui_mode_controller.rs` | **n/a**: Basic UI mode not added, by the owner's decision (decisions.md, "Batocera features") |

## 12. Emulators, options and launching

On MiSTer, an "emulator" maps naturally to a launch method and a "core" to
an alternative core (RBF/MRA variant, e.g. NES vs NES_YC). The value
delivery is the main design question: Batocera's ES only stores option
values; its external `configgen` turns them into emulator configuration.

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| E1 | Several emulators and cores per system with per-emulator/per-core `command`, `default="true"`, `incompatible_extensions` | `SystemData.cpp:1217-1281, 1876-2009` | `<emulators><emulator name command><cores><core default netplay command>` in `es_systems.cfg` | G | add (a system without `<emulators>` is ES) | Parsed with `es_systems.cfg`. · gate-file | `src/app/system_data.rs`, `src/app/mister/spec.rs` | **ported** |
| E2 | Per-system emulator/core choice (EMULATOR SETTINGS menu) and per-game override (D9) | `GuiMenu.cpp:3267-3375`; `<sys>.emulator`, `<sys>.core` | | G | add | None. | `src/app/guis/gui_emulator_settings.rs` (new) | **ported** |
| E3 | Warning before launching a file type the selected emulator/core cannot read | `FileData.cpp:1766-1795`, `ViewController.cpp:474-489` | `incompatible_extensions` | G | add (only with the attribute) | One string compare per launch. | `src/app/views/view_controller.rs` | **ported** |
| E4 | `es_features.cfg`: declarative catalog of options per emulator/core/system (switch, slider, list, text, file pickers, submenus, groups, order, `requires`), with `es_features_*.cfg` overlays | `CustomFeatures.cpp:94-549`[^batocera-features] | XML, ~1 MB in Batocera | G | gate-file: no file → no option menus (Batocera shows RetroArch options everywhere when absent) | Lean: parse when an options menu first opens, share definitions by index; Batocera parses at startup and copies lists per emulator/core/system. · Off: one `stat` when a menu could show options | `src/app/custom_features.rs` (new) | **ported** |
| E5 | ADVANCED SYSTEM OPTIONS / ADVANCED GAME OPTIONS / GAME SETTINGS (global defaults): generated from E4, with the inherited value shown ("Current setting: X") | `GuiMenu.cpp:2373-2869, 4972-5485` | values `global.<k>`, `<sys>.<k>`, `<sys>["<rom>"].<k>` (A1) | G | add | gate-open | `src/app/guis/gui_system_options.rs` (new) | **ported** |
| E6 | Delivery of option values to the launch (Batocera: `configgen` reads `batocera.conf`) | n/a in ES | proposal: `%OPTION:key%` tags, environment variables, or a per-launch conf file; on MiSTer, MGL attributes or MiSTer.ini `[core]` sections (to verify) | G/S | add | One small write per launch when used. · Off: none | `src/app/file_data.rs`, `src/app/mister/mgl.rs` | **untested on hardware**: %OPTION:key% and %RETROARCHCONFIG% tested on PC; the MiSTer MGL core choice and mister. options only unit-tested, never tried on a DE10-Nano |
| E7 | Extended launch tags: `%SYSTEM%`, `%EMULATOR%`, `%CORE%`, `%HOME%`, `%GAMENAME%`, `%SYSTEMNAME%`, `%GAMEINFOXML%` (writes the game as a one-entry gamelist), `%CONTROLLERSCONFIG%` (per-player index/guid/name/buttons/hats/axes and gun/wheel flags) | `FileData.cpp:488-661`, `InputManager.cpp:1465-1497` | `/tmp/game.xml`, `/tmp/es_input_players.cfg` | G | add (tags absent from ES commands expand to nothing new); Batocera's implicit appends (`-monitor`, `-emulator/-core`, save-state args) never added to ES commands | Files written only when the tag is present. · Off: none | `src/app/file_data.rs` | **ported** |
| E8 | Launch error popup for exit codes 200-300 with messages (emulator crashed, bad arguments, missing core, `/tmp/launch_error.log`) | `FileData.cpp:663-699, 809-810` | | G | setting `LaunchErrorPopup=false` | None. | `src/app/file_data.rs` | **ported** |
| E9 | Play count and last played updated only when the game exited with code 0 | `FileData.cpp:781-800` | | G | setting `CountOnlySuccessfulLaunches=false` (ES always counts) | None. | `src/app/file_data.rs` | **ported** |
| E10 | Launch this game at startup (per game), STOP LAUNCHING THIS GAME AT STARTUP, `--no-startup-game` | `GuiMenu.cpp:780-795, 5466-5481`, `main.cpp:448-460` | `global.bootgame.path/.cmd` | G | add (off unless set) | One process spawn at boot; on MiSTer one `load_core` of the stored MGL (Main_MiSTer's `bootcore=` overlaps). · Off: one key lookup | `src/app/es_main.rs`, `src/app/mister/launcher.rs` | **untested on hardware**: PC path tested; the MiSTer startup game (bootgame.mgl load_core before the UI takes the screen) only unit-tested, no board run recorded |
| E11 | Watchers paused, music stopped, file cache reset, save-state repository refreshed around a launch | `FileData.cpp:701-814` | | G | part of the features involved | None. | `src/app/file_data.rs` | **ported** |
| E12 | AUTOCONFIGURE CONTROLLERS / emulator autoconfig handoff via `%CONTROLLERSCONFIG%` | `SC:global.disableautocontrollers` | | G | add (tag only) | None. | `src/app/file_data.rs` | **ported** |
| E13 | Per-game launch splash with the game image and name [theme] | `Window::setCustomSplashScreen`, `FileData.cpp:772` | | G | with A16 | One frame. | `src/core/window_impl.rs` | **ported** |

## 13. Libretro / configgen emulator options (class B)

All of these are values ES only stores for Batocera's `configgen`/RetroArch.
They are class B: MiSTer cores have no such options, and an ES `<command>`
user would declare their own options through E4 instead. Where MiSTer has a
**MiSTer.ini analog** (from the MiSTer docs, to verify against Main_MiSTer),
it is noted; such analogs belong to the S research, not to this feature.

| # | Feature | Batocera | MiSTer analog | Cl | Status |
|---|---|---|---|---|---|
| L1 | GAME ASPECT RATIO (26 RetroArch ratios) | `LibretroRatio.cpp`; `<cfg>.ratio` | core OSD aspect, `custom_aspect_ratio_N` | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L2 | VIDEO MODE per game/system | `batocera-resolution listModes`; `<cfg>.videomode` | `video_mode` (global or per core) | B (ported on a Batocera installation, listed while the menu is open: [emulator menus](../../porting/batocera-emulator-menus.md)) | **ported**: Batocera installation: batocera-resolution modes listed while the menu is open; elsewhere the catalog's choices |
| L3 | SMOOTH GAMES (bilinear) | `<cfg>.smooth` | `vfilter_default` (scaler filters) | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L4 | REWIND | `<cfg>.rewind` | none (FPGA cores) | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L5 | INTEGER SCALING | `<cfg>.integerscale` | `vscale_mode` | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L6 | SHADER SET | `<cfg>.shaderset` (dirs with `rendering-defaults.yml`) | scaler filters, `shmask_default` | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision); installed sets listed on a Batocera installation |
| L7 | VIDEO FILTER (RetroArch CPU filters) | `<cfg>.videofilters` / `.videofilter` (inconsistent key) | none | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L8 | DECORATIONS (bezel set, stretch, tattoo, corner, custom PNG, resize) and THE BEZEL PROJECT | `<cfg>.bezel*`; `batocera-es-thebezelproject` | none (no overlay layer) | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision); THE BEZEL PROJECT through batocera-es-thebezelproject |
| L9 | LATENCY REDUCTION (run-ahead, second instance, auto frame delay, VRR runloop) | `<cfg>.runahead`... | `vsync_adjust` (different thing) | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L10 | AI GAME TRANSLATION (service URL, target language, pause) | `global.ai_service_*` | none | B | **ported**: Batocera installation GAME SETTINGS (global.ai_service_*); none in MiSTer mode |
| L11 | COLORIZATION (126 Game Boy palettes, gambatte) | `<cfg>-renderer.colorization` | GB core OSD palettes | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L12 | FULL BOOT (PS2), EMULATED WIIMOTES, CHANGE SCREEN LAYOUT (3DS), INTERNAL RESOLUTION (PSP/Wii/GC) | `.fullboot`, `.emulatedwiimotes`, `.layout_option`, `.internalresolution` | none | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L13 | AUTOCONFIGURE CONTROLLERS (configgen part) | `.disableautocontrollers` | none | B | **ported**: emulator mode (catalog flag) and Batocera installation; none in MiSTer mode (decision) |
| L14 | Wine runners list | `batocera-wine-runners` | none | B | **partial**: runners preset offers only the catalog's choices: Batocera's installed Wine runners (batocera-wine-runners) are not listed (x86 Batocera only) |
| L15 | RESTRICT JOYSTICK HOTKEYS TO EXIT | `global.exithotkeyonly` | none | B | **ported**: Batocera installation, CONTROLLER SETTINGS > BEHAVIOR |
| L16 | Built-in name-gated fallbacks when no `es_features.cfg` exists (options shown for gb/ps2/wii/3ds/psp by system name) | `GuiMenu.cpp:5233-5440` | none | B | **n/a**: deliberately not added: no es_features.cfg means no options (decision E4); Batocera installations ship a catalog |
| L17 | `windows_installers` launch special case | `ViewController.cpp:460-472` | none | B | **not ported**: Batocera reloads all games after a windows_installers launch (doLaunchGame); the port does nothing special (x86 Batocera Wine only) |
| L18 | Implicit `-monitor N` append when the command contains ` -system ` | `FileData.cpp:643-645` | none | B (ported: with `--monitor N`, [launch notes](../../porting/batocera-launch.md)) | **ported** |

The **generic** part of all of these (a menu row storing a value) is E4/E5:
a user who wants, say, a "rewind" switch for a RetroArch `<command>` declares
it in `es_features.cfg` and passes it with E6.

## 14. Save states

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| K1 | `es_savestates.cfg`: describes where each emulator/core keeps states and how files are named (`{{system}}`, `{{core}}`, `{{romfilename}}`, `{{slot}}`, first slot, image, autosave file, incremental) | `SaveStateConfigFile.cpp:27-336` | XML; MiSTer: `/media/fat/savestates/<core>/<rom>_<slot>.ss` expressible (to verify against Main_MiSTer) | G | gate-file (Batocera uses a built-in RetroArch layout when absent: never do that) | Parse once when first needed. · Off: one `stat` | `src/app/save_states/config.rs` | **ported** |
| K2 | Save-state repository: per-system listing of states with screenshot and date; renumbering; next free slot | `SaveStateRepository.cpp:60-313` | `readdir` of each save dir | G | with K1 | One `readdir` per save dir when a system is first asked, refreshed after a game. · Off: none | `src/app/save_states/repository.rs` | **ported** |
| K3 | SAVESTATE MANAGER picker: start new game, auto save, each slot (screenshot, date, emulator:core); A launch from state, Y delete, X copy to free slot | `GuiSaveState.cpp:15-305` | screenshots decoded on demand | G | add (opened from G-1; buttons per §8) | ~6 visible tile textures. · gate-open | `src/app/guis/gui_save_state.rs` (new) | **untested on hardware**: picker ported and tested; MiSTer slot loading at launch (STATE_LOAD_KEYS per-core shortcuts and delays) never tried on the DE10-Nano |
| K4 | Show the manager automatically before launch (always / if not empty) | `SC:global.savestates` | | G | add (off) | One `readdir` per launch when on. · Off: none | `src/app/views/view_controller.rs` | **ported** |
| K5 | Save-state theme variable and list icon (`system.savestates`, V4) [theme] | `SystemData.cpp:1612` | | G | add | None. | `src/app/system_data.rs` | **ported** |
| K6 | Launch arguments that load/save a slot (`-state_slot`, `-autosave`, `-state_file`), RetroArch auto-state copy/backup/MD5 dance, incremental slots | `SaveState.cpp:67-211` | copies whole state files + MD5 | B | n/a | Batocera's emulatorlauncher protocol; MGL cannot load a slot (as far as known), so on MiSTer the manager is view/delete/copy only. An ES-mode equivalent would be `%STATE_SLOT%`/`%STATE_FILE%` tags (part of E7, no file copies). | `src/app/file_data.rs` (Batocera installation: the arguments appended), `src/app/save_states/` (Batocera installation without `es_savestates.cfg`: the built-in RetroArch layout's copies, backups and MD5 checks, the owner's decision of 2026-11-21) | **ported**: on a Batocera installation (arguments, RetroArch layout copies); elsewhere %STATE_SLOT%/%STATE_FILE%/%AUTOSAVE%/%STATE_ARGS% placeholders; MiSTer view/delete/copy |

## 15. Netplay (class B)

All RetroArch netplay; MiSTer has no netplay. An ES user with a RetroArch
`<command>` can still pass `%NETPLAY%`-like options through E6.

| # | Feature | Batocera | Why B | Cl | Status |
|---|---|---|---|---|---|
| R1 | NETPLAY SETTINGS (enable, nickname, port, relay server incl. community list, auto-create lobby, show relay-only/missing games, index at startup) | `GuiNetPlaySettings.cpp`, `resources/community_relay_servers.xml` | RetroArch netplay | B | **ported**: Batocera installation and plain ES mode (RetroArch commands); n/a on MiSTer |
| R2 | Netplay lobby browser (libretro lobby JSON, LAN UDP discovery "RANQ"/"RANS", CRC/name matching, join or watch) from X on the system view | `GuiNetPlay.cpp:164-1109` | RetroArch rooms | B | **ported**: Batocera installation and plain ES mode; n/a on MiSTer |
| R3 | `%NETPLAY%` tag and host/client/spectator arguments; START A NETPLAY GAME popup; auto-host on launch | `FileData.cpp:602-641`, `GuiGameOptions.cpp:171-201` | emulatorlauncher arguments; plain ES mode: RetroArch's own arguments (`--host`, `--connect`), the owner's decision of 2026-11-21, `src/app/file_data/netplay.rs` | B | **ported**: Batocera installation and plain ES mode (RetroArch --host/--connect); n/a on MiSTer |
| R4 | Netplay CRC32 indexing (first 64 MB of each ROM) | `ThreadedHasher.cpp` | only useful for RetroArch netplay (the hashing utility itself is D11) | B | **ported**: Batocera installation and plain ES mode; n/a on MiSTer |
| R5 | Netplay theme variables | `SystemData.cpp:1597-1611` | depends on R1-R4 | B | **ported**: false on MiSTer |

## 16. RetroAchievements

The frontend side (account, viewers, matching) is generic web-API work;
whether games actually earn achievements depends on the emulator (RetroArch
in ES mode; on MiSTer, only if a cheevos-capable Main/core is used, which is
an open question).

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| H1 | RETROACHIEVEMENTS SETTINGS: enable, login (validated, token stored), hardcore, leaderboards, verbose, rich presence, encore, screenshot, challenge indicators, unofficial, unlock sound, menu entry, index at startup | `GuiRetroAchievementsSettings.cpp`; `global.retroachievements*`; `dorequest.php?r=login` | HTTPS (`ring`) | G | add (off) | One HTTPS login on validation. · Off: none | `src/app/guis/gui_retro_achievements_settings.rs` (new), `src/app/retro_achievements.rs` (new) | **untested on hardware**: ported and tested; MiSTer unlocking (rcheevos Main_MiSTer fork detection, /media/fat/retroachievements.cfg written) never tried on a board |
| H2 | Token refresh | `NetworkThread.cpp:92-157` (every 120 min) | | G | add | Lean: refresh on demand when a request gets an auth error, no timer. · Off: none | `src/app/retro_achievements.rs` | **ported** |
| H3 | User summary screen (avatar, points, rank, recent games with progress; X launches the matched local game) | `GuiRetroAchievements.cpp`; `API_GetUserSummary.php`, `API_GetUserRankAndScore.php` | needs a user-supplied web API key (Batocera compiles one in) | G | add | Small JSON + badge images (bounded cache). · gate-open | `src/app/guis/gui_retro_achievements.rs` (new) | **ported** |
| H4 | Per-game achievements list (badges, dates, points, completion) | `GuiGameAchievements.cpp`; `API_GetGameInfoAndUserProgress.php` | | G | add | As H3. · gate-open | `src/app/guis/gui_game_achievements.rs` (new) | **ported** |
| H5 | RA hash indexing: download the hash library and game list, compute each ROM's RA hash (console-specific rules), store `cheevosHash`/`cheevosId` | `RetroAchievements.cpp:494-648`, `external/libcheevos` | rcheevos (C, ARMv7 OK, feature flag) or a Rust re-implementation; hash library JSON is several MB | G | add (explicit) | Full ROM reads; parse the library streaming. · Off: never at startup | `src/app/retro_achievements.rs`, `src/app/hasher.rs` | **ported** |
| H6 | "Has achievements" support per system/core, filter, collection (C2), list icon, theme variables [theme] | `SystemData.cpp:1785-1829`, `FileData.cpp:253-259` | | G | add | None. | `src/app/system_data.rs`, `src/app/file_filter_index.rs` | **ported** |
| H7 | Main-menu RETROACHIEVEMENTS entry when enabled and logged in | `GuiMenu.cpp:161-168` | | G | add | None. | `src/app/guis/gui_menu.rs` | **ported** |

## 17. Media viewers

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| J1 | PDF manual and magazine viewer: page grid, zoom (re-render at 300 dpi), pan | `GuiImageViewer.cpp:330-390, 554-604, 677-686`; `ApiSystem.cpp:2383-2468` | Batocera: `pdfinfo` + `pdftoppm` (poppler) writing JPEGs to a temp dir | G | add (entry only when a renderer is available) | 1-3 s/page at 125 dpi on the A9. Lean: render the visible page only, at screen size, into an SD cache dir (not `/tmp`, which is RAM on MiSTer), delete on close. Renderer choice is an open question. · gate-open; no probe for `pdftoppm` until a manual is opened | `src/app/guis/gui_image_viewer.rs` (new) | **partial**: viewer done (hayro, in memory) but behind the pdf feature, which no release build enables (Pi tarball gles,music,ffmpeg; desktop default): PDFs never open |
| J2 | CBZ (zip of images) manual/comic viewer | `GuiImageViewer.cpp:392-538` | zip (pure Rust `miniz_oxide`) | G | add | One image decode per page; extract lazily to the SD cache. · gate-open | same | **ported** |
| J3 | Map viewer (image or PDF) | `GuiGameOptions.cpp:83-93` | `map` metadata | G | add | As J1/J2. | same | **ported** |
| J4 | VIEW GAME MEDIA: slideshow of every image-type metadata path | `FileData.cpp:293-318`, `GuiImageViewer.cpp:648-692` | | G | add | One decode per image. · gate-open | same | **ported** |
| J5 | Full-screen video viewer | `GuiImageViewer.cpp:706-763` | existing video component | G | add | Same as ES video. · gate-open | same + `src/core/components/video_component.rs` | **ported** |
| J6 | VIEW USER MANUAL (the system's own PDF manual) from the quick-access menu | `GuiMenu.cpp:4850-4857` | `Paths manual` | G | add | As J1. | `src/app/guis/gui_menu.rs` | **partial**: QUICK ACCESS entry only when the build can render notice.pdf; no release build has the pdf feature, so it never shows |

## 18. Scrapers and media

RetroPie scrapes one image per game with TheGamesDB or ScreenScraper
(fixed `box-2D`, region US, language EN) into
`~/.emulationstation/downloaded_images/<system>/`; the port does the same.
Batocera adds engines, media types and background scraping. Everything
below keeps ES's defaults (`Scraper=TheGamesDB`, image only, home folder,
GuiScraperMulti with "user decides on conflicts").

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| S1 | Engine registry: ScreenScraper, TheGamesDB, HfsDB, IGDB, ArcadeDB; an engine is listed only if its credentials exist | `Scraper.cpp:23-83, 197-204` | build-time dev credentials | G | `Scraper=TheGamesDB` | None. | `src/app/scrapers/scraper.rs` | **ported** |
| S2 | Per-engine media capabilities drive which options and "missing media" checks appear | `Scraper.h:225-247`, `Scraper.cpp:85-188` | | G | add | None. | `src/app/scrapers/scraper.rs` | **ported** |
| S3 | Stop at the first platform id that returns results (multi-platform systems) | `Scraper.cpp:236-247` | | G | setting `ScraperStopAtFirstPlatform=false` | Fewer requests when on. · Off: ES | `src/app/scrapers/scraper.rs` | **ported** |
| S4 | Rate limiting: HTTP 429 + Retry-After (15 s, 5 tries), 404 = no result | `Scraper.cpp:20-21, 341-376` | | G | low-risk; with report A9 | Sleeps on the worker only. | `src/app/scrapers/scraper.rs`, `src/core/http_req.rs` | **ported** |
| S5 | ScreenScraper user account (`ScreenScraperUser`/`Pass`) and thread count from `ssuserInfos.php` `<maxthreads>` | `GuiScraperStart.cpp:353-357`, `ScreenScraper.cpp:855-977` | password in clear in `es_settings.cfg` (as Batocera) | G | add (empty = ES) | One async request at batch start (Batocera blocks the UI thread). · Off: none | `src/app/scrapers/screen_scraper.rs`, `src/app/guis/gui_scraper_start.rs` | **ported** |
| S6 | ScreenScraper query enrichment: `api.screenscraper.fr`, `romtype`, `romtaille`, optional `md5`/`crc`, `jeuRecherche.php` for name searches | `ScreenScraper.cpp:255-339, 846-853` | | G | md5 part behind S30 | None extra. | `src/app/scrapers/screen_scraper.rs` | **ported** |
| S7 | Region and language of names, descriptions, dates and media follow the ROM's region tags and the UI language | `ScreenScraper.cpp:401, 461-644` | needs D8 | G | setting `ScraperLanguage=en`, `ScraperRegion` auto = ES's US | None. · Off: ES | `src/app/scrapers/screen_scraper.rs` | **ported** |
| S8 | PREFERRED REGION for media (EU, US, JP, WOR) | `GuiScraperStart.cpp:273-284`; `ST:ScraperRegion` | | G | add | None. | same | **ported** |
| S9 | Extra ScreenScraper metadata: game id, family, localized genre + genre ids, arcade board, players, rating | `ScreenScraper.cpp:503-677` | needs D1, D6 | G | add (new keys only) | None. | same | **ported** |
| S10 | Media fallback chains ("rip lists": ss→sstitle, box-2D→box-3D, wheel→wheel-hd→...→marquee, video-normalized→video) | `ScreenScraper.cpp:419-446, 695-829` | | G | add | None. | same | **ported** |
| S11 | TheGamesDB extra media (screenshot, title screen, clear logo, fanart, box back) via `/v1/Games/Images` | `GamesDBJSONScraper.cpp:170-573` | one extra request per result | G | add (only if a source setting asks) | +1 HTTPS request per result. · Off: ES single request | `src/app/scrapers/games_db_json_scraper.rs` | **ported** |
| S12 | ArcadeDB engine (`adb.arcadeitalia.net`, no key, plain HTTP): title or short title, history, year, manufacturer, genre, players, flyer/title/in-game/marquee, short gameplay video; SHORT NAME option | `ArcadeDBJSONScraper.cpp:26-218`; `ST:ScrapeShortTitle` | on MiSTer the query must use the MRA `<setname>` (MRA file names are long names) | G | add | One small JSON request, no TLS. | `src/app/scrapers/arcade_db_json_scraper.rs` (new) | **untested on hardware**: never scraped against the real ArcadeDB service (fixtures; HTTPS checked through CT logs and an external fetch only) |
| S13 | HfsDB engine (`db.hfsplay.fr`): token auth, search per platform, 10 media types, names/descriptions per language | `HfsDBScraper.cpp` | needs a MiSTerStation HfsDB developer login, POST + headers + base64 | G | add (hidden without credentials) | Token cached 30 min in memory. | `src/app/scrapers/hfs_db_scraper.rs` (new) | **untested on hardware**: never tried against the real HfsDB service (fixtures only), notably the user's own account in place of Batocera's developer login |
| S14 | IGDB engine: user-supplied Twitch client id/secret, Apicalypse POST query, cover/screenshot/artwork | `IGDBScraper.cpp`; `ST:IGDBClientID`, `IGDBSecret` | POST + headers | G | add | Large originals: download size and resize CPU. | `src/app/scrapers/igdb_scraper.rs` (new) | **untested on hardware**: never tried against the real Twitch/IGDB API (fixtures only) |
| S15 | Media saved next to the ROMs: `<rom dir>/images/<stem>-<suffix>`, `videos/`, `manuals/`, `magazines/`, relative paths in the gamelist | `Scraper.cpp:779-813` | requires D30 so media folders are not scanned as ROMs | G | setting `ScraperMediaLocation=home` | Same writes, different place. · Off: ES | `src/app/scrapers/scraper.rs` | **ported** |
| S16 | Video scraping (`ScrapeVideos`) | `GuiScraperStart.cpp:298-299` | MP4 2-10 MB each; needs A11 streaming | G | add (false) | Streams to disk (never RAM); SD space. · Off: none | `src/app/scrapers/*` | **ported** |
| S17 | Extra media toggles: fanart, bezel 16:9, box back, map, manual (PDF), title shot, cartridge | `GuiScraperStart.cpp:290-325`; `ST:Scrape*` | full-size images are not resized (1080p = 8 MB RGBA when displayed) | G | add (all false) | Lean: resize every displayed image type to the screen size (Batocera resizes only some). · Off: none | `src/app/scrapers/scraper.rs` | **ported** |
| S18 | IMAGE SOURCE (screenshot, title, mix v1/v2, box 2D/3D, fanart, none) | `GuiScraperStart.cpp:168-208`; `ST:ScrapperImageSrc` | | G | default `box-2D` (ES) | None. | `src/app/scrapers/*`, `gui_scraper_start.rs` | **ported** |
| S19 | BOX SOURCE for `<thumbnail>` (none, box 2D, box 3D) | `:210-247`; `ST:ScrapperThumbSrc` | | G | default `""` (ES writes no thumbnail) | +1 download per game when set. | same | **ported** |
| S20 | LOGO SOURCE for `<marquee>` (none, wheel HD, wheel, marquee) | `:249-271`; `ST:ScrapperLogoSrc` | | G | default `""` | +1 download per game when set. | same | **ported** |
| S21 | Sequential per-game media queue streamed to `.tmp` then renamed, current item shown ("DOWNLOADING VIDEO") | `Scraper.cpp:396-520`, `HttpReq.cpp:308-496` | needs A11 | G | add | RAM flat. | `src/app/scrapers/scraper.rs`, `src/app/components/scraper_search_component.rs` | **ported** |
| S22 | File extension from Content-Type | `Scraper.cpp:646-678` | | G | add | None. | `src/app/scrapers/scraper.rs` | **ported** |
| S23 | OVERWRITE MEDIAS off: keep existing files, skip downloads | `Scraper.cpp:400-447`; `ST:ScrapeOverWrite=true` | | G | true = ES | 1-2 stats per media when off. | same | **ported** |
| S24 | Tabbed SCRAPER screen (SCRAPE, OPTIONS, ACCOUNTS) | `GuiScraperStart.cpp:13-465` | needs A4 | G | add as SCRAPER OPTIONS; ES screen kept | gate-open | `src/app/guis/gui_scraper_start.rs` | **ported** |
| S25 | Batch filters: games missing any / all media, ignore recently scraped (day...year), systems the engine supports, current system preselected | `GuiScraperStart.cpp:82-150, 397-445`; `ST:ScraperMediaFilter`, `RecentlyScrappedFilter` | needs S28 dates | G | ES's two filters stay default; recently-scraped default "no" | Queue build stats ~10 paths per game: lean, one `readdir` per media folder, off the UI thread. | same | **ported** |
| S26 | Background multi-threaded scraping: auto-accept first result, corner progress card, "scraping finished" toast, stop on fatal errors (401/403/423/426/430/431), editors blocked while running | `ThreadedScraper.cpp` | needs A6, A8 | G | setting `BackgroundScraping=false` (ES modal batch) | Lean: workers block on I/O, results through a channel + eventfd (Batocera's coordinator spins a core at 100 %); a few MB per worker. · Off: no thread | `src/app/scrapers/threaded_scraper.rs` (new) | **partial**: the metadata editor is not refused while a background scrape or hash runs (Batocera's openMetaDataEd refuses it); collections and UPDATE GAMELISTS are |
| S27 | OVERWRITE NAMES / OVERWRITE DESCRIPTIONS off: keep the user's text | `MetaData.cpp:507-528`; `ST:ScrapeNames`, `ScrapeDescription` | | G | true = ES | None. | `src/app/meta_data.rs` | **ported** |
| S28 | Merge rules (keep favorites, play stats, kid, tags, region, emulator...) and per-engine scrape dates `<scrap name date/>`; `ZZZ(notgame)` names set hidden | `MetaData.cpp:470-605` | | G | setting `ScraperKeepUserMetadata` (report A5); `ZZZ` hide behind its own switch | None. | `src/app/meta_data.rs`, `src/app/scrapers/threaded_scraper.rs` | **ported** |
| S29 | INCLUDED SCRAPERS for manual searches | `GuiScraperStart.cpp:328-350`; `ST:DisabledManualScrapers` | | G | add | None. | `gui_scraper_start.rs` | **ported** |
| S30 | ROM MD5 (and CRC) sent to ScreenScraper, cached in metadata; ≤128 MB; zip with one entry hashed inside; `.m3u` → first disc; arcade excluded | `ScreenScraper.cpp:262-302`, `ApiSystem.cpp:1348-1475` | `md-5`, `crc32fast`, `miniz_oxide`; `.7z` needs external `7za` (skip) | G | setting `ScraperHashRoms=false` | ~6 s per 128 MB from SD, once (cached). · Off: none | `src/app/hasher.rs` (new), `src/app/scrapers/screen_scraper.rs` | **ported** |
| S31 | Multi-engine manual search: all enabled engines in parallel, results grouped by engine with media icons, partial results while searching, BACK stops slow engines | `ScraperSearchComponent.cpp:200-740` | | G | setting `MultiEngineSearch=false` | N parallel HTTPS + previews, ~1-2 MB per engine. · Off: ES | `src/app/components/scraper_search_component.rs` | **partial**: result rows lack Batocera's per-result media icons (the icon font is now bundled); parallel engines, groups and BACK are done |
| S32 | Search-result preview thumbnails cached on disk for 24 h | `WebImageComponent.cpp`, `ScraperSearchComponent.cpp:44` | `~/.emulationstation/tmp` | G | not recommended (ES keeps previews in memory) | SD writes per preview. · Off: ES | — | **n/a**: not taken by design: previews stay in memory (lean redesign, section 1.4), no 24 h disk cache |
| S33 | FastScrap: website media URLs with a forged Referer | `ScreenScraper.cpp:881-909` | | B | do not take | Bypasses the API and its quota (terms of service). | — | **n/a**: not taken: bypasses ScreenScraper's API and quota (terms of service) |
| S34 | Pad-to-key profile scraping (`<sp2kcfg>` → `<rom>.p2k.cfg`) | `ScreenScraper.cpp:679-680`, `FileData.cpp:1689-1703`; `ST:ScrapePadToKey` | | B | do not take | Only useful with Batocera's evmapy (I16). | — | **ported**: on a Batocera installation only (PADTOKEY SETTINGS), where Batocera's evmapy uses the files; not shown elsewhere |

## 19. Input

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| I1 | SWITCH CONFIRM & CANCEL BUTTONS (OK south vs east), help images follow | `InputConfig.cpp:341-439`; `ST:InvertButtons` | | G | OK = east (ES); Batocera's default is south | None. | `src/core/input_config.rs`, `src/core/help_style.rs` | **ported**: Confirm follows the installation (south on Batocera, east elsewhere); InvertButtons swaps both, help prompts included. |
| I2 | Batocera `es_input.cfg` input names (`pageup`, `l2`, `l3`, `joystick1up`, `hotkey`...) readable through an alias layer, so Batocera configs work | `GuiInputConfig.cpp:51-77` | `es_input.cfg` | G | setting `AcceptBatoceraInputNames=false`; ES names always written | One table lookup per input name at load. · Off: none | `src/core/input_manager.rs`, `src/core/input_config.rs` | **ported**: Always on (Batocera's default), no switch; ES names still written. |
| I3 | Config matching tolerant to SDL 2.26 GUID CRC bytes; system-wide `es_input.cfg` next to the binary | `InputManager.cpp:880-993, 1104-1126` | | G | report A8 (fix) for the CRC part; system file additive | Parse on hotplug only. | `src/core/input_manager.rs` | **ported** |
| I4 | Unknown pads configured automatically from SDL's GameController database and written to `es_input.cfg` | `InputManager.cpp:582-605, 962-993` | SDL backend only | G | setting `AutoConfigurePads=false` | One mapping lookup per hotplug. · Off: none | `src/core/input_manager.rs`, `src/core/backend/sdl*` | **ported**: From Main_MiSTer's mapping, gamecontrollerdb.txt and SDL's own database. |
| I5 | Pressing a button on an unconfigured pad opens the configuration screen | `ViewController.cpp:913-918` | | G | setting (off) | None. | `src/app/views/view_controller.rs` | **ported** |
| I6 | Controller connected/disconnected toasts (wheel icon for wheels) | `InputManager.cpp:804-870`; `ST:ShowControllerNotifications` | needs A5 | G | default false | One toast per hotplug. · Off: none | `src/core/input_manager.rs` | **ported** |
| I7 | PLAYER ASSIGNMENTS P1-P8: choose which pad is player N (by device path, GUID+name, name); feeds `%CONTROLLERSCONFIG%`, FirstJoystickOnly, the activity bar | `InputManager.cpp:1312-1497`, `GuiControllersSettings.cpp:331-514`; `ST:INPUT P{n}NAME/GUID/PATH` | device path from sysfs (lean: read `/sys/class/input/*/device` instead of libudev) | G | add ("DEFAULT" = ES order) | Recomputed on hotplug. · Off: none | `src/app/guis/gui_controllers_settings.rs` (new), `src/core/input_manager.rs` | **ported** |
| I8 | Mouse and touch: hit-testing of GUI elements, wheel, cursor auto-hidden after 5 s | `Window.cpp:1348-1452`, `InputManager.cpp:749-769` | | G | setting `MouseInput=false` | Event-driven; lean: the 5 s hide uses a timerfd armed only while the cursor shows. · Off: events ignored | `src/core/window_impl.rs`, `src/core/input_manager.rs` | **ported** |
| I9 | Mapping wizard: "no hotkey assigned, use SELECT as hotkey?" prompt, auto-skip of inputs a pad lacks | `GuiInputConfig.cpp:85-93, 264-286` | | G | setting (off); ES list and names kept | None. | `src/core/guis/gui_input_config.rs` | **ported** |
| I10 | Device detection: hotkey cancels outside first run, mouse ignored | `GuiDetectDevice.cpp` | | G | add | None. | `src/core/guis/gui_detect_device.rs` | **ported** |
| I11 | Axis resting-state offset for triggers that rest at -32768 | `InputManager.cpp:683-735` | SDL `JoystickGetAxisInitialState` | G | add (fixes spurious trigger inputs) | Cached per axis per GUID. | `src/core/input_manager.rs` | **ported** |
| I12 | Light guns: detection, one crosshair per gun, gun as pointer (move tolerance), gun buttons as ES inputs, connect toasts, "calibrating" screen | `GunManager.cpp:240-1134`, `Window.cpp:545-629, 791-905`; `ST:DrawGunCrosshair`, `ShowGunsNotifications`, `GunMoveTolerence` | udev properties `ID_INPUT_GUN`; lean: read them from netlink uevents / sysfs, no libudev polling | G | add (nothing happens without a gun) | Lean: gun evdev fds in the main `poll` only while a gun is present (Batocera polls the udev monitor every loop). · Off: no fd | `src/core/gun_manager.rs` (new), `src/core/window_impl.rs` | **ported**: tried on the DE10-Nano with two Sindens (detection, crosshairs, menu navigation with the gun, the OSD combo, Time Crisis on the PSX core, the driver as a child process with its download and the disabled Sinden); the CALIBRATING GUN screen and gun families other than the Sinden are known from the sources only (no such gun to try) |
| I13 | Sinden border drawing (thin/medium/big, colors, 4:3 or full, game-only) with the UI shrunk inside | `Window.cpp:545-629`; `SC:controllers.guns.borders*` | | G | add (only with a Sinden) | One rectangle frame per frame while shown; the UI drawn scaled into it (no allocation, the matrix product once per `set_matrix`). | `src/core/window_impl.rs`, `src/core/renderer/margin.rs`, `src/core/renderer/mod.rs`, `src/core/gun_manager.rs`, `src/core/mouse.rs` | **untested on hardware**: border drawn and the whole UI (views, menus, help bar, popups) shrunk inside it as Batocera's `setScreenMargin` (the renderer's screen margin: vertices, scissors and hit tests mapped; border and crosshairs on the whole screen), tested on every renderer path; never tried with a Sinden on the board (steps in the [Sinden notes](../../porting/sinden.md#the-ui-inside-the-border-on-the-board)). |
| I14 | Wheel recognition (udev `ID_INPUT_WHEEL`) for notifications and launch flags | `InputManager.cpp:803-866`, `InputConfig.cpp:126-160` | udev | S | add | Property read once per hotplug. | `src/core/input_manager.rs` | **partial**: Wheels recognized only through udev's ID_INPUT_WHEEL (Batocera's rules): none on MiSTer Linux or a plain Pi OS. |
| I15 | Ctrl-M mouse hit-test debug view | `Window.cpp:262-281` | | G | only with `--debug` (ES gating kept for Ctrl-G/T/I) | None. | `src/core/window_impl.rs` | **ported** |
| I16 | Pad-to-keyboard profiles (`.keys` JSON, legacy `.p2k.cfg`) and their editor | `KeyboardMapping.cpp`, `GuiKeyMappingEditor.cpp` | executed by Batocera's evmapy daemon | B | n/a | Needs an evdev→uinput remapper at runtime; MiSTer's Main owns input. | — | **ported**: On a Batocera installation only (evmapy key files); nothing on MiSTer or elsewhere (Batocera daemon). |
| I17 | KEYBOARDTOPADS (arcade encoders as virtual pads) | `GuiKeyboardtopads.cpp` | `keyboardToPads`, `batocera-hotkeys` | B | n/a | MiSTer handles encoders (JammaSD...) natively. | — | **ported**: On a Batocera installation only (keyboardToPads); n/a on MiSTer, which handles encoders natively. |
| I18 | JOYSTICK HOTKEYS (per-button hotkey actions) | `GuiControllersSettings.cpp:516-653` | `batocera-joysticks-hotkeys` | B | n/a | Emulator hotkeys; MiSTer has fixed OSD combos. | — | **ported**: On a Batocera installation only (batocera-joysticks-hotkeys); n/a on MiSTer. |
| I19 | GLOBAL HOTKEYS | `GuiControllersSettings.cpp:681-790` | `batocera-hotkeys` | B | n/a | Batocera daemon. | — | **ported**: On a Batocera installation only (batocera-hotkeys); n/a on MiSTer. |
| I20 | Hotkey + button opens the control center | `main.cpp:726-757` | `batocera-controlcenter` | B | n/a | Batocera tool. | — | **ported**: On a Batocera installation only, drawn by MiSTerStation ([control center](../../porting/batocera-control-center.md)) or by batocera-controlcenter; n/a on MiSTer. |
| I21 | Sinden camera (contrast, brightness, exposure, recoil), Wiimote gun mode, Steam Deck gun | `GuiControllersSettings.cpp:791-920` | Batocera remap daemons | B | Sinden rows ported (Batocera 43.1's keys; its remap script on a Batocera installation, values kept elsewhere); Wiimote and Steam Deck n/a | Batocera daemons; MiSTer's Sinden support lives in Main. | `src/app/guis/gui_controllers_settings.rs` | **untested on hardware**: only the RECOIL row was never tried with a gun; the camera rows were tried on the DE10-Nano through the Sinden driver (Batocera's script on a Batocera installation); Wiimote and Steam Deck guns n/a |

## 20. Audio and music

The port has its own audio stack (`src/core/audio/`: ALSA PCM, MiSTer's
`/dev/MrAudio`, SDL). Background music needs decoders; on MiSTer the
FFmpeg feature already used for video can decode MP3/Ogg/FLAC, otherwise
pure-Rust decoders behind a feature flag.

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| AU1 | Background music: random tracks from the theme, user and system music folders (recursive), avoids recent songs, 1 s fade in, chains songs, stops during games | `AudioManager.cpp`; `ST:audio.bgmusic=true` | `.mp3 .ogg .flac .wav .mod .xm .s3m .it .opus...`; SDL_mixer in Batocera | G | `BackgroundMusic=false` | 5-8 % of one core while playing; decode buffers ~100-200 KB; one folder walk per playlist rebuild (lean: walk once, keep the list). · Off: no decoder, no thread, folders never read | `src/core/audio_manager.rs`, `src/core/audio/music.rs` (new) | **partial**: Opus and tracker modules (.mod .xm .s3m .it...) listed but not decoded (skipped); music through /dev/MrAudio untested on the DE10-Nano. |
| AU2 | Per-system music: theme `bgsound` loop or theme sound folder, or a sub-folder named after the system | `AudioManager.cpp:643-685`; `ST:audio.thememusics`, `audio.persystem` | [theme] | G | with AU1 | One folder listing per system change (cached). · Off: none | same | **ported** |
| AU3 | Song title toast (ID3v2/ID3v1 title + artist, MOD internal title, else file name) | `AudioManager.cpp:480-641`; `ST:audio.display_titles`, `audio.display_titles_time` | id3 parsing (small, pure Rust) | G | with AU1 | One tag read per song. · Off: none | same | **ported** |
| AU4 | Favorite songs: selector screen, "play only favorites" | `FavoriteMusicManager.cpp`, `GuiFavoriteMusicSelector.cpp`; `ST:audio.useFavoriteMusic` | `<music dir>/favorites.m3u` (`path;name` lines) | G | with AU1 | Selector walks the music folders when opened. · gate-open | `src/app/guis/gui_favorite_music_selector.rs` (new) | **ported** |
| AU5 | Music ducked to 5 % while a video with sound plays | `AudioManager.cpp:687-753`; `ST:VideoLowersMusic` | | G | with AU1 | A gain ramp per frame while fading. | `src/core/audio_manager.rs`, `src/core/components/video_component.rs` | **ported** |
| AU6 | MUSIC VOLUME (logarithmic) | `ST:MusicVolume=128` | | G | with AU1 | None. | `src/core/audio_manager.rs` | **ported** |
| AU7 | Skip song / add current song to favorites (quick access, R3) | `GuiMenu.cpp:4764-4834` | | G | with AU1 | None. | `src/app/guis/gui_menu.rs` | **ported** |
| AU8 | Live system volume slider, persisted and restored at boot | `GuiMenu.cpp:4258-4269`; `SC:audio.volume` | | G | add (ES slider applies on close) | None. | `src/app/guis/gui_menu.rs`, `src/app/volume_control.rs` | **ported** |
| AU9 | Navigation sounds accept Ogg/MP3 (mixer) | `Sound.cpp` | | G | add; `EnableSounds=true` kept | Decode once per sound. | `src/core/sound.rs` | **ported** |
| AU10 | ALSA mixer fallback to the first element with playback volume | `VolumeControl.cpp:319-335` | | G | report section 3 | One loop at init. | `src/app/volume_control.rs` | **ported** |

## 21. Screensaver, video and power

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| SV1 | Stop music while the screensaver runs | `SystemScreenSaver.cpp:123-124, 267-279`; `ST:StopMusicOnScreenSaver` | with AU1 | G | add | None. | `src/app/system_screen_saver.rs` | **ported** |
| SV2 | Date and time on the video/slideshow screensaver (formats configurable) | `SystemScreenSaver.cpp:581-610, 877-925`; `ST:ScreenSaverDateTime`, `ScreenSaverDateFormat`, `ScreenSaverTimeFormat` | | G | add (false) | One text redraw per second while the screensaver runs. · Off: none | same | **ported** |
| SV3 | Marquee image instead of the game-name text | `:799-846`; `ST:ScreenSaverMarquee` | | G | default false | One image per game shown. | same | **ported** |
| SV4 | Bezel frame around screensaver media (system or random decoration set) | `:686-795`; `ST:ScreenSaverDecorations` | needs bezel sets (none on MiSTer by default) | G | default `none` | One extra full-screen image. · Off: none | same | **ported** |
| SV5 | Separate custom video folder (dir, recurse, extensions) | `:145-172, 448-494`; `ST:SlideshowScreenSaverCustomVideoSource`... | | G | add; ES keys kept (`SlideshowScreenSaverCustomMediaSource`...) | One listing when the screensaver starts. | same + `src/app/guis/gui_video_screensaver_options.rs` | **ported** |
| SV6 | Slideshow game info box toggle | `ST:SlideshowScreenSaverGameName` | | G | default = ES look | None. | `src/app/system_screen_saver.rs` | **ported** |
| SV7 | Single-page screensaver settings with file browser and OSK for paths | `GuiGeneralScreensaverOptions.cpp` | needs A9, P6 | G | add browse buttons; ES pages kept | gate-open | `src/app/guis/gui_*screensaver_options.rs` | **ported**: Batocera's rows and file browser added to ES's three screensaver pages (the row's plan), not Batocera's single page. |
| SV8 | LAUNCH SCREENSAVER entry (quick access) | `GuiMenu.cpp:4838-4848` | | G | with M4 | None. | `src/app/guis/gui_menu.rs` | **ported** |
| VI1 | Videos decoded at the displayed size instead of the source size (`OptimizeVideo`); RPi upload capped at 25 fps | `VideoVlcComponent.cpp:488, 770-790` | libVLC / FFmpeg scaler | G | setting `OptimizeVideo=false` (identical pixels only if scaled the same way) | Big CPU/RAM saving on the A9. · Off: ES | `src/core/video/*`, `src/core/components/video_vlc_component.rs` | **ported**: Batocera's Raspberry Pi 25 fps upload cap deliberately not taken. |
| VI2 | Video element properties: start effect, loops, per-element audio, snapshot source/delay, default video [theme] | `VideoVlcComponent.cpp:935-1110` | | G | theme opt-in | None. | theme-format inventory | **ported** |
| VI3 | Extra libVLC arguments from a setting | `VideoVlcComponent.cpp:646-675`; `SC:vlc.commandline` | | G | add | None. | `src/core/components/video_vlc_component.rs` | **ported** |
| VI4 | Boot/intro video mode (`--video`, ends on the ready flag) | `main.cpp:81-90, 374-446` | | G | A14 | A second short-lived process. | `src/app/es_main.rs` | **ported** |
| VI5 | Menu background shader (blur, CRT, scanlines...) rendered once when a menu opens [theme] | `Window.cpp:631-720`, `resources/shaders/*` | GL/GLES shaders | G | theme opt-in; GL renderers only | One offscreen pass per menu open on the GPU; not offered by the software renderer. · Off: none | `src/core/renderer/*`, `src/core/backend/gl*` | **partial**: Menu background blur rendered (approximated by box blurs) and pointwise shaders on every backend; crt, pixelate and custom GLSL menu shaders not rendered. |
| VI6 | Post-process shader theme element [theme] | `PostProcessShaderComponent.cpp` | GL | G | theme opt-in; GL only | Per frame while shown, GPU. | theme-format inventory | **partial**: Pointwise screenshader effects rendered on every backend; crt, pixelate, region blurs, theme GLSL files and the video crt/blur shaders not. |
| SV9 | "suspend" screensaver type (`pm-suspend`) | `SystemScreenSaver.cpp:97-120` | | B | n/a | The DE10-Nano and Pi cannot suspend; a "blank the output" type would be S (§26). | `src/app/system_screen_saver.rs` (offered where `pm-is-supported --suspend` succeeds, else `black`) | **ported**: Offered only where pm-is-supported --suspend succeeds (not the DE10-Nano nor a Pi); black there. |
| PW1 | PowerSaver `default` mode with a 40 ms idle timeout | `PowerSaver.cpp:49` | | B | do not take | A regression for idle CPU; ES's PowerSaver is kept. | — | **ported**: Taken by the owner's decision (2026-11-11) despite the row's "do not take": the default mode wakes every 40 ms in standby. |
| PW2 | Removal of ES's "deinit audio when the device is paused" | `PowerSaver.cpp` | | B | do not take | ES behavior kept. | — | **n/a**: Not taken (row: do not take): ES's audio deinit when the device is paused is kept, closing the idle audio device. |

## 22. Overlays and popups

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| P1 | On-screen clock (HH:MM or 12-hour), hidden before year 2000 (no RTC); theme `clock` element [theme] | `Window.cpp:146-155, 497-523, 749`; `ST:DrawClock`, `ClockMode12` | | G | `DrawClock=false` | Lean: a timerfd firing at the next minute boundary (Batocera checks every second); one text rebuild per minute. · Off: no timer | `src/core/components/clock_component.rs` (new), `src/core/window_impl.rs` | **ported** |
| P2 | Controller activity bar: one icon per player that flashes on input (hotkey color), gun/wheel icons, per-pad battery [theme] | `ControllerActivityComponent.cpp`; `ST:ShowControllerActivity`, `ShowControllerBattery` | pad battery from sysfs `power_supply` (scope=Device) | G | false | Up to 8 quads per frame while shown; redraw on input only. · Off: not built | `src/core/components/controller_activity_component.rs` (new) | **ported** |
| P3 | Device battery icon and percent | `BatteryIndicatorComponent.cpp`, `Platform.cpp:381-470`; `ST:ShowBattery` | `/sys/class/power_supply` | S | off; hidden without a battery | Lean: `power_supply` uevents via netlink, no 5 s poll. · Off: one `readdir` of `power_supply` at most, when the option is shown | `src/core/components/battery_icon_component.rs`, `battery_text_component.rs` | **ported** |
| P4 | Network indicator (IP present) | `NetworkIconComponent.cpp`; `ST:ShowNetworkIndicator` | `getifaddrs` | G | false | Lean: netlink route socket in the main `poll` instead of a 5 s poll. · Off: no socket | `src/core/components/network_icon_component.rs` (new) | **ported** |
| P5 | Volume overlay (bar + percent for 2.65 s) whenever the volume changes | `VolumeInfoComponent.cpp`; `ST:VolumePopup` | | G | false | Lean: shown from our own volume changes and ALSA control events, no 40 ms polling. · Off: none | `src/core/components/volume_info_component.rs` (new) | **ported** |
| P6 | Gamepad on-screen keyboard (US, FR, KR layouts, shift/alt layers, cursor movement), used by every text entry | `GuiTextEditPopupKeyboard.cpp`; `ST:UseOSK` | Hangul font for KR | G | `UseOSK=false` (ES popup) | ~60 buttons built on open. · gate-open | `src/core/guis/gui_text_edit_popup_keyboard.rs` (new) | **ported** |
| P7 | Message box icons (info, question, warning, error), back falls back to the last button | `GuiMsgBox.cpp:40-201` | small SVGs | G | setting `MsgBoxIcons=false` | One icon texture per box. · Off: ES | `src/core/guis/gui_msg_box.rs` | **ported** |
| P8 | "REBOOT REQUIRED" toast after changing settings that need it; `--exit-on-reboot-required` quits instead | `GuiMenu.cpp:2285-2301` | | G | add | None. | `src/app/guis/gui_menu.rs` | **ported** |
| P9 | Multi-line menu entries summarizing a submenu's values | `MultiLineMenuEntry.cpp`, `GuiMenu.cpp:2705-2747` | | G | add (used by new menus only) | None. | `src/core/components/multi_line_menu_entry.rs` (new) | **ported** |
| P10 | Scrollbar and tabs in menus | `ScrollbarComponent.cpp`, `ComponentTab.cpp` | | G | add (new menus only) | None. | `src/core/components/*` (new) | **ported** |

## 23. Accessibility and localization

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| T1 | Screen reader: speaks the selected game (then its description), system, menu rows and values, buttons, message boxes, toasts; F3 toggles | `TextToSpeech.cpp`; `ST:TTS=false` | espeak (C, feature flag) or an external process | G | false | espeak thread + 2-10 MB voice data while on. · Off: library not loaded (feature flag + gate-setting) | `src/core/text_to_speech.rs`, see [screen reader notes](../../porting/batocera-accessibility.md) | **untested on hardware**: espeak-ng speech never tried on the DE10-Nano (only under qemu-arm); start-up, synthesis speed and RAM are estimates |
| T2 | UI translation: every string through a catalog, plural rules, context; 35 bundled languages; localized dates | `LocaleES.cpp`, `locale/` (1,288 msgids) | `.po` files (an internal parser, as Batocera's Windows build) | G | `Language=en_US` with ES's exact English strings (Batocera rewords many) | Non-English: parse one catalog at startup (a few hundred KB, ~20-50 ms), one hash lookup per string build. · Off (en_US): no catalog loaded, lookups bypassed | `src/core/locale.rs` (new), every UI file (mechanical) | **partial**: a few texts still built in English: collection folder descriptions, splash Loading system config... and Preloading UI, file tag names; machine translations unreviewed |
| T3 | Right-to-left layout (Arabic, Hebrew): bidi reordering, right-aligned menus and dialogs | `Font.cpp:630-678`, components | FriBidi (C) or a Rust bidi crate | G | only for RTL languages | One bidi pass per text cache build. · Off: none | `src/core/resources/font.rs`, components | **ported** |
| T4 | Bundled fallback fonts (icons, CJK, Korean, Arabic, Hebrew) | `resources/*.ttf` | 122 KB icons; 4 MB CJK each | G | ES chain stays default for RetroPie themes, bundled fonts used only when the system lacks them; Batocera's chain (subsets of its files) with Batocera-format themes (owner's decision, 2026-11-15) | Lean: one shared mmap per file (report B8). · Off: not opened until a glyph needs them | `src/core/resources/font.rs` | **ported** |
| T5 | LANGUAGE picker with native names, also driving the OSK layout, scraper language and date formats | `GuiMenu.cpp:1430-1492` | | G | add | None. | `src/app/guis/gui_menu.rs` | **ported** |

## 24. Scripting events

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| X1 | New events: `start`, `update-gamelists`; `theme-changed` with new/old names; `screensaver-start <behavior>` | `main.cpp:583`, `GuiMenu.cpp:3261, 4141`, `SystemScreenSaver.cpp:104` | `scripts/<event>/` | G | add (ES events unchanged) | One `fork` per event when scripts exist. · Off: lean, the script directories are listed once at startup and refreshed by inotify; no fork when empty | `src/core/scripting.rs` | **ported** |
| X2 | Batocera event names `game-selected` / `system-selected` (fewer arguments) alongside ES's `game-select` / `system-select` / `screensaver-game-select` | `FileData.cpp:1853`, `SystemView.cpp:757` | | G | setting `ScriptBatoceraEvents=false` | Fires per cursor move: lean, debounce (e.g. 300 ms) and only when the directory has scripts. · Off: none | `src/core/scripting.rs` | **ported** |
| X3 | Asynchronous (fire-and-forget) script execution with stdout/stderr logs | `Scripting.cpp:58-150` | `es_script_stdout.log`, `es_script_stderr.log` | G | setting `ScriptsAsync=false` (ES waits and stops at the first failure) | No UI stall when on. · Off: ES | `src/core/scripting.rs` | **ported** |
| X4 | Single scripts in `scripts/` called with the event name as first argument; extra directory `/var/run/emulationstation/scripts` | `Scripting.cpp:153-216` | | G | setting (off) | Covered by X1's listing. | `src/core/scripting.rs` | **ported** |

## 25. Web API, remote control and online content

Batocera starts an HTTP server on port 1234 unconditionally[^batocera-http]
(127.0.0.1, or all interfaces with `PublicWebAccess`), unauthenticated.
Proposed: off by default (`WebApi=false`), localhost by default when on,
optional shared token for public access (open question).

| # | Feature | Batocera | Data / deps | Cl | ES default | Cost (on) · off | Port | Status |
|---|---|---|---|---|---|---|---|---|
| W1 | HTTP server with local/public switch | `HttpServerThread.cpp:128-147`, `main.cpp:639` | plain HTTP; Batocera uses cpp-httplib | G | `WebApi=false` | Lean: one non-blocking listener in the main `poll`, small requests handled inline, large ones on one worker (Batocera: 3 threads). · Off: no socket, no thread | `src/app/services/http_server.rs` (new) | **ported** |
| W2 | Read routes: `/caps`, `/systems`, `/systems/{s}`, `/systems/{s}/logo`, `/systems/{s}/games`, `/systems/{s}/games/{id}`, `/systems/{s}/games/{id}/media/{type}`, `/runningGame`, `/isIdle`, `/resources/*` | `HttpServerThread.cpp`, `HttpApi.cpp:20-130` | JSON | G | with W1 | Library JSON streamed (no full in-memory string); lean ids (no MD5 per game per request). | `src/app/services/http_api.rs` (new) | **ported** |
| W3 | Write routes: update metadata (POST game JSON), upload media, `/addgames/{s}`, `/removegames/{s}` (deletes ROM files) | `HttpApi.cpp:210-265`, `HttpServerThread.cpp` | gamelist fragments | G | with W1; destructive routes behind a second switch | Writes as the metadata editor does. | same | **ported** |
| W4 | Remote control: `/launch` (ROM path), `/input` (inject button), `/notify` (toast), `/messagebox`, `/quit`, `/restart` (reboots!), `/emukill`, `/reloadgames` | `HttpServerThread.cpp` | MiSTer: `/emukill` = return to the menu core (S) | G | with W1 | Posted to the UI thread. | same | **ported** |
| W5 | Built-in web page listing systems and games with Play, Reload, Quit, Kill | `resources/services/index.html`, `main.css` | static files | G | with W1 | Served from resources. | `resources/services/` (new) | **ported** |
| W6 | NFC/Zaparoo: write the selected game to an NFC tag from the game menu (Zaparoo Core API on 127.0.0.1:7497) | `ZaparooSupport.cpp:24-63`, `GuiGameOptions.cpp:243-284` | Zaparoo Core runs natively on MiSTer; tags launch through MGL | G | add (entry only when Zaparoo answers) | Lean: probe `/health` when the game menu opens (Batocera probes at startup with a 3 s timeout). · Off: no probe | `src/app/zaparoo.rs` (new), `src/app/guis/gui_game_options.rs` | **untested on hardware**: Zaparoo and batocera-nfc tag writing tested only against fakes; never tried with a real NFC reader on a MiSTer or the cabinet |
| W7 | Theme downloader: browse, install, update, remove themes from a JSON index (screenshots, author, size, up to date) | `GuiThemeInstaller.cpp`, `ApiSystem.cpp:1046-1307`; `SC:global.themes.url` | HTTPS, GitHub zip archives, unzip | G | add | Downloads 10-100 MB and unzips on SD (use an SD temp dir, not `/tmp`). · gate-open; queue thread only while active (A13) | `src/app/guis/gui_theme_installer.rs` (new) | **partial**: off a Batocera installation the theme selector lists only ES's two theme folders, so an emulationstation.ini themes folder is ignored |

## 26. System integration

Batocera runs one script per capability (`/usr/bin/batocera-*`) through
`ApiSystem`[^batocera-api]; a menu entry is hidden when its script is
missing. MiSTerStation should keep that shape: one `SystemApi` trait with a
capability query, a MiSTer implementation (designed by the
[MiSTer system research](../mister-system.md)) and a generic Linux one. Menus ask the capability when they are
built (gate-open), never at startup. Each call that blocks runs in A7.

Only user-visible behavior is described for S items; the MiSTer column is
a hint for that research, not a design.

| # | Feature (user-visible behavior) | Batocera | MiSTer hint | Cl | Status |
|---|---|---|---|---|---|
| Y1 | INFORMATION page: version, free space of user and system storage (red below 2 GB), per-drive usage, system facts, video driver | `GuiSystemInformation.cpp`, `batocera-info`, `statvfs` | Main_MiSTer and frontend versions, `/media/fat` and USB drives | S | **partial**: MiSTer INFORMATION lacks the red free-space warning below 2 GB and the VIDEO DRIVER group (both on a Batocera installation) |
| Y2 | IP ADDRESS shown in network settings | `getifaddrs` | native | S | **untested on hardware**: MiSTer IP ADDRESS (Main's getNet) never tried on a DE10-Nano; Batocera installation through queryIPAddress |
| Y3 | INTERNET STATUS (ping of public resolvers) | `ping` | native socket | S | **partial**: MiSTer shows NETWORK STATUS from addresses and the default route, no internet check (documented deviation); Batocera installation pings 8.8.8.8, 1.1.1.1, 9.9.9.9 |
| Y4 | HOSTNAME | `SC:system.hostname` | `/etc/hostname` persistence to check | S | **untested on hardware**: MiSTer HOSTNAME writer (hostname, hosts, /media/fat/linux copies) never tried on a DE10-Nano |
| Y5 | ENABLE WI-FI with SSID, key and country | `batocera-wifi enable/disable` | wpa_supplicant config | S | **untested on hardware**: MiSTer ENABLE WI-FI and WI-FI COUNTRY over wpa_supplicant's control socket tested against a fake daemon only |
| Y6 | Wi-Fi network list (scan, connected mark, refresh, manual entry, several saved networks) | `batocera-wifi scanlist/list/connected` | wpa_supplicant control socket | S | **untested on hardware**: MiSTer WI-FI NETWORKS (live scan, saved networks, hidden network) tested against hostap replies written from sources, not recorded on a device; on a Batocera installation, several saved networks where `batocera-wifi` keeps them (after 43.1), tested against a fake script |
| Y7 | Plane mode (all radios off) | `batocera-planemode` | rfkill | S | **partial**: Batocera installation only (batocera-planemode in QUICK ACCESS); no plane mode on MiSTer (rfkill) |
| Y8 | ENABLE BLUETOOTH | `batocera-bluetooth enable/disable` | BlueZ | S | **untested on hardware**: MiSTer ENABLE BLUETOOTH (BlueZ SetPowered over the in-tree D-Bus client) never tried on a DE10-Nano |
| Y9 | PAIR BLUETOOTH PADS AUTOMATICALLY (scan + trust inputs, progress card) | `batocera-bluetooth trust input` | BlueZ D-Bus or MiSTer's pairing script | S | **untested on hardware**: MiSTer automatic pairing (Main's btpair after bt_reset_before_pair) never tried with real pads |
| Y10 | PAIR A BLUETOOTH DEVICE MANUALLY (live device list) | `batocera-bluetooth live_devices` | as Y9 | S | **untested on hardware**: MiSTer SEARCH FOR DEVICES and pairing agent never tried on a DE10-Nano (8BitDo, DS4, keyboards to check) |
| Y11 | BLUETOOTH DEVICE LIST: connect, disconnect, forget, forget all | `batocera-bluetooth list/connect/...` | as Y9 | S | **untested on hardware**: MiSTer DEVICE OPTIONS (connect, disconnect, forget, forget all) tested with a fake worker only |
| Y12 | CHECK FOR UPDATES with an "update available" toast | `batocera-upgrade --check-upgrade` (watcher every 24 h) | `update_all`/downloader check, once at startup when enabled | S | **untested on hardware**: automatic check on by default (`updates.enabled`), 30 s after the start then every 24 h, Batocera's UPDATE AVAILABLE toast; MiSTer: databases, Linux and MiSTerStation's release, the report shown in UPDATES; Batocera installation: `canupdate`; elsewhere: MiSTerStation's release; silent offline, one retry when the network comes up ([updater notes](../../porting/mister-system-update.md)); tested with fakes, not on a board |
| Y13 | UPDATE TYPE (stable/beta) | `SC:updates.type` | downloader channels | S | **untested on hardware**: Batocera installation: UPDATE TYPE (updates.type); MiSTer: early-access cores through OPTIONAL DATABASES (unofficial distribution), not tried on a board |
| Y14 | START UPDATE with progress, then APPLY (restart) | `batocera-upgrade` | downloader run + Main restart | S | **untested on hardware**: MiSTer START UPDATE, restart prompt and Linux update never run on a DE10-Nano (validated against Downloader on the PC) |
| Y15 | START LOCAL MEDIA UPDATE (update from a file on a drive) | `batocera-upgrade --check-media-upgrade` | a `misterstation-offline-update/` folder on the SD card or a USB drive: the files by URL (`mirror/`) and a MiSTerStation release, filled on a PC by `tools/offline-update/prepare_offline_update.py` | S | **untested on hardware**: MiSTer: START LOCAL MEDIA UPDATE in UPDATES runs START UPDATE's pipeline from the folder (databases, Main_MiSTer, Sinden driver, then the Linux image and a MiSTerStation release), no network, no clock (`update::local`, `update::release`, `guis::mister::updates`); Batocera installation: Batocera's entry, `--check-media-upgrade` then `--media-upgrade --media`. Unit tests only, see the [updater notes](../../porting/mister-system-update.md#start-local-media-update) |
| Y16 | STORAGE DEVICE: where user data/games live | `batocera-config storage` | games root on `/media/fat` vs USB vs network share; done: Main's storage switch in STORAGE, and the games of the merged drives and shares shown with the SD card's in Main's order ([game drives](../../porting/mister-game-drives.md)) | S | **untested on hardware**: MiSTer STORAGE switch (device.bin then restart) and Main finding the USB root never tried on a board |
| Y17 | BACKUP USER DATA to a drive with progress | `batocera-sync` | copy of `~/.emulationstation`, saves, MiSTer.ini | S | **partial**: Batocera installation only (batocera-sync); no MiSTer backup of ~/.emulationstation, saves and MiSTer.ini to a drive |
| Y18 | EJECT AN EXTRA DISK (then reload game lists) | `batocera-storage-manager eject` | `umount` of `/media/usb*`; done: EJECT in STORAGE, the lists reloaded when a merged drive or share goes; an ejected drive's merge is forgotten, as Batocera's | S | **untested on hardware**: MiSTer EJECT in STORAGE and the reload never tried with a real USB drive or share |
| Y19 | Drive hotplug prompt: "game drive detected, merge its games?" (yes / not now / ignore forever), then reload; "new drive detected": format and merge | `Window.cpp:1459-1622`, `POST /storage/event` | netlink block uevents, MiSTer's USB games layout; done: `/proc/self/mounts` (`POLLPRI`) and block uevents, Batocera's boxes and queue, choices by file system id, FORMAT & MERGE as exFAT written natively ([game drives](../../porting/mister-game-drives.md)); on a Batocera installation `POST /storage/event` feeds the same boxes, answered by `batocera-storage-manager` ([installation notes](../../porting/batocera-installation.md)) | S | **untested on hardware**: MiSTer drive prompts, POLLPRI on /proc/self/mounts, uevents and FORMAT & MERGE never tried on a DE10-Nano; cabinet events posted by hand only |
| Y20 | VIDEO OUTPUT selection | `batocera-config lsoutputs` | HDMI / analog (`direct_video`, `vga_mode`) | S | **untested on hardware**: MiSTer through VIDEO & AUDIO's VIDEO OUTPUT and ANALOG OUTPUT (direct_video, vga_mode) never tried on a board |
| Y21 | VIDEO MODE of the frontend | `batocera-resolution`, `SC:es.resolution` | MiSTer.ini `video_mode` / menu resolution | S | **untested on hardware**: MiSTer video_mode and fb_size in VIDEO & AUDIO (the frontend follows at restart) never tried on a board |
| Y22 | SCREEN ROTATION | `SC:display.rotate` | frontend rotation (ES `--screenrotate`) | S | **ported**: Batocera installation (display.rotate); on MiSTer, SYSTEM SETTINGS > DISPLAY > SCREEN ROTATION (`ScreenRotate`, kept in `SavedScreenRotate`; [system menus' notes](../../porting/mister-system-menus.md)) |
| Y23 | VARIABLE REFRESH RATE | `SC:display.vrr` | MiSTer.ini `vrr_mode` | S | **untested on hardware**: MiSTer vrr_mode in VIDEO & AUDIO never tried on a board |
| Y24 | AUDIO OUTPUT selection | `batocera-audio list/set` | HDMI vs analog | S | **untested on hardware**: Batocera installation: batocera-audio; MiSTer: both outputs always on, INI audio options (hdmi_audio_96k...) not tried on a board |
| Y25 | AUDIO PROFILE | `batocera-audio list-profiles` | likely none (PipeWire concept) | S | **ported**: Batocera installation (batocera-audio list-profiles); no MiSTer counterpart |
| Y26 | TIME ZONE | `batocera-timezone` | `/etc/localtime`, NTP | S | **untested on hardware**: MiSTer TIME ZONE (zone file, musl TZ reload) never tried on a board |
| Y27 | KEYBOARD LAYOUT / VARIANT | `batocera-keyboard` | console keymap, MiSTer.ini `keyrah_mode`-like options to check | S | **ported**: Batocera installation (batocera-keyboard); MiSTer skipped by the study (console keymap; KEYBOARD REMAP in CONTROLLERS) |
| Y28 | OS locale part of LANGUAGE | `SC:system.language` | probably none | S | **ported**: Batocera installation (system.language); no OS locale on MiSTer |
| Y29 | SERVICES (one switch per service: start/stop, enable at boot) | `batocera-services` | Samba, SSH, FTP, user-startup scripts | S | **untested on hardware**: MiSTer SERVICES (SSH, FTP, Samba on/off and at boot) tested on fakes only |
| Y30 | SECURITY (protect shares, show root password) | `batocera-config getRootPassword` | Samba/SSH credentials | S | **untested on hardware**: MiSTer SECURITY (root and Samba passwords, host keys, anonymous FTP) tested on fakes only |
| Y31 | CREATE A SUPPORT FILE (logs archive) | `batocera-support` | archive of logs and configs | S | **partial**: Batocera installation only (batocera-support); no MiSTer archive of logs and configurations |
| Y32 | Kill the running game / return to the menu (web API, hotkey) | `batocera-es-swissknife --emukill` | `load_core menu.rbf` through `/dev/MiSTer_cmd` | S | **untested on hardware**: Web API /emukill: MiSTer load_core menu.rbf, Batocera batocera-es-swissknife; not tried on a DE10-Nano |
| Y33 | Pad battery levels (feeds P2) | `batocera-padsinfo` every 15 s | sysfs `power_supply` scope=Device, uevents | S | **untested on hardware**: Pad battery from sysfs power_supply with uevents; a Bluetooth DS4 or Xbox pad's level never checked on hardware |
| Y34 | MISSING BIOS CHECK screen (installed systems / all, status, MD5, path) | `GuiBios.cpp`, `batocera-systems` | a MiSTer BIOS table (`boot.rom` per core folder) | S | **partial**: Batocera installation only (batocera-systems, GuiBios); no MiSTer BIOS table (boot.rom per core folder) |
| Y35 | CHECK BIOS FILES BEFORE RUNNING A GAME (warn, launch anyway) | `ViewController.cpp:494-516`; `ST:CheckBiosesAtLaunch` | as Y34; default off (Batocera true) | S | **partial**: Launch check only on a Batocera installation with batocera-systems; nothing on MiSTer |
| Y36 | Boot splash setting (splash, silent, none) | `SC:splash.screen.*` | MiSTer.ini `bootscreen` | S | **untested on hardware**: Batocera installation: SPLASH SETTING (splash.screen.*); MiSTer: bootscreen in VIDEO & AUDIO > BOOT, not tried on a board |
| Y37 | Kodi launcher and Kodi at boot | `batocera-kodi` | no Kodi on MiSTer | B | **n/a**: No Kodi on MiSTer, and not in Batocera 43.1's build |
| Y38 | CONTENT DOWNLOADER (pacman store) | `batocera-store` | Batocera packages | B | **untested on hardware**: Batocera installation: batocera-store; MiSTer: OPTIONAL DATABASES in downloader.ini, not tried on a board |
| Y39 | Updates via torrent | `batocera-upgrade-torrent` | Batocera images | B | **n/a**: Batocera image updates by torrent; no meaning on MiSTer |
| Y40 | ARCHITECTURE UPDATE | `batocera-architecture-compatibility` | Batocera images | B | **n/a**: Batocera image architecture changes; no meaning on MiSTer |
| Y41 | INSTALL ON A NEW DISK | `batocera-install` | OS installer | B | **ported**: Batocera installation only (batocera-install); OS installer, n/a on MiSTer |
| Y42 | FORMAT A DISK, EXTRA DRIVE FILESYSTEM TYPE | `batocera-format` | destructive; MiSTer users prepare SD/USB with Mr. Fusion/tools | B | **ported**: Batocera installation only (batocera-format, EXTRA DRIVE FILESYSTEM TYPE); MiSTer formats new drives only through FORMAT & MERGE (Y19) |
| Y43 | OVERCLOCK | `batocera-overclock` | fixed ARM clock; FPGA clocks per core | B | **ported**: Batocera installation only (batocera-overclock); fixed ARM clock on MiSTer |
| Y44 | CPU SECURITY MITIGATIONS | `batocera-mitigations` | x86 concept | B | **n/a**: x86 CPU mitigations; no meaning on the targets |
| Y45 | OVERSCAN | `batocera-config overscan` (RPi `config.txt`) | Pi-only, outside the frontend | B | **ported**: Batocera installation only (Pi config.txt overscan); n/a on MiSTer |
| Y46 | BRIGHTNESS (backlight) | `/sys/class/backlight` | no backlight; plain ES mode: SYSTEM SETTINGS > HARDWARE where a backlight exists (2026-11-21, `src/app/guis/gui_menu.rs`) | B | **ported**: Batocera installation and plain ES mode where a backlight exists; no backlight on MiSTer |
| Y47 | LED HARDWARE, button/power LED colors, multimedia keys | `batocera-led-handheld`, `batocera-gameforce` | handheld hardware | B | **ported**: LED HARDWARE on a Batocera installation with a colour LED; handheld multimedia keys n/a |
| Y48 | DMD settings (pinball dot matrix) | `batocera-services`, `SC:dmd.*` | pinball cabinets | B | **ported**: Batocera installation only (DMD server, format, ZeDMD brightness); n/a on MiSTer |
| Y49 | MULTISCREENS (backglass themes, second/third outputs) | `batocera-backglass` | single output | B | **ported**: Batocera installation only (backglass, DMD screen outputs); single output on MiSTer |
| Y50 | SUSPEND SYSTEM (quit menu) | `batocera-shutdown gui` | no suspend; plain ES mode: systemd's or elogind's suspend where allowed (2026-11-21, `src/app/api_system.rs`) | B | **ported**: Batocera installation (batocera-shutdown gui) and plain ES mode (systemd or elogind); no suspend on MiSTer |
| Y51 | HDR | `batocera-resolution supportHdr` | HDMI HDR output of Main is a core-side setting | B | **n/a**: Batocera's HDR switch not ported; MiSTer's own hdr option is editable in VIDEO & AUDIO |

The hardware PS3-controller toggle, the file manager (F1), `batocera-nfc`,
the pre-gamelist hook script and the Windows-only options are further B
items with no user value outside Batocera; they are not counted.
`batocera-nfc` (the game menu's NFC tag writing) and the pre-gamelist
hook are done on a Batocera installation (2026-11-16, see the
[web API notes](../../porting/batocera-web-api.md) and the
[installation notes](../../porting/batocera-installation.md)).

## 27. Implementation order (dependency waves)

Each wave is a set of agents working in parallel on **disjoint files**;
a wave starts when the previous one is merged. Every agent follows
`CLAUDE.md` (ES defaults, free when unused, cost notes, tests, porting notes
under `docs/porting/`). New modules are named after the feature (the
Batocera file names are given only as references).

### Wave 0: infrastructure

| Agent | Items | Files |
|---|---|---|
| 0a settings | A1, A2, new setting keys with ES defaults, per-system override helper | `src/core/settings.rs`, `src/core/system_conf.rs` (new) |
| 0b menu framework | A4, P9, P10, A9 | `src/app/guis/gui_settings.rs`, `src/core/components/menu_component.rs`, `component_list.rs`, new `component_tab.rs`, `scrollbar_component.rs`, `multi_line_menu_entry.rs`, `src/app/guis/gui_file_browser.rs` |
| 0c notifications | A5, A6, A7, A8, P8 | `src/core/window_impl.rs`, `src/core/window.rs`, `src/core/power_saver.rs`, `src/app/guis/gui_info_popup.rs`, new `async_notification_component.rs`, `gui_loading.rs` |
| 0d input helpers | A10, P6 | new `src/core/multi_state_input.rs`, new `src/core/guis/gui_text_edit_popup_keyboard.rs`, `src/core/guis/gui_text_edit_popup.rs` (factory hook) |
| 0e HTTP | A11, A12 | `src/core/http_req.rs`, new `web_image_component.rs` |
| 0f data model | D1-D5, D13 (with report A4) | `src/app/meta_data.rs`, `src/app/gamelist.rs` |
| 0g startup | A3, A14, A15, A16 | `src/app/es_main.rs`, `src/core/platform.rs`, new `src/core/splash.rs` |

### Wave 1: data, systems, collections

| Agent | Items | Files |
|---|---|---|
| 1a systems | D14, D23-D32, D35, E1, G-5, V14 | `src/app/system_data.rs`, `src/app/platform_id.rs`, `src/core/utils/file_system_util.rs` |
| 1b file data and launch | D8 (new `lang_parser.rs`), D9, D10, D12, D24 apply, F4, F5, F13, V5, V6, E7-E13, G-3 | `src/app/file_data.rs`, new `src/app/lang_parser.rs`, `src/app/es_main.rs` (E10), `src/app/mister/launcher.rs` (D10, E10) |
| 1c reference data | D6, D7, D33, D34, D11/G-6/S30 hasher | new `src/app/genres.rs`, `src/app/file_tag.rs`, `src/app/hasher.rs`, `src/core/mame_names.rs` |
| 1d gamelist tools | D15-D19, D21 | `src/app/gamelist.rs` (after 0f) |
| 1e sorting and filters | F1-F3, F6, F8, F9, C5 evaluation | `src/app/file_sorts.rs`, `src/app/file_filter_index.rs`, `src/core/utils/string_util.rs` |
| 1f collections | C1-C4, C6, C8, C9, C11 | `src/app/collection_system_manager.rs` |
| 1g options engine | E4, E6 | new `src/app/custom_features.rs`, `src/app/mister/mgl.rs` |

### Wave 2: views, navigation, menus

| Agent | Items | Files |
|---|---|---|
| 2a game list views | N1-N4, N10, F6/F10 bindings, M8, M21, M23, U2, V7-V10, V12 hooks | `src/app/views/gamelist/*` |
| 2b system view and controller | N5-N9, F7, C12, D19 reload, E3, I5, M6, M7, M16, V2, V3 | `src/app/views/system_view.rs`, `src/app/views/view_controller.rs`, `src/app/views/ui_mode_controller.rs` |
| 2c name formatter | V4, V11, V13 | new `src/app/views/gamelist/game_name_formatter.rs`, `src/app/components/text_list_component.rs` |
| 2d game menu and editor | G-1, G-2, G-4, G-7, C5 editor, C7, F8 entry, F11, N3, N4 | new `src/app/guis/gui_game_options.rs`, `gui_meta_data_ed.rs`, `gui_gamelist_options.rs`, `gui_gamelist_filter.rs` |
| 2e main menu | M1-M5, M9, M10, M13-M15, M17-M20, M22, M26, M27, D20-D22, F12, U1, U3, AU8, T5; hidden stub entries for every wave-3 and wave-4 feature | `src/app/guis/gui_menu.rs`, new `gui_theme_configuration.rs` |
| 2f collection and emulator menus | C10, C13, D28-D29 UI, E2, E5 | `src/app/guis/gui_collection_systems_options.rs`, new `gui_emulator_settings.rs`, `gui_system_options.rs` |
| 2g new view type | V1 | new `carousel_game_list_view.rs`, `carousel_component.rs` |

### Wave 3: services (parallel, each self-contained)

Menu entries for these features are stubbed (hidden) by agent 2e, so no
wave-3 agent edits `gui_menu.rs`; each one only fills in its stub's action.

| Agent | Items | Files |
|---|---|---|
| 3a scrapers core | S1-S4, S10, S11, S15-S23, S27, S28 | `src/app/scrapers/scraper.rs`, `screen_scraper.rs`, `games_db_json_scraper*.rs`, `src/app/meta_data.rs` (merge only) |
| 3b scraper engines | S5-S9, S12-S14, S30 hook | new `arcade_db_json_scraper.rs`, `hfs_db_scraper.rs`, `igdb_scraper.rs` |
| 3c scraper UI | S24-S26, S29, S31 | `gui_scraper_start.rs`, `gui_scraper_multi.rs`, `gui_game_scraper.rs`, `scraper_search_component.rs`, new `threaded_scraper.rs` |
| 3d music | AU1-AU7, AU9, AU10, SV1 | `src/core/audio_manager.rs`, `src/core/audio/*`, `src/core/sound.rs`, `src/app/volume_control.rs`, new `gui_favorite_music_selector.rs` |
| 3e overlays | P1-P5, P7, M11, M12 | `src/core/window_impl.rs` (render hooks only), new overlay components, `src/core/guis/gui_msg_box.rs` |
| 3f input | I1-I15, M24 | `src/core/input_manager.rs`, `src/core/input_config.rs`, `src/core/guis/gui_input_config.rs`, `gui_detect_device.rs`, new `gun_manager.rs`, new `gui_controllers_settings.rs` |
| 3g screensaver and video | SV2-SV8, VI1-VI3, VI5, VI6 | `src/app/system_screen_saver.rs`, screensaver option GUIs, `src/core/video/*`, video components |
| 3h scripting | X1-X4 | `src/core/scripting.rs` |
| 3i save states and viewers | K1-K5, J1-J6 | new `save_state_*.rs`, `gui_save_state.rs`, `gui_image_viewer.rs`; `src/app/views/view_controller.rs` (K4 launch hook only) |
| 3j RetroAchievements | H1-H7 | new `retro_achievements.rs`, its GUIs |
| 3k web API and Zaparoo | W1-W6, M25 | new `src/app/services/*`, `src/app/zaparoo.rs`, `resources/services/` |
| 3l content | A13, W7 | new `content_installer.rs`, `gui_theme_installer.rs` |

### Wave 4: system integration and cross-cutting passes

| Agent | Items | Files |
|---|---|---|
| 4a system API | `SystemApi` trait + generic Linux backend; Y1-Y3, Y32 | `src/app/api_system.rs` and `src/app/api_system/` (landed there) |
| 4b MiSTer backend | Y4-Y36 MiSTer side, per the MiSTer-internals research | `src/app/mister/*` (landed in `src/app/mister/system/`) |
| 4c system menus | network, Wi-Fi, Bluetooth, updates, storage, display, audio output, services, information, BIOS screens | new GUIs under `src/app/guis/` |
| 4d localization | T2-T4 (catalog infrastructure first, then a mechanical pass over every UI string with ES's English as the msgid) | `src/core/locale.rs` (new), then all GUI files: run alone, after the other agents of the wave are merged |
| 4e accessibility | T1 | new `src/core/text_to_speech.rs`, hooks in components (after 4d) |

Not scheduled: S32 (not recommended), VI4 (same work as A14) and every
class B item.

## 28. RetroPie features Batocera removed (the port keeps them)

Not new features, but a Batocera-derived change must never drop them:

* Random collection and its settings (`RandomCollection*`), "get new random
  games", collection edit mode (Y), double press removes from favorites,
  `CollectionsShowParenthesisData`, `DefaultScreenSaverCollection`.
* LAUNCH SYSTEM SCREENSAVER in the list options; Select starting the
  screensaver on the system view (`ScreenSaverControls`).
* Favorite heart image in lists; `LeadingArticles`; `UseFullscreenPaging`;
  `DisableKidStartMenu`.
* `SaveGamelistsMode` (on exit / always / never), `AsyncFileIO`,
  `BackgroundIndexing`, `SystemSleepTime`, `VlcScreenSaverResolution`,
  subtitle settings, AUDIO CARD / AUDIO DEVICE / OMX AUDIO DEVICE pickers.
* RESTART EMULATIONSTATION, QUIT EMULATIONSTATION on Linux, `ConfirmQuit`.
* `--no-confirm-quit` and `--scrape` command-line options.
* The interactive batch scraper ("user decides on conflicts").
* The screensaver's "add to collection" control.

## 29. Open questions for the user

1. **Option delivery (E6).** How should emulator/core options reach the
   game: new `<command>` tags, environment variables, a per-launch conf
   file? On MiSTer, may MiSTerStation write MiSTer.ini `[core]` sections or
   MGL attributes, or should those options stay out of scope?
2. **Credentials.** The ScreenScraper dev id (ES's scrambled key is kept),
   an HfsDB developer login, a RetroAchievements web API key: does the
   project apply for its own, or are these user-supplied only?
3. **PDF manuals (J1).** Options: call an external `pdftoppm` when present
   (absent on MiSTer), bundle a C renderer behind a feature flag (MuPDF or
   poppler: large), or support CBZ/images only on MiSTer.
4. **Web API (§25).** Off by default and localhost-only; for public access,
   add a shared token (not in Batocera)? Keep the destructive routes
   (`/removegames`, `/restart`)?
5. **Bundled data from Batocera** (MIT): `genres.xml`, `gamesdb.xml`
   (gun/wheel games), `arcaderoms.xml`, flag images, translations (`.po`).
   Re-use them as data, or rebuild them from upstream sources?
6. **Translations (T2).** The msgids must be ES's English strings; Batocera's
   catalogs use reworded English. Re-key Batocera's translations onto ES's
   strings, or start new catalogs?
7. **Save states on MiSTer (§14).** Without a way to load a slot at launch,
   the manager would only view, delete and copy states. Worth it?
8. **RetroAchievements on MiSTer (§16).** Is a cheevos-capable Main_MiSTer
   in scope? Without it the RA screens are a viewer only.
9. **Batocera presets.** Besides per-feature switches defaulting to ES, do
   you want a single "Batocera behavior" preset (button layout, sort,
   folders, decorations, music...)?
10. **"Basic" UI mode (U3)** and the class-B RetroArch options (§13): skip
    entirely, or expose them as `es_features.cfg` examples for RetroArch
    `<command>` users?
11. **Scripting (X2).** Fire Batocera's event names as well (behind a
    switch), so Batocera user scripts work unchanged?

[^batocera-es]: batocera-emulationstation at 703116c6a
[^batocera-menu]: Batocera GuiMenu.cpp (main menu tree)
[^batocera-api]: Batocera ApiSystem.cpp (system integration scripts)
[^batocera-http]: Batocera HttpServerThread.cpp (web API)
[^batocera-features]: Batocera CustomFeatures.cpp (es_features.cfg)
[^es]: EmulationStation (RetroPie fork)
[^es-menu]: RetroPie ES GuiMenu.cpp
[^report]: What MiSTerStation could take from Batocera's EmulationStation fork
[^features]: MiSTerStation features
[^follow-ups]: Open porting follow-ups
