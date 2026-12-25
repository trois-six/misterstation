---
type: Reference
title: "Performance: what a DE10-Nano can do"
description: "What MiSTerStation's main target can and cannot do: the DE10-Nano's budgets, what is fast and slow there, the measured frame rates, start-up times and memory, the reasons behind the design, and how it is measured."
tags: [performance, de10-nano, memory, startup, frame-rate, measurement]
status: stable
---

# Performance: what a DE10-Nano can do

MiSTerStation is written for the slowest machine it runs on. The figures
here are measured on a DE10-Nano under MiSTer Linux, at 1920x1080 with
MiSTerStation's menu core, unless a line says otherwise.

# The machine

| | |
|---|---|
| CPU | two Cortex-A9 cores at 800 MHz, NEON, no integer division, 512 KB of L2 cache |
| Useful estimate | about 600 million instructions a second and per core |
| Memory for Linux | about 500 MB, shared with Main_MiSTer |
| Writing cached memory | 1.3 GB/s, shared by both cores |
| Writing the framebuffer | 760 MB/s |
| Reading the framebuffer back | 60 MB/s |
| GPU | none; the FPGA helps through [MiSTerStation's menu core](porting/mister-fpga.md) |
| Storage | an SD card: opening or examining one file that is not cached costs about 63 µs, 17 µs once cached |

What follows from it:

* **A frame at 60 Hz has 16.7 ms.** Copying one 1080p frame takes 13 ms. A
  theme that stacks four full-screen pictures cannot be redrawn whole at
  each frame by the CPU.
* **The second core adds arithmetic, not memory bandwidth.** The FPGA's own
  reads also slow the CPU, by 14 % while a 1080p page is on the screen.
* **Large allocations are slow.** Making the pages of a new 8 MB buffer
  takes 40 to 65 ms.
* **Text is slow to lay out and pictures are slow to decode**: a carousel
  logo in SVG takes 10 to 27 ms, a long game description tens of
  milliseconds.

# The budgets

* A static screen draws nothing. The loop still wakes at the refresh rate
  to update the components, 1 to 5 % of a core.
* No allocation per frame while nothing changes.
* Textures are bounded by `MaxVRAM`, and so are the renderer's large
  buffers.
* Nothing is read, listed or examined on the SD card that ES would not
  read, and usually less.
* A feature that is not used costs nothing: no file, thread, timer or
  memory.

# Frame rates

Frames a second, themes with the videos converted as
[advised](video-conversion.md):

| Theme | Carousel, key held | Carousel, one step | System view at rest |
|---|---|---|---|
| carbon | 57 to 60 | 55 to 57 | still |
| carbon-2021 | 60 | 56 | still |
| carbon-batocera | 45 to 54 | 33 to 42 | still |
| art-book-next | 32 to 33 | 30 to 32 | still |
| knulli | 30 to 33 | 28 to 30 | still |
| Alekfull-ARTFLIX | 29 to 30 | 29 to 30 | 27 to 29 (animated) |
| Hypermax-Plus-PixN | 20 to 24 | 22 to 24 | 22 to 25 (animated, turned video) |

"Still" means nothing is drawn. While the screen moves, frames are drawn at
half the size by the FPGA's rasterizer; the
[motion notes](porting/software-renderer-motion.md) say when.

Without the menu core, MiSTerStation runs at 960x540 on the official one,
where carbon's carousel reaches the 60 Hz refresh.

# What themes cost

Drawing time by kind, over the screens of 25 themes (measured on a PC; the
board takes about eight times longer):

| Kind | Share |
|---|---|
| Pictures | 83 % (55 % nearest texel, 28 % filtered) |
| Glyphs | 9 % |
| Turned pictures | 4.5 % |
| One-color rectangles | 2.4 % |
| Clearing | 0.9 % |

Pictures that cover half the screen or more take 51 % of everything. That is
why the optimizations go to large pictures, and why they look at what is
drawn, never at which theme draws it.

For a theme author, in order of cost: full-screen pictures with
transparency stacked on each other, animations that repeat forever (the
whole area under them is drawn again), turned pictures and videos, pictures
much larger than the place they fill.

# Starting

Time from the start of the program, carbon at 1080p. "Usable" means the
system view is drawn and answers. "Cold" is after a boot, nothing cached.

| Library | Usable, warm | Usable, cold |
|---|---|---|
| one game | 1.2 s | 2.0 s |
| 94 systems, few games listed | 1.5 to 1.7 s | 2.8 to 3.7 s |
| 12,600 scraped games in ten systems | 2.0 s | 3.6 s |

The first picture comes after 0.75 to 1.05 s warm and 1.4 to 1.5 s cold,
whatever the library. About half of that is the hand-over of the screen
with Main_MiSTer.

What makes it so:

* **No access per game.** ES asks the file system about each game of a
  gamelist. MiSTerStation lists the folders once and compares. The
  [library index](porting/library-index.md) also spares reading the
  gamelists again: half a second for 12,600 games.
* **Four loading threads** for two cores, as Batocera: they wait for the
  card as much as they compute. Usable after 3.93 s with one, 3.56 with
  two, 3.44 with four (cold).
* **What is visible first.** The logos on the screen are loaded before
  anything else, the others by a background thread, which does nothing
  while the carousel moves. Loading them in the moving frame gave frames of
  0.2 to 0.45 s.
* **Arcade names** are looked up through small Bloom filters compiled into
  the binary (262 KB), so most lookups never open the database files.

Opening a list of 12,600 games takes 1.15 s, of which 0.76 s is the text of
the details panel. Coming back from a game takes 1.3 s until the view
answers.

Tried and not kept: reading the binary ahead of its use (no gain).

# Memory

| Situation | Resident memory |
|---|---|
| one game | 30 to 34 MB |
| 12,600 scraped games | 40 to 54 MB (about 1 KB per scraped game, 0.5 KB otherwise) |
| rich themes at 1080p, highest point | 55 to 97 MB; 133 MB (Alekfull-ARTFLIX), 175 MB (Hypermax-Plus-PixN) |
| while a game runs | 12 to 25 MB, most of it the program file, which Linux can drop |

While a core runs, MiSTerStation keeps the library and frees the rest.
Leaving entirely would save those megabytes but cost a full start at each
return from a game.

On a Raspberry Pi 4 with 16,103 games, a list scrolling takes 37 % of a core
and 235 to 239 MB, against 63 % and 306 to 319 MB for Batocera's
EmulationStation.

# How it is measured

* **On the board**: a build with the `perf-stats` feature logs each frame's
  steps, and its `MISTERSTATION_PERF_*` variables force or trace one path
  of the renderer. Such builds are never shipped.
* **On a PC**: `scripts/profile-screens.sh` replays fixed scenarios (idle,
  menu, lists, carousel) on generated libraries and counts frames, system
  calls, allocations and instructions.
* **Across themes**: `tools/theme-sweep/cost_sweep.py` draws the screens of
  every installed theme and adds up their cost by kind.
* **Against regressions**: `just guard` compares instruction counts,
  allocations per frame and the idle process with recorded values, which
  may only improve.

The commands are in the [development guide](development.md). Instruction
counts do not see the memory: a change to a pixel loop is kept only when
the board itself shows a gain.
