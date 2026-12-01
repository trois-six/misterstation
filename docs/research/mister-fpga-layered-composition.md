---
type: Research Report
title: "A layered composition in the MiSTer's FPGA"
description: "Whether the menu core can make MiSTerStation's UI run at 30 frames a second at native 1920x1080 by composing views as layers at scanout (pages moved by a camera, sprites, affine sprites), which HPS-FPGA and memory paths it can use, the per-scanline DDR budget of each option, the FPGA resources, the software side, the frame rate per theme and screen at each stage (measured by the stage 0 census of the 24 sweep themes), what stays impossible and why, the staged plan and the owner's decisions."
tags: [research, mister, fpga, compositor, layers, sprites, bandwidth, de10-nano, renderer, 1080p, roadmap, census]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-01T18:00:00Z }
sources:
  - { id: study, resource: mister-fpga-acceleration.md, title: "FPGA acceleration on the DE10-Nano (§3.1 measurements, §3.3 composition, §3.4 blitter not planned, §3.5 memory sharing)" }
  - { id: bgl, resource: mister-fpga-background-layer.md, title: "A background layer composed by the MiSTer's FPGA (element classes, bandwidth, one-pass alpha, the prototype, step 0's board measurements)" }
  - { id: fpga-notes, resource: ../porting/mister-fpga.md, title: "MiSTer FPGA compositor porting notes (UI layer, two UI pages, even pacing, half-size motion frames, video key)" }
  - { id: backend-notes, resource: ../porting/backend-native.md, title: "Native platform backend notes (dirty rectangles, layer cache, kept sources, idle screens and what a Hypermax frame costs)" }
  - { id: decisions, resource: decisions.md, title: "Owner's decisions (FPGA composition of RetroPie themes, the background layer, ambient animations)" }
  - { id: campaign, resource: "board campaign notes of 2026-11-21 (not published)", title: "Board campaign of 2026-11-21 and its follow-ups (frun.sh, fan.py, tables-main.md, tables-post.md): per theme carousel, list, menu, transitions, still screens" }
  - { id: abi, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/docs/compositor-abi.md", title: "MiSTerStation menu core: compositor descriptor ABI 1.2 (private repository, not published yet)" }
  - { id: design, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/docs/design.md", title: "MiSTerStation menu core: design (clocks, ports, line fetching, 853 MB/s cap, build results, timing)" }
  - { id: fit, resource: "https://github.com/trois-six/misterstation-menu/tree/223ced7", title: "MiSTerStation menu core: Quartus 17.0.2 fitter report of the 2026-11-14 build (output_files/menu.fit.rpt, kept locally), resources by entity" }
  - { id: sysmem, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/sys/sysmem.sv", title: "MiSTerStation menu core: sys/sysmem.sv (the Template's HPS interface: f2sdram ports 0 to 2, hps2fpga and fpga2hps unused)" }
  - { id: menu-sv, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/menu.sv", title: "MiSTerStation menu core: menu.sv (SDRAM size probe and clearing, paused while the framebuffer is shown)" }
  - { id: main-fpga, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/7912f7693a2328ef5b53ac83be74d5c99b932a47/fpga_io.cpp", title: "Main_MiSTer fpga_io.cpp (do_bridge: f2sdram port resets, bridge resets, L3 remap)" }
  - { id: es-system, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/SystemView.cpp", title: "EmulationStation SystemView.cpp (carousel logos' scale and opacity by distance, extras slid by the camera)" }
  - { id: es-vc, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/ViewController.cpp", title: "EmulationStation ViewController.cpp (fade and slide transitions, launch animations)" }
  - { id: es-camera, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/animations/MoveCameraAnimation.h", title: "EmulationStation MoveCameraAnimation.h (400 ms cubic ease-out of the camera)" }
  - { id: es-detailed, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/DetailedGameListView.cpp", title: "EmulationStation DetailedGameListView.cpp (the info panel fades out in 150 ms while the list scrolls)" }
  - { id: es-ilist, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/IList.h", title: "EmulationStation IList.h (scroll tiers: 500 ms, then 114, 32 and 16 ms per step)" }
  - { id: es-renderer, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp", title: "EmulationStation Renderer.cpp (vertices rounded in local space, the matrix not)" }
  - { id: hps-trm, resource: "https://www.intel.com/content/www/us/en/docs/programmable/683126/", title: "Intel Cyclone V Hard Processor System Technical Reference Manual (SDRAM controller and its FPGA ports, HPS-FPGA bridges, ACP)" }
  - { id: hw, resource: "https://github.com/MiSTer-devel/Hardware_MiSTer", title: "MiSTer add-on hardware (SDRAM boards, I/O board)" }
  - { id: census, resource: ../../tools/layer-census/layer_census.py, title: "The layer census (stage 0): runs, classification of the display lists, stage model, board milliseconds" }
  - { id: perf-stats, resource: ../../src/core/perf_stats.rs, title: "perf-stats harness: the display list census (MISTERSTATION_PERF_CENSUS) and the frame log" }
  - { id: voodoo, resource: "https://github.com/victor-fisyuk/voodoo-fpga-public", title: "Voodoo FPGA: a 3dfx Voodoo 1 in SystemVerilog (README only, source not published)" }
---

# A layered composition in the MiSTer's FPGA

> Part of the [research notes](index.md). Status: stage 0 (the census)
> done; stage A's first delivery implemented, not measured on the board
> yet (section 9, "Stage A: status"). It follows the [FPGA acceleration study](mister-fpga-acceleration.md)[^study]
> and the [background layer study](mister-fpga-background-layer.md)[^bgl],
> whose step 0 measured what the FPGA's DDR reads cost the renderer and
> whose prototype (the moving wallpaper in the video layer) runs on the
> board. The owner's yardstick (2026-11-28): **30 frames a second at
> native 1920x1080** on every screen of the popular themes (still view,
> carousel slide, view transition, list scroll), without upscaling; the
> 960x540 UI shown 2x is the last resort.

## Recommendation, in short

* **Compose views, not elements.** Almost every full-screen animation in
  ES and Batocera is a **camera** move (the carousel's extras, the view
  slide, the launch zoom) or an **opacity** (fades)[^es-system][^es-vc].
  Render each view, or each system's extras, once into a **page** in FPGA
  memory and let the core apply the camera at scanout. The CPU then
  repaints only what changes content (text, a newly loaded image, a
  list row), never a background under it. Still frames stay today's exact
  software frames. Pages are used only while something moves, the rule
  the owner already chose for the background layer[^decisions].
* **The smallest path to 30 fps at native 1080p** is two stages:
  * **A, software only, on today's core (ABI 1.2).** The page goes in the
    existing background layer, nearest, moved by whole pixels, as
    **RGB565** (the only full-width format that fits under a 1080p UI in
    the core's 853 MB/s, measured without underrun[^bgl]). The CPU draws
    the logos, the info bar and the overlays into the UI layer. The
    census (section 7) measured that this brings the carousel slides of
    **16 to 17 of the 24 themes** and the slides into a game list of 18
    to 30 fps at native 1080p (60 for most), the fades out of a game list
    of 19 and into one of 14; fades are not free in A, because ES draws
    the help prompts over its fade rectangle.
  * **B, small RTL (ABI 1.3).**
    * A **second DDR port** (the `ram2` port, shared with ALSA) for the
      background layer, so that **XRGB8888** pages fit under a 1080p UI.
    * Pages anywhere in the **448 MB above `0x24000000`**.
    * Horizontal and vertical **wrap**.
    * The **bilinear** background and the **master fade** already decided.
    * An **occupancy map** that lets the UI layer skip empty blocks.
    * **Rounded corners and saturation** on the video layer.

    Pages then keep full quality, and crossfades, zooms and video previews
    with effects leave the CPU.
* **C, a sprite layer** (scale, opacity and clip, several sprites per
  line), takes the carousel to 60 fps and covers Batocera's activation
  storyboards, pulses and panel fades. **D, an affine
  sprite engine** with tile caches, is needed only for per-frame
  rotations: Hypermax-Plus-PixN's turning character, wheel carousels
  (`logoRotation`), ckau-book's turned storyboards. It is the largest
  and riskiest piece of RTL, and it needs DSP blocks taken back from
  `ascal`'s unused filters.
* **Memory paths.**
  * **The DDR3 bandwidth shared with the CPU is the binding constraint**,
    not the port. Every 100 MB/s the FPGA reads slows the renderer by about
    3.7 % (step 0)[^bgl]. Pages move that cost to where it no longer
    matters: during motion the CPU draws a tenth of what it draws today.
  * The **SDRAM add-on** (about 3.5 to 4.4 KB a line, separate from the
    CPU) is a useful extra memory for static sprites but cannot carry a
    full-width 1080p XRGB plane, and not every board has it: optional
    stage E.
  * **M10K** (about 499 KB free of 708 KB) holds line buffers and tile
    caches, not planes.
  * The **AXI bridge** and the **ACP** are not needed for the target.
* **Impossible at native 1080p** even with every stage:
  * a full-screen image turning forever (carbon-batocera's optional
    "carbon controllers" subset);
  * a rotated video preview (Hypermax-Plus-PixN's game lists);
  * effects that read the composed frame (Batocera's `screenshader`,
    the menu blur).

  The binding constraint and the fallback of each are in section 7.
  Upscaling does not rescue the first two either.

Measured by the census (section 7, "Census"): of the 24 themes, how many
reach 30 fps or more at native 1080p (the 90th percentile frame, board
milliseconds modeled from the PC's display lists); "today" is the native
1080p software frame (the board's half-size motion frames reach 30 on the
carousels of nbba, pixel-metadata, art-book and retrorama only).

| Screen (themes measured) | Today | After A | After B | After C | After D | Still missing after D |
|---|---|---|---|---|---|---|
| Carousel slide, one move (24) | 4 | 17 | 18 | 18 | 18 | carbon-batocera, ckau-book, Alekfull-ARTFLIX, art-book-next, Hypermax-Plus-PixN, iconic |
| Carousel slide, key held (24) | 4 | 16 | 17 | 18 | 18 | the same |
| Carousel, ES's `fade` style (23) | 1 | 2 | 9 | 10 | 10 | the RetroPie themes whose extras crossfade over a moving logo band, and the Batocera themes above |
| Slide into a game list (24) | 0 | 18 | 17 | 21 | 21 | carbon-2021, ckau-book, Alekfull-ARTFLIX, Hypermax-Plus-PixN |
| Slide back to the system view (24) | 0 | 8 | 9 | 13 | 14 | 10: the system view fades its extras in while the camera moves, and B's second page plus the UI exceed one port |
| Fade into a game list (24) | 0 | 14 | 16 | 17 | 17 | 7 |
| Fade out of a game list (24) | 0 | 19 | 19 | 19 | 19 | ComicBook, carbon-batocera, Alekfull-NX, Alekfull-ARTFLIX, Hypermax-Plus-PixN |
| Launch zoom (24) | 0 | 0 | 16 | 16 | 16 | 8 |
| Launch fade (24) | 0 | 0 | 19 | 20 | 20 | carbon-batocera, Alekfull-NX, Alekfull-ARTFLIX, art-book-next |
| List step, work under 33 ms (23) | 16 | 20 | 20 | 20 | 20 | tft (36 ms), ckau-book (87), Hypermax-Plus-PixN (147) |
| Main menu, first frame under 33 ms (24) | 0 | 0 | 0 | 0 | 0 | ES draws a full-screen overlay image under its menu: 65 to 88 ms at every stage |
| Animated still views | Alekfull-ARTFLIX 109 ms, Hypermax-Plus-PixN 192 ms | unchanged | Alekfull-ARTFLIX 5 ms (60), Hypermax-Plus-PixN 82 ms | the same | the same | Hypermax-Plus-PixN |

The estimates this table replaces are kept in section 7.

# 1. The yardstick and what limits it today

## 30 fps at native 1080p

* A frame every two refreshes of a 1080p60 output: 33.3 ms of work at
  most, kept steady by the even pacing (P1080-5)[^fpga-notes].
* The output line: 2,200 clocks at 148.5 MHz, **14.81 us**, 1,080
  active lines out of 1,125.

## Where the software stands (board, half-size motion frames)

| Theme | Carousel | Lists (held key) | Still system view |
|---|---|---|---|
| Hypermax-Plus-PixN | 5.5 fps | 10 fps, 197 ms of work a step | about 8.5 fps (prototype P), 155 % CPU |
| carbon | 20 to 25 fps | 10 to 15 (the key repeat's tier) | 0 frames |
| knulli | about 30 fps | 10 (work 15.6 ms) | 0 frames |
| carbon-batocera | 9 to 13 fps | 27 (work 28 ms) | 0 frames |

These are the owner's figures of 2026-11-28 and the campaign's[^campaign][^backend-notes].
Every carousel figure is a **half-size** frame (960x540 drawn, shown 2x),
the owner's P1080-6 deviation[^fpga-notes]. At native 1080p the same
software is two to three times slower: the last native measurements (two
pages, 2026-11-20) gave carbon 51.5 ms (18 fps) and art-book-next 140 ms
(6.6 fps) a carousel frame, the copy alone 13 ms[^fpga-notes].

**Why software cannot get there.** A carousel frame repaints the whole
screen because every layer of it moves: carbon's tiled background,
centre fade, bottom bar and controller art are all system "extras" that
slide with the camera[^es-system]. That is 4 to 10 million pixel-layers
and 8 MB of copy per frame, against a renderer bound by memory (1.35 GB/s
of fill, 760 MB/s of reads)[^study]. Each software optimization gained 15
to 30 %; 30 fps at native 1080p needs 3 to 10 times.

**Lists are a different case.** ES's held key steps the list every 500
ms, then every 114 ms for 2 s, 32 ms for 4 s, then 16 ms[^es-ilist], and
the info panel fades out in 150 ms while the list scrolls[^es-detailed].
The lists' "10 to 15 fps" are the scroll tier's pace, not the renderer's.
What matters is the work per step: 10 to 22 ms on 20 of 24 themes at
native 1080p already (the yardstick is met), knulli 15.6 since its fix,
tft 60, carbon-batocera 28, Hypermax-Plus-PixN 197[^campaign][^backend-notes].

# 2. Decomposition (question 1)

## What ES and Batocera animate

| Animation | Source | What moves | Register-only with |
|---|---|---|---|
| Carousel slide, `slide` | `SystemView`: `camOffset` and `extrasCamOffset` eased over 500 ms[^es-system] | every system's extras by `(i - extrasCamOffset) * screen width` (or height), clipped to the screen; logos by `i * spacing` with a scale `1 + (logoScale - 1)(1 - abs(distance))` and an opacity `0x80 + 0x7F(1 - abs(distance))` | extras: a page per system, one wide plane (A); logos: sprites with scale and opacity (C); wheels add a rotation `logoRotation * distance` (D) |
| Carousel, `fade` / `fade & slide` (Batocera) | the old extras fade out, the new ones in, optionally moving | two pages with opacities | two page layers (B) |
| Carousel, `instant` | extras switch at once, logos slide | logos | sprites (C); A draws them per frame |
| System info bar | fades on each move | a small text box | sprite opacity (C); A redraws it |
| View transition `fade` | `ViewController`: a black rectangle, 240 ms out, 240 ms in[^es-vc] | opacity of the whole screen | the UI layer's opacity (A, exact over black), the master fade (B) |
| View transition `slide` | `MoveCameraAnimation`, 400 ms cubic ease-out[^es-camera] | two views side by side or stacked | two pages in one plane (A) |
| Game launch `fade` / `slide` | 800 ms fade; `LaunchAnimation`: camera zoom into the centre plus fade, 1500 / 600 ms[^es-vc] | opacity; scale of the view | fade: A; zoom: bilinear page (B) |
| List step | `IList` scroll tiers[^es-ilist] | rows shift by one; the selector; the selected row's marquee | content change: one or two rows redrawn over a page (A); the marquee as a sprite (C) |
| Info panel while scrolling | 150 ms fade out, fade in when stopped[^es-detailed] | opacity of a group | CPU repaint of the panel (A, about 5 frames); group sprite (C) |
| Storyboards (Batocera) | translation, scale, opacity, rotation, colour per element, `repeat="forever"` or on activation | single elements | translate, scale, opacity: sprites (C); rotation: affine (D); colour: CPU |
| Menus | no motion: a content change over a dimmed view, which freezes under the menu (only the top GUI updates)[^bgl] | the menu box appears; its rows change | the view as a frozen page, the dim as opacity; the menu box drawn once (A), its scrolling a sprite offset (C) |
| Video | the video layer; texture path for effects[^fpga-notes] | pictures | the video layer; rounded corners and saturation in B |

**ES's camera is not rounded.** Vertices are rounded in their local
space, but the camera's translation reaches the matrix as a float, so GL
samples a sliding page between pixels[^es-renderer]. Nearest sampling at
whole-pixel offsets (A) is at most half a pixel off in position and
sharper during the motion. That is a "filtering and rounding" difference
the owner allowed for the FPGA[^decisions]. The bilinear page (B) gives
back the sub-pixel blend.

## Per view

| View, screen | Layers (bottom to top) | CPU per frame while it moves |
|---|---|---|
| System view, carousel slide (A) | `bg_color`; page plane (the extras of system `i` and `i+1`, RGB565, base moved per frame); video layer (a system video); UI layer (logos, info bar, help, clock; premultiplied, transparent elsewhere) | the logos and the info bar redrawn in their band, the band copied: about 12 to 20 ms |
| The same (B) | the page XRGB8888 on the second port; the UI with its occupancy map | the same, at full quality |
| The same (C) | page plane; video; sprite layer (logos, info bar); sparse UI (help, clock) | table writes, ES's update: about 4 to 6 ms |
| System view, still, animated theme | page (everything static, flattened); background plane (a moving bottom image, bilinear, B); video; sprites (pulses, C); affine sprites (turning elements, D); UI (text that changes) | what the stages above do not take |
| View slide (A) | page plane with the two views (stacked or side by side); UI (help bar) | none after the target page is rendered (on the helper thread, at the start) |
| Fade, launch fade, screensaver dim | the frozen frame in the UI layer; its opacity over black (A) or the master fade (B) | none; the new view is drawn while the screen is black |
| Game list, scroll step | page (the view's static decor); UI (list rows, selector, panel) | the changed rows and the panel: about 3 to 10 ms, no background redrawn under them |
| Menu open | the view's last frame as a page; the dim; the menu (UI in A, a sprite in C) | the menu box once, then its rows when they change |

## Rules

* A page holds a **contiguous z-range** of the frame's display list.
  Every layer above or below it is another z-range. When the elements
  interleave more than the layers available, the moving element is drawn
  by the CPU into the layer of its z-range, as today: correct, only
  slower.
* An element whose transform changes by translation and scale only, or
  whose opacity changes, is promoted to a sprite (C). An element that
  turns is promoted to an affine sprite (D), or drawn by the CPU. An
  element whose content changes (text, colour, a new image, a video
  picture with effects) is drawn by the CPU into its layer, with dirty
  rectangles.
* Pages, sprites and affine sources are rendered **once**, from the same
  display list and the same pixel loops as the software frame, over
  transparent black with the coverage kept in the alpha lane: the
  prototype's one-pass alpha, which `mix` already computes and
  tests[^bgl].

# 3. Hardware model options (question 2)

## The current core and what is free

| | Used (build of 2026-11-16) | Free | Notes |
|---|---|---|---|
| ALMs | 10,996 of 41,910 (26 %) | 30,914 | compositor 3,724, `ascal` 1,781, `emu` rest, audio 924[^design][^fit] |
| M10K blocks | 163 of 553 (29 %) | 390 (about 4.0 Mbit, 499 KB of the device's 708 KB) | compositor 103, `ascal` 41 |
| DSP blocks | 62 of 112 (55 %) | 50 | compositor 29, `ascal` 23, audio IIR 8 |
| Worst setup slack, HDMI 148.5 MHz | +0.099 ns (`ascal`), compositor's paths +0.816 ns | | modes 12 and 13 already fail in `ascal`[^design] |

Unit costs from the fitter report[^fit][^bgl]:

| Block | ALMs | M10K | DSP |
|---|---|---|---|
| nearest RGB layer (4 line slots of 1024 x 64 bits) | 143 | 34 | 0 |
| blend stage | about 60 | 0 | 4 |
| bilinear RGB layer (B1 of the background study) | about 750 | about 66 | 9 to 12 |
| YUV video layer (three bilinear planes, matrix) | 655 | 35 | 15 |

**DSP blocks are the scarcest resource, M10K the next.**

## The options

| Option | What it is | ALMs | M10K | DSP | Timing risk at 148.5 MHz | What it makes register-only |
|---|---|---|---|---|---|---|
| (a) planes | 2 more RGB planes with offsets, wrap, opacity; nearest (whole-pixel moves) or bilinear (zooms) | nearest +400, bilinear +1,500 | nearest +68, bilinear +132 | nearest +8, bilinear +26 to 32 | low (nearest) to moderate (bilinear: 64 M10K per layer, the line address's fan-out to pipeline) | camera moves of whole views and extras, crossfades, zooms |
| (b) planes + sprites | a sprite layer: up to 8 horizontally disjoint spans a line, 64 sprites a frame, each with its own source row, scale (bilinear), opacity and clip; a second layer for overlapping sprites | +2,000 to 3,000 per layer | +70 to 90 per layer | +14 to 17 per layer (bilinear) or +4 (nearest) | moderate: a per-pixel span switch (compare and reload a DDA), pipelined | logos, info bars, panel fades, menu scrolling, translate/scale/opacity storyboards |
| (c) tiled plane | the UI as tiles: a map of 64x8 blocks, empty ones not fetched (occupancy); or full tile indices (reuse) | occupancy +300 to 500; indices +800 to 1,200 | +1 to 2; +14 to 16 | 0 | low | a sparse UI: bandwidth in proportion to what is drawn; tiled backgrounds without DDR reads (with indices and an on-chip tile) |
| (d) retained scene list | a scanline renderer in the memory clock: per line, the frame's sprite list sorted by z, blended into a line buffer at 2 to 4 pixels a clock | +6,000 to 10,000 | +60 to 120 | nearest 16, bilinear 52 at 4 px/clock (over the 50 free), 26 at 2 px/clock | high | everything (b) does, exact z-order, any count; but 2 px/clock at 133 MHz is 3,940 pixels a line (two full layers) |
| (e) affine sprites | an engine in the memory clock rotating and scaling sprites stored as 8x8 tiles, through a tile cache per active sprite (32 to 48 KB), bilinear | +4,000 to 6,000 | +100 to 160 | +12 to 16 | high: wide caches, a long datapath; DSP use reaches 85 to 95 % | turning storyboards, wheel carousels' logos |
| (f) blitter / DMA | DDR to DDR rectangle copies and blends; through the ACP for CPU-cached sources | +1,500 to 3,000 (+500 to 1,000 for an AXI master) | +16 | +4 to 12 | moderate | nothing per frame (section 3, "The blitter, again"); one-off builds |

**Totals by stage** (section 9):

| After stage | ALMs | M10K | DSP | Comment |
|---|---|---|---|---|
| today | 10,996 (26 %) | 163 (29 %) | 62 (55 %) | |
| B (second fetcher and port arbiter +800, wrap +200, bilinear background +600 / +32 / +9 to 12, fade +60 / 0 / +4, occupancy +400 / +2, video effects +200 / 0 / +2, a third nearest plane +200 / +34 / +4) | about 13,450 (32 %) | about 235 (42 %) | about 81 to 84 (72 to 75 %) | |
| C (one bilinear sprite layer) | about 15,950 (38 %) | about 315 (57 %) | about 95 to 101 (85 to 90 %) | a second sprite layer only nearest (+4 DSP) |
| D (affine engine) | about 20,950 (50 %) | about 445 (80 %) | about 107 to 117: **up to 112 and over** | needs `ascal`'s filters stripped (up to 23 DSP; it only scales the menu's noise under an enabled table) or the video layer shared |

## Fit with `ascal` and the OSD

* The compositor sits after `ascal` and before Main's OSD, at the HDMI
  clock[^design]. More layers change neither: the OSD stays on top, and
  `ascal` keeps its own port and its timing, unless option "port 0" of
  section 4 is chosen.
* `ascal`'s +0.099 ns is the global margin: every stage adds placement
  pressure (M10K columns, DSP columns at 75 to 95 %). Each Quartus step
  sweeps fitter seeds, pipelines the line addresses one more stage
  (already planned for the UI layer), and keeps the compositor's paths
  above +0.5 ns.
* Stripping `ascal`'s polyphase and bicubic filters (to free DSP blocks
  for D) changes only how the menu's noise is scaled, which shows only
  without a table (Main's OSD over the noise). To verify in the
  Template's generics before D.

## The blitter, again (option f)

* A blit reads its source, reads the destination and writes it back.
  * Composing a 5-layer 1080p frame in DDR costs about 48 MB a frame,
    even with on-chip 64x64 tiles (each source read once, one write).
  * At 30 fps that is 1.44 GB/s, plus the 498 MB/s scanout: over what the
    shared DDR3 can give the FPGA (section 4).
  * Composing at scanout reads each layer once and writes nothing. That
    is strictly better for every per-frame composition.
* The blitter's remaining uses are one-off: building a page or a
  pre-rotated sprite in FPGA memory, or copying a CPU buffer through the
  ACP to save the CPU's copy (2.5 ms per logo band, 11 ms per page,
  section 5). None is on the 30 fps path. **Still not planned**; to
  reconsider only if D is rejected and quantized pre-rotation (section 7)
  is chosen.

## A rendering GPU in the FPGA (Voodoo FPGA, looked at 2026-11-30)

The owner pointed to Voodoo FPGA[^voodoo], a SystemVerilog reimplementation
of the 3dfx Voodoo 1 (triangle setup, rasterizer, texture unit with
bilinear filtering and a texture cache, blending, depth buffer; about
35,000 lines of RTL on a Lattice ECP5-85F at 83 % of its LUTs; 640x480
RGB565, an 80 MHz core with its SDRAM at 160 MHz). **Not usable here,
and not the model to follow**:

* its source is not published (only a README and screenshots, no
  licence); only its SDRAM controller, arbiter and display controller are
  planned to be released, and the SDRAM add-on is not used here
  ([decisions](decisions.md), "FPGA composition, next stages");
* a GPU renders into a framebuffer: at native 1080p, 30 fps and 2 to 4
  layers a pixel, the reads and writes are about 2 M pixels x 3 x 8 bytes
  x 30, about 1.4 GB/s, over what the shared DDR3 gives one port (section
  4), the same argument as the blitter's above; composing at scanout
  writes nothing;
* it fills about the whole of a device of the Cyclone V's size, where the
  menu core already carries `ascal`, the compositor and the video layer
  (stage C at about 90 % of the DSP blocks);
* MiSTerStation draws its own display list, not Glide or OpenGL: a GPU
  would also need a driver.

What it does confirm: a textured, bilinear, cached triangle pipeline
closes timing at 80 to 130 MHz on a device of this class, which is
encouraging for D's affine engine (a simpler subset). Two of its design
points are inputs to C and D: a **non-blocking texture cache** in front
of the bilinear sampler, and **merging consecutive accesses into
bursts** at the memory arbiter.

# 4. The HPS-FPGA and memory paths (question 3)

## Every path

| Path | Bandwidth | Cost, constraints | For 30 fps at native 1080p |
|---|---|---|---|
| **DDR3** (1 GB, 32-bit, 400 MHz) | 3.2 GB/s peak; the CPU alone reads 723 MB/s with NEON and copies 408 MB/s[^bgl] | shared by the CPU, `ascal`, ALSA and the compositor; the HPS controller arbitrates by priorities set by the boot loader[^design] | the binding constraint: section "The CPU's price" |
| **f2sdram port 1** (`ram1`, 64-bit, 133.33 MHz) | 1.07 GB/s peak; the core caps itself at 853 MB/s (80 %)[^design] | today's only compositor port | 12.6 KB a line: one XRGB8888 and one RGB565 full-width layer |
| **f2sdram: more ports?** | the controller has six command ports and 256 bits of read data (four 64-bit FIFOs); the Template uses all 256 bits: port 0 128-bit (`ascal`'s `vbuf`), ports 1 and 2 64-bit[^sysmem][^hps-trm] | no new port can be added; a second compositor port means sharing `ram2` (ALSA's ring and the palette: about 0.2 MB/s, latency-sensitive) or port 0 (`ascal`) | **`ram2` shared with ALSA (B)**: arbiter with ALSA first, the background layer's fetcher on it; +12.6 KB a line |
| **f2sdram port 0** (`vbuf`, 128-bit) | 1.6 GB/s at 100 MHz, 2.1 GB/s at 133 MHz | `ascal`'s; its input buffer is what failed in the first design[^design]; sharing it risks `ascal`'s latency | possible, riskier than `ram2`; not recommended |
| **Faster `clk_mem`** | 64-bit at 166 MHz: 1.33 GB/s | timing (+0.415 ns slack at 133 MHz today); the port's maximum clock to check in the HPS manual[^hps-trm] | +25 % on one port; less than a second port |
| **SDRAM add-on** (16-bit SDR, 32 to 128 MB on GPIO) | 200 MB/s at the menu's 100 MHz, 266 to 334 MB/s at 133 to 167 MHz; 85 to 90 % with page bursts: **about 3.5 to 4.4 KB a line** | separate from the CPU's DDR (no slowdown); needs a burst controller (the menu's `sdram.sv` is single-access, 100 MHz)[^menu-sv]; not on every board (add-on hardware[^hw]); dual-SDRAM boards take the I/O board's header (rare); data must be cleared before a core starts | an extra memory: static sprites, the help and clock overlay, the logos in 16 bits; **not** a full-width 1080p XRGB plane (7.68 KB a line). Optional stage E |
| **M10K** | on chip, any pattern | 390 free blocks, about 499 KB in all: a 1080p XRGB page is 8.3 MB, one logo 357x178 ARGB 254 KB | line buffers (32 to 66 blocks a layer), tile caches of D (32 to 48 KB per active sprite), a span table; not planes |
| **HPS-to-FPGA AXI bridge** (up to 128-bit, `0xC0000000`) | CPU stores through a `/dev/mem` mapping (device memory): about 100 MB/s, as the DDR's uncached path (estimate); more only with a write-combined mapping (kernel) | Main releases the bridges' resets and maps them for every core (`do_bridge(1)`: `brg_mod_reset` 0, remap `0x19`)[^main-fpga]; the Template leaves the bridge unused (`port_size_config` `2'b11`)[^sysmem]: the core can enable it, plus an AXI slave (about 500 ALMs) | direct writes into SDRAM or registers; nothing the DDR table and the write-combined DDR path do not already do. Not needed |
| **Lightweight bridge** (32-bit, `0xFF200000`) | registers, a few tens of MB/s | same rules | per-frame registers without the vertical-blank table read; not needed (the table read takes 5 us) |
| **Main's HPS-IO** (GPO/GPI of the FPGA manager) | a few MB/s | Main's own protocol (OSD, files) | none |
| **ACP** (coherent FPGA reads of CPU-cached memory, through the FPGA-to-HPS bridge) | shares the L2 with the CPU; a scanout through it would evict the renderer's working set | the FPGA-to-HPS bridge enabled in `sys`; physical addresses of scattered 4 KB pages (`/proc/self/pagemap`, root) or a kernel driver for contiguous buffers (the kernel has CMA but no `DMA_CMA`)[^study] | would save the CPU's copies (section 5); copies are not the bottleneck once pages exist. Not needed |
| **CPU to DDR, `/dev/mem`** (uncached) | 98 MB/s of writes[^design] | no kernel change | a 1080p XRGB page in 85 ms, RGB565 in 42 ms |
| **CPU to DDR, write-combined** | 760 MB/s from cached RAM, 956 from L2[^study] | `MiSTer_fb`'s mapping: the two UI pages already use its mode with doubled rows; more rows map further (Main's third buffer, the video ring, past `0x24000000`), with the console rules of the two pages[^fpga-notes]; or a small kernel module mapping a region write-combined | a page in 11 ms (XRGB) or 5.5 ms (RGB565); a logo band (1.9 MB) in 2.5 ms |

## Per-scanline budgets

Bytes per output line at 1080p60, 14.81 us a line (the fetcher reads up
to three lines ahead when lines are shared, one line otherwise, so the
per-line figure is the limit)[^design]:

| Budget | MB/s | Bytes a line | XRGB8888 px | RGB565 px |
|---|---|---|---|---|
| today's port, capped | 853 | 12,630 | 3,160 | 6,315 |
| one 64-bit port, uncapped | 1,067 | 15,800 | 3,950 | 7,900 |
| two 64-bit ports (or port 0 at 133 MHz), capped | 1,707 | 25,290 | 6,320 | 12,640 |
| what the DDR3 can give with the CPU running (estimate) | about 1,300 | about 19,250 | 4,800 | 9,600 |
| SDRAM 16-bit, 133 MHz / 167 MHz, effective | 240 / 300 | 3,550 / 4,440 | 890 / 1,110 | 1,775 / 2,220 |

A full-width layer costs, per line: XRGB8888 7,680 B (498 MB/s), RGB888
packed 5,760, RGB565 3,840 (249 MB/s), I420 3,840 on luma-and-chroma
lines and 2,880 on average (187 MB/s), 8-bit palettized 1,920. A 960x540
layer shown 2x costs a quarter in MB/s, and half per fetched line (every
other line).

**How many layers fit** (full width, native 1080p):

| Budget | Full-width layers | Sprite pixels a line next to a page (XRGB) and a sparse UI (25 %) |
|---|---|---|
| 853 MB/s | 1 XRGB + 1 RGB565 (11,520 B, measured: 0 underruns); or 3 RGB565 | 3,030 B: 757 ARGB pixels; with an RGB565 page 6,870 B: 1,717 |
| 1,067 MB/s | 2 XRGB (15,360 B, no margin) | 6,200 B: 1,550 |
| 1,707 MB/s | 3 XRGB (23,040 B) | 15,690 B: 3,920 |
| 960x540 layers shown 2x, 853 MB/s | 6 XRGB (3,840 B each per fetched line, shared by two lines) | ample |

**A slide costs one layer, not two.** The extras of systems `i` and
`i+1` are side by side (or stacked), and the screen shows exactly one
screen-width of them. Laid out next to each other in one buffer (the
layer's stride is up to 65,535 bytes: eight XRGB pages wide)[^abi], the
slide moves the layer's base by 4 bytes a pixel: the bandwidth of a
single full-width layer, with no new layer. The same holds for the view
slide and for vertical carousels (stacked pages, the base moved by
rows). A ring of pages needs the source to **wrap** (B).

**The carousel's band is the critical line set.** A default horizontal
carousel shows three logos of up to 480x167 pixels (`logoSize` 0.25 x
0.155), scaled up to 1.2, on a band of about 250 lines[^es-system]. On
those lines:

* page, logos in ARGB8888 and the overlay: 7,680 + up to 7,680 + 0 to
  1,900 B, which needs B's second port;
* RGB565 page under a full UI: 11,520 B, which fits today's port (A).

## The CPU's price

Step 0 (2026-11-27) measured the renderer while the core read test
layers[^bgl]. The benchmark ran as two copies at once, both cores loaded:

| FPGA reads (MB/s) | 0 | 124 | 311 | 373 | 498 | 622 | 685 | 747 |
|---|---|---|---|---|---|---|---|---|
| renderer slower by | 0 | 4.3 % | 11 % | 13 % | 14 % | 21 % | 23 % | 27.5 % |

About **3.7 % per 100 MB/s**. Extrapolated, and probably worse as the
DDR3 nears saturation: 996 MB/s about 37 %, 1,300 about 48 %, 1,700
about 63 %.

**Per stage, while the screen moves** (still screens stay at today's 498 MB/s, +14 %):

| Case | FPGA reads | Renderer slower by | CPU work a frame |
|---|---|---|---|
| today, half-size motion frame | 132 | 4 % | 20 to 180 ms |
| A, RGB565 page + 1080p UI | 747 | 27.5 % (measured) | 12 to 20 ms |
| B, XRGB page + UI with occupancy | about 650 | about 22 % | 12 to 20 ms |
| B, crossfade of two XRGB pages + sparse UI | about 1,150 | about 42 % | under 5 ms |
| C, page + sprites + sparse UI | about 750 | about 28 % | 4 to 6 ms |
| E, logos and overlay moved to SDRAM | -100 to -250 | -4 to -9 points | |

The slowdown applies to a much smaller amount of work: 27 % on 15 ms is
4 ms. It matters for what the CPU still does in full: video decoding
(Hypermax-Plus-PixN, ARTFLIX, knulli), image loading, and the frames of
section 7's cases.

# 5. Memory (question 4)

## Where the buffers live

| Region | Size | Today | Use for layers |
|---|---|---|---|
| `0x20000000` - `0x217FFFFF` | 24 MB | `ascal` | none |
| `0x21800000` - `0x21800FFF` | 4 KB | table, status | the sprite list (C) grows the table to a few KB |
| `0x21801000` - `0x21FFFFFF` | 8 MB | free (prototype P's two 4 MB I420 buffers) | A: one double-wide RGB565 page buffer (8.29 MB of 8.38) |
| `0x22000000` - `0x237BAFFF` | 24 MB | Main's three framebuffers; the two UI pages (page 1 overlaps Main's buffers 1 and 2) | UI pages, as today |
| `0x237BB000` - `0x23FFFFFF` | 8.27 MB | the video ring (4 MB), the board tools (4 MB) | as today |
| `0x24000000` - `0x3FFFFFFF` | **448 MB** | the menu core's DDR clearing, for cores that want clean memory; **paused while Main shows the framebuffer**, so it never runs under MiSTerStation[^design][^menu-sv] | B: pages, a ring of system pages, sprites, pre-rotated or tiled sources; the ABI's regions rule extended to `0x3FFFFFFF` |
| SDRAM add-on | 32, 64 or 128 MB (the menu probes it) | cleared only while the framebuffer is hidden[^menu-sv] | E: static sprites, the overlay |

**A finding beside the study.** Since the menu core clears the DDR above
`0x24000000` and the SDRAM only while the framebuffer is hidden, cores
launched from MiSTerStation start with whatever memory the previous core
left. The official menu does clear, slowly: one 8-byte write every 32
clocks, about two minutes a round[^design]. Using those regions makes
this the core's job. Before MiSTerStation launches a core, the core
clears what the table used, at the port's rate: 64 MB in about 80 ms. A
status bit tells MiSTerStation when it is done. This should be checked,
and the old clearing kept for what was not used.

## Cached, uncached, write-combined

* The CPU renders in **cached** RAM. Rendering into write-combined or
  uncached memory is not possible: blending reads the destination, at 60
  and 159 MB/s there[^study][^design].
* Pages are rendered **in bands** by the existing band renderer and
  copied band by band. RAM costs a band (0.5 MB), not a page, and
  nothing stays allocated after the motion.
* Uploads:
  * **Through `/dev/mem`** (uncached, 98 MB/s): 85 ms for an XRGB page,
    42 ms for RGB565. That is acceptable on the helper thread for a slide
    that starts, too slow for a held key (a page every 200 ms, the
    carousel's slow scroll tier).
  * **Write-combined** (760 MB/s): 11 and 5.5 ms. The two UI pages
    already get it from `MiSTer_fb`'s doubled mode, and a mode with more
    rows maps further. The earlier decision was "no third page for
    now"[^decisions]; pages make uploads frequent, so the question comes
    back to the owner (section 9).
* **Zero copy** (the FPGA reading the CPU's cached buffer through the
  ACP, or a blitter) would save the copies: 2.5 ms per logo band, 11 ms
  per page. Copies are no longer the bottleneck once pages exist, so it
  is not needed.

# 6. Software side (question 5)

## The scene

* **Camera groups, explicit.** `ViewController` and `SystemView` know
  their cameras. They mark the display list with the group each command
  was drawn under: the view, system `i`'s extras, the carousel, the
  window's overlays (help, clock, popups), and each component with a
  running animation. Code structure is free; behaviour stays ES's
  (CLAUDE.md).
* **Per-view rules, then a general promotion.** The camera groups come
  from per-view rules: robust, free to compute. Per-element promotion
  (C, D) is general: a component that has an animation on its transform
  or opacity (a storyboard, a `LambdaAnimation`, a carousel logo) is a
  sprite candidate. A frame-to-frame diff of the display list that looked
  for rigid motions is rejected: it costs every frame and guesses wrong
  on coincidences.
* **Pages.**
  * Rendered when a motion starts, from the target state's display list,
    on the renderer's helper thread, while the main thread keeps writing
    the camera.
  * The neighbours of the selected system are rendered after each move,
    and visited pages are kept in a bounded cache in the 448 MB region
    (B).
  * For held keys, the next page is ready before the camera reaches it:
    a carbon page costs about 40 to 50 ms of CPU and 5.5 to 11 ms of
    write-combined upload, inside the 200 ms of the carousel's scroll
    tier.
* **Leaving the layers.** When the motion stops, the layers already show
  the final state (within rounding). The exact 1080p software frame is
  rendered on the helper thread and flipped when ready. The motion does
  not stall on its last frame (today's half-size rule ends with the same
  full repaint).

## Fallbacks to software

| Effect | Fallback |
|---|---|
| more z-ranges than layers; an element that turns (before D) | drawn by the CPU into its z-range's layer, dirty rectangles |
| destination-reading blends (ES's menu selector `ONE_MINUS_DST_COLOR`, the tab bar) | everything under them flattened into the same layer; frozen views under a menu make that free |
| screen effects (Batocera `screenshader`, menu blur and `fadeShader`), captures | the whole frame in software, as today (half-size while it moves) |
| a translucent video, tints, colour storyboards, `saturation` / `roundCorners` on images | CPU; video effects move to the layer in B |
| `ScreenOffset`, `ScreenRotate`, other framebuffer layouts, a light gun's border | the border is `bg_color` and an inner window for every layer (as the half-size frames do); rotation and offsets: software |
| the **official menu core**, the Pi, the desktop | none of this runs: the software path, 960x540 by default on the official core[^study] |

## Correctness

* **Z-order:** contiguous z-ranges (section 2). A layer never holds two
  ranges with another layer between them.
* **Clipping:** ES's clip rectangles (the carousel's area, the screen
  for extras) become the layer's or the sprite's destination window and
  source offset. The core's rule "a layer cannot start left of or above
  the output" already expects the clip in `offs_x` / `offs_y`[^abi].
* **Alpha:** every non-bottom layer is premultiplied, drawn over
  transparent black, coverage in the alpha lane. The core's "over"
  matches ES's `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` within 3 levels, the
  prototype's 20,000-stack test[^bgl]. The master fade replaces the
  layers' own opacities, which do not compose exactly[^bgl].
* **Time:** ES's animation time stays the paced frame time (P1080-5).
  Register writes go in the same table as the UI's page flip, so all
  layers change on the same output frame[^fpga-notes].

## Free when unused

* A still screen is one page: the UI, exactly today's frame and today's
  498 MB/s. Nothing is mapped, rendered or uploaded until something
  moves. Page and sprite memory is FPGA-side DDR, outside Linux.
* Per frame without motion: a few comparisons on the display list's
  groups.
* The helper thread renders pages only while the user moves; no idle
  prefetch, except the two neighbours after a move (an owner's decision,
  section 9).

# 7. Gains (question 6)

## Census (stage 0, measured on the PC)

The census replaces this section's estimates (kept below, "Estimates")
with counts per theme and screen, taken from the display lists the
software renderer draws[^census][^perf-stats].

### Method

* **Runs.** The 23 sweep themes and RetroPie's carbon (the campaign's
  24th), each in two sessions: `TransitionStyle` and
  `GameTransitionStyle` `slide` (carousel and view slides, launch zoom)
  and `fade` (ES's carousel crossfade, view fades, launch fade). PC,
  Xvfb, the software renderer at 1920x1080, a `perf-stats,sdl` release
  build, the sweep's home (5 systems, 12 games each, no videos), starting
  on the system view. Sequence: 3 s still; one carousel move; the
  carousel key held 2.4 s (not 2.5: see the
  [reference comparison](../es-reference.md), "Timings"); Return into
  the game list; one list step; Down held 2.4 s; the main menu opened
  and closed; a game launched (the command is
  `true`); BackSpace back to the system view. The carousel key is Down
  for the four vertical carousels (cyber, epicnoir, ckau-book,
  Alekfull-ARTFLIX)[^census].
* **What is recorded.** `MISTERSTATION_PERF_CENSUS` (new, `perf-stats`
  only, one relaxed load a frame when unset) writes every presented
  frame's whole display list: per command its texture object, version
  and opacity, clip, bounds, vertex and texture-coordinate bounds, hashes
  of its shape (up to a translation, up to a scale), texture coordinates
  and colors, its alpha range and the angle of its first edge. The frame
  log (`MISTERSTATION_PERF_LOG`) gives the renderer's own pixel
  counts[^perf-stats].
* **Classes.** Each command is matched to the previous frame's command
  drawing the same thing (texture, version for images, texture
  coordinates, colors, shape up to a scale; the nearest instance first)
  and classified as section 2 defines: **static**; **moved by a camera**
  (a translation shared by three commands or a tenth of the screen; the
  members of one camera may differ by a pixel, since ES rounds each
  element's translation on its own; commands entering or leaving the
  screen with the camera belong to it); **transformed** (position alone,
  scale, alpha or clip); **turned**; **new content** (text, an image, a
  video picture). Invisible commands (alpha 0, off the screen) go with
  any group.
* **Stages.** Each frame's layers are filled from the bottom of the
  list, as section 2's rules say, and checked against the 853 MB/s cap
  (12,630 bytes a line per port):
  * A: one page (a contiguous bottom range moving by one translation,
    RGB565, 3,840 B a line) under the full XRGB UI layer (7,680 B); a
    fade is free only when its rectangle is the frame's top command over
    a frozen frame (the UI layer's opacity);
  * B: page 1 on the second port (translation, scale and opacity,
    bilinear), page 2 on the third plane (translation and opacity), a
    full-screen black rectangle right above the pages as their opacity,
    the master fade for a top one, the UI layer's occupancy map (64x8
    blocks);
  * C: rigid groups above the pages as sprites (64 at most, 8 a line,
    nothing CPU-drawn under them, the fetcher reading the two ports'
    spare bandwidth); D: turned commands too; "C uncapped": C without
    the bandwidth cap, to show where C is bandwidth-bound.

  Whatever is left is drawn by the CPU into the UI layer with the
  renderer's dirty rectangles (the old and new bounds of what changed).
* **Board milliseconds.** The CPU's pixels per draw path become
  DE10-Nano time with the board's per-pixel costs (one thread: solid
  fills 5.6 ns, glyphs 10, images at one texel a pixel 10.2 or 5.2 when
  opaque, `GL_LINEAR` 30, turned quads 100, clearing 2; two threads at a
  1.6 gain), the 3.5 ms per-frame constant, 7.0 ms per million copied
  pixels (the 1080p campaign's median) and step 0's slowdown of 3.7 %
  per 100 MB/s of FPGA reads[^backend-notes][^campaign][^bgl]. "fps" is
  60 over the refreshes the 90th-percentile frame of the screen's main
  motion takes (30 means two refreshes).
* **Checks and limits.**
  * The census's dirty-rectangle model gives the renderer's own counts
    (carousel frames: carbon 4.14 M pixels against the frame log's
    4.27 M, carbon-batocera 5.08 against 5.13, canvas 2.61 against
    2.60).
  * The milliseconds are within about 15 % of the last native board
    frames: carbon's carousel frame is 57.4 ms modeled, 51.5 ms measured
    on 2026-11-20[^fpga-notes]. art-book-next's 140 ms of that day
    predates the NEON `GL_LINEAR` loop (82.8 modeled).
  * Not modeled: per-frame work outside the pixel loops (a list step's
    text layout), the one-off page renders and uploads (section 5), the
    video layer (the sweep home has no videos; its bytes are given
    below).
  * Half-size motion frames are a MiSTer-mode path: "today" here is the
    native frame. The board's half-size figures stay those of section
    1.

### Carousel slide, key held

Per theme: the frames of the slide; the median commands a frame; the
median pixels of each class; the frame time (median ms, fps at the 90th
percentile) today and per stage; the extent of A's page; the bytes a line
at A, B and C (port 1 + port 2 + sprites, KB).

| Theme | Frames | Cmds a frame | Camera / transformed / turned / new (Mpx) | Today ms (fps) | A ms (fps) | A's page (px) | B | C | D | C uncapped | KB a line A / B / C |
|---|---|---|---|---|---|---|---|---|---|---|---|
| carbon | 134 | 24 | 3.45 / 0.18 / 0.0 / 0.0 | 57.4 (15) | 10.0 (60) | 3840x1080 | 10.3 (60) | 10.2 (60) | 10.2 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+12.4 |
| carbon-2021 | 128 | 24 | 3.49 / 0.18 / 0.0 / 0.0 | 57.7 (15) | 9.9 (60) | 3840x1080 | 10.3 (60) | 10.2 (60) | 10.2 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+12.4 |
| simple | 107 | 18 | 2.07 / 0.13 / 0.0 / 0.0 | 64.4 (12) | 7.3 (60) | 3840x1080 | 7.5 (60) | 7.3 (60) | 7.3 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+12.4 |
| nbba | 43 | 22 | 2.19 / 0.15 / 0.0 / 0.0 | 67.7 (12) | 8.8 (60) | 3840x1080 | 9.0 (60) | 8.9 (60) | 8.9 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+9.0 |
| clean-look | 63 | 18 | 2.07 / 0.11 / 0.0 / 0.0 | 64.4 (15) | 7.3 (60) | 3840x1080 | 7.5 (60) | 7.5 (60) | 7.5 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+7.7 |
| pixel-metadata | 152 | 20 | 4.42 / 0.12 / 0.0 / 0.0 | 109.3 (8.6) | 7.4 (60) | 3840x1080 | 7.3 (60) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 12.5+7.7 / 7.7+7.7+13.0 |
| tft | 51 | 8 | 2.58 / 0.0 / 0.0 / 0.0 | 31.0 (30) | 8.7 (30) | 3840x1080 | 3.8 (30) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 11.8+7.7 / 7.7+15.4 |
| cyber | 54 | 21 | 2.3 / 0.2 / 0.0 / 0.0 | 35.9 (20) | 16.2 (30) | 1920x2160 | 14.2 (30) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 12.5+7.7 / 7.7+17.2 |
| ComicBook | 54 | 21 | 4.15 / 0.31 / 0.0 / 0.0 | 82.8 (12) | 14.6 (30) | 3840x1080 | 15.2 (30) | 15.1 (60) | 15.1 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+13.6 |
| art-book | 45 | 10 | 2.08 / 0.1 / 0.0 / 0.0 | 29.6 (30) | 7.0 (60) | 3840x1080 | 7.2 (60) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+16.8 |
| retrorama | 41 | 15 | 2.07 / 0.0 / 0.0 / 0.0 | 61.3 (15) | 3.6 (60) | 3840x1080 | 3.6 (60) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+8.5 |
| eudora | 61 | 24 | 2.44 / 0.19 / 0.0 / 0.0 | 37.2 (20) | 10.6 (60) | 3840x1080 | 10.9 (30) | 10.8 (60) | 10.8 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+12.4 |
| switch | 42 | 16 | 2.84 / 0.0 / 0.0 / 0.0 | 42.4 (20) | 26.2 (30) | 3840x1080 | 27.4 (30) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+15.4 |
| epicnoir | 63 | 15 | 3.76 / 0.0 / 0.0 / 0.0 | 69.8 (12) | 3.5 (60) | 1924x2160 | 3.5 (60) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 7.7+7.7 / 1.8+23.0 |
| carbon-batocera | 106 | 33 | 2.22 / 2.35 / 0.0 / 0.0 | 83.8 (10) | 45.4 (20) | 3840x1080 | 47.4 (20) | 47.4 (20) | 47.4 (20) | 38.6 (20) | 11.5 / 7.7+7.7 / 7.7+7.7 |
| ckau-book | 55 | 36 | 1.51 / 2.18 / 0.36 / 0.0 | 96.6 (7.5) | 93.8 (8.6) | 2112x1188 | 99.3 (7.5) | 97.6 (7.5) | 96.2 (7.5) | 97.6 (7.5) | 11.5 / 7.7+7.7 / 7.7+7.7+7.7 |
| Alekfull-NX | 40 | 31 | 4.5 / 0.21 / 0.0 / 0.0 | 51.1 (15) | 20.1 (15) | 3840x1080 | 21.0 (15) | 3.6 (60) | 3.6 (60) | 3.6 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+15.2 |
| Alekfull-ARTFLIX | 18 | 41 | 4.16 / 2.08 / 0.24 / 0.02 | 108.8 (7.5) | 108.8 (7.5) | 2290x2160 | 62.0 (7.5) | 62.2 (7.5) | 62.0 (7.5) | 62.2 (12) | 11.5 / 7.7+7.7 / 7.7+7.7+16.9 |
| art-book-next | 54 | 23 | 5.22 / 0.01 / 0.0 / 0.0 | 82.8 (12) | 80.4 (12) | 3840x1080 | 84.9 (10) | 84.7 (10) | 84.7 (10) | 3.6 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+17.4 |
| Hypermax-Plus-PixN | 83 | 33 | 0.0 / 2.21 / 0.74 / 0.0 | 193.6 (5) | 193.6 (5) | - | 82.5 (10) | 82.5 (10) | 82.5 (10) | 75.7 (12) | 7.7 / 7.7+7.7 / 7.7+7.7 |
| minimal | 120 | 22 | 0.31 / 0.0 / 0.0 / 0.0 | 16.5 (30) | 9.1 (60) | 1920x1080 | 9.3 (60) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 11.3+7.7 / 7.7+7.7+9.0 |
| iconic | 90 | 29 | 8.47 / 0.09 / 0.0 / 0.0 | 72.1 (12) | 37.8 (20) | 3840x1080 | 39.2 (20) | 3.5 (20) | 3.5 (20) | 3.5 (60) | 11.5 / 7.7+7.7 / 7.7+7.7+17.5 |
| knulli | 103 | 23 | 6.49 / 0.0 / 0.0 / 0.0 | 145.2 (6) | 10.0 (20) | 3840x1080 | 5.3 (30) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 12.5+7.7 / 7.7+7.7+17.0 |
| canvas | 125 | 18 | 2.08 / 0.03 / 0.0 / 0.0 | 29.8 (30) | 4.4 (60) | 3840x1080 | 4.3 (60) | 3.5 (60) | 3.5 (60) | 3.5 (60) | 11.5 / 11.5+7.7 / 11.3+7.7+15.4 |

### Every screen

fps today / A / B / C / D (90th-percentile frame of each screen's main
motion; "-": the screen did not occur). "Launch" is the effect up to the
game: the way back (textures loaded again fading in) is the PC's, since a
core replaces the menu core on the MiSTer.

| Theme | Carousel, one move | Carousel held | Carousel, `fade` style | Slide into list | Slide out | Fade into list | Fade out | Launch zoom | Launch fade |
|---|---|---|---|---|---|---|---|---|---|
| carbon | 15/60/60/60/60 | 15/60/60/60/60 | 15/20/30/30/30 | 15/30/30/60/60 | 15/60/60/60/60 | 15/30/60/60/60 | 15/60/60/60/60 | 8.6/8.6/30/60/60 | 15/20/60/60/60 |
| carbon-2021 | 15/60/60/60/60 | 15/60/60/60/60 | 15/20/20/30/30 | 12/20/20/60/60 | 12/60/60/60/60 | 12/30/60/60/60 | 12/30/60/60/60 | 6/6/30/60/60 | 12/20/60/60/60 |
| simple | 12/60/60/60/60 | 12/60/60/60/60 | 12/20/30/30/30 | 12/60/60/60/60 | 12/60/60/60/60 | 12/30/60/60/60 | 12/30/60/60/60 | 8.6/8.6/30/60/60 | 10/20/60/60/60 |
| nbba | 12/60/60/60/60 | 12/60/60/60/60 | 12/20/20/20/20 | 7.5/30/30/60/60 | 10/10/8.6/12/12 | 7.5/30/60/60/60 | 7.5/60/60/60/60 | 6/6/30/60/60 | 6.7/20/60/60/60 |
| clean-look | 12/60/60/60/60 | 15/60/60/60/60 | 12/20/30/30/30 | 12/60/60/60/60 | 12/60/60/60/60 | 10/30/60/60/60 | 10/60/60/60/60 | 8.6/8.6/30/60/60 | 8.6/20/60/60/60 |
| pixel-metadata | 8.6/60/60/60/60 | 8.6/60/60/60/60 | 7.5/30/30/30/30 | 5/60/60/60/60 | 5.5/60/60/60/60 | 6/30/60/60/60 | 6/60/60/60/60 | 5/5/30/60/60 | 5.5/20/60/60/60 |
| tft | 30/60/60/60/60 | 30/30/30/60/60 | 20/20/20/20/20 | 12/60/60/60/60 | 12/12/20/60/60 | 12/12/12/12/12 | 12/30/60/60/60 | 5/4.6/6.7/6.7/6.7 | 10/20/60/60/60 |
| cyber | 20/60/60/60/60 | 20/30/30/60/60 | 20/20/30/60/60 | 20/60/60/60/60 | 20/20/20/20/20 | 20/30/60/60/60 | 20/30/60/60/60 | 8.6/8.6/30/60/60 | 15/20/60/60/60 |
| ComicBook | 12/60/60/60/60 | 12/30/30/60/60 | 12/20/60/60/60 | 12/30/30/60/60 | 10/10/10/10/10 | 10/12/12/12/12 | 10/10/12/12/12 | 8.6/8.6/30/30/30 | 10/20/60/60/60 |
| art-book | 30/60/60/60/60 | 30/60/60/60/60 | 20/20/20/20/20 | 15/60/60/60/60 | 20/60/60/60/60 | 15/15/20/20/20 | 15/30/60/60/60 | 8.6/8.6/30/60/60 | 15/20/60/60/60 |
| retrorama | 15/60/60/60/60 | 15/60/60/60/60 | 12/12/12/12/12 | 12/60/60/60/60 | 12/12/12/60/60 | 12/30/60/60/60 | 12/30/60/60/60 | 8.6/8.6/60/60/60 | 10/20/60/60/60 |
| eudora | 20/60/60/60/60 | 20/60/30/60/60 | 20/20/20/20/20 | 12/15/15/60/60 | 15/15/15/15/15 | 12/30/60/60/60 | 12/60/60/60/60 | 6/6/20/20/20 | 10/20/60/60/60 |
| switch | 20/30/30/60/60 | 20/30/30/60/60 | 20/20/30/60/60 | 20/30/30/60/60 | 20/20/20/60/60 | 20/20/20/20/20 | 20/60/60/60/60 | 8.6/8.6/60/60/60 | 15/20/60/60/60 |
| epicnoir | 12/60/60/60/60 | 12/60/60/60/60 | 12/12/12/12/12 | 15/60/60/60/60 | 10/10/15/20/20 | 12/30/60/60/60 | 12/60/60/60/60 | 8.6/8.6/30/60/60 | 15/20/60/60/60 |
| carbon-batocera | 10/20/20/20/20 | 10/20/20/20/20 | 7.5/7.5/10/10/10 | 6/30/20/30/30 | 8.6/12/12/12/12 | 6/6/6/6/6 | 6.7/10/12/12/12 | 3.8/3.5/6.7/6.7/6.7 | 4/7.5/7.5/12/12 |
| ckau-book | 10/8.6/8.6/8.6/8.6 | 7.5/8.6/7.5/7.5/7.5 | 8.6/10/10/10/10 | 6.7/6.7/6/6/6 | 10/20/20/20/60 | 6.7/20/20/60/60 | 8.6/30/30/60/60 | 5.5/5.5/20/20/20 | 7.5/20/20/60/60 |
| Alekfull-NX | 15/30/30/60/60 | 15/15/15/60/60 | 12/12/15/15/15 | 10/60/60/60/60 | 12/15/30/30/30 | 8.6/8.6/10/10/10 | 8.6/15/15/15/15 | 4.3/4.3/12/12/12 | 6.7/12/12/12/12 |
| Alekfull-ARTFLIX | 8.6/8.6/8.6/8.6/8.6 | 7.5/7.5/7.5/7.5/7.5 | 8.6/8.6/8.6/8.6/8.6 | 6.7/6.7/6.7/6.7/6.7 | 7.5/8.6/8.6/8.6/8.6 | 8.6/8.6/20/20/20 | 8.6/8.6/12/12/12 | 3.5/3.2/6.7/6.7/6.7 | 5/12/12/12/12 |
| art-book-next | 10/12/10/10/10 | 12/12/10/10/10 | 10/10/8.6/8.6/8.6 | 15/60/60/60/60 | 12/30/20/60/60 | 10/20/30/30/30 | 10/30/60/60/60 | 8.6/8.6/20/20/20 | 15/20/20/20/20 |
| Hypermax-Plus-PixN | 5/5/10/10/10 | 5/5/10/10/10 | 5/5/10/10/10 | 6.7/7.5/7.5/8.6/7.5 | 5/5/5.5/5.5/5.5 | 6/15/60/60/60 | 5/5/5.5/10/10 | 3.5/3.3/5/5/6 | 5/12/60/60/60 |
| minimal | 30/60/60/60/60 | 30/60/60/60/60 | 30/60/60/60/60 | 6.7/60/60/60/60 | 8.6/8.6/60/60/60 | 8.6/30/60/60/60 | 8.6/30/60/60/60 | 6.7/6.7/30/60/60 | 7.5/20/60/60/60 |
| iconic | 12/20/20/20/20 | 12/20/20/20/20 | 8.6/8.6/8.6/8.6/8.6 | 10/60/60/60/60 | 12/12/12/12/12 | 10/30/60/60/60 | 10/30/60/60/60 | 3.5/3.5/30/60/60 | 8.6/20/60/60/60 |
| knulli | 5.5/20/60/60/60 | 6/20/30/60/60 | 8.6/20/60/60/60 | 3.3/60/60/60/60 | 3.8/4.3/4/4/4 | 3.3/30/30/30/30 | 3.3/30/30/60/60 | 2.9/2.9/30/60/60 | 3.2/20/60/60/60 |
| canvas | 30/60/60/60/60 | 30/60/60/60/60 | - | 15/20/20/60/60 | 20/60/60/60/60 | 15/30/60/60/60 | 15/30/60/60/60 | 6.7/6.7/30/60/60 | 12/20/60/60/60 |

Work per step and first frames, ms today / A / B / C (list step: the
worst step; list held: the 90th percentile; menus: the first frame),
and the frames a still system view drew in 3 s:

| Theme | List step | List held | Menu open | Menu close | Still view frames |
|---|---|---|---|---|---|
| carbon | 17/16/16/16 | 16/15/15/6 | 103/83/88/88 | 46/21/21/21 | 0 |
| carbon-2021 | 26/16/16/16 | 28/16/16/12 | 119/83/88/88 | 61/21/21/21 | 0 |
| simple | 22/12/13/12 | 21/12/12/4 | 133/83/88/88 | 76/21/21/21 | 0 |
| nbba | 56/24/26/25 | 56/24/26/4 | 181/83/88/88 | 123/21/21/21 | 0 |
| clean-look | 32/21/22/22 | 32/21/22/4 | 141/83/88/88 | 83/21/21/21 | 0 |
| pixel-metadata | 38/13/13/12 | 33/12/12/10 | 207/83/88/88 | 150/21/22/22 | 0 |
| tft | 52/36/38/38 | 49/33/35/35 | 125/83/88/88 | - | 0 |
| cyber | 13/12/12/12 | 14/13/13/8 | 93/83/88/88 | 35/21/21/21 | 0 |
| ComicBook | 29/17/18/17 | 26/16/16/14 | 131/83/88/88 | 74/21/22/21 | 0 |
| art-book | 14/13/13/13 | 15/13/13/12 | 103/83/88/88 | - | 0 |
| retrorama | 22/14/14/13 | 22/14/15/4 | 128/83/88/88 | - | 0 |
| eudora | 24/14/14/14 | 25/14/15/14 | 128/83/88/88 | 71/21/21/21 | 0 |
| switch | 17/16/16/15 | 16/15/15/11 | 93/83/88/88 | - | 0 |
| epicnoir | 24/23/23/23 | 24/23/24/22 | 98/83/88/88 | 40/21/21/21 | 0 |
| carbon-batocera | 35/29/30/28 | 99/51/54/14 | 68/68/68/68 | 142/142/142/142 | 0 |
| ckau-book | 106/87/92/92 | 74/63/67/68 | 73/73/73/73 | 139/139/139/139 | 0 |
| Alekfull-NX | 31/15/15/15 | 31/15/15/15 | 140/66/69/69 | - | 0 |
| Alekfull-ARTFLIX | - | 105/82/87/87 | 196/78/82/82 | - | 8 |
| art-book-next | 17/16/17/17 | 8/7/8/6 | 85/68/72/72 | 42/21/21/21 | 0 |
| Hypermax-Plus-PixN | 147/147/147/147 | 145/84/89/67 | 187/67/70/70 | 145/11/11/4 | 59 |
| minimal | 14/6/6/6 | 16/7/7/7 | 147/68/71/71 | 104/21/21/21 | 0 |
| iconic | 22/15/15/15 | 22/17/18/8 | 129/65/68/68 | - | 60 |
| knulli | 135/28/28/28 | 135/28/28/28 | 330/65/68/68 | 290/21/21/21 | 0 |
| canvas | 18/12/12/12 | 18/13/14/6 | 98/65/68/68 | 57/21/21/21 | 0 |

Animated still views: Alekfull-ARTFLIX 109 ms a frame today and in A,
5 ms from B (its moving background art is page 1, scaled and moved);
Hypermax-Plus-PixN 192 ms today and in A, 82 ms from B to D (below);
iconic 7 ms (a small change).

### Bandwidth

* **A** reads 11,520 B a line (RGB565 page and full UI): fits, as step 0
  measured. **With a video on screen** (the video layer's I420 picture,
  about 2,880 B a line for a game video shown 1440 wide) it reads
  14,400 B, **over the cap**: A cannot keep its page while a theme or
  game video plays (knulli's and ckau-book's system views, every video
  game list).
* **B** puts page 1 alone on the second port (7,680 B). Port 1 carries
  the UI with its occupancy map, page 2 and the video: page 2 leaves
  4,950 B a line to the UI, which a help bar or an info panel across the
  screen exceeds. The census then keeps one page: cyber, tft,
  pixel-metadata, knulli, canvas and minimal use both pages on their
  carousels, the slides back to the system view mostly cannot.
* **C**'s sprites need 7.7 to 23 KB a line on top of the pages
  (carousel: 12.4 KB for carbon's five logos, 17.4 for art-book-next's
  full-height cards, 23 for epicnoir's vertical logos). Even with the
  fetcher reading both ports' spare (about 15.7 KB a line next to one
  page, 8 KB next to two) several carousels are bandwidth-bound: art-book-next, iconic
  and Alekfull-ARTFLIX reach 60 fps only uncapped.

### What misses 30 fps, and why

| Case | Themes | After | Why |
|---|---|---|---|
| Parallax carousel | art-book-next | D: 10 fps | two cameras at a 5:1 ratio: the background on one, the full-height cards on the other, each card with its own opacity; as sprites they need 17 KB a line (60 fps uncapped) |
| Interleaved per-element animation | carbon-batocera (2.35 M pixels transformed a frame), ckau-book (turned storyboards between the extras) | D: 20 and 7.5 fps | transformed and turned elements interleave with static ones in z: no contiguous range for a page, and CPU-drawn commands under them block sprites |
| Text logos | iconic | C: 20 fps | 8.5 M pixels of camera-moved logo text and images; C's sprites need 17.5 KB a line (60 uncapped) |
| Wheel carousel with moving art | Alekfull-ARTFLIX | D: 7.5 fps | a vertical wheel (turned logos) over a background that scales: 62 ms from B to D |
| Wallpaper scaling under everything | Hypermax-Plus-PixN | D: 10 to 12 fps | the bottom image scales forever (page 1 in B), but two static full-screen overlays and the wheel of turned logos lie between it and the turning character: with page 2 on port 1, the UI's help bar exceeds the port; what is left is 1.8 M pixels of images and 0.7 M turned pixels |
| ES's carousel `fade` style | 13 of 23 after C | B: 9 themes at 30, C: 10 | the black rectangle fades between the extras and the logo band; B's page opacity takes it when the extras are a single page, not when the logos (moving and scaling) sit under the help bar's full UI line |
| Slide back to the system view | nbba, cyber, ComicBook, eudora, epicnoir, carbon-batocera, Alekfull-ARTFLIX, Hypermax-Plus-PixN, iconic, knulli | D | the system view fades its info or extras in while the camera moves (an opacity A has not); B's second page plus the UI exceed port 1 |
| Fades in A | 10 themes into a list, 5 out | A: 15 to 20 fps | ES draws the help prompts over its fade rectangle: the UI layer's opacity would fade them too, so A draws a full-screen translucent fill each frame (about 29 ms, 30 fps at best) |
| Main menu, first frame | all | every stage: 65 to 88 ms | ES draws a full-screen overlay image (576x324 scaled) and the menu over the frozen view: 2 M pixels of `GL_LINEAR` once; Batocera's menu zoom and fade that follow are a group sprite from C |
| List steps | tft (36 ms), ckau-book (87), Hypermax-Plus-PixN (147) | C | rows and panels drawn over their own changing backgrounds (tft), storyboards and a bobbing full-screen character redrawn with the list (ckau-book, Hypermax-Plus-PixN) |

### Surprises against the estimates

* **Today is slower than estimated.** The native frames cost 2 to 9
  times the board's half-size work: knulli 145 ms (estimated 12 to 15
  fps, census 6), pixel-metadata 109 ms (estimated 20 fps, census 8.6),
  carbon 57 ms (estimated 18 fps, census 15).
* **A reaches fewer carousels: 16 to 17, not 21.** The losses:
  art-book-next (parallax, estimated 30), carbon-batocera (2.35 M
  pixels transformed a frame, estimated 30), Alekfull-NX held (15 fps)
  and knulli (20 fps in A, 30 from B). Where A works it works better
  than estimated: 60 fps (4 to 10 ms a frame) for 12 themes, 30 for 4
  more.
* **Fades are not free in A**, because of the help prompts over ES's
  fade rectangle; B's page opacity, not the master fade, is what takes
  them (the fade rectangle sits under the help).
* **ES's carousel `fade` style was not in the estimates.** With
  `TransitionStyle` `fade`, ES crossfades the extras through black on
  every carousel move: A gains little (2 themes at 30), B brings 9.
* **The launch zoom and launch fade need B** (none in A, 16 and 19
  from B), as estimated for the zoom; the fade too, for the same reason
  as the view fades.
* **The menu opening does not shrink** (estimated 15 to 30 ms): ES's
  full-screen overlay image under the menu costs about 65 ms by itself
  on the first frame. The menu closing does: 21 ms from A (Batocera
  repaints its whole view when the menu closes: 140 ms at every stage).
* **Bandwidth, not RTL, limits C.** Sprites at XRGB8888 exceed what
  the ports leave on art-book-next, iconic, Alekfull-ARTFLIX and
  Hypermax-Plus-PixN; D gains nothing over C on the sweep (one slide
  back, ckau-book's).
* **List steps are already met on 16 of 23 themes today** at native
  1080p, and A brings 20 (estimated 23 in A): the misses are tft,
  ckau-book and Hypermax-Plus-PixN.

### What this changes for stage A's design

* **Page geometry.** Every A page measured is two screens: 3,840x1080
  for horizontal carousels, 1,920x2,160 for vertical ones and for the
  view slides (ES places the game lists below the system view). In
  RGB565 that is 8.29 MB: the double-wide buffer of section 5 fits it in
  both orientations (as a 1,920-wide, 2,160-row buffer for the vertical
  case).
* **What goes in the page.** The bottom contiguous range moving with
  the camera, within a pixel per element (ES rounds each element's
  translation), including what enters and leaves the screen and what is
  invisible this frame: the page is rendered from the motion's whole
  extent, not from one frame.
* **Static pages count too.** A page that does not move (a list's or a
  menu's frozen view) lets the CPU redraw only what changes over a
  transparent UI: list steps drop by a third to a half (nbba 56 to
  24 ms, knulli 135 to 28).
* **Fades.** A draws ES's fade as one translucent fill a frame (30 fps)
  unless the help prompts may fade with the view, which is a deviation
  for the owner to decide; B's page opacity removes it.
* **Videos.** No page while the video layer shows a picture: the line
  budget is exceeded (14,400 B).
* **Where A is the end of the road at 853 MB/s:** carousels with
  per-element opacity or parallax (art-book-next, carbon-batocera) and
  the stages after A need the bandwidth more than new RTL. B's split
  (page 1 alone on the second port) is right; C should be designed with
  its sprites' bandwidth first (RGB565 or palettized sprites, or the
  SDRAM of stage E).

## Estimates (before the census, kept for comparison)

### Method

* "Today" is the board: the owner's figures of 2026-11-28 for carbon,
  knulli, carbon-batocera and Hypermax-Plus-PixN; the 2026-11-21
  campaign for the others[^campaign]. Today's carousel frames are
  half-size.
* "Native software" is an estimate. The measured native frames (carbon
  51.5 ms, art-book-next 140 ms, 2026-11-20)[^fpga-notes] are scaled by
  each theme's half-size pixel loops; most themes land at two to three
  times today's half-size frame time.
* Stages A to D are estimates from the CPU work left per frame:
  * the per-frame constant, about 3.5 ms (1 M instructions)[^backend-notes];
  * the logos (carbon's 1080p logos: 18 ms of pixel loops over two
    threads)[^study];
  * the band's write-combined copy, 2.5 ms;
  * the paced steps of 16.7 ms.

  "30" means two refreshes, steady; "60" one.
* Themes classes. **S**: static extras, horizontal or vertical
  carousel. **T**: transient activation storyboards (translation,
  scale, opacity). **R**: per-frame rotations (wheel carousels with
  `logoRotation`, turning storyboards). Classes come from the background
  study's survey of the sweep themes and the backend notes' rotation
  counts[^bgl][^backend-notes]. A theme whose `logoRotation` is not a
  wheel is S. Step 0 of the plan replaces these estimates with a census
  per theme and screen.

### Carousel slide, native 1080p (fps)

| Theme | Class | Today (half-size) | Native software | A | B | C | D | What limits the last stage |
|---|---|---|---|---|---|---|---|---|
| carbon | S | 20 to 25 | 18 | 30 | 30 | 60 | 60 | |
| carbon-2021 | S | 20 | 18 | 30 | 30 | 60 | 60 | |
| simple | S | 29 | 15 to 20 | 30 | 30 | 60 | 60 | |
| nbba | S | 30 | 15 to 20 | 30 | 30 | 60 | 60 | |
| clean-look | S | 23 | 12 to 15 | 30 | 30 | 60 | 60 | |
| pixel-metadata | S | 35 | 20 | 30 | 30 | 60 | 60 | |
| tft | S | 15 | 8 to 10 | 30 | 30 | 60 | 60 | |
| cyber | S | not measured | | 30 | 30 | 60 | 60 | |
| ComicBook | S | 15 | 8 to 10 | 30 | 30 | 60 | 60 | |
| art-book | S | 30 | 15 | 30 | 30 | 60 | 60 | |
| retrorama | S | 30 | 15 | 30 | 30 | 60 | 60 | |
| eudora | S | 20 | 10 to 12 | 30 | 30 | 60 | 60 | |
| switch | S | 20 | 10 | 30 | 30 | 60 | 60 | |
| epicnoir | S | not measured | | 30 | 30 | 60 | 60 | |
| Alekfull-NX | S | 10 | 5 | 30 | 30 | 60 | 60 | |
| art-book-next | S | 15 | 6.6 | 30 | 30 | 60 | 60 | a few storyboard rotations: CPU, small |
| minimal | S (R if its `logoRotation` is a wheel) | 19 | 10 to 12 | 30 | 30 | 60 | 60 | |
| iconic | S | 7.3 | 4 to 5 | 20 to 30 | 30 | 60 | 60 | text logos redrawn per frame in A |
| knulli | S | 30 | 12 to 15 | 30 | 30 | 60 | 60 | |
| canvas | S/T | 22 | 10 to 12 | 30 | 30 | 60 | 60 | |
| carbon-batocera (default subsets) | S/T | 9 to 13 | 5 to 7 | 30 | 30 | 60 | 60 | |
| Alekfull-ARTFLIX | T/R | 27 (native: its frames are not half-size) | 27 | 27 to 30 | 30 | 30 to 60 | 60 | wheel logos need D |
| ckau-book | T/R | not measured | | 15 or less | 15 to 20 | 20 to 30 | 30 to 60 | 71 rotation properties: D |
| Hypermax-Plus-PixN | R | 5.5 | 2 to 3 | 3 to 5 | 4 to 6 | 6 to 10 | 30 | the boxer and ten wheel logos turn every frame: D |

### Still views, view transitions, list scroll, native 1080p

| Screen | Today | A | B | C | D |
|---|---|---|---|---|---|
| Still view, static theme | 0 frames, 1 % CPU | same | same | same | same |
| Still view, Hypermax-Plus-PixN (38 forever storyboards) | 8.5 (half-size, prototype P) | 3 to 5 at native | 8 to 10 (wallpaper in the bilinear layer, overlays in a page; about 30 M instructions left) | 10 to 12 (pulses as sprites; the boxer still CPU: about 21 M instructions, 75 ms) | **30** (boxer affine) |
| Still view, Alekfull-ARTFLIX (12 forever, background art moving) | 27 | 27 | 30 (art in the bilinear background) | 30 to 60 | 60 |
| Still view, ckau-book, carbon-batocera subsets, canvas, knulli | 0 UI frames or small pulses; ckau-book's CPU is its videos | same | same | same | same |
| Transition `fade` (RetroPie's default, Hypermax-Plus-PixN's 5 layouts) | 7 to 19 (frames repainted) | **60** (UI opacity; the new view drawn while black) | 60 (master fade) | 60 | 60 |
| Transition `slide` (Batocera's `auto`: carbon-batocera, Alekfull-NX, iconic, art-book-next) | 10 to 40 | 30 to 60 (two pages; the target page rendered at the start: one-time latency of 40 to 150 ms) | 60 | 60 | 60 |
| Launch `slide` (zoom) | repainted | CPU | 60 (bilinear page + fade) | 60 | 60 |
| List step, 20 themes | work 10 to 22 ms: met | 3 to 10 ms (no background under the rows) | same | same | same |
| List step, tft | 60 ms | about 10 | about 10 | | |
| List step, carbon-batocera (grid, `animateColor`) | 28 ms, worst 181 | 10 to 15 | same | same | same |
| List step, Hypermax-Plus-PixN | 197 ms (a full-screen character bobbing, `md_fanart` zooming, a video turned with rounded corners) | over 100 | 60 to 80 | 40 to 60 (the bobbing character a sprite) | still over 33: the turned video (below) |
| Menu opening (first frame) | 56 (carbon) to 412 ms (Hypermax-Plus-PixN) | 15 to 30 ms (the view frozen as a page, the menu box only) | same | same | same |

## What stays impossible at native 1080p

| Case | Themes | Binding constraint | Why | Fallback |
|---|---|---|---|---|
| A full-screen image turning forever | carbon-batocera's optional "carbon controllers" subset (class D of the background study)[^bgl] | CPU and bandwidth | CPU: 2 M pixels at 100 to 160 instructions, about a second a frame. FPGA: at large angles each output line crosses the whole source, so a tile cache would need the whole 8 MB image (M10K holds 0.49 MB); uncached tiles cost 60 to 90 KB a line (budget 12.6 to 25) | none at 30 fps, not even at half size (about 240 ms a frame); the subset off, or quantized pre-rotation (thousands of 8 MB images: no) |
| A turned video preview | Hypermax-Plus-PixN's game lists (`md_video` with `rotation`, `roundCorners`, `saturation`) | CPU | 0.8 M pixels turned per picture, at 30 pictures a second; the video layer does not turn, and D would need each picture converted to RGB tiles first | D plus a YUV-to-tiles converter (more RTL), or the theme without the rotation; at half size about 10 fps |
| Effects reading the composed frame | Batocera `screenshader`, menu blur, `fadeShader` | correctness | they need the whole frame in software | software; half-size while it moves |
| More full-width translucent layers on one line than the budget | e.g. a crossfade of two XRGB pages under a full UI and a video: 26.9 KB a line | bandwidth | over even two ports' 25.3 KB | the UI's occupancy map, or one page RGB565 for the crossfade |
| Video decoding | 1080p H.264 theme videos | CPU (decoder) | the A9 decodes slower than 30 pictures a second; the UI's frame rate is not affected (the video layer shows what is decoded) | downscaled MPEG-2 copies[^study] |

## What upscaling adds (last resort)

* **Whole half-size frames** (today's P1080-6) divide the CPU's pixels by
  four. That brings 30 fps to what is CPU-bound and moderate:
  Hypermax-Plus-PixN's still view before D (about 25 to 35 ms with B and
  C), ckau-book's rotations, slide transitions in A without
  write-combined uploads.
* It does not reach 30 fps for the first two impossible cases above
  (about 4 and 10 fps).
* **Local upscaling** is a smaller deviation than whole half-size frames.
  Only the turning element is drawn at half resolution and the sprite
  layer (C) scales it 2x. Hypermax-Plus-PixN's boxer drops from 21 M to
  5.3 M instructions (about 19 ms), and its still view reaches 30 fps at
  C, without D.
* **A 960x540 UI over layers**, for comparison: every layer costs a
  quarter, so six XRGB layers fit today's port. Stages A and B then give
  60 fps on every S theme and 30 on Hypermax-Plus-PixN with C.

# 8. Relation to the background layer study

* Its prototype P (the moving wallpaper in the video layer) and its
  one-pass alpha, transparent clear, per-frame eligibility and upload
  thread are stage A's building blocks: a page is a generalized bottom
  image[^bgl].
* Its RTL (bilinear background, master fade, ABI 1.3) is part of B.
* Its rule "only while it moves" and the owner's decisions on it carry
  over[^decisions]. Its exclusion of class D (a moving full-screen layer
  not at the bottom) is lifted by C for translations and by D for small
  rotations.
* It assumed half-size UI frames under an XRGB background. At native
  1080p that combination does not fit one port (996 MB/s underruns every
  line)[^bgl], hence B's second port.

# 9. Staged plan (question 7)

| Stage | Work | Measurable gain (native 1080p) | Effort (RTL / Verilator / Quartus / Rust, weeks) | Risks |
|---|---|---|---|---|
| 0 | **Census** on the PC (**done** 2026-11-28, section 7, `tools/layer-census`): the sweep's themes and screens through the display list census; the display list grouped by camera, transform-and-opacity-only, rotation and content changes; the per-line bytes of each stage's layer set and the CPU left. Board: the write-combined mapping's row limit (`MiSTer_fb` mode with 3 and 4 pages, console held), out of scope since uploads start with `/dev/mem` (owner's decision). | section 7's measured counts per theme and screen | 0 / 0 / 0 / 1 | none |
| A | **Camera pages on ABI 1.2**: camera groups in the views; pages rendered in bands on the helper thread; the double-wide RGB565 page buffer in `0x21801000`; the background layer moved by whole pixels; the UI premultiplied over it (prototype P's path); fades by the UI's opacity; the end-of-motion exact frame on the helper thread; uploads through `/dev/mem` or the write-combined rows (decision 4) | carousel slides of 21 themes and slide transitions to 30; fades to 60; list steps 3 to 10 ms; menu opening 15 to 30 ms | 0 / 0 / 0 / 3 to 4 | RGB565 banding while moving; uncached uploads too slow for held keys; one-page cases (official menu, direct video) keep today's path |
| B | **ABI 1.3**: the background layer on `ram2` with ALSA first; regions to `0x3FFFFFFF` and a clear-before-core command; wrap; bilinear background; master fade; UI occupancy map; video rounded corners and saturation; a third nearest plane for crossfades | the same at XRGB8888; crossfades, launch zoom, ARTFLIX's art, knulli's and canvas's previews back on the video layer; Hypermax-Plus-PixN's still view about 10 | 3 to 4 / 2 / 1 / 2 to 3 | ALSA's latency on a shared port (audio test as on 2026-11-15); timing with 235 M10K and 85 DSP; the CPU slowdown at 650 to 1,150 MB/s |
| C | **Sprite layer** (ABI 2.0: a sprite list after the table, up to 64 sprites, 8 spans a line, bilinear scale, opacity, clip); promotion of animated components | carousels at 60; Batocera's activation storyboards, pulses, panel fades; Hypermax-Plus-PixN's lists 40 to 60 ms | 5 to 7 / 3 / 2 / 3 to 4 | DSP at about 90 %; span logic at 148.5 MHz; ordering corner cases |
| D | **Affine sprites** (tiled sources, tile caches, one engine shared by the line); `ascal`'s filters stripped for DSP | Hypermax-Plus-PixN 30 (carousel and still view), wheel carousels, ckau-book's rotations | 8 to 12 / 4 / 3 / 2 | the largest RTL; M10K at 80 %, DSP over budget without `ascal`'s; worth it for a few themes |
| E (optional) | **SDRAM** as a second memory: a burst controller, an upload DMA from DDR, the overlay and logos there when the board has it, cleared before a core | renderer 4 to 9 points less slowed; no fps by itself | 2 to 3 / 1 / 1 / 1 | not every board; the clearing duty |
| fallback | half-size frames (exist), or local half-resolution sprites (C) | the impossible cases of section 7 stay below 30 | | |

Every stage keeps the earlier one's fallbacks. A frame that a stage
cannot compose is drawn as today. A, B and C each have their own board
campaign: the 1080p `frun.sh` run on the sweep home, interleaved with
the previous build; underruns; the audio tone test; `mstctl verify`;
the webcam[^campaign][^design].

## Stage A: status (2026-11-29)

The first delivery, the camera pages (the [backend
notes](../porting/backend-native.md), "Frames over the page of their
camera group", and the [compositor notes](../porting/mister-fpga.md),
"Camera pages in the background layer"):

| Part | State |
|---|---|
| Camera groups in the views | done: the system view's lowest extras while they slide (ES's and Batocera's `slide` style, the two systems the camera moves between: 3840x1080 for horizontal carousels, 1920x2160 for vertical ones); the view controller's `slide` transition (the system view and a game list stacked, two game lists side by side) |
| Pages rendered in bands | done: the group recorded in page space (each element rounded where a still screen rounds it, the commands off the screen kept); its first commands that held for two frames (the census's contiguous bottom range: what changes above them, an image fading in, a scrolling text, is drawn over the page) drawn by the frame's pixel loops, bands and helper thread a chunk of rows at a time, in RGB565 with a 4x4 ordered dither; on the main and helper threads in the frame that makes it (the textures are not shared with other threads: rendering while the main thread goes on would need new `unsafe`) |
| The page buffer and the upload | done: the whole of `BUF0` (`0x21801000`), shared with prototype P's pictures, written through `/dev/mem` by a thread of its own (about 85 ms for 8.3 MB), only once no applied table reads the buffer |
| The background layer moved by whole pixels | done: ABI 1.2's background layer, `RGB565`, the screen's window of the page from `base`, in Main's window as the UI |
| The UI premultiplied over it | done: the prototype's alpha-keeping frames; only what moves over the page is repainted |
| The exact end-of-motion frame | done: the motion's last frame has no group, drawn whole in software (on the main thread with the helper, as the half-size frames' last frame) |
| Fallbacks | done: the official menu core, the Pi and the desktop (no page layer), a video playing or a video key, a screen effect, a menu or the screensaver, a blend reading the destination over the page, content that changes, a page not uploaded yet: today's frames, bit for bit; half-size frames only where no page is shown |
| Fades by the UI's opacity | not done: the frozen view as a static page, ES's fade rectangle and what is over it in the UI (30 fps at best, the owner's decision) |
| The carousel's `fade` style, the launch zoom, menus over a frozen page | not done (the zoom needs B's bilinear page) |
| Held keys | partly: one buffer, so the next pair's page waits until the camera leaves the current one and the layer is off while it uploads; a held carousel is drawn over pages for part of each step (to measure; two buffers need more memory than `BUF0`: B's 448 MB or a write-combined mapping) |
| Pages drawn ahead at rest | done (decision 9, below): four slots in the cores' DDR3 (ABI 1.4), the pages of both moves drawn in the frames that present nothing |

### The census with pages (PC, 2026-11-29)

`layer_census.py run --pages 85` (the 24 themes, both transitions, the
page layer simulated on the PC with uploads of 85 ms, the `/dev/mem`
copy of a 3840x1080 page) and `pages`: per screen, the board
milliseconds of the frames drawn over a page (the census's model of what
the renderer still drew, the switches to the page left out) and the
share of the motion's frames that were (the others: the frames before
the page is made and uploaded, the frames after a held key's camera
left it, drawn as today). `ms (fps)` is the 90th percentile frame; the
PC's frames are slower than the board's half-size ones (Xvfb, three runs
at once), so the share over a page is the PC's, to measure on the board.

| Screen | Over a page at 30 fps or more | Over a page, slower | No page |
|---|---|---|---|
| Carousel, one move | carbon, carbon-2021, simple, nbba, clean-look, pixel-metadata, tft, cyber, ComicBook, art-book, retrorama, eudora, knulli: 7.6 to 16 ms (60); 40 to 75 % of the slide's frames | switch 44 ms (20), epicnoir 68 ms (12, a short page: its vertical carousel's extras change above the background), carbon-batocera 87 ms (10, its transformed elements) | Alekfull-NX, Alekfull-ARTFLIX, art-book-next, Hypermax-Plus-PixN, ckau-book, minimal, iconic, canvas (Batocera themes: a static background, `static` extras, or extras that change; to look at one by one) |
| Carousel, key held | the same 13 and switch (26 ms, 30): 25 to 45 % of the frames (one buffer: each new pair of systems waits for the camera to leave the page shown, then for its upload) | epicnoir, carbon-batocera | the same |
| Slide into a game list | carbon 19.6 ms (30) | the others: 40 to 300 ms, the page holding only the views' first commands (the game's image fading in as it loads, then the list) | carbon-batocera, ckau-book, Alekfull-*, art-book-next, Hypermax-Plus-PixN, canvas |
| Slide back to the system view | simple, clean-look, tft, art-book, eudora, canvas 3.5 to 11 ms (60), cyber 19.6 (30) | carbon-2021 56 ms, pixel-metadata 116, carbon-batocera 44, minimal 35 | carbon, nbba, ComicBook, retrorama, switch, epicnoir and the Batocera themes |
| Fades (the `fade` transition) | none: not done in this delivery | | all |

### The first board campaign (2026-11-29)

`frun.sh` at 1080p, two Sindens, the fast-clear core, 47fdbf18 against
its base 9e0c3822, two interleaved passes: every carousel presented
fewer frames (carbon 15.7 to 13.1 fps, knulli held 30 to 22.9,
carbon-batocera 16.3 to 10.6), carbon-2021's slide into its list gained
(26 to 35 fps). The frame logs show why: each page was drawn and
converted on the main thread in one frame of 450 to 970 ms (carbon,
carbon-2021, knulli), made at the start of the held key and again for
the move after it (once more as the motion ended, never shown); over the
page the frames cost 21 to 44 ms of CPU and were held to three
refreshes by the pacing that the half-size frames before had set; a page
was shown for 3 frames at a time. knulli's slide into its list stopped
after 2.6 s in the first pass (the campaign's idle detector ended the
phase: no video started) but played as the base in the second: not
reproduced. The fix: pages only when they pay (the backend notes, "Only
when it pays"), the conversion in the bands, and the page's activity in
the logs for the next campaign. What stage A needs to gain on the
carousel at native 1080p is a page ready when the move starts: drawn
ahead (decision 9, the neighbours after a move: needs a buffer for each
direction, more than `BUF0`) or much cheaper to draw.

### Pages drawn ahead (decision 9, 2026-11-29)

The owner approved drawing the neighbours' pages ahead while the screen
rests, in the cores' DDR3, and dropped stage E's SDRAM add-on:

* **The menu core, ABI 1.4**: layers may lie in `0x24000000` to
  `0x3FFFFFFF` as well (the region rule's end moved from `0x24000000`;
  the cores' DDR3 is free while the menu core runs, Main maps it for a
  running core only, and the core clears it at its load: status bit
  11). The model's bounds tests and the bench (a background read from
  the region's end) pass; the bitstream is built with Quartus 17.0.2
  Lite (its timing in the menu core's design notes).
* **The slots**: four of 8 MiB at `0x24000000` on a 1.4 core whose clear
  ended; one in `BUF0` on a 1.3 core, or while the clear runs. The
  renderer keeps as many pages as the surface holds, the one used least
  recently going first, and lets go the pages the surface no longer
  holds.
* **Drawing ahead**: at rest, the system view records the group of the
  move to the next system, then of the move to the previous one (two
  slots or more); Batocera's view draws the system the move brings for
  the page only. The renderer draws the page in the frames that present
  nothing, about 4 ms of rows a frame, written to the slot by the main
  thread, and asks for frames until it is whole; nothing in a frame that
  presented something (an animation), nothing more once both pages are
  held, the work dropped as soon as the screen no longer rests, and at
  most four pages before the camera moves again. A move then shows its
  page from its first frame.
* **Its idle cost**, estimated from the first board campaign's
  measurements until the next one: 150 ns a pixel to draw and convert
  carbon's 3840x1080 page in one piece (the conversion now in the bands:
  about 40 ns, the board to confirm) and 20 ns to write it through
  `/dev/mem`: 4 ms a frame is about 50 rows, so a page in about 22 still
  frames (0.37 s at 60 Hz), both moves' pages in about 0.75 s of rest,
  each still frame also recording the view (0.2 to 1.2 ms). The board
  campaign measures it (the logs give each page's frames and idle
  milliseconds).
* **Not done**: the view controller's slides are not drawn ahead (their
  game list is not built before the move); the carousel's `fade` style
  and fades by the UI's opacity as before.

## Stage B, first part: MiSTerStation's side (ABI 1.5, 2026-12-01)

The menu core's ABI 1.5 (its design notes, section 14) reads the
background layer through a second DDR port and samples it bilinearly
(`BILINEAR`). MiSTerStation uses it for the camera pages ([compositor
notes](../porting/mister-fpga.md), "Bilinear camera pages"; [backend
notes](../porting/backend-native.md), "XRGB8888 pages at fractions of a
pixel"), not tested on the board yet:

* from `0x00010005`, the pages in the cores' DDR3 are XRGB8888 (no
  dither) and move by fractions of a pixel: the base by the camera's
  whole pixels, the fraction in the layer's offsets, a window one pixel
  wider or taller than the screen for the right or bottom neighbour; a
  frame over the page is, pixel for pixel, the core's interpolation of
  the frames drawn whole at the two whole positions around the camera;
  only at 1:1 (a scaled window stays nearest);
* the slots grow to 16 MiB, four of them (64 MiB of the cores' 448), the
  count kept; a page made during a motion takes 16.6 MB of RAM until its
  upload (about 170 ms through `/dev/mem`);
* before 1.5, and on a 1.5 core still clearing its DDR3 (one slot in
  `BUF0`), stage A's RGB565 page as before;
* the PC's census runs the same with `--page-abi 5`; the model's
  bilinear background layer is ported and checked against the C model's
  frames.

Not done: a page under a playing video (now within the two ports'
bandwidth), the launch zoom, and ABI 1.6's sprite layer (stage C, what
it needs is listed in the compositor notes, "Gaps and follow-ups").

## What the owner must decide

1. **The model**: views composed as pages, sprites and affine sprites by
   the FPGA while they move. Still frames stay exact software frames.
   This extends the decision of 2026-11-27 (FPGA differences allowed)
   from the background to whole views.
2. **Stage A's page format**: RGB565 dithered (no RTL, banding while
   moving) or waiting for B's XRGB8888.
3. **Camera moves by whole pixels** with nearest sampling in A (at most
   half a pixel off, sharper than ES's sub-pixel blend) until B's
   bilinear.
4. **The upload path**:
   * `MiSTer_fb`'s mode with more rows (no kernel change, Main's buffer
     rules, the console rules of the two pages);
   * a small kernel module mapping a region write-combined;
   * or `/dev/mem` (42 to 85 ms a page).

   The earlier "no third page" decision is reopened.
5. **The 448 MB above `0x24000000`** for pages. The core then clears
   what was used before a core starts. The finding of section 5 (no
   clearing under MiSTerStation today) needs a decision of its own.
6. **The second port**: `ram2` shared with ALSA (recommended) or port 0
   shared with `ascal`.
7. **The CPU's price**: FPGA reads up to about 1.15 GB/s while the
   screen moves, renderer about 40 % slower then (extrapolated, to
   measure in B).
8. **Go or no-go per stage**: C (sprites), D (affine: a few themes,
   largest effort, `ascal`'s filters stripped), E (SDRAM).
9. **Page prefetch**: the two neighbours rendered after each move (two
   page renders per selection change, not at idle), or only at the
   start of a slide (a 40 to 150 ms first frame).
10. **The last resort for what stays CPU-bound**: local half-resolution
    sprites, or whole half-size frames as today.
11. **The impossible cases** of section 7: accepted as they are
    (software, slower), or theme-side changes suggested to users (the
    rotating subset off, previews without rotation).

[^study]: FPGA acceleration on the DE10-Nano
[^bgl]: A background layer composed by the MiSTer's FPGA
[^fpga-notes]: MiSTer FPGA compositor porting notes
[^backend-notes]: Native platform backend notes
[^decisions]: Owner's decisions
[^campaign]: Board campaign of 2026-11-21 and its follow-ups
[^abi]: MiSTerStation menu core: compositor descriptor ABI
[^design]: MiSTerStation menu core: design
[^fit]: MiSTerStation menu core: fitter report of the 2026-11-14 build
[^sysmem]: MiSTerStation menu core: sys/sysmem.sv
[^menu-sv]: MiSTerStation menu core: menu.sv
[^main-fpga]: Main_MiSTer fpga_io.cpp
[^es-system]: EmulationStation SystemView.cpp
[^es-vc]: EmulationStation ViewController.cpp
[^es-camera]: EmulationStation MoveCameraAnimation.h
[^es-detailed]: EmulationStation DetailedGameListView.cpp
[^es-ilist]: EmulationStation IList.h
[^es-renderer]: EmulationStation Renderer.cpp
[^hps-trm]: Intel Cyclone V HPS Technical Reference Manual
[^hw]: MiSTer add-on hardware
[^census]: The layer census (stage 0)
[^perf-stats]: perf-stats harness
[^voodoo]: Voodoo FPGA: a 3dfx Voodoo 1 in SystemVerilog
