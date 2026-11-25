---
type: Reference
title: "Performance baseline (wave 6, phase A)"
description: "The measurement harness of the wave 6 performance pass, how to run it, the per-screen baseline of MiSTerStation against the reference ES, and the ranked hot spots grouped for parallel work."
tags: [performance, profiling, baseline, wave-6, de10-nano, harness]
status: draft
generated: { by: claude-code/claude-sonnet-5-5, at: 2026-11-25T13:00:00Z }
sources:
  - { id: es, resource: "https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d", title: "EmulationStation (RetroPie fork) at d9efd746, the reference build of target/es-reference" }
  - { id: roadmap, resource: /roadmap.md, title: "Roadmap — wave 6" }
  - { id: es-reference, resource: /es-reference.md, title: "Reference ES build, differential tests and screen comparisons" }
  - { id: valgrind, resource: "https://valgrind.org/docs/manual/cl-manual.html", title: "Callgrind manual" }
  - { id: heaptrack, resource: "https://github.com/KDE/heaptrack", title: "heaptrack" }
---

# Performance baseline (wave 6, phase A)

> Part of the [research notes](index.md).
> See also: [Roadmap](../roadmap.md) · [Reference ES](../es-reference.md) · [Development](../development.md)

Wave 6[^roadmap] reviews every screen for disk I/O, memory, CPU and GPU
work while staying 1:1 with ES[^es]. This document is its phase A: the
harness that measures a screen the same way on MiSTerStation and on the
reference ES[^es-reference], the baseline it produced, and the hot spots
it found, grouped so they can be split across parallel agents. Nothing
was optimized for it.

# 1. Method

## 1.1 What runs

| Name | Program | Build |
|---|---|---|
| `ms` | MiSTerStation, software renderer, desktop window (minifb) | `cargo build --profile profiling --features perf-stats,mister-system` (release code generation, symbols kept; the baseline's non-MiSTer scenarios ran without `mister-system`, whose code they don't reach) |
| `msgl` | MiSTerStation, OpenGL 2.1 renderer through SDL2 | `--features perf-stats,sdl,gl`, run with `--video sdl --renderer gl` |
| `es` | Reference ES, OpenGL 2.1 on Mesa's llvmpipe (one thread, `LP_NUM_THREADS=0`) | `scripts/build-es-reference.sh` (`target/es-reference`) |

The DE10-Nano build (`--no-default-features`, framebuffer and evdev) can't
open a display on a PC; `ms` runs the same software renderer and the same
code above the platform layer, so only the presentation differs (minifb
copies the dirty area to an X image, fbdev copies it to the framebuffer).

Every run starts the program headless under its own `Xvfb` (1280x720,
24 bits), on a fresh copy of a fixture home with the pinned carbon theme,
with `--windowed --resolution 1280 720 --no-splash`, from the repository
root (MiSTerStation finds `resources/` there). Keys are sent with
`xdotool`, with the same xdotool key names for both programs (the
fixture's `es_input.cfg`: Return = A, BackSpace = B, F5 = START, space =
SELECT, Page_Up/Page_Down = shoulders, arrows = d-pad). Before each run
the files of the home, the theme and the binary are dropped from the page
cache (`POSIX_FADV_DONTNEED`, no root needed), so start-up reads are cold;
shared libraries stay cached. `--warm` keeps the cache.

Fixture homes (`tools/profile/profile_screens.py homes`, cached under
`target/profile/homes/`):

| Home | Content |
|---|---|
| `fixture` | `tools/es-reference/fixtures/home`: 2 systems, 5 games, no media (the screen-comparison home) |
| `media` | 3 systems (nes, snes, megadrive) of 200 games each, every game with full metadata and a 320x240 PNG image |
| `large` | 30 systems: one of 5,000 games with images and metadata, 29 of 100 games with metadata |

## 1.2 Scenarios

Each scenario is a list of steps (keys, holds, waits, screenshots) cut
into **phases**; the harness records a timestamp and `/proc` counters at
every phase boundary. Every scenario starts with `startup` (launch to
first frame) and `settle` (2 s), and ends with `end` (SIGTERM, clean exit).

| Scenario | Home | Phases (after `startup`, `settle`) | ES |
|---|---|---|---|
| `startup` | fixture | `idle` 3 s | yes |
| `idle` | media | `idle` 10 s on the system view | yes |
| `system-scroll` | media | `steps` (10 x Right), `hold` (Right held 4 s), `after` | yes |
| `gamelist-basic`, `-detailed`, `-video`, `-grid` | media, `GamelistViewStyle` forced | `list-idle`, `list-steps` (10 x Down), `list-hold` (Down held 4 s), `list-pages` (4 x Page_Down), `list-back` | yes |
| `menu` | fixture | `menu-idle`, then `open-<entry>` for each main menu entry (open, 3 x Down, close), `close` | yes (ES's entries) |
| `metadata-editor` | media | `options` (SELECT menu), `editor` (ES: OPTIONS > EDIT; MiSTerStation: game menu, A held), `editor-idle`, `editor-scroll`, `text-entry` (NAME, on-screen keyboard), `close` | yes |
| `launch` | media | `launch` (A on a game, command `true %ROM%`), `after` | yes |
| `dialogs` | fixture | `quit-menu`, `msgbox` (QUIT EMULATIONSTATION confirmation), `msgbox-idle`, `close` | yes |
| `screensaver-dim`, `-black`, `-slideshow` | media, `ScreenSaverTime` 3 s | `screensaver` 10-12 s | yes |
| `mister-menus` | fixture | MiSTer mode (system menus always shown) in a `bwrap` sandbox (fake `/sys/module/MiSTer_fb/parameters/mode`, empty `/media/fat`): `open-system-settings`, `system-idle`, then each SYSTEM SETTINGS screen except BLUETOOTH (host BlueZ) and UPDATES (network) | no |
| `large-startup` | large | `idle` 3 s | yes |
| `large-startup-batocera` | large, Batocera's carbon (pinned b921e173, sparse: XML, fonts, small art, subset shaders, logos) | `idle` 3 s | no |
| `menus-batocera` | fixture, Batocera's carbon | `main-menu`, `submenu` (UI SETTINGS), `option-popup` (SCRAPER's source list), `msgbox` (QUIT > RESTART confirmation), `text-entry` (game menu, metadata editor, NAME keyboard), `close`; screenshots of each | no |
| `gamelist-basic-batocera`, `gamelist-detailed-batocera` | media, Batocera's carbon, basic / detailed | the game list steps (`list-idle`, `list-steps`, `list-hold`, `list-pages`, `list-back`): carbon's text list `<itemTemplate>` rows (basic) or glow, extra colors (detailed), scrollbar and `lines` (both) | no |
| `large-gamelist` | large, detailed | `carousel` (5 x Right, 5 x Left), `enter` (5,000-game list), `list-hold`, `list-pages`, `back` | yes |
| `huge-startup`, `huge-idle`, `huge-saver` | huge (30 systems of 667 games, 20,010 games, all with full metadata and a 320x240 image; 1,334 of them arcade or Neo Geo games) | `idle` 3 s; `idle` 30 s on the system view; dim screensaver after 3 s, `screensaver` 30 s | yes |

`PROFILE_RES=WxH` sets the resolution of every run (1280x720 by
default); 640x360 is the frame the DE10-Nano's integer scaling gives on
a 1080p output.

## 1.3 Tools and metrics

`--tool` selects how the program is run; `all` runs the four in turn.

* **`stats`** (default): the program alone. MiSTerStation's `perf-stats`
  feature (`src/core/perf_stats.rs`, compiled out otherwise) wraps the
  global allocator with counters and appends one line per presented frame
  to `$MISTERSTATION_PERF_LOG` (frames that present nothing are summed per
  10 ms: an idle loop runs tens of thousands of times per second): wall
  clock, thread and process CPU time, user-space instructions
  (`perf_event_open`, when the kernel allows it; on a hybrid CPU the
  counter counts on one core type only, so frames run on the other type
  read 0: run the harness under `taskset` on the performance cores,
  `/sys/devices/cpu_core/cpus`), allocations and bytes,
  live and peak heap, draw commands and vertices, pixels the software
  renderer cleared, drew (draw-command bounds clipped to the dirty area,
  an upper bound) and presented, and every 30 frames the texture memory
  of ES's `MaxVRAM` accounting (`TextureResource::getTotalMemUsage`,
  `Font::getTotalMemUsage`, `getTotalTextureSize`) and the real texel
  bytes. For ES, `tools/profile/es-frame-shim.c` (LD_PRELOAD) wraps
  `SDL_GL_SwapWindow` and `malloc`/`free` and writes the same columns
  (heap in use from `mallinfo2`). The harness adds per phase the `/proc`
  CPU time (`utime + stime`), I/O counters (`rchar`, `syscr`,
  `read_bytes`), `VmRSS` and `VmHWM`.
* **`strace`**: `strace -f -y -C`; the analyzer counts every syscall,
  then per path (fds resolved by `-y`, `openat(dirfd, relative)` joined)
  the opens, directory opens, stats, fstats, failures, directory reads,
  reads and bytes, grouped by class (home, ROMs, theme, resources, system
  fonts, system, sysfs...), and lists the paths opened or stat'ed more
  than once.
* **`heaptrack`**: total allocation calls, temporary allocations, peak
  heap and RSS, and the top allocation sites (`heaptrack_print`)[^heaptrack].
* **`callgrind`**: valgrind's instruction counts (`Ir`), dumped at every
  phase boundary with `callgrind_control` (deterministic up to the
  number of frames a phase gets, so compare `Ir` per frame), with the top
  functions per phase[^valgrind]. Waits are scaled by 4 (`--scale`).
  The `perf-stats` clocks go through the C library's `clock_gettime`:
  from 2026-11-09 to 2026-11-16 they used rustix's vDSO parser, which
  faults under valgrind, and every harness binary crashed at start
  under callgrind.

Caveats:

* Xvfb has no vertical blank: neither program is throttled to 60 Hz, so
  frame rates are "as fast as possible". CPU per frame and CPU per second
  of a phase are the comparable figures.
* ES's per-frame CPU includes llvmpipe rasterizing the whole screen on
  the CPU; MiSTerStation's software renderer only draws the dirty area.
  On the DE10-Nano ES does not exist; this ES column is the behavioral
  reference (what work ES does: files, allocations, loads), not a speed
  target.
* The development PC has a hybrid Intel CPU: `perf_event_open`'s generic
  instruction counter only counts on one core type, so the `instr`
  column is unreliable there (use callgrind). On ARM boards it is exact
  when the kernel has the PMU.
* ES under callgrind is impractical: llvmpipe's frames take tens of
  seconds there and even its start-up did not reach a frame in 10
  minutes. ES's start-up CPU is compared from the `stats` runs (process
  CPU up to the first frame).
* heaptrack slows MiSTerStation down to a crawl while its loop spins
  (section 3.5); use it for allocation sites, not timings.

# 2. How to run

```sh
# one scenario, both programs, frame/CPU/heap/RSS counters
scripts/profile-screens.sh --app both gamelist-detailed
# everything, every tool (hours: callgrind and heaptrack are slow)
scripts/profile-screens.sh --app both --tool all all
# the file system calls of one scenario, MiSTerStation only
scripts/profile-screens.sh --app ms --tool strace large-startup
# a labelled run, then the before/after comparison
scripts/profile-screens.sh --label before --tool stats,callgrind idle gamelist-grid
#   ... change the code ...
scripts/profile-screens.sh --label after --tool stats,callgrind idle gamelist-grid
scripts/profile-screens.sh diff before after          # writes target/profile/after/diff-before.md
# the OpenGL variant
MS_FEATURES=sdl,gl CARGO_TARGET_DIR=target/profile-gl scripts/profile-screens.sh \
  --ms-name msgl --ms-args '--video sdl --renderer gl' idle
scripts/profile-screens.sh list                       # the scenarios
```

`scripts/profile-screens.sh` builds MiSTerStation (`--profile profiling
--features perf-stats,mister-system`) unless `MS_BIN` names a binary, then runs
`tools/profile/profile_screens.py`. Results go to `target/profile/<label>/`:
`summary.md` (overview table, then per scenario the headline metrics,
the per-phase table, callgrind phases, file syscalls by class and the
repeated paths), `summary.json`, and one folder per program, tool and
scenario with the raw data (`frames.tsv`, `run.json` with the marks and
`/proc` samples, `strace.txt`, `heaptrack*.zst` and `heaptrack.txt`,
`callgrind.out.N` and their annotations, screenshots of each step,
`stdout.txt`, `es_log.txt`). `summary LABEL` re-analyzes a label without
running anything.

An optimization proves itself with `diff`: per scenario the start-up
time, RSS and heap peaks, and per phase CPU %, CPU per frame,
allocations and bytes per frame, pixels drawn and presented, read calls,
callgrind `Ir` and `Ir` per frame, strace counts and heaptrack totals,
before and after, for the scenarios both labels ran. Wall-clock figures
are noisy (the first frame of a cold start varies by 30 % or more from
run to run, CPU percentages by a few points): prove a gain with the
counts (callgrind `Ir`, allocations, pixels, syscalls, which move by a
few percent at most) and repeat the timing runs. Screenshots of every
step sit next to the numbers;
`scripts/compare-screens.sh` and the reference tests stay the
correctness net.

On the boards: a `perf-stats` build (add the feature to the ARM build
command of the development notes) runs as is on a DE10-Nano or a
Raspberry Pi with `MISTERSTATION_PERF_LOG=/tmp/frames.tsv`; the log is a
plain TSV (columns in its header) giving per frame CPU, allocations,
pixels and, when the kernel has the PMU, instructions. qemu-arm can't
count instructions (Debian's build has no TCG plugins); x86 callgrind
counts are the architecture-neutral proxy. DE10-Nano times are estimated
here at 600 M instructions per second (Cortex-A9 at 800 MHz, about 0.75
instruction per cycle on this kind of code), about 20 times slower than
the PC.

# 3. Baseline

Label `baseline`, 2026-11-02, on the development PC (x86-64, 16
threads, hybrid Intel CPU), MiSTerStation at the commit adding the
harness (main `d04ff0a` plus `perf-stats`), reference ES `d9efd746`. The
raw results are in `target/profile/baseline/` (not committed:
regenerate with the commands of section 2).

## 3.1 Headlines

* **Start-up is already better than ES**: first frame 80-260 ms against
  ES's 250-1,200 ms on the small homes (process CPU 178 ms against 270
  ms on the fixture home), 583 ms against 853 ms with 30 systems and
  8,050 games (1.40 s of CPU against 1.38 s, both loading gamelists on
  several threads), with half the allocations and a quarter of ES's RSS
  (ES's includes Mesa and LLVM).
* **MiSTerStation never rests.** Its main loop has no frame pacing when
  nothing changes: on every static screen it spins at 20,000-43,000
  iterations per second, using 77-89 % of a core and allocating 60-340
  times per iteration (2-3 million allocations per second), while
  presenting nothing (`idle px/s` = 0: the dirty rectangles work). On
  the DE10-Nano, one of the two Cortex-A9 cores is busy whenever the
  frontend shows anything, next to Main_MiSTer. ES is paced by the GL
  swap's vertical blank on real hardware (not in Xvfb).
* **A frame that changes is expensive.** The carousel's full-screen
  redraw costs about 215 M instructions (91 % in the software
  rasterizer's rectangle loop), which is about 360 ms on the DE10-Nano:
  3 frames per second. Holding Down in a detailed game list costs 82 M
  instructions per drawn frame (about 7 frames per second there).
* **File system work is mostly ES's**, and MiSTerStation does less of it
  than ES everywhere except in menus, where it re-reads the same
  resource SVGs on every menu (158 opens of `option_arrow.svg` in the
  menu walk, 52 for ES).
* **Bugs found**: MiSTerStation aborts on every game launch from a game
  list ("RefCell already borrowed", section 3.8).

## 3.2 Start-up and memory

First frame: from the program's start to its first frame after loading
(ES's window-creation swap is skipped). Allocations: up to that frame.
RSS and heap: peaks over the scenario. MaxVRAM: ES's accounting of the
textures and font atlases (`getTotalMemUsage`, alpha atlases counted at
4 bytes per texel, as in ES); texel MB: the real texture bytes.

| Scenario | first frame ms (MS / ES) | allocations before it (MS / ES) | RSS peak MB (MS / ES) | heap peak MB (MS / ES) | MaxVRAM textures + fonts MB (MS) | texel MB (MS) |
|---|---|---|---|---|---|---|
| startup | 174 / 308 | 116,392 / 282,959 | 35.7 / 163.6 | 23.0 / 57.0 | 2.6 + 12.0 | 4.9 |
| idle | 136 / 339 | 194,714 / 415,052 | 39.7 / 175.0 | 25.8 / 65.8 | 3.1 + 12.0 | 5.4 |
| system-scroll | 153 / 320 | 194,728 / 415,191 | 39.6 / 175.4 | 25.8 / 65.8 | 3.1 + 12.0 | 5.4 |
| gamelist-basic | 131 / 307 | 196,169 / 396,731 | 42.4 / 172.9 | 27.8 / 63.6 | 3.3 + 16.0 | 6.5 |
| gamelist-detailed | 90 / 1,121 | 194,937 / 414,221 | 45.0 / 179.9 | 29.9 / 66.9 | 3.6 + 20.0 | 7.8 |
| gamelist-video | 108 / 589 | 194,706 / 423,295 | 45.0 / 180.1 | 29.9 / 66.4 | 3.6 + 20.0 | 7.8 |
| gamelist-grid | 216 / 1,192 | 196,513 / 422,111 | 60.8 / 224.9 | 45.2 / 92.6 | 21.3 + 12.0 | 23.6 |
| menu | 257 / 252 | 118,373 / 282,841 | 40.7 / 178.3 | 25.7 / 62.3 | 2.6 + 12.0 | 5.6 |
| metadata-editor | 106 / 372 | 194,716 / 413,762 | 44.1 / 182.2 | 31.2 / 72.0 | 3.6 + 20.0 | 8.5 |
| dialogs | 112 / 286 | 116,532 / 283,122 | 37.8 / 174.0 | 24.0 / 59.9 | 2.6 + 12.0 | 5.6 |
| screensaver-dim | 115 / 350 | 194,717 / 415,030 | 39.3 / 176.8 | 25.8 / 65.8 | 3.1 + 12.0 | 5.4 |
| screensaver-black | 127 / 299 | 194,717 / 415,072 | 39.8 / 177.7 | 25.8 / 65.9 | 3.1 + 12.0 | 5.4 |
| screensaver-slideshow | 96 / 306 | 194,715 / 415,115 | 44.4 / 179.2 | 30.4 / 66.5 | 3.4 + 20.0 | 7.6 |
| mister-menus | 81 / - | 117,931 / - | 39.3 / - | 24.0 / - | 2.6 + 12.0 | 5.6 |
| large-startup | 583 / 853 | 1,203,324 / 1,724,814 | 94.7 / 243.7 | 60.3 / 127.0 | 6.0 + 16.0 | 6.5 |
| large-gamelist | 362 / 1,509 | 1,203,313 / 1,806,637 | 98.6 / 256.4 | 64.2 / 132.8 | 7.6 + 24.0 | 10.4 |

The grid view decodes every visible game image at full size: 21 MB of
textures for the 200-game list (ES does the same). The font atlases are
counted 12-24 MB by ES's accounting but hold 1 MB of alpha texels each.

## 3.3 Steady phases

MiSTerStation: CPU of the phase, main loop iterations per second,
allocations (and KB) per iteration, iterations that changed the screen
("drawn frames") per second, thread CPU per drawn frame, megapixels
presented per second. ES: CPU, frames per second (each one a full
redraw by llvmpipe on its own thread), CPU per frame, allocations per
frame. Xvfb has no vertical blank: neither program is throttled. The
`mister-menus` rows come from a build with `mister-system`.

| Scenario / phase | MS CPU % | MS loops/s | MS allocs (KB) / loop | MS drawn frames/s | MS ms / drawn frame | MS Mpx/s presented | ES CPU % | ES fps | ES ms / frame | ES allocs (KB) / frame |
|---|---|---|---|---|---|---|---|---|---|---|
| startup / idle | 81.7 | 31,776 | 63.0 (20.1) | 22.0 | 4.16 | 1.30 | 97.0 | 30.0 | 32.3 | 161.0 (2,133.3) |
| idle / idle | 80.2 | 36,267 | 63.6 (20.7) | 0.0 | - | 0.00 | 95.3 | 46.1 | 20.6 | 295.0 (3,130.6) |
| system-scroll / steps | 95.0 | 4,250 | 63.9 (20.7) | 39.5 | 21.46 | 35.82 | 96.5 | 32.1 | 30.2 | 326.7 (3,173.5) |
| system-scroll / hold | 95.4 | 3,374 | 63.8 (20.5) | 36.7 | 23.64 | 32.14 | 95.6 | 45.6 | 20.9 | 338.0 (3,182.6) |
| system-scroll / after | 81.0 | 31,990 | 63.6 (20.4) | 41.5 | 3.19 | 2.40 | 93.0 | 64.0 | 14.4 | 295.0 (3,130.4) |
| gamelist-basic / list-idle | 84.7 | 20,552 | 86.0 (177.1) | 0.0 | - | 0.00 | 97.0 | 24.7 | 39.2 | 185.0 (2,627.5) |
| gamelist-basic / list-steps | 85.6 | 20,015 | 86.0 (177.1) | 2.9 | 18.13 | 0.62 | 95.7 | 24.1 | 39.4 | 187.9 (2,640.9) |
| gamelist-basic / list-hold | 85.7 | 17,766 | 86.0 (177.2) | 13.5 | 9.79 | 3.30 | 91.9 | 37.4 | 24.6 | 190.5 (2,642.2) |
| gamelist-basic / list-pages | 82.8 | 19,812 | 86.0 (177.2) | 1.6 | - | 0.40 | 96.7 | 28.4 | 34.3 | 193.3 (2,633.6) |
| gamelist-basic / list-back | 82.1 | 28,324 | 63.7 (21.3) | 31.8 | 6.73 | 11.22 | 96.8 | 25.6 | 37.3 | 225.9 (2,696.7) |
| gamelist-detailed / list-idle | 87.6 | 13,730 | 113.3 (266.8) | 0.0 | - | 0.00 | 90.7 | 64.3 | 14.1 | 268.0 (3,309.8) |
| gamelist-detailed / list-steps | 74.3 | 8,897 | 113.4 (316.7) | 2.9 | - | 1.87 | 89.6 | 56.7 | 15.7 | 294.3 (3,608.4) |
| gamelist-detailed / list-hold | 75.2 | 7,763 | 111.7 (364.6) | 19.2 | 9.30 | 5.45 | 88.5 | 62.2 | 14.2 | 274.6 (3,563.8) |
| gamelist-detailed / list-pages | 32.6 | 3,763 | 113.5 (319.8) | 1.5 | - | 0.96 | 89.4 | 58.7 | 15.1 | 286.5 (3,561.4) |
| gamelist-detailed / list-back | 59.3 | 10,210 | 63.8 (21.9) | 9.4 | 15.60 | 4.97 | 94.5 | 67.4 | 14.0 | 300.9 (3,295.2) |
| gamelist-video / list-idle | 84.6 | 16,325 | 113.3 (266.8) | 0.0 | - | 0.00 | 76.9 | 35.6 | 21.2 | 252.1 (3,150.3) |
| gamelist-video / list-steps | 78.4 | 7,335 | 113.4 (323.6) | 47.1 | 4.69 | 7.77 | 77.9 | 27.2 | 28.8 | 305.9 (3,560.4) |
| gamelist-video / list-hold | 79.4 | 7,918 | 111.9 (349.3) | 24.5 | 4.67 | 5.31 | 79.9 | 32.9 | 24.2 | 264.7 (3,410.5) |
| gamelist-video / list-pages | 76.7 | 6,843 | 113.4 (319.8) | 12.1 | 8.27 | 2.41 | 76.7 | 27.3 | 28.1 | 289.9 (3,465.4) |
| gamelist-video / list-back | 80.2 | 19,634 | 64.0 (22.9) | 12.2 | 19.01 | 5.54 | 94.3 | 26.9 | 34.9 | 292.6 (3,145.9) |
| gamelist-grid / list-idle | 82.9 | 10,467 | 114.0 (144.2) | 4.3 | - | 0.23 | 84.9 | 54.7 | 15.4 | 376.1 (3,418.8) |
| gamelist-grid / list-steps | 75.7 | 3,777 | 122.5 (247.5) | 58.1 | 8.48 | 21.65 | 73.0 | 57.5 | 12.7 | 444.3 (3,856.1) |
| gamelist-grid / list-hold | 62.7 | 2,558 | 123.6 (216.3) | 55.3 | 8.38 | 24.41 | 77.7 | 59.7 | 12.9 | 495.0 (4,478.4) |
| gamelist-grid / list-pages | 72.2 | 4,568 | 118.6 (149.8) | 58.3 | 7.94 | 42.34 | 86.9 | 77.0 | 11.2 | 433.6 (3,714.5) |
| gamelist-grid / list-back | 79.4 | 21,721 | 63.9 (21.1) | 17.8 | 11.51 | 7.88 | 71.4 | 31.2 | 22.4 | 312.7 (2,671.5) |
| menu / menu-idle | 84.0 | 20,345 | 120.7 (60.3) | 0.0 | - | 0.00 | 96.0 | 34.0 | 27.9 | 218.0 (3,302.6) |
| menu / open-ui | 79.8 | 16,987 | 135.6 (65.7) | 4.7 | 7.35 | 0.82 | 97.4 | 24.4 | 39.6 | 369.3 (4,588.8) |
| menu / close | 81.5 | 29,440 | 63.5 (20.5) | 25.5 | 3.25 | 2.03 | 96.4 | 42.3 | 22.7 | 165.8 (2,172.1) |
| metadata-editor / options | 88.0 | 14,204 | 145.1 (290.8) | 6.1 | 5.92 | 1.89 | 95.8 | 39.5 | 24.2 | 314.6 (3,696.3) |
| metadata-editor / editor | 86.6 | 16,327 | 150.6 (302.3) | 3.2 | 6.91 | 0.80 | 96.3 | 32.2 | 29.9 | 418.9 (5,236.8) |
| metadata-editor / editor-idle | 89.3 | 15,002 | 208.1 (350.3) | 0.0 | - | 0.00 | 97.3 | 29.0 | 33.3 | 417.1 (6,251.6) |
| metadata-editor / editor-scroll | 88.3 | 9,834 | 209.3 (348.0) | 3.5 | - | 0.68 | 97.1 | 28.9 | 33.6 | 451.8 (6,323.3) |
| metadata-editor / text-entry | 88.4 | 11,029 | 343.6 (327.4) | 4.0 | 2.48 | 0.32 | 95.2 | 43.7 | 21.6 | 268.5 (3,349.4) |
| metadata-editor / close | 86.3 | 17,310 | 107.3 (152.4) | 7.1 | 15.12 | 6.13 | 95.6 | 44.7 | 21.4 | 295.1 (3,798.5) |
| dialogs / quit-menu | 83.3 | 18,360 | 145.4 (65.3) | 7.6 | 15.93 | 3.87 | 96.7 | 33.9 | 28.0 | 241.1 (3,342.3) |
| dialogs / msgbox | 83.2 | 28,062 | 97.1 (40.3) | 0.5 | - | 0.28 | 97.7 | 27.5 | 36.1 | 200.4 (2,684.6) |
| dialogs / msgbox-idle | 81.6 | 35,156 | 88.0 (36.0) | 0.0 | - | 0.00 | 94.6 | 54.3 | 17.3 | 173.0 (2,338.4) |
| dialogs / close | 82.0 | 28,302 | 102.2 (43.3) | 27.2 | 2.20 | 2.09 | 95.0 | 50.9 | 18.7 | 190.2 (2,686.9) |
| screensaver-dim / screensaver | 78.5 | 35,129 | 66.6 (20.8) | 0.0 | - | 0.00 | 96.1 | 39.9 | 24.0 | 297.0 (3,195.4) |
| screensaver-black / screensaver | 77.1 | 42,907 | 66.6 (20.8) | 0.0 | - | 0.00 | 95.4 | 42.9 | 22.2 | 297.0 (3,194.3) |
| screensaver-slideshow / screensaver | 78.3 | 38,748 | 72.6 (33.9) | 0.5 | - | 0.35 | 94.7 | 63.1 | 15.0 | 299.7 (3,274.2) |
| mister-menus / open-system-settings | 83.5 | 26,232 | 127.0 (51.7) | 7.2 | 14.20 | 3.67 | - | - | - | - |
| mister-menus / system-idle | 83.0 | 25,964 | 127.0 (51.7) | 0.0 | - | 0.00 | - | - | - | - |
| mister-menus / open-information | 83.1 | 23,658 | 121.2 (64.8) | 0.9 | 22.00 | 0.45 | - | - | - | - |
| mister-menus / open-storage | 81.3 | 23,386 | 111.6 (60.3) | 4.5 | 3.13 | 0.44 | - | - | - | - |
| mister-menus / close | 78.9 | 28,312 | 84.2 (35.8) | 37.6 | 2.24 | 2.69 | - | - | - | - |
| large-startup / idle | 82.6 | 33,469 | 63.6 (20.7) | 30.3 | 3.03 | 1.74 | 96.0 | 37.0 | 25.3 | 215.0 (2,403.4) |
| large-gamelist / carousel | 91.3 | 4,584 | 64.1 (21.0) | 60.8 | 13.30 | 53.71 | 93.5 | 46.0 | 19.9 | 320.8 (2,911.8) |
| large-gamelist / enter | 83.7 | 21,628 | 111.1 (167.7) | 8.7 | 13.24 | 7.70 | 90.8 | 61.2 | 14.5 | 266.9 (2,960.2) |
| large-gamelist / list-hold | 84.6 | 18,726 | 111.2 (230.9) | 28.8 | 3.41 | 3.54 | 90.4 | 67.4 | 12.9 | 269.4 (3,184.5) |
| large-gamelist / list-pages | 86.1 | 25,275 | 111.2 (182.0) | 1.2 | - | 0.81 | 92.3 | 71.0 | 12.6 | 273.8 (3,041.1) |
| large-gamelist / back | 80.1 | 26,289 | 64.0 (21.9) | 20.9 | 10.06 | 10.86 | 93.1 | 80.2 | 11.1 | 297.0 (2,918.1) |

Reading the table:

* Every MiSTerStation phase sits at 75-95 % CPU whatever happens on
  screen; static phases (`*-idle`, screensavers, `msgbox-idle`) draw
  nothing yet run 13,000-43,000 iterations per second.
* Allocations per iteration follow the number of draw commands and
  vertices on screen: 63 on the system view (20 KB), 86-114 in game
  lists (150-360 KB), 208 in the metadata editor, 344 with the
  on-screen keyboard. ES allocates more per frame (160-500, 2-6 MB with
  the GL driver) but at 25-80 frames per second.
* A drawn frame costs 2-24 ms on the PC; the full-screen ones (carousel,
  grid pages, fades) are the slowest, which is the software
  rasterizer's per-pixel cost (section 3.4).

## 3.4 Where the instructions go (callgrind)

Instructions (`Ir`) per main loop iteration and per drawn frame (frames
counted in the frame log of the callgrind run), and the top functions
(own cost, inlined code included), MiSTerStation, waits scaled by 4.
`image_resize_linear` is minifb copying and rescaling the whole frame to
its X image on every present: development window only.

| Scenario / phase | Ir / iteration | Ir / drawn frame | Top functions (share of the phase) |
|---|---|---|---|
| idle / idle (system view) | 124 k | - | `renderer::record` 17 %, `SoftwareBackend::render` (display list diff) 9 %, `Settings::get_bool` 9 %, `memcmp` 7 %, `ImageComponent::render` 6 %, `Textures::push_front` 4 %, SipHash of `ComponentId` 6 %, malloc/free about 9 % |
| system-scroll / hold | 3.1 M | 215 M | `software::rect` inner loop 91 %, `image_resize_linear` 4 % |
| gamelist-detailed / list-idle | 509 k | - | `renderer::record` 42 %, display list diff 28 %, `memcpy` 8 %, malloc 3 % |
| gamelist-detailed / list-hold | 10.6 M | 82 M | `software::rect` 82 %, `image_resize_linear` 11 %, `record` 2 % |
| gamelist-grid / list-hold | 2.8 M | 87 M | `software::rect` 63 %, `image_resize_linear` 11 %, `record` 6 %, display list diff 4 % |
| startup / startup (to first frame) | - | 597 M (all of start-up) | texture decoding (`TextureDataShared::load`) 15 %, XML parsing (`pugixml`) 20 %, SVG rasterizing (tiny-skia, simplecss) 17 %, UTF-8 checks 3 % |

On the DE10-Nano (600 M instructions per second): 0.2 ms per idle
iteration on the system view and 0.85 ms in a detailed game list (so a
paced 60 Hz loop would cost 1-5 % of a core), 360 ms per carousel frame,
140 ms per game list scroll frame, about 1 s of CPU for the start-up of
the fixture home.

## 3.5 Allocation sites (heaptrack)

Steady state on the system view (idle scenario, 10.6 M allocations in
the run, against ES's 0.6 M):

| Calls | Site (MiSTerStation's first frames) | What |
|---|---|---|
| 4.2 M | `src/core/components/image_component.rs:817` -> `src/core/renderer/mod.rs:812` (`record`, inlined) | one `Vec<Vertex>` per draw call |
| 3.58 M | `src/app/es_main.rs:1124` (`EsLoop::frame`, code inlined into it: the line tables don't tell which) | most likely `swap_buffers`' command vector, taken with `mem::take` and regrown every frame, and its clone into `SoftwareBackend::prev` (one vertex `Vec` per command) |
| 0.56 M | `src/core/resources/texture_resource.rs:99/226` (`TextureResource::bind` -> `TextureDataManager::bind`) | the texture cache's LRU update allocates on every bind (ES's does too) |
| 0.47 M | `src/core/backend/desktop_window.rs:155` | minifb's event pump (development window only) |
| 0.16 M | `src/core/settings.rs:874/918` from `window::render` | `settings::get_string` returns an owned `String` (ES too) |
| 0.16 M | `src/core/resources/font.rs:1201` -> `record` | text vertices |
| 77 k (once) | `src/core/mame_names.rs:174-177` from `es_main.rs` | the MAME names table built as owned strings at start-up: 62 % of the start-up allocations (ES: 72 k in `MameNames::init`) |
| 13-21 k (once) | `src/core/utils/xml_writer.rs:262` | `es_settings.cfg` written through a DOM copy (Batocera's `LastSystem`, saved at exit when the selected system changed) |

Under heaptrack MiSTerStation crawls (it records the 2-3 M allocations
per second of the spinning loop) and most scenarios after the game
lists time out; the counting allocator of `perf-stats` gives the
per-frame figures, heaptrack the sites. ES's top steady sites are
`Font::renderTextCache` (text vertex caches rebuilt per render),
`TextureDataManager::bind` and Mesa.

## 3.6 File system (strace)

Opens (files and directories), stats (stat, fstat, access, readlink),
directory reads and bytes read on the files the program itself uses
(home, ROMs, theme, `resources/`, system fonts); the total syscall count
includes the X11 traffic of the spinning loop.

| Scenario | opens (MS / ES) | stats (MS / ES) | dir reads (MS / ES) | bytes read MB (MS / ES) | syscalls (MS / ES) |
|---|---|---|---|---|---|
| startup | 92 / 117 | 720 / 731 | 22 / 20 | 5.0 / 29.1 | 71,636 / 74,247 |
| idle | 108 / 181 | 1,420 / 2,944 | 28 / 30 | 6.1 / 48.5 | 204,276 / 88,398 |
| system-scroll | 111 / 173 | 1,419 / 2,944 | 32 / 30 | 6.0 / 48.4 | 174,577 / 100,316 |
| gamelist-basic | 123 / 145 | 1,454 / 2,066 | 28 / 30 | 6.3 / 30.2 | 533,794 / 111,899 |
| gamelist-detailed | 145 / 195 | 1,640 / 2,969 | 28 / 30 | 6.7 / 48.4 | 469,907 / 121,135 |
| gamelist-video | 145 / 189 | 1,640 / 2,967 | 28 / 30 | 6.7 / 42.4 | 472,864 / 119,647 |
| gamelist-grid | 353 / 337 | 1,674 / 2,212 | 32 / 30 | 6.4 / 30.0 | 365,898 / 125,701 |
| menu | 538 / 311 | 1,668 / 962 | 36 / 26 | 6.0 / 70.9 | 987,111 / 152,691 |
| metadata-editor | 258 / 259 | 1,780 / 2,969 | 28 / 30 | 7.0 / 66.3 | 692,638 / 125,469 |
| dialogs | 173 / 149 | 819 / 752 | 22 / 20 | 5.1 / 35.0 | 430,495 / 109,651 |
| screensaver-dim | 107 / 172 | 1,419 / 2,945 | 28 / 30 | 6.1 / 48.4 | 538,411 / 110,699 |
| screensaver-slideshow | 117 / 178 | 1,431 / 2,949 | 28 / 30 | 6.2 / 48.4 | 543,180 / 112,220 |
| large-startup | 430 / 651 | 11,372 / 17,383 | 142 / 202 | 22.8 / 74.2 | 163,097 / 140,875 |
| large-gamelist | 471 / 779 | 11,585 / 22,548 | 152 / 202 | 23.6 / 74.3 | 410,690 / 190,877 |

ES reads 24-53 MB of system fallback fonts at start-up (it loads
`DroidSansFallbackFull.ttf` and the others whole); MiSTerStation maps
its bundled subsets (B8). Repeated paths (MiSTerStation; ES shows the
same pattern unless noted):

* Every system theme load stats the theme's XML file once per path
  property: `carbon.xml` 58 times per system (`resolve_relative_path`'s
  `is_directory` on the XML file), 1,740 stats for 30 systems; the
  `themes` folders are listed again for each system (35 directory
  opens and 70 directory reads with 30 systems) and the theme path's
  components are stat'ed 17-42 times each (`~`, `~/.emulationstation`,
  `carbon`, `carbon/art`) by path canonicalization.
* One stat per ROM at load (8,020 for 8,050 games; ES: 13,203).
* Menus re-open and re-read their resource SVGs for every row of every
  menu opened: `option_arrow.svg` 158 times, `off.svg` 110, `arrow.svg`
  56, `on.svg` 42 in the menu walk (ES 52, 43, 26, 20: same pattern,
  MiSTerStation has more rows), each re-parsed and re-rasterized.
* `es_input.cfg` is parsed three times at start-up (Batocera's exact,
  then approximate, lookup per device), the font files once per size
  (`Cabin-Bold.ttf` three times in the detailed game list, as ES).
* At exit MiSTerStation writes `es_settings.cfg` when the selected
  system changed (Batocera's `LastSystem`), an SD card write ES doesn't
  do; also `/tmp/emulationstation.ready` at start-up (Batocera).

## 3.7 OpenGL variant

The GL build (`--video sdl --renderer gl`, llvmpipe on one thread)
redraws every frame like ES: 86 frames per second on the idle system
view at 10.7 ms each, 57 per second in the detailed game list at 16 ms,
41-90 allocations per frame (no copy of the previous frame: the
software backend's diff is not used), RSS 168-173 MB (Mesa). On a
Raspberry Pi the swap's vertical blank paces it at 60 Hz, so the idle
spin does not happen there, but every frame is a full redraw, as in ES.

## 3.8 Bugs and differences found on the way

* **Crash on game launch** (fixed after this baseline: the launch now runs
  through `window::defer`, test `launch_runs_from_the_window_update`)
  (all platforms, any transition): A on a game
  aborts with "RefCell already borrowed" at
  `src/core/window_impl.rs:130` (`window::deinit` borrows every GUI of
  the stack for `on_hide`, the view controller included, while
  `ViewController::update` is running the launch animation's
  end-of-animation callback, `src/app/views/view_controller.rs:1143`,
  `launch_ex`, through `FileData::launch_game`,
  `src/app/file_data.rs:1207`). The `launch` scenario reproduces it;
  ES launches and returns. Not a performance item: for the integrator.
* **SIGTERM** (fixed after this baseline: a quit event with every native backend) killed MiSTerStation outside MiSTer mode without the clean
  shutdown ES gets from SDL (`SDL_QUIT`): no gamelist or settings save.
  The `perf-stats` build installs the handler (`install_term_signal_handler`)
  so the harness can measure the shutdown; production builds only do it
  on a MiSTer.
* With `SortAllSystems` on, ES starts on `megadrive` (first by name) and
  MiSTerStation on `nes`: explained, Batocera's default `SortSystems`
  (`manufacturer`) puts Nintendo before Sega, which is the intended
  Batocera behavior; the metadata editor shows the image path relative
  (`./images/00000.png`) where ES shows it absolute. The relative image path
  is Batocera's editor behavior (`GuiMetaDataEd.cpp` reads `get(key, false)`),
  checked by group G: the data model resolves paths as ES does; the game list scenarios are equivalent either way
  (same sizes).
* MiSTerStation logs "Help icon ... misisng!" and draws no help icons
  when started outside the repository root without installed resources
  (they are looked up in the home, next to the binary, then in the
  working directory): the harness runs it from the repository root.

# 4. Hot spots and anomalies, ranked

Ranked by the estimated gain on the DE10-Nano (600 M instructions per
second, 2 cores, musl's allocator, SD card). "ES too" marks work ES does
the same way: optimizing it keeps the behavior 1:1 but goes beyond ES.

| # | Hot spot | Evidence | Where | Estimated DE10-Nano gain | ES too |
|---|---|---|---|---|---|
| 1 | **The main loop never waits.** When a frame presents nothing, nothing blocks: no vertical blank wait (the fbdev surface only waits in `present`, which a clean frame skips), no sleep. | 77-89 % of a core in every static phase, 13,000-43,000 iterations per second, 124 k instructions per iteration on the system view, 509 k in a detailed list | `src/app/es_main.rs` (`main_loop`, `EsLoop::frame`), `src/core/renderer/mod.rs` (`swap_buffers`), `src/core/renderer/software.rs` (`render` without present), `src/core/backend/fbdev.rs` (`FbSurface::present`, vsync), `src/core/backend/desktop_window.rs`, `src/core/backend/sdl.rs` | One A9 core (half the SoC) freed whenever a screen is static, which is most of the time: a loop paced at the refresh rate, as ES's swap is, costs 1-5 % of a core (0.2-0.85 ms per frame at 60 Hz) | no: ES blocks in the swap |
| 2 | **Software rasterizer per-pixel cost.** `software::rect`'s pixel loop: per pixel a flat-color test, a texel fetch, a modulate and a generic blend dispatched on the blend factors, in floating point for colors | 82-91 % of every drawn frame; a full-screen frame costs 215 M instructions (about 230 per pixel over the layers: background, extras, carousel, text); game list scrolling 67-87 M per drawn frame; menu openings 180-350 M (full-screen dim and the menu box) | `src/core/renderer/software.rs` (`rect`, `blend`, `modulate`, `with_sampler`, `fill`, `triangle`), `src/core/renderer/effects.rs`, `src/core/renderer/mod.rs` (`Texture::mip_for`) | Carousel 360 ms per frame (3 fps) and list scrolling 110-145 ms (7-9 fps) today; span loops specialized per blend mode and texture kind (solid fill, opaque copy, alpha-mask tint, constant-color source-over), fixed-point stepping, skipping texels with alpha 0 and the black clear under an opaque full-screen layer typically bring 3-5x: 10-15 fps for the carousel, 25-30 fps for lists and menus | no (GPU in ES) |
| 3 | **The display list is rebuilt, copied and compared every iteration.** `record` allocates a `Vec<Vertex>` per draw call, `swap_buffers` takes the command vector (regrown each frame), `SoftwareBackend::render` clones every command into `prev` and `diff_area` compares all vertices | 63-344 allocations and 20-360 KB per iteration; `record` + diff + `memcpy` = 78 % of an idle iteration in a detailed list (400 k instructions), 4.2 M + 3.6 M of the 10.6 M allocations of the idle heaptrack run | `src/core/renderer/mod.rs` (`record`, `swap_buffers`, `DrawCmd`), `src/core/renderer/software.rs` (`render`, `diff_area`, `prev`); consumers of `DrawCmd`: `src/core/backend/gl.rs`, `gl_legacy.rs`, `vulkan.rs`, `src/core/renderer/effects.rs` | 0.5-0.7 ms per frame in lists (4 % of a core at 60 Hz after #1), most of the allocator traffic (musl's allocator is slow and fragments), lower peak heap | no |
| 4 | **Per-frame component overheads.** `Settings::get_bool` walks Batocera's added defaults by string comparison behind a mutex for settings read every frame; a SipHash `HashMap<ComponentId, _>` lookup (`component_list::notify_parent_size_changed`, `ROW_PARENTS`) reached many times per frame (some component resizes itself every frame); the texture cache's LRU `push_front` (allocates on every bind); `settings::get_string` allocates | 9 %, 6 % and 4 % of an idle iteration, plus one allocation per frame for `get_string` | `src/core/settings.rs` (`lookup_*`, `added_default`), `src/core/components/component_list.rs` (`ROW_PARENTS`) and the caller resizing every frame, `src/core/resources/texture_data_manager.rs` (`Textures::push_front`, `bind`), `src/core/resources/texture_resource.rs`, `src/core/window_impl.rs` (settings read per frame) | About 25 % of a static frame (0.05-0.2 ms per frame on the DE10-Nano) | partly (bind, get_string) |
| 5 | **Start-up CPU and allocations.** MAME names built as 77 k owned strings (62 % of the fixture's start-up allocations); XML parsing 10-20 % (string copies, UTF-8 re-validation); path normalization (`get_generic_path`) 5 % and lossy UTF-8 conversions 5 % with 8,050 games; SVG rasterization of the logos 8-17 %; image decoding 15-18 % | 597 M instructions to the first frame on the fixture home (1 s on the DE10-Nano), 3.1 G with 30 systems and 8,050 games (5 s of CPU, 1.2 M allocations, 150 per game, 60 MB of heap) | `src/core/mame_names.rs`, `src/core/utils/pugixml.rs`, `src/core/utils/file_system_util.rs` (`get_generic_path`), `src/app/gamelist.rs`, `src/app/file_data.rs`, `src/app/meta_data.rs`, `src/app/system_data.rs`, `src/core/resources/texture_data.rs` | 0.1-0.2 s on the fixture start-up (MAME names alone: 77 k allocations, 1.8 MB of heap); 1-2 s and 20-30 MB of heap with a large collection (compact metadata storage, borrowed strings, no lossy conversions) | yes (MAME names, per-game objects) |
| 6 | **Menus reload their resources on every opening.** Each menu re-opens, re-reads, re-parses and re-rasterizes the same SVGs (`option_arrow.svg` 158 times in the walk, `busy_*.svg` 13-18 times in the MiSTer screens) | strace of `menu` and `mister-menus` | `src/core/resources/texture_resource.rs`, `src/core/resources/texture_data.rs`, `src/core/resources/resource_manager.rs`, `src/core/components/option_list_component.rs`, `switch_component.rs`, `busy_component.rs` | 10-50 file reads and SVG rasterizations per menu opening (milliseconds each on the A9), on top of #2 | yes (fewer rows) |
| 7 | **Theme loading I/O.** The theme XML is stat'ed once per path property (`resolve_relative_path` -> `is_directory`, 58 per system), the theme folders are listed again per system, path canonicalization stats each component 17-42 times | 1,740 stats of `carbon.xml` with 30 systems, 35 directory listings, 2,805 theme stats in total | `src/core/theme_data.rs`, `src/core/utils/file_system_util.rs` (`resolve_relative_path`, canonical paths), `src/app/system_data.rs` (theme set listing) | About 2,000 syscalls on the large home: tens of ms cold on the SD card | yes |
| 8 | **Texture memory.** Game images decoded at full size whatever the displayed size; font atlases one per size | grid view: 21 MB of textures for the visible tiles (ES: same); fonts 1 MB per size | `src/core/resources/texture_data.rs`, `src/core/resources/texture_data_manager.rs`, `src/core/components/image_component.rs`, `src/core/components/image_grid_component.rs`, `src/core/resources/font.rs` | 10-15 MB of RAM in grid views (shared with Main_MiSTer), fewer cache evictions under `MaxVRAM` | yes |
| 9 | **Data model per ROM.** One stat per ROM at load (8,020) and 150 allocations per game | strace and counters of `large-startup` | `src/app/system_data.rs` (`populate_folder`), `src/app/gamelist.rs`, `src/app/file_data.rs`, `src/app/meta_data.rs`, `src/app/file_filter_index.rs`, `src/app/collection_system_manager.rs` | Part of #5's 1-2 s; the stats are ES's behavior (`ParseGamelistOnly` skips them) | yes |
| 10 | **Input configuration parsed three times** at start-up (Batocera's lookup: exact, then approximate, per device) | strace | `src/core/input_manager.rs` (`load_input_config`, `try_load_input_config`) | A few ms | no |
| 11 | **MiSTer system screens** scan every `/proc/N/stat` and `comm` to find daemons (814 processes here, about 100 on a MiSTer) when SERVICES, SECURITY and DATE & TIME open (corrected by group I: NETWORK uses pid files); otherwise their screens cost what other menus cost | strace of `mister-menus` | `src/app/mister/system/netconfig.rs`, `src/app/mister/system/services.rs`, `src/app/guis/mister/` | Small on a MiSTer | n/a |
| 12 | **OpenGL renderer redraws unchanged frames** (Raspberry Pi) | every frame is a full draw, 10-16 ms on llvmpipe | `src/core/backend/gl.rs`, `src/core/backend/gl_legacy.rs`, `src/core/backend/vulkan.rs` | GPU and CPU time on static screens of a Pi (vsync-paced there) | yes |
| 13 | **Settings written through a DOM copy** at exit when the selected system changed (Batocera's `LastSystem`) | 13-21 k allocations per save, one SD card write | `src/core/settings.rs` (`save_file`), `src/core/utils/xml_writer.rs` | Small | n/a |

Development-window-only costs, not on the DE10-Nano: minifb's
`image_resize_linear` (4-11 % of drawn frames: the window copies and
rescales the whole frame on every present) and its X11 event pump.

# 5. Proposed split for phase B

Groups with disjoint files, so that agents can work in parallel; each one
proves its changes with `scripts/profile-screens.sh --label before/after`
and `diff` on the listed scenarios, and keeps `scripts/compare-screens.sh`
and the reference tests green.

| Group | Hot spots | Files | Scenarios to prove it |
|---|---|---|---|
| A. Main loop and platform pacing | #1 | `src/app/es_main.rs`, `src/core/backend/fbdev.rs`, `src/core/backend/desktop_window.rs`, `src/core/backend/sdl.rs`, `src/core/backend/mod.rs`, `src/core/power_saver.rs` | `idle`, `screensaver-*`, `dialogs` (`*-idle` phases: CPU % and loops/s), `system-scroll` (frame rate unchanged) |
| B. Software rasterizer | #2, the `prev` copy and `diff_area` of #3 | `src/core/renderer/software.rs`, `src/core/renderer/effects.rs` | `system-scroll`, `gamelist-*` (`list-hold`), `menu` (`open-*`): ms per drawn frame, `Ir` per drawn frame; screenshots identical |
| C. Display list and GPU backends | #3 (`record`, `DrawCmd`, `swap_buffers`), #12 | `src/core/renderer/mod.rs`, `src/core/backend/gl.rs`, `src/core/backend/gl_legacy.rs`, `src/core/backend/vulkan.rs` | `gamelist-detailed`, `metadata-editor`: allocations per iteration, `Ir` per idle iteration |
| D. Components and per-frame state | #4 | `src/core/settings.rs`, `src/core/components/component_list.rs`, `src/core/components/image_component.rs`, `src/core/components/text_component.rs`, `src/core/window_impl.rs`, `src/core/gui_component.rs` | `idle`, `menu`: `Ir` per idle iteration, allocations |
| E. Resources, textures and fonts | #6, #8 | `src/core/resources/texture_resource.rs`, `src/core/resources/texture_data.rs`, `src/core/resources/texture_data_manager.rs`, `src/core/resources/resource_manager.rs`, `src/core/resources/font.rs`, `src/core/components/image_grid_component.rs`, `src/core/components/option_list_component.rs`, `src/core/components/switch_component.rs`, `src/core/components/busy_component.rs` | `menu`, `mister-menus` (resource opens), `gamelist-grid` (texel MB, RSS) |
| F. Theme loading | #7 | `src/core/theme_data.rs`, `src/core/utils/file_system_util.rs` | `startup`, `large-startup` (strace theme stats and directory reads) |
| G. Start-up and data model | #5, #9, #13 | `src/core/mame_names.rs`, `src/core/utils/pugixml.rs`, `src/core/utils/xml_writer.rs`, `src/app/gamelist.rs`, `src/app/file_data.rs`, `src/app/meta_data.rs`, `src/app/system_data.rs`, `src/app/file_filter_index.rs`, `src/app/collection_system_manager.rs` | `startup`, `large-startup`, `large-gamelist`: first frame, allocations before it, heap peak, `Ir` to the first frame |
| H. Input | #10 | `src/core/input_manager.rs` | `startup` (strace of `es_input.cfg`) |
| I. MiSTer system screens | #11 | `src/app/mister/system/netconfig.rs`, `src/app/mister/system/services.rs`, `src/app/guis/mister/` | `mister-menus` (`/proc` reads) |

Order: A first (it changes every steady-state figure and makes heaptrack
usable again; it needs `renderer::swap_buffers` to tell whether the frame
presented anything, a signature change in C's `src/core/renderer/mod.rs`
to agree on), then the others in parallel; if C changes the layout of
`DrawCmd` (one vertex arena per frame instead of a `Vec` per command), B
adapts its diff to it, so C's interface lands first. The launch crash
(section 3.8) is a bug for the integrator, not for these groups, but it
blocks the `launch` scenario (game launch and return, MiSTer core
returns) until it is fixed.

# 6. Phase B results

Measured with the harness (`--label <group>-before/after`, `diff`);
instruction, allocation and syscall counts, PC; DE10-Nano gains estimated
at 600 M instructions per second.

| Group | Hot spot | Scenario | Metric before -> after | Estimated DE10-Nano gain |
|---|---|---|---|---|
| B | #2 | `system-scroll` (steps, hold) | rasterizer instructions per drawn pixel 78.8 -> 12.4, 75.5 -> 11.8; armv7 benchmark (qemu) full system view 331 -> 30 ms | carousel frame 360 ms -> 40-60 ms (3 -> 15-25 fps) |
| B | #2 | `gamelist-basic`, `-detailed` (list-steps, list-hold) | 58.5-78.7 -> 13.6-35.1 instructions per drawn pixel; armv7 benchmark game list 127 -> 14 ms | list scrolling 7-9 -> 20-30 fps |
| B | #2 | `gamelist-grid` (steps, hold, pages) | 109-112 -> 39-42.5 instructions per drawn pixel | about 2.7x per grid frame |
| B | #2 | `menu` (open-*, close) | 115-123 -> 29-35, 76.9 -> 9.6 instructions per drawn pixel | menu opening frames 180-350 M -> 50-100 M instructions |
| A | #1 | `idle`, screensavers, `dialogs`, `*-idle` phases | 8,000-25,000 -> about 60 loops/s; CPU 19-86 % -> 2-6 %; read syscalls -99 %; phase `Ir` -67 to -91 % | about 95 % of one A9 core freed on static screens (60 frames of 0.2-0.85 ms: 1-5 % of a core instead of 100 %) |
| A | #1 | `system-scroll`, `gamelist-*` | drawn frames capped at the refresh rate, animation durations unchanged | no change to the cost of a drawn frame |
| G | #5 (MAME names) | `startup` | `MameNames()` 189 M -> 73 M `Ir`; 81 k -> 8 allocations | 0.2 s per start-up |
| G | #5 (XML parsing) | `large-startup` | 453 M -> 272 M `Ir` (MAME files included) | 0.3 s |
| G | #5, #9 (start-up) | `large-startup` | `Ir` to the first frame 1.48 G -> 1.08 G; allocations 1.07 M -> 469 k; heap peak 52 -> 43 MB, RSS peak 89 -> 72 MB | 0.65 s and 9 MB |
| G | #5, #9 (start-up) | `startup` | `Ir` to the first frame 266 M -> 145 M; allocations 88 k -> 7.3 k; heap peak 21.0 -> 18.1 MB | 0.2 s |
| G | #13 (gamelist save) | `large-startup` exit / `launch` | 386 M -> 24 M `Ir` / 28.7 M -> 3.8 M | 0.6 s at exit, 40 ms per save after a game |
| F | #7 | `large-startup` | theme stats 2,805 -> 156, theme folder listings 35 -> 1, theme opens 265 -> 229, home stats 103 -> 35 | about 2,700 system calls: tens of ms on a cold SD card |
| F | #7 | `startup` | theme stats 565 -> 51, home folder opens 12 -> 6 | a few ms |
| F | #5 (paths) | `large-startup` | `get_generic_path` 339 M -> 65 M, `get_file_name` 196 M -> 51 M, `from_utf8_lossy` 159 M -> under 1 M instructions (callgrind with its overhead: first frame 3.06 G -> 2.80 G) | about 0.44 s of CPU with 8,050 games |
| F | #5 (paths) | `startup` | first frame 593 M -> 581 M instructions | about 20 ms |
| H | #10 | `startup` | `es_input.cfg` opens 3 -> 1, reads 3 -> 1 (2,373 -> 791 bytes); `input_manager::init` 668 k -> 476 k instructions; 1 allocation per axis event -> 0 | 0.3 ms per start-up and game return on the fixture, 2-5 ms with a real file and two pads, 1-2 ms per hotplug |
| I | #11 | `mister-menus` | `/proc/<pid>/*` system calls 17,469 -> 8,113 (`statx` 2,491 -> 0, reads 9,958 -> 2,703), bytes 202 KB -> 30 KB; DATE & TIME 2 reads instead of a scan while ntpd runs | 1-3 ms and about 400 system calls per SERVICES or SECURITY opening |
| I | review | `mister-menus` | SHA-crypt of the default password once per root hash; time zone search only when `linux/timezone` changes; `device.bin` read once per STORAGE opening; Bluetooth INI read moved off the GUI thread | tens of ms per SECURITY reopening, about 5 ms per DATE & TIME opening |
| C | #3 | `idle`, `menu`, `gamelist-detailed`, `metadata-editor` static phases | allocations per iteration 39 / 96 / 106 / 199 -> 0; display-list instructions per iteration 44.5 k -> 35.7 k, 118.6 k -> 89.8 k, 375.6 k -> 304.5 k, 515.3 k -> 414.8 k | 0.02-0.17 ms per frame, 2,300-12,000 fewer allocations per second at 60 Hz |
| C | #3 | `gamelist-detailed` list-hold, `metadata-editor` text-entry | allocations per iteration 106 -> 3.2, 344 -> 8.4; display-list instructions 762.5 k -> 525.2 k, 534.3 k -> 385.6 k | up to 0.4 ms per frame |
| C | #12 | GL variant `idle`, `menu`, `gamelist-detailed` idle phases | full redraws 172 / 50 / 44 per s -> 0 / 0 / 4 (list animation); CPU 57 / 92 / 78 % -> 0.8 / 1.0 / 2.7 % | Raspberry Pi: no GPU frame or swap on static screens; VSync-off swaps paced |
| WP4 | #5 (MAME names on first use) | `startup` | `Ir` to the first frame 148 M -> 85 M; bytes read 4.68 -> 0.43 MB; heap peak 18.1 -> 16.0 MB | 0.1 s per start without an arcade or Neo Geo system |
| WP4 | #5 (XML scans) | `large-startup` | `parse_tree` 138 M -> 115 M, XML loading 199 M -> 161 M, first frame 828 M -> 785 M | about 0.07 s |
| WP4 | settings save | `menu` | 183 k -> 116 k `Ir` per save, about 500 -> 5 allocations | under 1 ms per save |
| WP4 | SIGTERM | all | clean shutdown with the native backends (status 0 in the harness) | - |
| WP5 | #9 (data model memory, B10) | `large-startup` | heap in use after loading 44.1 -> 34.6 MB; allocations to the first frame 331 k -> 258 k; RSS peak 71.9 -> 60.5 MB | about 9.5 MB of RAM at 8,050 games (about 24 MB at 20k); CPU neutral |
| WP12 | theme memory | `large-startup-batocera` | peak heap 101.7 -> 75.7 MB, RSS 128.9 -> 113.0 MB; theme heap 744 -> 178 KB per system | -18 MB with 32 systems, +0.18 s at start-up |
| WP12 | theme memory | `large-startup` | peak heap 52.2 -> 50.8 MB; theme heap 55 -> 19 KB per system | -1.2 MB, +8 ms |
| WP1 | #6, #8 (theme textures) | `large-startup` | theme opens 230 -> 137, reads 425 -> 239; textures 6.2 -> 5.9 MB | about 340 system calls and 93 decodes: 10-20 ms of start-up |
| WP1 | #8 (OptimizeVRAM, odd sizes) | `gamelist-grid`, 640x479 media | textures 87.6 -> 25.0 MB; RSS peak 123 -> 60 MB; heap peak 105 -> 45 MB | about 63 MB of RAM |
| WP1 | #2 (clear under an opaque layer) | system view, `gamelist-detailed` | pixels cleared per presented pixel 100 % -> 0 % (static screens, lists), 39-86 % (carousel); grid unchanged | about 1 ms per list frame, up to 2-3 ms per full-screen frame (memory bandwidth) |
| WP2 | font atlas refresh (GPU backends) | `metadata-editor` (GL) | 1,048,576 -> 3,193 bytes uploaded per refresh | Raspberry Pi: a few ms -> microseconds per refresh |
| E | #6 | `menu` | resource opens 542 -> 96, stats 661 -> 215, texture-load instructions 27.6 M -> 2.7 M | 3-10 ms and 10-60 SD card reads per menu opening |
| E | #6 | `mister-menus` | opens 317 -> 78 (`option_arrow.svg` 114 -> 2, `busy_*.svg` 13-16 -> at most 7) | same per screen |
| E | #4 (texture cache) | `menu` idle / `gamelist-grid` idle | cache instructions per iteration 813 -> 182 / 2,123 -> 462; allocations per iteration 98.9 -> 97.0 / 114 -> 109 | 1-3 µs and 2-5 allocations per frame |
| E | #8 | `gamelist-grid` | 21 MB of texels unchanged: Batocera's B6 is only bit-identical for images drawn at half size or less | needs groups C and D (size hint, mip choice from the original size) |
| E2 | #8 | `gamelist-grid` (640x480 media) | textures 75.5 -> 23.3 MB; RSS peak 121 -> 60 MB; texture instructions per image 19.7 M -> 15.8 M | about 52 MB of RAM, about 7 ms per image |
| E2 | #8 | `gamelist-grid`, `MaxVRAM` 24 | reloads after eviction 77 -> 0; RSS peak 83 -> 60 MB | 10-20 ms per avoided reload |
| E2 | #8 | `gamelist-detailed`, `system-scroll` | unchanged (carbon draws its images above half size; SVG logos are rasterized at their size) | - |
| D | #4 (settings) | `idle` idle | settings instructions per iteration 10,971 -> 1,670; total 86,006 -> 76,398 (-11 %); allocations per iteration 40 -> 39 | 16 µs per frame |
| D | #4 (settings) | `menu` idle | settings instructions per iteration 19,203 -> 3,008; allocations 98.9 -> 97.9 | 27 µs per frame |
| D | #4 (settings) | `gamelist-detailed` idle | settings instructions per iteration 21,500 -> 3,142; allocations 107 -> 106 | 31 µs per frame |
| D | #4 (settings) | `metadata-editor` idle | settings instructions per iteration 32,583 -> 5,106; total 652 k -> 620 k; allocations 203.7 -> 202.7 | 46 µs per frame |
| D | #4 (component list) | long lists | rows walked once per frame instead of three times | about 50 µs per frame at 1,000 rows (estimate) |
| Others | theme storyboards and bindings | `large-startup-batocera` | distinct storyboards / bindings per pass 217 / 347 -> 31 / 50 (7 systems); live heap at the first frame -1.1 MB (35 KB per system); theme loading `Ir` 1,820 M -> 1,839 M | 1.1 MB of RAM for about 30 ms of start-up |
| Others | `exists` cache paths | `large-startup` | cache at the peak 2.33 -> 0.46 MB; live heap at the first frame 34.58 -> 33.13 MB; `Ir` to the first frame 785 M -> 764 M | about 1.9 MB of RAM with 8,050 games (less with short real paths), about 35 ms |
| Others | start-up heap peak | `large-startup` | threaded 45.6-47.2 MB vs sequential 37.4 MB peak; not changed (the DE10-Nano is sequential) | none on the DE10-Nano |
| Others | lzma-rust2 0.16 + 0.22 | DE10-Nano build | 12,127,432 -> 12,127,320 bytes, one LZMA crate | none (dependency hygiene, 7z hardening) |
| leftovers | menu fade redraws | `menu`, `menus-batocera` | `Ir` 6,938 M -> 4,992 M (-28 %), 14,062 M -> 8,617 M (-39 %); pixels drawn per fade frame 1.2-1.6 M -> about 10 k | about 48 M instructions (80 ms) -> under 1 M per fade frame; 1.2 s of CPU per first menu opening |
| leftovers | dirty rectangles | `gamelist-detailed` list-hold | 11.2 M -> 6.7 M `Ir` per frame | about 7 ms per scrolling frame |
| leftovers | framebuffer copy per rectangle | DE10-Nano (estimate) | about 400 k pixels copied per fade frame -> two small rectangles | 1-2 ms per frame |
| leftovers | `Font::get` canonical paths | `menus-batocera` | `lstat` / `statx` 71,937 -> 69,592 | 2-4 ms over the scenario |
| leftovers | `/addgames` without a theme | web API (estimate) | theme parse per request on an unloaded system -> none | tens of ms per request |
| themepaths | #7 (Batocera paths) | `large-startup-batocera` | `lstat`/`statx` 360,621 -> 10,563, `readlink` 10,746 -> 3, `getcwd` 11,593 -> 3,399, syscalls 404,284 -> 41,423; `Ir` to the first frame 3,429 M -> 2,969 M; theme opens 115 -> 114 | about 90 k system calls and 0.4-0.7 s of CPU with 32 systems |
| themepaths | #7 (Batocera paths) | `menus-batocera` | `lstat`/`statx` 69,579 -> 1,426, `readlink` 2,100 -> 5, syscalls 210,003 -> 138,623; `Ir` to the first frame 737 M -> 661 M; theme opens 212 -> 204 | 60-120 ms per start-up |
| linear | #2 (`GL_LINEAR` minification) | `gamelist-grid` (list-steps, list-hold, list-pages) | rasterizer instructions per drawn pixel 68.1-68.5 -> 48.5-48.8, 74.1-76.0 -> 46.8-51.3, 64.8-65.1 -> 44.2-46.5; `bench_spans` grid 48.0 M -> 28.6 M per frame (nearest texel 22.1 M) | grid scrolling frame about 34 -> 24 ms (20 ms with the nearest texel); a grid tile pixel 77 -> 25 ARM instructions before `over` (generated loops) |
| linear | #2 | `system-scroll`; `bench_spans` system view | unchanged (no quad minified between 1 and 2 texels per pixel there: carbon's SVG logos are rasterized at their size; the 29.7 -> 35.5 first measured was run-to-run variation); synthetic view with PNG logos 83.4 M -> 70.4 M per frame (nearest 63.8 M) | carousel frame with minified PNG logos about 102 -> 90 ms |
| gpumem | cabinet memory (GPU renderers) | `gamelist-grid-batocera` (GL, `MaxVRAM` 216) | live heap 74.4 -> 30.7 MB; texels in RAM 63.2 -> 19.4 MB; RSS 261.1 -> 227.3 MB; `getTotalMemUsage` and font VRAM unchanged | none on the DE10-Nano (software renderer unchanged); Raspberry Pi cabinet: about 25-33 MB less private memory |
| gpumem | cabinet memory (GPU renderers) | `large-startup-batocera` (GL) | live heap 51.5 -> 40.7 MB; texels 21.7 -> 11.0 MB; RSS 228.7 -> 218.5 MB | - |
| gpumem | software renderer | `large-startup-batocera`, `gamelist-grid-batocera` | texels, heap and screenshots unchanged | none |
| async | `AsyncImages` (cabinet memory gap) | `large-startup-batocera` with carbon's per-system art, software | textures 130.1 -> 30.0 MB; heap peak 185 -> 81 MB; RSS peak 224 -> 126 MB; `Ir` to the first frame 4,531 M -> 2,971 M (to the end of settle 5,014 M -> 3,773 M); start-up reads 18.9 -> 16.5 MB | about 100 MB of RAM, first frame 2.6 s earlier (2.1 s of CPU) with a Batocera theme of 30 systems |
| async | `AsyncImages` | same, GL | textures 130.1 -> 30.0 MB; heap peak 174 -> 73 MB; RSS peak 350 -> 263 MB | Raspberry Pi: about 100 MB |
| async | `AsyncImages` | `gamelist-grid-batocera` | textures 60.7 -> 58.7 MB; heap peak 98.5 -> 96.2 MB; RSS peak +3 to +7 MB (glibc arena of the loader thread) | - |
| textlist | Batocera text list templates (`<itemTemplate>`, scrollbar) | `gamelist-basic-batocera` (callgrind, before: the plain rows) | `Ir` per idle frame 323 k -> 586 k (about 80 text draws recorded instead of 20); `list-steps` 426 M -> 892 M (+47 M per step: the row entering made and bound, four texts and a rounded image per row drawn); `list-pages` 252 M -> 747 M (about 12 M per instance made); heap peak unchanged (44.3 MB), allocations while held 3 -> 65 per frame (the instances made) | DE10-Nano (360p, about 1.6 ms per M instructions): about 10-15 ms per row entering the list, 0.4 ms per frame while frames run; 0 with a theme without template |
| textlist | Batocera text list glow, extra colors, scrollbar | `gamelist-detailed-batocera` (callgrind, glow size 1 on x86-64 by carbon's `ifArch`) | idle frame 559 k -> 576 k `Ir`; `list-steps` 2,237 M -> 2,958 M (glow bakes about 10 M per row entering, `effects::glow_alpha` 98 M over the phase); `list-hold` 13.1 M -> 19.3 M per frame (bakes and one blended glow quad per row) | DE10-Nano: carbon's glow size there is 2 (16 copies, the 360p rows a quarter of the pixels): about 15 ms per row entering, a glow quad per row redrawn while scrolling (1-2 ms per frame); 0 without `glowColor` |
| async | `AsyncImages` turned on, RetroPie carbon | `large-startup`, `gamelist-*`, `system-scroll` (software) | textures, texels, bytes read identical; `Ir` to the first frame 769 M -> 751 M, to the end of settle 1,086 M -> 1,112 M | none: kept off for RetroPie themes |
| runtime | #1 vectorized source-over (`over_span`) | `bench_spans`, one frame (x86 callgrind / armv7 qemu-arm count) | system view 71.40 -> 55.58 M / 60.68 -> 49.79 M; game list 13.42 -> 13.96 M / 14.36 -> 15.22 M (the per-pixel iterator test, removed by the chunked sources); grid 29.00 -> 30.43 M / 27.27 -> 27.38 M | carousel frame about 100 -> 82 ms (720p) |
| runtime | #2 Batocera's filtered glyphs | `bench_spans` Batocera list | 41.93 -> 33.09 M / 35.30 -> 27.25 M (-21 % / -23 %) | about 13 ms per 720p Batocera list frame |
| runtime | #4 display-list record and bit compare | `bench_static_frame` (5,000 vertices, nothing to repaint) | 488.1 -> 332.6 k / 714.2 -> 495.9 k (-32 % / -31 %) | 0.36 ms less per static frame |
| runtime | #5, #6 rounding and `f32 as i64` without library calls | `bench_spans`, `bench_static_frame` | ARM, with the whole series (the helpers removed from the spans of the final build): game list 12.91 -> 11.68 M (-10 %), other scenes -0.1 to -0.7 %; static frame 495.9 -> 494.7 k (x86 332.6 -> 355.6 k: glibc's x86 `floorf` is one `roundss`) | about 2 ms per 720p list scroll frame (540 glyph quads) |
| runtime | #7 tint bytewise, unchecked gather | `bench_spans` | system view 56.29 -> 50.66 M / 50.78 -> 39.30 M; game list 14.17 -> 13.19 M / 14.25 -> 12.44 M; grid 30.81 -> 27.77 M / 28.55 -> 22.80 M | carousel frame about 19 ms less (720p) |
| runtime | chunked span sources (`Sources`) | `bench_spans` | system view 50.66 -> 44.23 M / 39.30 -> 35.50 M; game list 13.19 -> 11.92 M / 12.44 -> 11.68 M; grid 27.77 -> 22.69 M / 22.80 -> 20.14 M | the game list's opaque tiled background back below its cost before #1 |
| runtime | #1-#7 together | `bench_spans`, `bench_static_frame` | system view -38 % / -41 %; game list -11 % / -19 %; Batocera list -29 % / -27 %; grid -22 % / -26 %; static frame -29 % / -30 %; frame hashes identical | carousel frame about 100 -> 60 ms at 720p, 25 -> 15 ms at 360p |
| runtime | #8 video upload in the texture's byte order, upload buffer reused | `bench_video_update` (320x240, x86) | held texels 587.8 -> 119.1 k instructions per frame; released (GPU) 894.5 -> 148.8 k, one 300 KB allocation per frame -> none | Raspberry Pi: about 0.7 M instructions per video frame on the UI thread (no FFmpeg player on the DE10-Nano) |
| runtime | #9 harness: development window shown 1:1 | minifb 0.28 present, 1280x720 (callgrind) | 9.41 -> 1.94 M instructions per present | measurement accuracy: the harness's drawn frames lose 7.5 M instructions that no DE10-Nano present has |
| runtime | #3 frame elision | `idle`, `gamelist-detailed`, `menu` (callgrind, the same binary with `MISTERSTATION_FRAME_SKIP=0`) | idle 267.4 -> 107.6 M per 10 s (the rest mostly the window's event pumping); list-idle 270.0 -> 48.0 M; list-pages 246.0 -> 46.5 M; list-steps 445.6 -> 213.4 M; menu-idle 129.6 -> 34.5 M per 3 s | static game list about 5 % -> 1 % of an A9 core (60 updates and about 4 renders per second); verify mode over 18 scenarios: 6 single frames up to 150 ms late, screenshots identical |

Group `runtime` (2026-11-09) is the runtime review's list (`#n` are its
hot spots: the frame elision is its #3); instructions are those of the
benchmark tests (`bench_spans`, `bench_static_frame`,
`bench_video_update`, x86 callgrind / armv7 qemu-arm count of one frame)
unless the harness is named. Every change is bit-identical: the frame
hashes of `bench_spans` and the random-quad tests are unchanged; with
the frame elision, harness screenshots differ only where two runs
without it differ too.

Group `startup` (2026-11-09) is the start-up and memory review's list
(`#n` are its opportunities). Measured on the `huge` home (30 systems of
667 games, 20,010 games with full metadata and images, RetroPie carbon,
`PROFILE_RES=640x360`, the integer-scaled frame of a 1080p output), the
same harness run before and after each change (`huge-startup`: callgrind
to the first frame, threads merged; strace to the end; `es_main::run`
inclusive is the main thread's serial part). Identical behavior is
checked on every change by the screenshots of 11 scenarios (44 images)
and of the `huge` system view, pixel for pixel, and by the logs (sorted:
the threaded loader's lines come in any order).

| Change | Scenario | Before -> after | Estimated DE10-Nano gain |
|---|---|---|---|
| #1 SVGs not rasterized at their own size | `huge-startup` | instructions to the first frame 2,657.6 M -> 1,781.0 M (-33 %); main thread 1,425.5 M -> 550.0 M (-61 %), `SystemView::populate` 1,125.6 M -> 242.7 M; opens 234 -> 231 | about 1.45 s of CPU, all of it on the serial path to the first frame (30 systems) |
| #2 no `stat` per ROM the scan listed | `huge-startup` | `stat`s 20,603 -> 591 (ROM folders' `statx` 20,130 -> 120); instructions to the first frame 1,781.0 M -> 1,671.7 M | 0.4-1.2 s of exFAT lookups with 20,000 games (quadratic in a folder's size), plus about 0.18 s of CPU |
| #3 MAME names only for unnamed games, BIOS candidates without the tables | `huge-startup` (1,334 named arcade and Neo Geo games) | instructions to the first frame 1,671.7 M -> 1,430.4 M (`get_real_name` 262 M and `FileData::new` 310 M gone; the candidate scan 43.5 M); resource bytes read 8.12 -> 3.78 MB (`mamenames.xml` and `gamesdb.xml` not read), opens 17 -> 15; live heap after loading 45.65 -> 40.46 MB | about 0.4 s of CPU, 4.3 MB less from the SD card, 5.2 MB of RAM |
| #5 (part) collections' per-game name test without `getName()`; `isArcadeAsset`'s system checked before the stem | `huge-startup` | instructions to the first frame 1,430.4 M -> 1,359.6 M; main thread 547.1 M -> 506.9 M (`populate_entry` 256.7 M -> 202.1 M); `is_arcade_asset` 80.9 M -> 50.6 M | about 0.07 s on the serial path to the first frame, 0.05 s in the loaders |
| #6 filter index counted on first read | `huge-startup` | instructions to the first frame 1,359.6 M -> 1,138.5 M (`add_to_index` 207.0 M -> 0); main thread 506.9 M -> 388.7 M (`populate_entry` 202.1 M -> 97.7 M); loader threads 819.9 M -> 717.2 M | about 0.37 s of CPU, 0.2 s of it on the serial path to the first frame; paid on the first filter menu, kid or kiosk mode or dynamic collection instead (about 5 M instructions, 8 ms, per 667-game system) |
| #8 (part) FxHash for the by-file-name maps | `huge-startup` | instructions to the first frame 1,138.5 M -> 1,100.7 M; main thread 388.7 M -> 360.0 M (`add_child` 68.8 M -> 35.4 M; SipHash of the children keys 79 M -> 0) | about 60 ms of CPU, 50 ms of it on the serial path |
| #9 font atlases grown on demand | `huge-startup` (system view) | live heap 40.34 -> 36.67 MB (the atlases' zeroed 1 MB blocks); `RssAnon` 54,972 -> 54,364 kB (the software renderer's untouched atlas pages were never resident); screenshots identical | about 0.6 MB of resident memory on the DE10-Nano (the rest was only allocated); 1 MB of GPU memory per atlas on the Raspberry Pi (64-128 rows allocated instead of 512) |
| #10 (a) nothing drawn under an opaque screensaver | `screensaver-slideshow`, `screensaver-black`, `huge-saver` (dim), callgrind over the `screensaver` phase | slideshow 551.0 M -> 358.1 M (1.64 M -> 1.06 M per loop); black 105.6 M -> 95.3 M (0.66 M -> 0.60 M per loop, mostly the development window's event pumping); dim unchanged (322 M); screenshots of the three identical | about 1 ms per slideshow frame for the whole time the screensaver runs (the black one's static frames were already skipped by the frame elision) |

Not done in group `startup`: #4 of its list (building the "all games"
and favorites collections off the main thread). A collection entry is
an `Rc` node of the collection's tree pointing at its game in another
system's tree, so the collections cannot be built on a worker while the
UI thread holds those trees, and per-system preparation in the loader
threads would leave on the main thread only the inserts and the final
sort; making the main thread's part cheap instead (#5 part, #6, #8 part
above) took `populate_entry` from 256.7 M to 72.1 M instructions. Also
not done: #7 (compressed descriptions, see the
[data model notes](../porting/app-data.md)) and the collection entries
pointing at their game (#8).

Allocator of the DE10-Nano build (#4 of the `startup` review). The
armv7 build (`cargo zigbuild --target armv7-unknown-linux-musleabihf`)
links zig's libc, not musl's: its `malloc` is zig's `SmpAllocator`
(the binary holds `heap.SmpAllocator` and `c.malloc` symbols, none of
mallocng's). The notes above that say "musl's allocator" mean this one.
`SmpAllocator` serves large blocks straight from `mmap` and unmaps them
when they are freed. On the PC, the same load (the `huge` home,
`--scrape`, an `x86_64-unknown-linux-musl` zigbuild against glibc) took
1.40 G against 0.64 G cycles, 60 k against 18-21 k page faults and 181 M
against 46 M cycles in the allocator, for a peak RSS 16 MB lower (58
against 74 MB: freed blocks go back to the kernel). The allocator is
not changed without a measurement on the board. What to measure there,
with the `perf-stats` build and `perf stat -e task-clock,page-faults`
(or `/proc/<pid>/stat` and `status`): the start-up to the first frame
with a large library, page faults, peak and steady RSS, and the frame
times of the carousel and a scrolling list; with zig's `malloc`, then
with Rust's own musl `mallocng` (a build linked by `rustc` for
`armv7-unknown-linux-musleabihf` with its self-contained musl), and
with a small pure-Rust size-class allocator set as `#[global_allocator]`.
The large transient blocks removed since (the SVG rasters at their own
size, #1) already shrink the gap.

Correction to #4 (group D): the SipHash of `ComponentId` seen in the
profiles is the texture cache's `u64` key hash (`TextureDataManager::get`,
identical functions merged by the compiler), not `ROW_PARENTS`; no
component resizes itself every frame in the profiled scenarios.

[^es]: EmulationStation (RetroPie fork)
[^roadmap]: Roadmap — wave 6
[^es-reference]: Reference ES build, differential tests and screen comparisons
[^valgrind]: Callgrind manual
[^heaptrack]: heaptrack

## Batocera cabinet (Raspberry Pi 4, GLES, real hardware)

Owner's Batocera 43.1 cabinet, NeoGeo theme, 16,103 games, the owner's settings (`MaxVRAM` 216), both frontends freshly started on the same screens: the system view at 60 s (console video playing), then the ALL GAMES list 30 s later (game video playing), memory from `/proc/<pid>/smaps_rollup` (kB), CPU from `/proc/<pid>/stat` (ticks of 10 ms). Measured on 2026-11-08 with main `dd8c5699` (aarch64 build with FFmpeg):

| Frontend | Screen | PSS | Pss_Anon | Pss_File | CPU |
|---|---|---|---|---|---|
| Batocera ES 43.1 | system view, 60 s | 306,495 | 262,220 | 44,071 | 58.5 s since start |
| MiSTerStation | system view, 60 s | 238,725 | 221,008 | 17,547 | 35.6 s since start |
| Batocera ES 43.1 | list, +30 s | 318,557 | 273,820 | 44,513 | 63 % of a core |
| MiSTerStation | list, +30 s | 235,197 | 216,904 | 18,123 | 37 % of a core (31 % the next 30 s) |

Before the GPU texture copies were released (gpumem) and `AsyncImages` was wired, MiSTerStation measured 356,723 kB PSS (338,660 anon) on the list screen.

## 1080p game list scrolling on the board (2026-11-25 review)

What the 2026-11-21 board runs (`frun.sh`: Down held 2.5 s on the game list, menu core, 1920x1080) show about "stutter", read frame by frame (the frame log's columns, `fan.py`'s phases). Costs are the board's.

* **The cadence is ES's.** ES's list scroll tiers (`QUICK_SCROLL_TIERS`, ported in `core::components::i_list`) are a step every 500 ms for the first 500 ms, every 114 ms for the next 2,000 ms, every 32 ms then 16 ms. A key held 2.5 s that the board script presses a few hundred ms after the phase mark lives almost only in the 114 ms tier: nine selection changes a second, each of 20-30 ms of work, are what `fan.py` calls "fps 9" and "interval p50 110-118 ms" in the last 1.3 s of the hold (its comment calls this window ES's fastest tier: it is the second). A run whose hold reaches the 32 ms tier before its end (carbon's second run, 21 fps over the same window) is not a faster build, it is a key held 100 ms longer or pressed 100 ms earlier. The measure to compare is the work per step and the spikes, not frames per second of a hold this close to a tier boundary.
* **Why one theme's list phase has 74 frames one run and 148 the next.** The phase ends when the process has been idle for 0.5 s (10 s at most), and long after the key is released carbon repaints one 154 k pixel area on every frame for as long as an animation runs (most likely the game's description scrolling by itself, ES's `autoScroll`): 20 frames a second for 1.5 s in one run, for the 6 s up to the end of the phase in the other, from 7.7 s after the phase mark. The extra frames are that animation, not the list. The same runs also show the pacer holding such a small animation four refreshes (67 ms) after a slow frame (what made it go up is not in the log), then stepping down 4, 3, 2, 1 over about a second (`pacing`: six frames to go down one refresh): the animation drawn at 15 then 20 then 30 then 60 frames a second although each frame took 8-12 ms.
* **The spikes are the layer cache buffer.** A frame that allocates exactly the frame-sized buffer (8,294,400 bytes at 1080p, `alloc_bytes` of the frame log) has 40-48 ms (64 ms on knulli) of main thread time outside the pixel loops, against 0-4 ms for the frames that do not (carbon 39 ms median over 7 frames, carbon-2021 41, box2's carbon 40, art-book-next 47, Alekfull-ARTFLIX 47, carbon-batocera 48, knulli 64 over 92). The DE10-Nano build's libc is zig's, whose `calloc` is `malloc` plus a `memset` of the whole block (`lib/c/malloc.zig`), served from `mmap` and unmapped at `free`: 2,025 page faults and 8.3 MB written. The cache freed its buffer after four rendered frames without a copy, which a list stepping every 500 then 114 ms does between every step; `LayerCache` now keeps it two seconds after its last use (see the [backend notes](../porting/backend-native.md), "Layer cache"). On the host (x86, glibc) the same knulli hold made three of these allocations before (the first press, 0.5 s, 2.5 s) and one after.
* **What is left of the first step of a hold.** On knulli the first Down repaints a 0.8 M pixel area through the whole background stack (130 ms of `general` loops and 88 ms of image loops over both threads, 265 ms on the frame) and creates the cache: the first paint of the changed area, which no cache can serve. The end of the hold repaints the info panel fading back in (140 ms, the buffer included before the change above). The `list` phase of knulli, carbon-batocera, Hypermax and carbon also starts with the process far from idle: 54 % (carbon) to 160 % (knulli) of a core while the list is only displayed, the `idle` wait of the `enter` phase timing out after 30 s (`enter` phase 30.8 s), a periodic 200 ms frame on knulli (video previews: this needs a look on the board, the home's videos and the decoder's threads against the main and the helper thread, which share two cores).
* **carbon-batocera's steps.** At the DE10-Nano's glow size of 2 each row entering bakes its text glow on the main thread: `glow_alpha` was a gather over every pixel of the layer for each of the 16 offsets of the ring (2.15 ms for a 700 x 50 row on the PC, an order of magnitude more on the board), now a scatter of the covered pixels (0.47 ms, same bytes). The frame log's allocation columns count every thread: its 4,300 allocations and 5-10 MB per step are not reproduced on the host (25 per step with the sweep's small images), so they are probably the image decoders of other threads, not the frame.
