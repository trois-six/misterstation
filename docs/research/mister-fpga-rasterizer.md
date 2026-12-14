---
type: Research Report
title: "A textured-quad rasterizer in the MiSTer's FPGA"
description: "Feasibility study of a rasterizer in the menu core drawing what the software renderer draws on the DE10-Nano's Cortex-A9 (filtered, blended, scaled images, solids, gradients, glyphs, turned quads) into the UI page: the workload per theme at 960x540 and 1920x1080, the DDR bandwidth with an on-chip band buffer and a texture row cache, the FPGA resources and timing left by ABI 1.6, a command-list interface for an ABI after 1.7, which drawing paths can be bit-exact, the effort, the risks and a phased plan starting with a measured prototype, and the phases built since (P0 to P5: the prototype, the motion frames, the rate cap, the 2.0 core without the sprite layer, turned triangles, the core's frames overlapped with the next one's, the 2.2 core's underrun events and its hold of the rasterizer while the scanout is short of lines, NeoGeo's bimodal runs: the rasterizer hung by two band ends in a row, the core's fix and MiSTerStation's recovery) with their board measurements."
tags: [research, mister, fpga, rasterizer, gpu, renderer, bandwidth, de10-nano, compositor, abi, exactness]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-14T18:00:00Z }
sources:
  - { id: m4k, resource: "https://github.com/the-parts-bin/m4k-system/tree/670ce957efb521dcc629829756a063d25cea0bad", title: "m4k-system (Apache-2.0): README and rtl/raster.v, a Tang Nano 4K rasterizer (edge and span steppers, bilinear, blending, double line buffers)" }
  - { id: layers, resource: mister-fpga-layered-composition.md, title: "A layered composition in the MiSTer's FPGA (the census of 24 themes, per-scanline budgets, the CPU's price of FPGA reads, the Voodoo FPGA and blitter arguments)" }
  - { id: bgl, resource: mister-fpga-background-layer.md, title: "A background layer composed by the MiSTer's FPGA (step 0: the renderer slowed by 3.7 % per 100 MB/s of FPGA reads; steps 1b to 1i)" }
  - { id: study, resource: mister-fpga-acceleration.md, title: "FPGA acceleration on the DE10-Nano (the CPU's fill and read rates, the blitter not planned)" }
  - { id: decisions, resource: decisions.md, title: "Owner's decisions (FPGA composition may differ by its filtering and rounding, 2026-11-27; quality while the screen moves, 2026-11-29 and 2026-12-05)" }
  - { id: fpga-notes, resource: ../porting/mister-fpga.md, title: "MiSTer FPGA compositor porting notes (two UI pages, uploads through /dev/mem at 98 MB/s, half-size motion frames, costs)" }
  - { id: backend-notes, resource: ../porting/backend-native.md, title: "Native platform backend notes (the quality ladder, GL_LINEAR with NEON, bands, layer cache)" }
  - { id: sw, resource: ../../src/core/renderer/software.rs, title: "The software renderer (mul255, lerp_texel, bilinear, blend_k, Quad::u_linear and v_linear, lerp_col, the band repaint)" }
  - { id: affine, resource: ../../src/core/renderer/software/triangle/affine.rs, title: "The software renderer's affine stepping of turned textured quads (32.32 fixed point from an f64 row start)" }
  - { id: census, resource: ../../tools/layer-census/layer_census.py, title: "The layer census (display lists of every presented frame, PC, 1920x1080)" }
  - { id: board, resource: "board campaign notes of 2026-12-04 and 2026-12-05 (not published: runs m35, m37, abn-abn1f, cb-main6c and the dumps cb-dump-1, abn-dump-klist, m33-knulli-dump)", title: "Board frame logs and per-command dumps of the half-size motion frames (DE10-Nano, 1.6 core)" }
  - { id: design, resource: "https://github.com/trois-six/misterstation-menu/blob/fdfaa4f/docs/design.md", title: "MiSTerStation menu core: design (clocks, ports, the 853 MB/s cap, ABI 1.6 build: resources and timing; private repository)" }
  - { id: abi, resource: "https://github.com/trois-six/misterstation-menu/blob/fdfaa4f/docs/compositor-abi.md", title: "MiSTerStation menu core: compositor descriptor ABI 1.6 (private repository)" }
  - { id: layer2, resource: "https://github.com/trois-six/misterstation-menu/tree/7c3c697", title: "MiSTerStation menu core, branch layer2: a second picture layer (ABI 1.7, in progress; private repository)" }
  - { id: sysmem, resource: "https://github.com/trois-six/misterstation-menu/blob/fdfaa4f/sys/sysmem.sv", title: "MiSTerStation menu core: sys/sysmem.sv (the f2sdram ports; ram2 has write signals the core does not use)" }
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/7912f7693a2328ef5b53ac83be74d5c99b932a47/shmem.cpp", title: "Main_MiSTer shmem.cpp and video.cpp (/dev/mem mappings of 0x20000000 - 0x3FFFFFFF, FB_ADDR)" }
  - { id: cv, resource: "https://www.intel.com/content/www/us/en/docs/programmable/683375/", title: "Intel Cyclone V device handbook (M10K blocks, variable-precision DSP blocks: three 9x9 multipliers per block)" }
  - { id: p0, resource: "https://github.com/trois-six/misterstation-menu/blob/raster-p0/docs/rasterizer.md", title: "MiSTerStation menu core, branch raster-p0: the rasterizer prototype (ABI 1.8-draft, the build, its seeds' timing, the board's measurements; private repository)" }
  - { id: p1, resource: "board campaign notes of 2026-12-07 (not published: runs p1-off, p1-rast, p1-dbg, p1-probe on the DE10-Nano)", title: "Board frame logs of MiSTerStation's motion frames with and without the rasterizer (8 themes, one binary, MISTERSTATION_PERF_RASTER=off)" }
  - { id: fpga-notes-p1, resource: ../porting/mister-fpga.md, title: "MiSTer FPGA compositor porting notes: the rasterizer's motion frames (P1)" }
  - { id: p4, resource: "board campaign notes of 2026-12-07 and 08 (not published: runs p4-spr18, p4-dbg, p2ctl-1 to 3, p3pre, p3dump, p3-1, p3-2, p3dbg2 on the DE10-Nano; the menu core's branches raster-p4 and raster-p3, docs/rasterizer.md)", title: "The 2.0 core without the sprite layer, and the rasterizer's turned triangles" }
  - { id: p5, resource: "board campaign notes of 2026-12-08 (not published: runs p5, p5b, p5c, p5d, p5e on the DE10-Nano; MiSTerStation's branch raster-p5)", title: "The core's frames overlapped with the next one's translation: board runs and sessions" }
  - { id: bimodal, resource: "board campaign notes of 2026-12-10 (not published: runs cam-360 and cam-bf 1 to 4, ng-bfprobe, ng-diag1 to ng-diag3, ng-guard, ng-fix, ng-cdbg, ng-core on the DE10-Nano; MiSTerStation's branch neogeo-bimodal, the menu core's branches raster-hang and raster-hang-dbg)", title: "NeoGeo's bimodal runs: the rasterizer hung by two band ends in a row" }
  - { id: p2, resource: "board campaign notes of 2026-12-07 (not published: the rate cap's sweep pace-s3, runs p2 on the DE10-Nano; the menu core's branch raster-p2, docs/rasterizer.md)", title: "The rasterizer's rate cap on the board and the menu core's P2 build" }
---

# A textured-quad rasterizer in the MiSTer's FPGA

> Part of the [research notes](index.md). Status: feasibility study
> (owner's request of 2026-12-05), then the prototype P0 built and
> measured (section 8), MiSTerStation's motion frames drawn by it, P1
> (section 9), and P2's rate cap and turned-quad budget (section 10). It
> follows the
> [layered composition study](mister-fpga-layered-composition.md)[^layers],
> which composes views at scanout and set a rendering GPU aside, and the
> [background layer study](mister-fpga-background-layer.md)[^bgl], whose
> steps 1b to 1i moved theme-specific element classes into FPGA layers.
> The question here is the generic one: can the menu core **draw** what
> the software renderer draws, quad by quad, into the UI page, so that the
> CPU only builds the list?

## Recommendation, in short

* **Go for a prototype (P0), with conditions to go further.** The
  layered study set a GPU aside because a GPU blends in DDR; a
  rasterizer that blends on chip does not, and its numbers are good:
  * **Workload** (section 1): a half-size motion frame is 20 to 40 quads
    and 1 to 2 M layer-pixels; the CPU spends 23 to 106 ms of work on it
    today (pixel loops of 37 to 177 ms over two threads), a rasterizer
    at one pixel a clock and 133 MHz 8 to 18 ms. It would take **90 to
    98 % of a motion frame's CPU time**; layout, text shaping, the list
    and its translation, decode and uploads stay on the CPU.
  * **Bandwidth** (section 2): drawn into a **band buffer on chip**
    (two copies of 960x16 pixels, 120 M10K) and written once, a frame
    costs its texels plus one write: 3 to 22 MB at 960x540 (90 to
    650 MB/s at 30 fps, half that with the 2x2 levels of minified
    images already approved for motion), 10 to 38 MB at 1920x1080.
    Blending in DDR would cost 0.8 to 1.7 GB/s more at 1080p: that is
    the Voodoo objection, and the band removes it.
  * **Resources** (section 3): about 3,700 ALMs, 160 to 180 M10K and
    8 to 9 DSP blocks at one pixel a clock: it fits 1.6 (19 DSP, 276 M10K
    free) but **not the DSP budget after layer 2** (about 3 free): its
    multipliers then go to ALMs (about 1,300 more) or to `ascal`'s unused
    filters. `clk_mem` (133.33 MHz) is the clock; placement at high M10K
    and DSP use is the timing risk.
  * **Exactness** (section 5): every float in the software renderer is
    per row or per column of a quad; with the CPU sending those values
    as tables, **every axis-aligned path (solids, nearest, `GL_LINEAR`,
    glyphs, gradients, all blend factors) is bit-exact**, and the affine
    turned quads too with a tile cache. Still frames can follow motion
    frames, once a CRC comparison proves it on the sweep.
* **What it would change**: at 960x540 every theme measured reaches
  30 fps on its carousel with the CPU nearly idle (carbon-batocera from
  about 10 today, art-book-next from about 17, Hypermax-Plus-PixN from
  9 to 12; its turned quads from P3 on); at native
  1920x1080 with two pixels a clock, five of the seven reach 30 fps
  (Hypermax-Plus-PixN and Alekfull-ARTFLIX stay bandwidth-bound at 20 to
  23 fps). The half-size and nearest rungs of the quality ladder[^backend-notes] become
  fallbacks, not the rule.
* **It supersedes element-class layers** (section 6): the sprite layer,
  layer 2's cross-fade, the background promotions and the planned affine
  sprites (stage D) each solve one class of element; the rasterizer
  draws the frame. The video layer stays.
* **Conditions after P0**: at least 100 M pixels a second measured on
  blended bilinear quads, a carbon-batocera-like synthetic frame in under
  20 ms, no scanout underrun, the renderer's slowdown while drawing
  measured; the owner's choice on layer 2 and the DSP blocks; the upload
  path (98 MB/s through `/dev/mem` is enough to start).

# 1. Workload (question 1)

## Method

* **Board, half-size motion frames** (960x540 drawn, shown 2x, the
  Sinden border shown): the frame logs of the held system carousel on the
  1.6 core, main of 2026-12-05 (runs `abn-abn1f` and `cb-main6c`, two
  passes; Hypermax-Plus-PixN and Alekfull-ARTFLIX from `m37`), medians
  over the half-size frames of the motion: commands, layer-pixels drawn
  and cleared, the pixel loops' time summed over the two drawing threads,
  the frame's work; and the per-command dumps (`MISTERSTATION_PERF_DUMP`)
  of carbon-batocera, art-book-next and knulli for texture sizes and
  scales[^board].
* **PC, every frame's display list** (the layer census's runs at
  1920x1080, software renderer, the sweep's home without videos, the
  slide transitions)[^census], modelled at 1920x1080 and at 960x540 (every
  coordinate halved) by a band rasterizer: the quads drawn, their
  layer-pixels by path, those whose blend reads the destination, the
  texel bytes read from DDR (section 2's row cache), the frame's write,
  and the clocks at one pixel a clock plus 24 clocks per quad and band.
  These are **whole frames**: the median of the heavier half of the
  phase's frames, with no dirty rectangles; the board's repaints of a
  list step are smaller.
* NeoGeo (the owner's cabinet theme, Ruckage's "Neo-Geo X build") is not
  measured: it has no local copy and is not in the sweep; the queued
  cross-theme sweep includes it.

## What the CPU spends on a motion frame today (board, 960x540)

| Theme | Commands | Layer-pixels drawn + cleared (M) | Pixel loops, both threads (ms) | Of which | Frame's work (ms) |
|---|---|---|---|---|---|
| carbon | 31 | 0.55 + 0.40 | 37 to 55 | solid 8 to 11, nearest 13 to 19, linear 8 to 9, clear 3 to 5 | 23 to 38 |
| carbon-2021 | 31 | 0.56 + 0.42 | 37 to 41 | solid 8 to 10, nearest 9 to 13, linear 9 to 10, clear 3 | 25 to 35 |
| knulli | 27 | 1.2 to 2.4 + 0.3 | 46 to 94 | nearest 10 to 50, linear 37 to 42 (before its colour stack moved to the FPGA's layer: 20 ms of work since) | 30 to 54 |
| art-book-next | 29 | 1.75 + 0 | 65 to 78 | solid 52 to 66 (its one-colour tiled background), linear 12 | 47 to 53 |
| carbon-batocera | 42 | 2.06 + 0.52 | 125 to 177 | linear 115 to 143, glyphs 5 to 18, solid 6 to 9 | 74 to 106 |
| Hypermax-Plus-PixN | 41 | 1.48 + 0.38 | 123 | turned 63 to 76, linear 49 to 53 | 73 to 80 |
| Alekfull-ARTFLIX | 50 | 0.14 (full-size partial repaints, no half-size frame) | 15 | linear 12, turned 2.5 | 17 to 20 |

Besides the loops, a frame costs the CPU about 3.5 ms (the census's
per-frame constant: the views' update and render, the list) and the
copy of the frame into the write-combined page (about 5.5 ms at
960x540, 13 ms at 1920x1080)[^layers][^board]. The rasterizer takes the
loops, the clears and the copy: **90 to 98 % of a motion frame's CPU
time** (carbon about 92 %, carbon-batocera about 98 %). The CPU keeps the
3.5 ms, plus the list's translation (section 4: about 0.5 to 1 ms for
30 to 80 quads, with their tables), plus the texture uploads.

## What the rasterizer would draw (PC display lists, whole frames)

Held carousel, the median of its moving frames (median quads, M
layer-pixels with solid / nearest / linear / glyph / turned, M pixels
whose blend reads the destination, MB of texels read without and with a
2x2-averaged level for images read at 1.8 texels a pixel or more, the
rasterizer's milliseconds at one pixel a clock and 133 MHz):

| Theme | Size | Quads | Layer-pixels (s / n / l / g / t) | Blended | Texels MB (with 2x2 levels) | ms at 1 px/clock |
|---|---|---|---|---|---|---|
| carbon | 960x540 | 22 | 1.04 (0.12 / 0.57 / 0.34 / 0 / 0) | 0.52 | 1.6 (0.6) | 7.8 |
| | 1920x1080 | 22 | 4.14 | 2.07 | 2.4 | 31.2 |
| carbon-2021 | 960x540 | 22 | 1.05 (0.12 / 0.58 / 0.34 / 0 / 0) | 0.53 | 1.7 (0.6) | 7.9 |
| | 1920x1080 | 22 | 4.19 | 2.11 | 2.6 | 31.5 |
| knulli | 960x540 | 22 | 1.72 (0 / 0 / 1.65 / 0 / 0) | 1.20 | 0.9 (0.7) | 13.0 |
| | 1920x1080 | 22 | 6.90 | 4.83 | 1.2 | 52.0 |
| art-book-next | 960x540 | 22 | 1.32 (0 / 0.64 / 0.68 / 0 / 0) | 0.74 | 9.9 (2.7) | 10.0 |
| | 1920x1080 | 22 | 5.28 | 2.97 | 10.7 | 39.8 |
| carbon-batocera | 960x540 | 33 | 1.27 (0.12 / 0.52 / 0.60 / 0.03 / 0) | 0.74 | 8.9 (6.4) | 9.6 |
| | 1920x1080 | 33 | 5.09 | 2.98 | 13.6 | 38.3 |
| Hypermax-Plus-PixN | 960x540 | 31 | 2.02 (0 / 1.09 / 0.53 / 0 / 0.41) | 1.50 | 19.4 (8.7) | 15.3 |
| | 1920x1080 | 31 | 8.09 | 6.02 | 29.2 | 60.9 |
| Alekfull-ARTFLIX | 960x540 | 37 | 1.79 (0 / 1.04 / 0.62 / 0.05 / 0.08) | 1.17 | 17.9 (12.2) | 13.5 |
| | 1920x1080 | 37 | 7.16 | 4.69 | 26.7 | 53.9 |

The other motions are of the same order: the slide into a game list
6 to 20 ms at 960x540 (knulli 26, its translucent full-screen layers),
25 to 105 ms at 1920x1080; a held list, whole frames, 7 to 26 ms at
960x540. Texels are what a band rasterizer **fetches**; it **samples**
four a pixel for `GL_LINEAR` (5 to 8 M texels a half-size frame), all
from the row cache.

Against the board's dumps of the same carousels at 960x540 (with the
dirty rectangles and the camera's exact frames): carbon-batocera 38 to
40 quads, 1.6 to 1.9 M layer-pixels, 13 to 15 MB of texels (its 1920x1080
`backfade.png` alone 8.3 MB, the two cross-fading 1280x720 pictures 3.9
MB each); art-book-next 26 quads, 1.74 M layer-pixels, 12 to 14 MB
(arts read at about 2 texels a pixel); knulli 27 to 30 quads, 1.7 M,
3 MB[^board]. The model and the board agree within about 30 %.

**In short**: a half-size motion frame is **20 to 40 quads and 1 to
2 M layer-pixels** (8 to 15 ms of a one-pixel-a-clock rasterizer, against
23 to 106 ms of CPU work today), and **2 to 20 MB of texels**, the
minified images (pictures, arts, wallpapers) being most of it. Native
1080p is four times the pixels but about the same texel bytes for the
minified images.

# 2. Memory bandwidth (question 2)

## The paths the core has

| Path | Width, clock | Peak | Used today by | Left for a rasterizer |
|---|---|---|---|---|
| f2sdram port 1 (`ram1`) | 64 bits, `clk_mem` 133.33 MHz | 1,067 MB/s, the core caps itself at 853 | the table, the status, the UI page, the video, the DDR3 clear (writes), half of the sprites | while the screen moves: the half-size UI page shown 2x reads 124 MB/s, a 1080p one 498, a full-screen 720p video 83 more[^design] |
| f2sdram port 2 (`ram2`) | 64 bits, 133.33 MHz | the same, capped at 853 | ALSA's ring (0.2 MB/s), the background layer, layer 2 (1.7), the other half of the sprites | the whole port when the rasterizer draws the frame (no background layer needed under it); **reads only** at the core's ports today, though `sysmem.sv` has the write signals[^sysmem] |
| f2sdram port 0 (`vbuf`) | 128 bits, 100 MHz | 1.6 GB/s | `ascal`, which under the compositor only scales the menu's noise (about 30 MB/s) | possible, but `ascal`'s input buffer is what failed in the first design[^design]: not recommended |
| HPS DDR3 | 32 bits, 400 MHz | 3.2 GB/s | the CPU (723 MB/s of NEON reads, 408 of copies)[^study], all the ports | about **1.3 GB/s for the FPGA** with the CPU running (estimate of the layered study); every 100 MB/s the FPGA moves slows the renderer by about 3.7 %[^layers][^bgl] |
| M10K | on chip | any pattern, one read and one write a block a clock | 277 of 553 blocks in 1.6[^design] | the band buffer and the texture row cache below |

Main_MiSTer maps the same `0x20000000` - `0x3FFFFFFF` window through
`/dev/mem` for the cores' ROMs and its framebuffers[^main]; while the menu
core runs, the cores' 448 MB above `0x24000000` are free once the core's
clear is done (state bit 11)[^abi].

## The render target: a band on chip, not the page in DDR

The Voodoo FPGA and blitter arguments of the layered study (a GPU reads
and writes its framebuffer for every layer, 1.4 GB/s at native 1080p)
hold for a rasterizer that blends in DDR[^layers]. They do not hold for
one that blends **on chip**: the software renderer already draws in
bands that stay in the L2 cache (192 KB, replaying the list per band)[^sw],
and m4k-system's rasterizer shades a line into a line buffer that a second
copy writes out while the next line is shaded[^m4k]. The menu core can do
both at once:

* the frame is cut into **bands** of 960x16 or 1920x8 pixels (61 KB,
  60 M10K blocks; two copies, 120 blocks, so that one band is written out
  while the next is drawn);
* for each band the rasterizer walks the frame's command list, skips the
  quads that miss the band (one comparison of their row range), and
  blends the others' rows into the band in list order;
* the band is written to the page **once**: 4 bytes a pixel of the
  repainted area, whatever the overdraw; destination reads, blends and
  ES's destination-colour blends (the selector bar's
  `ONE_MINUS_DST_COLOR`) cost no DDR at all;
* a repaint of dirty rectangles (the renderer's list step, a video box)
  bands only the rectangle and writes only it.

Against blending in DDR, per half-size motion frame (section 1's board
dumps): carbon-batocera's 1.6 to 1.9 M layer-pixels, 1.0 to 1.8 M of them
blended, would read 4 to 7 MB and write 6.4 to 7.6 MB; the band writes
2.07 MB. At native 1080p the ratio is the same, four times larger.

## Texture fetch: a row cache per band

A quad of the list is drawn into a band row by row; its source rows come
from DDR in bursts into a **ring of four row slots** (2,048 texels each,
even and odd columns in separate M10K banks, each slot its own blocks:
the top and bottom rows of a bilinear pixel are always two slots, so four
texels are read a clock without a second copy; 32 blocks). This is the
compositor's line-slot scheme (`mst_bg_layer`) and the sprite layer's row
cache, with the band as the "display"[^design].

* **Hit rate.** Each source row a band needs is fetched once per band:
  a magnified image (fewer than one texel a pixel) reads each row once,
  plus one row per band again (the bilinear bottom row shared with the
  next band); at 16-row bands and a 2x magnification that is 1 row in
  9, 11 % more than the image's footprint. A 1:1 image reads 1 row in 16
  again (6 %). A minified one reads every source row of its footprint
  (two a pixel row at 2:1): no reuse is possible, the bytes are the
  footprint's.
* **Tiled textures** (carbon's fiber, art-book-next's tiles) of up to
  16 KB are read whole once per band (a 32x32 tile: 4 KB per band, 140 KB
  a half-size frame).
* **Glyph atlases** are 8-bit alpha textures: a quarter of the bytes.
* **Minified images dominate the bytes**: carbon-batocera's 1920x1080
  `backfade.png` drawn at 960x540 reads 8.3 MB a frame, its two
  cross-fading 1280x720 pictures 3.9 MB each (board dump). A half-size
  level of such images (the 2x2-averaged copy the owner approved for
  motion frames, 2026-12-05, for images read at 1.8 texels a pixel or
  more) divides those bytes by four; section 1's table gives both.
* Rows wider than 2,048 texels (a 3,840-wide page drawn as one quad) are
  split by the CPU into quads of at most 2,048 source columns.

## Budgets at 960x540 and 1920x1080, 30 frames a second

Per held-carousel frame (section 1's model): the texels plus the
band's write (2.07 MB at 960x540, 8.29 MB at 1920x1080), then at 30
frames a second; the drawing time is the larger of the pixel clocks and
the bytes over what the DDR3 leaves the rasterizer (about 1.3 GB/s for
the FPGA with the CPU running, minus the scanout: 124 MB/s for a
half-size UI page, 498 MB/s at 1080p, so about 1.18 and 0.8 GB/s):

| Theme | 960x540: MB a frame (2x2 levels) | MB/s at 30 fps | Drawing, ms | 1920x1080: MB a frame | MB/s at 30 fps | Drawing at 2 px/clock, ms |
|---|---|---|---|---|---|---|
| carbon | 3.7 (2.7) | 110 (80) | 7.8 | 10.7 | 320 | 15.6 |
| carbon-2021 | 3.7 (2.7) | 112 (81) | 7.9 | 10.9 | 327 | 15.8 |
| knulli | 3.0 (2.8) | 90 (83) | 13.0 | 9.5 | 285 | 26.0 |
| art-book-next | 11.9 (4.8) | 358 (143) | 10.1 (10.0) | 19.0 | 570 | 23.8 (bytes) |
| carbon-batocera | 11.0 (8.5) | 329 (254) | 9.6 | 21.9 | 656 | 27.4 (bytes) |
| Hypermax-Plus-PixN | 21.5 (10.8) | 644 (324) | 18.2 (15.3) | 37.5 | 1,125 | 46.9 (bytes) |
| Alekfull-ARTFLIX | 20.0 (14.3) | 600 (428) | 17.0 (13.5) | 34.9 | 1,048 | 43.6 (bytes) |

* **960x540 fits everywhere**: 8 to 18 ms of drawing a frame, under
  650 MB/s at 30 fps (330 with the 2x2 levels), one or both ports. The
  renderer would be slowed by up to 24 % while the core draws (step 0's
  3.7 % per 100 MB/s), on work that is now a few milliseconds.
* **1920x1080 at 30 fps fits five of the seven** at two pixels a clock
  (16 to 27 ms); Hypermax-Plus-PixN and Alekfull-ARTFLIX are bound by
  the bytes (about 1.1 GB/s plus the scanout: over the DDR3's share,
  20 to 23 fps), their 1:1 images having no smaller level to read.
* Blending in DDR instead of the band would add the blended pixels'
  reads and every layer-pixel's write: at 1920x1080, 2 to 6 M blended
  pixels and 4 to 8 M written, 25 to 55 MB a frame more, 0.8 to 1.7 GB/s
  at 30 fps: the band buffer is what makes the rasterizer possible.

## Uploads

Textures must lie in the FPGA's DDR window. MiSTerStation writes there
through the uncached `/dev/mem` mapping at about 98 MB/s (the board's
picture uploads took 94 to 197 ms for a 1280x720 picture with their
conversions)[^fpga-notes][^bgl]:

* a 1920x1080 ARGB texture is 8.3 MB, 85 ms; a 576x337 logo 0.8 MB,
  8 ms; a 2048x256 glyph atlas 0.5 MB, 5 ms;
* uploaded by the texture loader's thread right after the decode (ES
  loads textures asynchronously already), so a texture is resident before
  most motions need it; until it is, the frame falls back to the CPU
  (section 4);
* a write-combined mapping (a small kernel module, or `MiSTer_fb`'s
  mapping extended past the framebuffers) would write at 760 MB/s: the
  same open question the background layer and the pages raised[^layers];
  the rasterizer makes it more pressing, not mandatory;
* the store follows `MaxVRAM` (100 MB, Batocera's 128 to 216): it fits
  the cores' 448 MB; it costs no Linux RAM (the window is outside Linux's
  512 MB), and once still frames are drawn by the FPGA too (section 5),
  the CPU's own copy of a resident texture could be dropped: `MaxVRAM`
  would leave the shared RAM;
* the cores' window is cleared when the core is loaded again (after a
  game): the store is uploaded again then, in the background.

# 3. FPGA resources and timing (question 3)

## What is left

| Resource | 1.6 build (`43b421d`, 2026-12-01) | Free | With layer 2 (1.7, estimate: a second background fetcher and sampler, one more blend) |
|---|---|---|---|
| ALMs | 15,674 of 41,910 (37 %) | 26,236 | about 25,000 free |
| M10K blocks | 277 of 553 (50 %) | 276 | about 215 free |
| DSP blocks | 93 of 112 (83 %) | 19 | about 3 free |
| Registers | 28,295 | | |
| `clk_mem` (133.33 MHz) setup slack | +0.435 ns | | |
| HDMI 148.5 MHz setup slack | +0.225 ns (the compositor's paths +0.227) | | |

From the design's build table[^design] and layer 2's change list (a
second `mst_bg_fetch`, `mst_bg_layer` and blend: about 600 + 590 ALMs,
56 M10K, 13 to 16 DSP blocks, figures of 1.5's background layer)[^layer2].
**DSP blocks are gone after layer 2**, M10K are the next constraint,
ALMs are plentiful.

## The rasterizer's blocks

| Block | Role | ALMs | M10K | DSP (9x9 mode) |
|---|---|---|---|---|
| list fetcher | reads the command list (64-byte descriptors, 8-beat bursts), a 2-band look-ahead of the quads touching the next band | 500 | 2 | 0 |
| band sequencer, row stepper | per band and quad: the row range, the source row of each pixel row (a 16.16 DDA, or the CPU's row table in exact mode) | 400 | 0 to 4 | 0 |
| row-cache fetcher | the ring of four source rows (tags, look-ahead, 64-beat bursts, merged as the sprite fetcher merges them), on both ports behind `mst_spr_arb`-style arbiters | 700 | 2 (FIFOs) | 0 |
| row cache | 4 slots x 2,048 texels, even and odd banks | 50 | 32 | 0 |
| span stepper | per pixel the column taps and weight (a DDA, or the CPU's column table in exact mode) | 300 | 0 to 16 | 0 |
| sampler | decode (ARGB8888, XRGB8888, A8, premultiplied), the two-step bilinear of the software (12 lerps of 8x9 bits) | 500 | 0 | 4 |
| tint and gradient | `mul255` by the quad's colour, or a per-row / per-column colour lerp | 200 | 0 | 2 |
| blend | source-over `mul255(s, a) + mul255(d, 255 - a)`, the other ES factors, the kept alpha | 300 | 0 | 2 to 3 |
| band buffer | two copies of 960x16 (or 1920x8) pixels, read-modify-write a pixel a clock | 150 | 120 | 0 |
| write-out | bursts of the band's rows (or of the dirty rectangle) on `ram1` | 300 | 2 | 0 |
| control, status, CRC | doorbell, counters, the frame's CRC-32 for the exactness checks | 300 | 0 | 0 |
| **Total, 1 pixel a clock** | | **about 3,700** | **about 160 to 180** | **8 to 9** |
| 2 pixels a clock (native 1080p) | the sampler, tint and blend doubled, 4 banks a slot | +1,200 | +0 (wider banks) | +8 to 9 |
| turned quads (phase 3) | per-row spans and 32.32 u, v steppers, a tile cache (8x8 tiles, 32 KB) in place of the row ring for those quads | +2,000 to 3,000 | +32 to 48 | +2 |

Unit costs are those of the compositor's own blocks (`mst_bg_fetch`
588 ALMs, `mst_spr_fetch` 2,463 with its list and spans,
`mst_bg_layer` 56 M10K)[^design]; m4k-system's whole rasterizer, with a
perspective divider and depth buffer the menu does not need, is 1,733
LUTs and four DSP blocks on a Gowin device[^m4k].

**The DSP blocks.** Cyclone V's variable-precision blocks hold three
independent 9x9 multipliers[^cv]: the 24 small products of a pixel
(12 lerps, 4 tints, 7 blend terms with the kept alpha) fit 8 to 9
blocks if synthesis is told to pack them (the compositor's sampler uses
12 blocks for its 16 products at 18x18). With 1.6 that fits (19 free);
after layer 2 it does not (about 3 free). The ways out, in order:

1. the multipliers in ALMs: an 8x9 product is about 45 to 60 ALMs, 24 of
   them about 1,300 ALMs, which the device has;
2. `ascal`'s polyphase filters stripped under the compositor (up to 23
   blocks; it only scales the menu's noise then), the step the layered
   study already planned for stage D[^layers];
3. later, the layers the rasterizer makes redundant (section 6).

## Clock and timing

* The rasterizer belongs in `clk_mem` (133.33 MHz), where its DDR
  masters, the arbiters and the fetchers already are: 133 M pixels a
  second at one pixel a clock. Nothing of it is on the HDMI clock, whose
  slack (+0.225 ns) is the tight one.
* `clk_mem` closed at +0.435 ns in 1.6 with the sprite fetcher's paths
  pipelined. The rasterizer's datapath is a pipeline with no feedback but
  the band buffer's read-modify-write (a pixel's destination is read
  ahead and forwarded when two consecutive quads hit the same pixel), so
  it can be registered at every stage: about 25 stages from the row cache
  to the band. The risk is placement with M10K at 80 % and DSP at 100 %,
  not logic depth: seeds swept from the first build, as the design notes
  ask for stage D already.
* Fallback: the rasterizer in a clock of its own (100 MHz, `clk_sys`)
  with FIFOs to the ports: 100 M pixels a second, easier placement.

# 4. Interface (question 4): a command list, ABI after 1.7

Layer 2 takes 1.7; the rasterizer would be the next minor (1.8), or part
of a 2.0 that drops what it supersedes (section 6). A draft:

## Where things live

| What | Where | Written by |
|---|---|---|
| raster control block (64 B) | `0x21800400` (the table's 4 KiB page, after layer 2's descriptor at `0x200`) | MiSTerStation, uncached |
| raster status (32 B) | `0x21800180`, after the 40-byte status block | the core |
| command lists, two used in turn | `0x21801000` - `0x21FFFFFF` (as the sprite blocks) | MiSTerStation |
| column and row tables (exact mode) | after each list | MiSTerStation |
| textures | the cores' window `0x24000000` - `0x3FFFFFFF`, once the clear is done | MiSTerStation's upload thread |
| targets | the two UI pages (`0x22000000` - `0x237BAFFF`) | the rasterizer |

## Control block and synchronisation

| Offset | Field | |
|---|---|---|
| +0x00 | `seq` | the list's number; a new value starts it |
| +0x04 | `list` | physical address of the first descriptor |
| +0x08 | `count` | descriptors |
| +0x0C | `target` | page base |
| +0x10 | `stride` | bytes; bits 31:28 the format (XRGB8888, ARGB8888 with the kept alpha) |
| +0x14 | `area` | the repainted rectangle: `x \| y << 16` |
| +0x18 | `area_size` | `w \| h << 16` (the whole 960x540 or 1920x1080 frame, or a dirty rectangle) |
| +0x1C | `flags` | bit 0 `PRESENT`: once drawn, the UI layer shows the target from the next vertical sync (the core switches its own UI base); bit 1 `CRC`: write the CRC-32 of the area to the status |
| +0x20 | reserved | |

* **Doorbell.** The table's header gets a flag (`RASTER`); while it is
  set, the core reads the control block's `seq` with the table at each
  vertical sync and once every 64 lines (one 8-byte read, 0.5 MB/s):
  a list starts within about 1 ms of being written. Without the flag the
  rasterizer is idle and reads nothing: **free when unused**. (A register
  on the lightweight HPS bridge would start it at once, but the Template
  leaves that bridge unused: a `sys` change for 1 ms.)
* **Status**: `seq` done, the quads drawn, those refused (bits per
  reason), clocks busy, clocks waiting for DDR, the CRC.
* **Pipelining.** The CPU builds list N + 1 while the core draws list N
  into the hidden page; `PRESENT` shows it at the next vertical sync
  without a table write from the CPU. A 30 fps frame then has two
  refreshes for the CPU's list and two for the drawing, overlapped: one
  frame of latency more than today's software frame, as the page flip of
  the two UI pages already has.
* **Lifetimes.** A texture referenced by a list in flight is freed only
  once the status's `seq` has passed it, as the sprite blocks and the
  video's pictures are recycled today[^abi].

## The quad descriptor (64 bytes, 8 beats)

| Offset | Field |
|---|---|
| +0x00 | `op`: QUAD, CLEAR (a rectangle to black), BASE (start the band from a DDR image: the layer cache's saved base), END; `filter` (nearest, linear); `colour` (flat, vertical, horizontal, four corners); `blend` (source and destination factors, 4 bits each: ES's ten); `keep_alpha`; `exact` (tables) |
| +0x04 | the pixel rectangle `[px0, px1) x [py0, py1)`: the quad's pixels already clipped to its clip and to the repainted area (16 bits each, 8 bytes) |
| +0x0C | texture base, stride, `width \| height`, format (ARGB8888, XRGB8888, A8, premultiplied), wrap per axis (repeat, clamp) |
| +0x1C | motion mode: `u0`, `du/dx`, `v0`, `dv/dy` (signed 16.16, or 24.8 with half a texel taken off for linear); exact mode: the addresses of the column table (one 32-bit entry a pixel column: tap, next tap, weight) and of the row table (the same a pixel row) |
| +0x2C | the colour: one `0xRRGGBBAA`, or four corners, or the address of a per-row / per-column colour table (exact gradients) |
| +0x3C | reserved |

Rotated quads (phase 3) add an `op` AFFINE: per-row span `[x0, x1)` and
the row's first `(u, v)` in 32.32, with the two constant steps, from a
row table the CPU fills.

## What stays on the CPU

* The whole of ES: layout, text shaping (FreeType, the glyph atlases),
  the display list, dirty rectangles, the quality ladder's choice of
  level and filter, the motion detection.
* The list's translation: per command, the clip, the texture's resident
  copy, the steps or tables. The tables are what the renderer computes
  already for its own loops (the `GL_LINEAR` loop keeps the column set-ups
  of its last eight quads)[^sw]: O(width + height) per quad, not per
  pixel.
* Texture decode and upload; the 2x2 levels (`box_filter`) and the other
  kept sources.

## Fallbacks

* **Frame level** (phase 1): a frame whose list holds a command the
  rasterizer does not take is drawn by the CPU as today, whatever the
  quality ladder says. Not taken in phase 1: turned quads, lines,
  effects that read the frame (`screenshader`, the menu's blur source),
  textures not resident yet, a quad wider than the row cache that cannot
  be split, a video key the list cannot express.
* **Command level** (later): an element the rasterizer cannot draw but
  that does not read what is under it (a shader-made image) is drawn by
  the CPU into a texture (`rasterize_keep`) and sent as a quad at its
  place in the list.
* The video layer stays the compositor's (YUV at scanout); the
  rasterizer writes the video key's alpha into the page as the renderer
  does (`keep_alpha`).

# 5. Exactness (question 5)

The software renderer's per-pixel arithmetic is **integer**; only its
set-up is floating point[^sw]:

* `mul255(a, b)`: `t = a * b + 128`, `(t + (t >> 8)) >> 8`;
* `GL_LINEAR`: the taps of a pixel column and of a pixel row come from
  `f32` (`(u0 + (px + 0.5 - x0) * du_dx) * sw * 256` truncated, minus
  128), then `lerp_texel` twice, each step floored to 8 bits
  (`(a * (256 - w) + b * w) >> 8`, llvmpipe's 8-bit filtering);
* nearest: the column in 16.16 stepped from `u_start` by `u_step`
  (integers), the row from `f32` per row;
* the tint `mul255` per channel, the blend
  `mul255(s, a) + mul255(d, 255 - a)` (the kept alpha
  `a + mul255(d_a, 255 - a)`), the other factors with `min(255)`;
* gradients: `lerp_col` with an 8-bit `t` from `f32` per row (vertical)
  or column (horizontal), four corners as two of them;
* turned textured quads (the `affine` path): which pixels a row covers
  from the reference's `f32` inside tests, `(u, v)` stepped in 32.32
  fixed point from an `f64` start per row[^affine].

So **every quantity the FPGA would have to reproduce in floating point
is per row or per column**, never per pixel, for every axis-aligned path
and for the affine one. If the CPU sends those per-row and per-column
values (the tables of section 4, O(w + h) a quad), the FPGA's work is
integer arithmetic the software defines bit for bit:

| Path | Float part | In the rasterizer |
|---|---|---|
| clear, solid fills | none | **exact** |
| nearest images, glyphs | the row per pixel row | **exact** (the row table; columns stepped in 16.16 as the CPU steps them) |
| `GL_LINEAR` images | taps per column and per row | **exact** with the tables; with a 16.16 DDA instead (motion mode), a tap's weight differs by one 1/256 step on some columns, a channel by at most a level or two |
| gradients | `t` per row or column | **exact** with a colour table; a DDA differs by a level |
| other blend factors, kept alpha | none | **exact** |
| turned textured quads (`affine`) | spans and starts per row | **exact** with a row table, the 32.32 steppers and a tile cache (phase 3) |
| turned quads with gradient colours, untextured triangles | per pixel (`general`) | **no**: the CPU (rare) |
| effects (`effects.rs`) | various | **no**: the CPU |
| half-size frames, HalfNearest, 2x2 levels | the CPU's choices | the commands the CPU chose: exact to the motion frame the CPU would draw |

Two traps:

* **The compositor's sampler rounds differently.** `mst_sampler` computes
  `(ht * 256 + (hb - ht) * fy + 32768) >> 16` with 16-bit intermediate
  rows, one rounding; the software floors each of its two steps to 8
  bits. Reusing it as is would change most filtered pixels by a level:
  the rasterizer needs its own two-step datapath (the same DSP count).
* **Transparent runs.** The software skips transparent texel runs and
  copies opaque ones; that is a speed-up of the same result (a blend with
  alpha 0 or 255 gives the same pixel), so the rasterizer may blend every
  pixel.

**What can run on still frames too**: with the tables, every
axis-aligned path, which is every command of a still frame in the
themes measured except turned images (Hypermax-Plus-PixN, ckau-book) and
effects. That is a stronger result than the owner's rule needs: phase 1
can stay on motion frames with DDAs (the FPGA's rounding, as decided on
2026-11-27 for what it composes)[^decisions], and phase 2 takes still
frames when the tables make it exact, **checked, not assumed**: a debug
mode draws each frame both ways and compares the core's CRC of the area
with the CPU's, over the theme sweep, before any still frame is handed
over.

# 6. Effort, risks and plan (question 6)

## Phases

| Phase | What | Proves | Effort (agent time, with Quartus runs of about 10 minutes behind the build lock) |
|---|---|---|---|
| **P0, prototype** | RTL only: axis-aligned quads, nearest and bilinear with 16.16 DDAs, flat tint, source-over and opaque copy, ARGB8888 / XRGB8888 / A8 textures, double 960x16 band, the row ring, write-out on `ram1`, reads on both ports behind the existing arbiters; the C model and the Verilator bench (every pixel against the model, under the DDR3 clear and the ALSA model, with the compositor's layers running); a board tool (`mstctl raster`) writing synthetic lists into a 960x540 page | the throughput (M pixels a second at 1:1, 2:1 down, 1:2 up, with blending), the DDR rates, no scanout underrun, the renderer's slowdown while it draws (`devmem_bw`, the insn guard's `bench_half_hypermax`), the CRC against the model, the build's resources and timing | about 1,500 lines of SystemVerilog, 400 of C, 1 to 2 weeks |
| **P1, motion frames** | MiSTerStation: the texture store in the cores' window and its uploads, the list builder after the quality ladder, the frame-level fallback, `PRESENT`; the 2x2 levels of minified images; the ladder's rungs below native quality used only when the rasterizer is absent or refuses a frame | the 8 themes' carousels, slides and fades on the board at 960x540, then 1920x1080 | 2 to 3 weeks |
| **P2, exact and still frames** | column, row and colour tables, every blend factor, the kept alpha, the CRC debug mode over the theme sweep; 2 pixels a clock; still frames (list steps, the video box's repaints, menus) drawn by the FPGA once the CRC matches | bit-exact rendering, native 1080p at 30 fps where the bandwidth allows | 2 to 3 weeks |
| **P3, turned quads** | the affine op, its row table and a tile cache | Hypermax-Plus-PixN, wheel carousels (`logoRotation`), ckau-book's storyboards | about 2 weeks |
| **P4, a 2.0 core (optional)** | the layers the rasterizer supersedes removed: the sprite layer (stage C: 78 + 12 M10K, 14 DSP), possibly layer 2 and the background layer's promotions; the video layer stays | DSP and M10K given back for 2 pixels a clock and the tile cache | 1 week |

## Relation to layer 2 and the scanout layers

* **Layer 2** composes carbon-batocera's cross-fade at scanout: no
  drawing at all, its two pictures read at 499 MB/s on `ram2` while they
  fade, uploaded ahead at rest. The rasterizer draws the same cross-fade
  as two full-screen quads (their 7.7 MB of texels a half-size frame) and
  everything else of that frame too. Layer 2 is nearly done and needs no
  new MiSTerStation machinery beyond its uploads: finishing it is cheap,
  but it takes the last DSP blocks (section 3), and it solves one
  element class where the rasterizer solves the frame. **The rasterizer
  supersedes it** for MiSTerStation's own frames; whether to merge
  layer 2 now is a DSP question for the owner (below).
* **Pages, the sprite layer, the background promotions** (steps 1b to
  1i) exist because the CPU could not draw a motion frame in time. With
  the rasterizer, a motion frame is drawn whatever its element classes:
  the parallax (art-book-next), interleaved per-element animations
  (carbon-batocera), fades, the census's "still missing after D" list.
  **Stage D (affine sprites) should not be started**: P3 covers its cases
  generically.
* **The video layer stays**: YUV conversion and scaling at scanout cost
  no drawing and no write; the rasterizer only writes the key's alpha.
* Composition at scanout remains the cheaper way for what it does well (a
  whole still view moved by a camera reads one page and draws nothing),
  but every such case is now one more special path to maintain; the
  owner's rule (generic optimizations, triggered by what is drawn) points
  to the rasterizer as the main path and the layers as its fallback on
  the official menu core's absence.

## Risks

| Risk | Why | Mitigation |
|---|---|---|
| DSP blocks | 93 of 112 in 1.6, about 109 with layer 2 | multipliers in ALMs (about 1,300), `ascal`'s filters, P4 |
| Placement and timing | M10K at 80 % and DSP at 100 % with layer 2; `clk_mem` +0.435 ns | a deep pipeline, seeds swept from the first build, the 100 MHz clock as a fallback |
| DDR3 shared with the CPU | 0.3 to 1.1 GB/s while a frame is drawn: the renderer 10 to 40 % slower (step 0's 3.7 % per 100 MB/s), video decoding too | the CPU has little left to draw; measured in P0; 2x2 levels; rates capped as the fetchers are |
| Uploads at 98 MB/s | the first motion after a load may find textures not resident: that frame is the CPU's | uploads right after decode; a write-combined mapping (an open question since the background layer) |
| Two renderers | MiSTerStation keeps the software renderer (official menu core, other platforms, still frames until P2): any divergence is a visible bug | the C model is the software's integer core, the CRC debug mode, the sweep, the reference tests unchanged |
| Latency | one frame more than a software frame (the list, then the drawing) | `PRESENT` at the next vertical sync; the even pacing |
| The clear at the core's load | textures in the cores' window are wiped after each game | uploaded again in the background, the CPU drawing meanwhile |
| Read-modify-write hazards | two quads hitting the same band pixel within the pipeline's depth | forwarding in the band buffer's pipeline (tested by the bench's overlapping quads) |
| Free when unused | a polling rasterizer, uploads nobody needs | no read without the table's flag; uploads only with a core that reports the rasterizer |

## What the owner must decide

1. **Go for P0** (the prototype and its measurements), or not.
2. **Layer 2 and the DSP blocks**: merge layer 2 now and build the
   rasterizer with multipliers in ALMs (or with `ascal`'s filters
   stripped), or hold layer 2 until P0's numbers.
3. **Stage D**: dropped in favour of P3.
4. **Exactness**: phase 1 on motion frames with the FPGA's DDA rounding
   (within the 2026-11-27 decision), still frames only from P2 and only
   once the CRC debug mode matches on the sweep.
5. **Uploads**: `/dev/mem` at 98 MB/s for P1, or a write-combined
   mapping (a kernel module) for the texture store.

# 7. What is taken from m4k-system

m4k-system's rasterizer (Apache-2.0) is the model of the pipeline's
shape, not of its formats or sizes[^m4k]:

| Idea in `rtl/raster.v` | Here |
|---|---|
| an edge stepper per scanline handing spans to a span stepper, one pixel a clock | the band sequencer and row stepper hand pixel rows to the span stepper; quads are axis-aligned rectangles until phase 3, so the "edges" are the CPU's row table or a clip |
| bilinear in four cycles from a single-port texture RAM | four texels a clock from banked row slots (M10K are plentiful, the clock is not) |
| `dst + (src - dst) * a` blending, colours with two guard bits, clamped | the software's `mul255` form, for exactness; tables per row instead of stepped colours, so no drift and no guard bits needed (the 16.16 DDAs of the motion mode keep guard bits) |
| two line buffers, the write-out overlapping the shading | two band buffers, the same overlap, bursts of a band's rows |
| byte masks for pixels not drawn | the write-out covers the repainted rectangle only; no masks |
| triangle set-up on the CPU, the rasterizer interrupting when done | the list built by the CPU, the status's `seq` and the core's own page switch (`PRESENT`) |
| RGB565 dithered output, 1,024-texel textures in BRAM, 360x240 | XRGB8888 pages, textures in DDR through a row cache, 960x540 to 1920x1080 |

No code is reused. Should any be, it keeps its Apache-2.0 notice and
licence text; the menu core is GPL-2.0-or-later, so a combined work
would be distributed under GPL-3.0 (Apache-2.0 is compatible with GPLv3,
not with GPLv2 alone).

# 8. Phase P0: the prototype on the board (2026-12-05)

The owner decided to go for P0 on 2026-12-05, layer 2 to be merged
(about 3 DSP blocks left): the prototype was built on the menu core's
branch `raster-p0` (from its `main` at `fdfaa4f`), as a separate module
and two port arbiters, without DSP blocks, and measured on the
DE10-Nano with synthetic command lists[^p0].

## What was built

* **The ABI, 1.8-draft** (`model/mst_raster.h`, the core's
  `docs/rasterizer.md`): the control block at `0x21800400` and the
  status at `0x21800180` (section 4's drafts, with a magic, a clear colour
  and counters), the 64-byte quad descriptor of section 4 for P0's subset:
  solid or textured (ARGB8888, texels read as opaque on request), nearest
  or bilinear from 16.16 steppers, a `0xRRGGBBAA` tint, source-over with
  or without the kept alpha, or copy; up to 256 quads a frame (128 in
  the build measured on 2026-12-05), an area up to 1,024 pixels wide. Frames and quads outside the regions or the
  rules are refused (state word), never drawn.
* **The RTL** (`rtl/mst/mst_raster.sv`, `mst_rast_pix.sv`,
  `mst_rast_fetch.sv`, `mst_rast_arb.sv`): bands of 16 rows in two band
  copies of 1,024 x 16 pixels; the sequencer walks the list per band; a
  row cache of four slots of 2,048 texels (even and odd banks: four
  texels a clock); a fetcher on each port (`ram2` first); a 15-stage
  pixel pipeline, a pixel a clock, its 23 products as 9 x 4 and 8 x 4
  partial products in logic; the write-out with the clear written behind
  it and the CRC-32 of the area. `mst_rast_arb` gives the rasterizer what
  each port's existing masters leave, paced at the core's 853 MB/s cap;
  those masters see their own read beats only.
* **The model** (`model/mst_raster.c`): the rules and the frame, its
  arithmetic checked against a transcription of the software renderer's
  `mul255`, `lerp_texel`, `bilinear` and `blend_k` (every value, millions
  of random pixels); synthetic scenes shared by the bench and the board
  tool, among them carbon-batocera's half-size motion frame (two
  1280x720 pictures cross-fading, a 1920x1080 mostly transparent overlay,
  a panel and bars, five logos, 100 glyph quads: 111 quads, 1.89 M
  layer-pixels, 17.9 MB of texels).
* **The bench** (`make -C sim raster`, Verilator): every pixel against the
  model, under random port waits, latencies and gaps, with primary
  masters on both ports; the scenes, 40 random lists, refused frames: all
  match, also under `MST_BUSY=40 MST_GAP=20 MST_LAT=200`.
* **The board tool** (`tools/mstraster.c`, C: it links the model the bench
  uses, so the CRC it checks is the model's, and the scenes are the
  bench's): writes a scene through `/dev/mem`, has the core draw it into a
  960x540 page, checks every frame's CRC, times it from the status, counts
  the compositor's underruns, measures the ARM's `memcpy`.

## Resources and timing

DE10-Nano build, Quartus 17.0.2, 4 processors (the core's
`docs/rasterizer.md`, section 6, has each seed):

| | Whole core | 1.6 | Rasterizer | its pixel pipeline | the two arbiters |
|---|---|---|---|---|---|
| ALMs | 19,434 (46 %) | 15,674 (37 %) | 3,744 | 1,770 | 315 |
| RAM blocks (M10K) | 455 (82 %) | 277 (50 %) | 176 | 39 | 2 |
| DSP blocks | 93 (83 %) | 93 | **0** | 0 | 0 |

The rasterizer is section 3's estimate (3,700 ALMs, 160 to 180 M10K)
without its 8 to 9 DSP blocks. With layer 2 merged (ABI 1.7) and 256
quads: 21,882 ALMs (52 %), **510 of 553 RAM blocks (92 %)**, 110 of 112
DSP blocks (layer 2's), the rasterizer 4,292 ALMs and 182 M10K, its
arbiters 376 ALMs, the two port register stages 134 ALMs.

Timing (`clk_mem`, 133.33 MHz; the other clocks meet with margin): the
build measured on 2026-12-05 missed by 0.088 ns (total -0.363 ns) on
the control's quad checks, since split in stages. Merged with layer 2,
the first build missed by 0.2 to 0.6 ns depending on the seed, on the
ports: the arbiters' FIFOs of bursts and the compositor's fetchers
behind the port's busy and read data, which layer 2 already had at the
limit (it met timing at seed 3 only, +0.047 ns). Each f2sdram port got
a register stage (`mst_port_reg`: busy and read data a clock later,
commands through a FIFO of two), the arbiters their head bursts and
pacer registered, and three of layer 2's files their routing
registered without a clock more; then **every clock met at fitter seed
3** (`clk_mem` +0.041 ns, `CLK_VIDEO` +1.092 ns, holds, recovery and
pulse widths met), the margin of layer 2's own build. The core's
`docs/rasterizer.md`, section 6, has every build and seed[^p0].

## Measured

Every frame of every scene matched the model's CRC (bit-exact). Three
conditions: the bare core (no scanout), the 960x540 test page shown 2x
by the compositor (124 MB/s of scanout: a half-size motion frame's), and
MiSTerStation idle at 1920x1080 (its 1080p page scanned out at 498 MB/s,
a worst case P1 does not reach):

| Criterion | Measured | |
|---|---|---|
| >= 100 Mpx/s on blended bilinear quads | **132.2 Mpx/s** (four blended bilinear 960x540 layers at a sub-texel offset, 15.69 ms for 2.07 M layer-pixels; 132.3 bare, 131.4 under the 1080p page) | met |
| carbon-batocera-like frame < 20 ms | **17.0 ms** with the half page (16.0 bare; 15.1 with the overlay's 2x2 level; 22.8 under the 1080p page) | met |
| no scanout underrun | **0** with the half page, frames back to back for 8 s with the ARM copying memory meanwhile; under the 1080p page: 10 lines in 6 s of frames back to back, about 1,050 with the ARM's `memcpy` on top (the DDR3 saturated) | met for P1's frames |
| timing closed | the build measured here missed `clk_mem` by 0.088 ns; merged with layer 2, **met at seed 3** (+0.041 ns) after the ports' register stages | met (seed 3, as layer 2) |
| bit-exact with the model | every frame (thousands), every scene and 8 random lists | met |

* Minified images are bandwidth-bound: 2:1 (33 MB of texels a frame)
  79.5 Mpx/s; 1:2 and 1:1 at the clock (132 Mpx/s).
* **The ARM's memcpy** (8 MB buffers, one thread): with the half page
  219 MB/s alone, **169 MB/s while the core draws carbon-batocera's frame
  back to back (-23 %)** (and -22 % with `bilin-1x`): about the 3.7 % per
  100 MB/s of the background study's step 0 for the 1.1 to 1.3 GB/s the
  rasterizer moves; with the 1080p page and MiSTerStation running, 199 ->
  128 MB/s (-36 %).

## Go or no-go for P1

**Go**: throughput, the synthetic frame and the underruns meet the
criteria where P1 runs (half-size frames), the frames are bit-exact with
the model, and no DSP block is used. To keep in mind: the 1080p page
under heavy load can underrun (a rate cap in the control block is the
lever), and M10K are at 82 % before layer 2.

# 9. Phase P1: MiSTerStation's motion frames (2026-12-07)

Built on both branches `raster-p0` (MiSTerStation and the menu core);
how MiSTerStation does it is in the
[porting notes](../porting/mister-fpga.md) ("The rasterizer's motion
frames")[^fpga-notes-p1]:

* the frames a motion draws at half the size (960x540) are translated
  into the core's quads (the pixel loops' own setup: clip, level,
  steppers; one-axis gradients as textures of their colors; repeated
  textures laid out; the glyph strips' linking triangles skipped; a
  2,048-wide font atlas described from the columns a quad steps over),
  drawn by the core into the page it does not show, then shown; a frame
  it cannot take goes down the quality ladder as before;
* textures in the cores' DDR3 from `0x36000000` (after layer 2's
  picture slots), `MaxVRAM` at most (128 MiB), the least recently used
  let go, uploaded through `/dev/mem` when a frame first needs them (16
  MB a frame at most past the first texture);
* the core is detected by its status (1.8 or later), the end of its
  DDR3 clear and a probe frame: the 1.6 and 1.7 cores, the official menu
  and a stale status never answer, the frames stay the CPU's; nothing is
  mapped or probed before the first motion frame;
* `perf-stats` builds: `MISTERSTATION_PERF_RASTER=off` keeps the frames
  on the CPU (one binary for the A/B runs below).

## Measured on the board

DE10-Nano, 1920x1080 (no TV on the HDMI output, `video_mode=8`), a
merged core of section 8 (`b1062f5`, seed 3, before its timing closed;
the timing-clean `4f07381` then gave the same carousels on four themes:
carbon 59.2 fps, carbon-2021 58.3, art-book-next 29.2, carbon-batocera
18.0, and matched every P0 scene's CRC), the sweep's home and its
input script (idle, carousel with Right held 2.4 s, menu, game list,
list held, back), each theme once with the rasterizer and once with
`MISTERSTATION_PERF_RASTER=off`, the same binary[^p1]. Carousel, the
last 1.3 s of the hold, CPU -> rasterizer:

| Theme | fps | work p50 ms (CPU + the core's draw) | the core's draw p50 ms | CPU cpu0 / cpu1 % | motion frames the core drew (debug run) | refused, first reason |
|---|---|---|---|---|---|---|
| carbon | 30.0 -> **60.0** | 22.2 -> 15.2 | 7.0 | 76 / 61 -> 56 / 19 | 177 of 183 | more than 256 quads (the transition into the game list) |
| carbon-2021 | 30.0 -> **58.4** | 21.2 -> 15.2 | 7.2 | 79 / 68 -> 39 / 20 | 171 of 179 | more than 256 quads |
| art-book-next | 15.6 -> **29.2** | 35.4 -> 32.6 | 20.4 | 74 / 64 -> 50 / 29 | 61 of 62 | a texture not uploaded yet |
| carbon-batocera | 15.2 -> 17.7 | 38.5 -> 22.6 | 14.1 | 86 / 85 -> 69 / 60 | 42 of 62 | a gradient |
| knulli | 30.1 -> 31.5 | 19.4 -> 20.9 | (CPU) | 77 / 53 -> 60 / 58 | 13 of 100 | a gradient, the video key |
| NeoGeo | (no carousel motion) | | | | 20 of 23 | the video key |
| Alekfull-ARTFLIX | 23.7 -> 25.3 | 15.5 -> 16.5 | (CPU) | | 0 of 348 | turned quads, more than 256 quads, the video key |
| Hypermax-Plus-PixN | 12.8 -> 13.6 | 61.5 -> 63.8 | (CPU) | | 0 of 2,490 | turned quads |

* **Where the core draws the frames, the carousel doubles**: carbon and
  carbon-2021 at 60 fps (their frames in 7 ms), art-book-next at 29 fps
  (its full-screen fills in 20 ms instead of the CPU's 40), with the
  CPU at a third to a half of what it was. carbon-batocera gains less:
  about 31 ms pass between two of its frames' tables (the loop's update,
  9 ms of list and translation, 14 ms of the core's drawing, one after
  the other: the main thread waits), just above what the frame pacing
  takes for two refreshes with its 10 % margin, so it holds three (50
  ms); the carousel's first frames upload the pictures (54 to 141 ms of
  CPU each).
* **Bit-exact**: the frames are the core's arithmetic, which the P0
  bench and board checked against the software renderer's; no TV was
  connected, so nothing was looked at.
* **Unchanged** within the runs' noise: the game list, the menu, the
  view transitions (full-size frames, the CPU's), the still screen's
  CPU, memory (the textures are in the cores' DDR3, not in RAM). The
  first frame of the menu, measured 2 to 3 times each way on carbon and
  knulli, spreads over 210 to 460 ms either way (the harness's Python
  takes about a core around each key). After a rasterized carousel the
  core is idle (its counters still over a second) and the ARM's
  `memcpy` unchanged.
* **Underruns**: 0 in every CPU run; with the rasterizer a few lines in
  3 of 16 runs (5 while carbon-2021 started, 2 in art-book-next, 11 in
  carbon-batocera on the final core): a motion's first frame is drawn
  while the 1080p page is still scanned out, P0's worst case (section
  8), each a glitch of a few lines. To bring to zero: a cap of the
  rasterizer's rate while a 1080p page is scanned out (the control
  block's reserved flags, `mst_rast_arb`'s pacing).
* **The ARM's memory** while the core draws back to back (the P0 tool,
  half page): `memcpy` -41 % to -51 % on 2026-12-07, with the merged
  cores and with 2026-12-05's build alike (-23 % on 2026-12-05: the
  board's conditions, not the build); a motion frame leaves the CPU idle
  while the core draws, but the second render thread, decoders and
  loaders share the DDR3 meanwhile (the same cap is the lever).
* **Uploads**: a motion's first frames upload its textures (up to 16 MB
  a frame at 98 MB/s); carbon-batocera's worst carousel frame took 160
  ms of work (208 ms between frames).

## What the core does not take yet

From the refusals above, by how many frames they keep on the CPU:

1. **Turned quads** (Hypermax-Plus-PixN, Alekfull-ARTFLIX: all their
   motion frames): the core's quads are axis-aligned; section 4's
   descriptor has the 2D steppers, the RTL needs them and the edge tests.
2. **Gradients across a texture** (carbon-batocera, knulli): an image
   tinted by a horizontal or two-axis gradient needs a tint stepped per
   pixel (the vertical ones are drawn as flat bands).
3. **The video key** (knulli, NeoGeo, Alekfull-ARTFLIX): frames under
   the video layer's transparent key.
4. **More than 256 quads** (carbon's and carbon-2021's transition into
   the game list, Alekfull-ARTFLIX).
5. **Overlap**: building the next frame's list while the core draws
   (carbon-batocera's 9 + 14 ms would fit two refreshes), and textures
   uploaded while the screen rests rather than in a motion's first
   frames.

# 10. Phase P2: the rate cap, and what turned quads need (2026-12-07)

Built on the branches `raster-p2` of both repositories (the menu core
from its `main` at `c4a6073`, MiSTerStation from `a00cfcde`)[^p2].

## A rate cap while a full-size page is scanned out

P1's underruns (a few lines in 3 of 16 runs) came from a motion's first
frame: it is drawn while the still frame before it, a full-size 1080p
page, is scanned out (498 MB/s on `ram1`), the rasterizer taking up to
853 MB/s on each port meanwhile, with the CPU's loaders on the DDR3 too.

* **The core** (ABI 1.8-draft, compatible: the field was reserved and
  ignored): the control block's `flags` bits 15:8 hold a cap `n`; on
  each port, every burst of the rasterizer (a read's command, a write's
  first beat) adds its beats to a debt that `mst_rast_arb` pays back
  4 / `n` a clock, and the rasterizer is granted the port again only once
  it is paid: at most **4,267 / `n` MB/s a port** (0: none, the core's
  853 MB/s pacing as before). It changes no pixel; the port's own
  masters are not touched. The model documents the field and its bound
  (`mst_raster_pace_max_beats`) and draws every scene capped with the
  same CRC; the bench draws capped frames (caps 6, 16 and 40) and checks
  the rasterizer's beats on each port against the bound (at 16: 258 +
  216 MB/s for 267 a port), every pixel against the model.
* **MiSTerStation** (`compositor::raster`, generic: what the core scans
  out, not a theme): a frame drawn while the UI layer shows a full-size
  page gets the cap; under a half-size page (the motion's next frames)
  none (below). `perf-stats` builds take
  `MISTERSTATION_PERF_RASTER_PACE=full[,half]` and log the scanout's
  underrun lines counted while the core draws and between frames.
* **The build** (`1f57d16`, a debt counter in each arbiter): 21,795
  ALMs (52 %), 510 of 553 RAM blocks, 110 of 112 DSP blocks, as before.
  Seed 3 missed (`clk_mem` -0.043 ns in the sprite fetcher, the HDMI
  clock -0.187 ns in `sys`), seed 2 too (HDMI -0.059 ns); **seed 1 met
  every clock** (`clk_mem` +0.129 ns, HDMI +0.217 ns, `CLK_VIDEO`
  +1.139 ns, holds +0.245 ns): the core's qsf now says seed 1.

The cap's value, from a sweep on the board (`mstraster`, MiSTerStation
idle at 1920x1080 so that its 1080p page is scanned out, carbon-batocera's
synthetic frame back to back for 6 s, alone then with the ARM's `memcpy`
on top, which saturates the DDR3; underruns are lines the compositor
missed):

| Cap `n` (MB/s a port) | `batocera` frame (ms) | `bilin-1x` (ms) | underruns, the core alone | underruns, with `memcpy` | the ARM's `memcpy` while the core draws |
|---|---|---|---|---|---|
| none (853) | 22.8 | 15.8 | 6 | **811** | -30 % |
| 8 (533) | 31.5 | 17.8 | 0 | 48 | -28 % |
| **12 (356)** | 47.9 | 29.6 | **0** | **0** | -17 % |
| 16 (267) | 61.7 | 38.4 | 0 | 0 | -7 % |
| 24 (178) | 94.9 | 58.6 | 0 | 0 | -14 % |

**12** is the smallest cap with no underrun even under that saturation
(a motion's first frame is one frame, not 6 s of them, with less of the
CPU's traffic): MiSTerStation's `FULL_PAGE_PACE`. It slows only the
frames drawn under a full-size page: carbon-batocera's synthetic frame
from 22.8 to 47.9 ms there (16.0 bare, 17.0 under a half-size page,
unchanged), carbon's real ones far less (their 2 MB write and few
texels). Every frame of every capped run matched the model's CRC.

### MiSTerStation's runs with the cap

The core `1f57d16` at seed 1 (timing met), MiSTerStation's `perf-stats`
build of the branch with the cap at 12 under a full-size page, the P1
harness (the sweep's home, the 8 themes, idle, carousel with Right held
2.4 s, menu, game list, list held, back), two passes: **16 runs**, the
underruns read from the core's status after each phase (pass 2) or at
the run's start and end (pass 1); the held carousel's last 1.3 s:

| Theme | fps, P1 (runs `p1-rast`, `p1-final`) | fps, P2 (pass 1, pass 2) | underrun lines, P1 | underrun lines, P2 (pass 1, pass 2) |
|---|---|---|---|---|
| carbon | 60.0, 59.2 | 56.5, 56.9 | 0, 0 | 0, 0 |
| carbon-2021 | 58.4, 58.3 | 40.2, 55.6 | **5**, 0 | 0, 0 |
| art-book-next | 29.2, 29.2 | 19.8, 19.5 | 0, 0 (2 in `p1-dbg`) | **30**, 0 |
| carbon-batocera | 17.7, 18.0 | 17.8, 15.0 | 0, **11** | 0, 0 |
| knulli | 31.5 | 31.6, 31.5 | 0 | 0, 0 |
| NeoGeo | (no carousel motion) | | 0 | 0, 0 |
| Alekfull-ARTFLIX | 25.3 | 24.9, 20.5 | 0 | 0, 0 |
| Hypermax-Plus-PixN | 13.6 | 11.3, 11.1 | 0 | 0, 0 |

* **The motion's first frame no longer underruns**: carbon-2021's and
  carbon-batocera's lines of P1 (drawn under the 1080p page) are gone
  in their 4 runs each, and the sweep above gives none even with the
  ARM's `memcpy` on top.
* **art-book-next still underruns, under the half-size page**: 1 run of
  16 (30 lines), against 3 of 16 in P1. A `perf-stats` diagnostic
  (`log_underruns`, `note_underruns`: the lines counted while the core
  drew a frame and between frames) shows them **while the core draws
  under the half-size page** (cap 0), not in a first frame: 3 and 15
  lines in two frames of one run. A cap there does not remove them: 7,
  6 and 15 lines in three runs at 8 (533 MB/s a port), 3 lines at 12
  (and the carousel at 16.4 fps). The same day, the core without the
  cap gave 46 lines and P1's binary on the same core 22: these lines are
  not the rate's but another pattern of art-book-next's frames (the
  synthetic frames under the half-size page give none with the ARM's
  `memcpy` on top: 2:1 minified layers at 1.3 GB/s, carbon-batocera's
  frame, 256 glyph quads 266 times a second, random lists). Open: to find which
  of its accesses (their bursts, their rows) the scanout's fetch cannot
  wait for; MiSTerStation keeps no cap under a half-size page
  (`HALF_PAGE_PACE` 0).
* **The fps below P1's are the day's, not the cap's** (which only
  applies to the frames drawn under a full-size page, a motion's first):
  the same day on the same core, P1's own binary gave carbon-2021 53.0
  fps and art-book-next 20.0, and this binary with the cap off 41.7 and
  21.9 (carbon-2021 alternates: 40.2 and 55.6 in the two passes). Both
  binaries show, that day, held carousel frames of 20 to 40 ms of the
  main thread's CPU every few frames (art-book-next: 9 of 28 with P1's
  binary, 10 of 30 with this one; 13 and 15 ms a frame on average,
  against 8 in P1's runs of 2026-12-07 morning), which hold the pacing
  at two or three refreshes for a while: the board's state (its home,
  its loaders) differs from the morning's; what those frames do is
  open.

## Turned quads: what the core needs, and its memory

Hypermax-Plus-PixN's motion frames are all refused for turned quads (the
wheel's logos: a 153 x 35 pixel quad turned about 26 degrees in the
board's debug log), Alekfull-ARTFLIX's for turned quads, the video key
and more than 256 quads. What drawing them bit-exact takes:

* **Coverage and coordinates from the CPU.** The software draws a turned
  image as two triangles (`triangle::affine`): which pixels a row covers
  comes from the reference's `f32` inside test near the edges, the row's
  first `(u, v)` from an `f64`, then 32.32 steps. The CPU must send, per
  triangle and pixel row, the covered span and the first `(u, v)` (20
  bytes a row: section 4's row table); the core steps two 64-bit
  coordinates a pixel and samples with the `GL_LINEAR` 24.8 taps or the
  nearest texel the software takes. Arithmetic and tables fit the ABI
  (a new `op`, no break).
* **The texels: a 2D cache.** A turned pixel row crosses texel rows: the
  logo above reads about 70 texel rows along one 153-pixel row, and a
  16-row band of it a strip of about 110 rows. The row cache (four rows
  of 2,048 texels) cannot hold that; a band would refetch its rows for
  every pixel row (a DDR latency every few pixels). Section 3's tile cache
  (8 x 8 texel tiles, 32 KB, four banks so that a bilinear pixel's four
  texels come in a clock, tags, miss handling) is what holds a band's
  strip: **about 32 to 48 M10K, 2,000 to 3,000 ALMs**.
* **The memory left.** The merged core uses 510 of 553 M10K (the P2
  build, `1f57d16`): **43 free**, and the core met timing only at a few
  seeds at 92 %. The tile cache would put it at 98 to 100 %: not
  without freeing blocks first, an owner's decision. Per entity (the
  P2 build's fit report): the rasterizer 182 (its two band copies 128,
  the row cache 32, the list 13), the sprite layer 78 + its fetcher 12
  (and 14 DSP blocks), layer 2 57 (and 17 DSP), the background layer 52,
  the video layer 35, the UI layer 34, `ascal` 41.

The options, for the owner:

1. **P4: remove the sprite layer** (stage C, ABI 1.6's sprites: 90 M10K,
   14 DSP, about 3,500 ALMs). The rasterizer draws what it composes when
   it takes the frame; where it refuses one (gradients across a texture,
   the video key) the sprites' frames would go back to the CPU's
   half-size frames. An ABI 2.0 (a feature removed).
2. **Remove layer 2** (57 M10K, 17 DSP): carbon-batocera's cross-fade,
   which the rasterizer already draws in its frames (17.7 fps today,
   bound by the CPU's list and the pacing, not the core).
3. **Halve the band** (16 to 8 rows: 64 M10K back, no ABI change): the
   list walked twice as often and a magnified image's rows refetched
   twice as often; P1's frames to measure again (carbon's 7 ms are
   pixel-bound, art-book-next's fills too).
4. **The CPU's sources** (no RTL, no M10K): the turned images' pixels
   computed by the CPU's own affine loop (`affine_sources`, exact) into a
   texture the core blends 1:1 at its place in the list (section 4's
   command-level fallback). The rest of the frame goes to the core; the
   turned images' sampling stays the CPU's (most of Hypermax-Plus-PixN's
   turned time).

Alekfull-ARTFLIX gains from none of these alone: its frames also carry
the video key and more than 256 quads.

# 11. Phases P4 and P3: the 2.0 core, then turned triangles (2026-12-07 and 08)

The owner's decision of 2026-12-07 on section 10's options: the ABI may
break; P4 first (the sprite layer removed, layer 2 and the video layer
kept), then P3 (turned triangles) in the space freed[^p4].

## P4: the sprite layer removed (core 2.0)

* **Which frames used the sprite layer.** MiSTerStation promotes an
  element to a sprite only in a frame drawn **over a camera page** (the
  compositor notes' stages A to C: a view's camera moving over a page of
  its two screens, the frame drawn at the full size over it). Those frames
  never went to the rasterizer, which draws half-size motion frames
  (`half.rs`: a frame over a page is not one); so no frame the sprite
  layer served is "refused by the rasterizer": they are the camera
  pages' frames. On the board, the sweep's home at 1080p, **no frame was
  drawn over a camera page** in the 16 runs of section 10, in 4 more with
  the `slide` transition style (carbon, carbon-2021, art-book-next,
  carbon-batocera) and in one with debug logging (no page made or drawn
  ahead at all): the sprite layer was not used, so its removal costs
  nothing measurable there. Where pages are shown, a 2.0 core leaves
  those frames' logos to the CPU, over the page, as a 1.5 core does
  (the sprite layer's own board test was never run: "to run" in the
  compositor notes).
* **The core** (`7fcadf3`): the sprite fetcher and layer go
  (`mst_spr_fetch`, `mst_spr_layer`), with the ports' two sprite
  arbiters and the sprite block's read; the table keeps its layout and
  major version 1, the sprite words ignored; the status says
  `0x00020000`. The model keeps the 1.6 - 1.7 sprite layer and models
  2.0 with `mst_ref_set_sprites(0)`; the compositor's bench runs its
  sprite scenarios against it (no sprite drawn, no source read): every
  bench passes (the compositor, under stress, the rasterizer, the clears,
  the arbiter).
* **MiSTerStation** (`0cf8b4f0`): a status of major version 2 is a valid
  compositor with every feature of 1.x but the sprites
  (`abi::has_minor`, `abi::has_sprites`); the 1.6 to 1.8 cores as before.
* **Resources and timing** (`7fcadf3`, seed 1): 17,375 ALMs (41 %),
  **420 of 553 RAM blocks (76 %)**, 96 of 112 DSP blocks: 90 RAM blocks
  and 14 DSP blocks freed. `clk_mem` missed by 0.362 ns (the sequencer's
  row-cache lookup: the four slots' tag compare and the free slot's
  search into the allocation; then the port 1 grant into the
  compositor's acceptance, -0.19 ns); the lookup is registered in P3's
  build (below). The HDMI clock +0.506 ns, `CLK_VIDEO` +1.325 ns.

## P3: turned triangles (core 2.1)

* **The op** (the core's `rasterizer.md`, section 9): an AFFINE quad is
  a turned textured triangle: its box, a **row table** (32 bytes a row:
  the pixels `[x0, x1)`, the signed 32.32 texel coordinates at `x0`) and
  the steps per pixel. Pixel `x` samples at `(u + (x - x0) su, v + (x -
  x0) sv)`: `GL_LINEAR` at `(t >> 24) - 128` (24.8, the taps clamped) or
  the texel `t >> 32`, then the tint and the blend: the software's
  `triangle::affine` rows, given their spans and starts, which the CPU
  computes with the software's own tests. As section 4 planned (the row
  table, the 32.32 steppers, a tile cache), without the CPU's row starts
  in `f64`: the table carries them.
* **`mst_rast_aff`**: an AFFINE quad's band at a time, once the pixel
  pipeline's queue is empty: the band's table rows in one burst; the
  pixels' coordinates stepped in 64 bits, the taps, the four texels from
  a **2D texel cache** (128 tiles of 16 x 8, direct mapped, four banks
  by the texels' parities so that a bilinear pixel reads its four in a
  clock, four copies of the tags, cleared each frame; a miss drops the
  pixels behind it, reads the tile's rows and issues the pixel again),
  into the pixel pipeline's lerp stages; the band walked in column
  chunks of 64, 32 or 16 pixels (from the steps), so that a band's rows
  reuse the tiles the rows above them read. 70 RAM blocks (64 for the
  banks), about 1,600 ALMs.
* **What a turned picture costs the core**: Hypermax's heaviest
  triangles (a 640 x 480 card drawn 494 x 368, a 512 x 858 panel drawn
  255 x 530, a 540 x 123 logo, from a frame's draw commands on the
  board) are pictures larger than they are drawn: nearly every texel is
  read once, so the cost is the textures' bytes and each tile's
  latency, not the pixels. The bench's `turned-big` (those three over a
  picture): 8 x 8 tiles and whole rows 19.6 ms (15,716 misses, 92 clocks
  each, 73 % of the turned clocks); the chunks 18.9; 16 x 8 tiles (half
  the misses, 118 clocks each) with the tile's address by a multiply
  **15.0 ms**.
* **Exactness**, in three steps: the model's AFFINE op is the software's
  integer core (`mst_raster_sample_affine`: the taps and the two 8-bit
  lerps of `fetch_linear`, the texel of `fetch_argb`, `mul255`, the
  blend); the bench draws a Hypermax-like wheel of 14 turned logos and
  random turned triangles (12 seeds: scales 1:8 to 8:1, nearest and
  bilinear, every blend and flag, odd tables) against the model, **every
  pixel equal**; and MiSTerStation's
  `the_rasterizers_rows_of_turned_triangles_are_the_drawn_pixels`
  replays the rows of 4,000 random turned images with an independent
  transcription of the model's arithmetic against the software's `draw`:
  **the same pixels, bit for bit**.
* **MiSTerStation** (`fdbcbcf9`): with a 2.1 core, a turned triangle the
  software draws with its affine stepping is an AFFINE quad
  (`triangle::raster_rows`: its rows' spans from the row bounds and the
  reference's `f32` inside tests near the edges, one span a row, the
  starts from `Affine::start`); the rows go to a table of the list's (8,192
  rows a frame at most, from the arena's `0x10000`). Triangles of
  gradient colors, untextured, repeated, or without row bounds stay the
  CPU's (the frame's).
* **Resources and timing** (the core's `rasterizer.md`, section 9): the
  first 2.1 build missed `clk_mem` by 0.890 ns; with the compare and the
  span checks registered and the row cache's slot words selected a
  stage earlier, then the chunks and the 16 x 8 tiles (`05c9002`):
  19,039 ALMs (45 %), **492 of 553 RAM blocks (89 %)**, 97 of 112 DSP
  blocks; **seed 3 meets every clock** (`clk_mem` +0.270 ns, the HDMI
  clock +0.331 ns, holds +0.201 ns and up), the core's qsf now says
  seed 3. On the board (seed 3) every frame of every scene matches the
  model's CRC, no underrun: `turned` 9.6 ms (12.2 with 8 x 8 tiles),
  `turned-big` 15.3 ms, the random turned triangles 29 to 58 ms (73 to
  193 before the chunks and tiles), the axis-aligned scenes unchanged.

## The board: P3 against P2, same day

Two passes of the 8 themes (the P1 harness: the sweep's home, idle,
carousel with Right held 2.4 s, menu, game list, list held, back; the
held carousel's last 1.3 s) with the 2.1 core (`05c9002`, seed 3) and
MiSTerStation's `perf-stats` build of `fdbcbcf9` on the P2 branch's base
(the P2 binary's base, so that only P4 and P3 differ), against three
passes of P2 (the core `1f57d16` at seed 1 and the P2 binary) on
2026-12-07 at night and 2026-12-08 in the morning, the P3 passes
between and after them[^p4]:

| Theme | fps, P2 (3 passes) | fps, P3 (2 passes) | underrun lines, P2 | underrun lines, P3 |
|---|---|---|---|---|
| carbon | 56.5, 42.2, 42.6 | 40.9, 54.4 | 0, 0, 0 | 0, 0 |
| carbon-2021 | 36.9, 48.6, 55.4 | 41.2, 40.5 | 0, 0, 14 | 0, 0 |
| art-book-next | 21.0, 22.0, 21.3 | 21.8, 22.2 | 1, 35, 24 | 37, 9 |
| carbon-batocera | 19.0, 14.2, 15.3 | 17.6, 18.1 | 0, 0, 0 | 0, 0 |
| knulli | 35.6, 32.6, 28.9 | 33.4, 31.3 | 0, 0, 0 | 0, 0 |
| NeoGeo | (no carousel motion) | | 0, 0, 0 | 0, 0 |
| Alekfull-ARTFLIX | 23.2, 24.1, 22.6 | 21.8, 20.9 | 0, 0, 0 | 0, 0 |
| Hypermax-Plus-PixN | 9.1, 9.9, 13.4 | 7.5, 10.1 | 0, 0, 0 | 1, 2 |

* **The themes without turned triangles are unchanged**: their spread
  from a pass to the next (carbon and carbon-2021 between about 41 and
  56 fps with either core and binary) is the day's, not P3's.
* **Alekfull-ARTFLIX is not affected**: its held carousel has no
  half-size motion frame with either (its frames are the full-size
  CPU's, which the rasterizer never sees), so its turned quads are
  still drawn by the CPU; within its spread (an earlier P3 run, the
  first 2.1 core, 23.7 fps).
* **Hypermax-Plus-PixN: drawn by the core, not faster.** Every motion
  frame of its carousel now goes to the core (none did before), bit for
  bit, but a frame costs about as much: with P2, the CPU draws its
  frames at the full size, partly repainted, over two threads (64 to 93
  ms of work); with P3, the main thread translates the half-size frame
  (about 100 quads of which some 98 turned triangles, 4,550 table rows:
  ~21 ms; the textures of the systems coming into view uploaded to the
  core's memory at 98 MB/s: ~24 ms in half the frames), then the core
  draws it in ~43 ms (the 1920 x 1080 background read at 2:1, as the
  bench's `bilin-down`, 22 ms; the turned pictures, as `turned-big`,
  15 ms), one after the other: 76 to 118 ms of work (a debug build's
  timers on the board, run `p3dbg2`). The levers are known: building
  the next frame's list while the core draws (section 9's overlap), the
  pictures uploaded while the screen rests, the rows computed faster
  (the span's inner pixels are tested one by one), the background's
  half-size level read instead of its full size.
* **Underruns**: art-book-next's lines under the half-size page come with
  P2 too (1, 35, 24 lines in its three passes): not P3's; Hypermax's 1
  and 2 lines came before its carousel (the idle phase's count).

## The side items

* **art-book-next's lines under the half-size page** (section 10): a
  look at its frames found no cause: not the rate (a cap does not cure
  them), not the uploads, and no synthetic frame reproduces them
  (2:1 minified layers, carbon-batocera's frame, 256 glyph quads at
  266 a second, random lists, the turned scenes, with the ARM's
  `memcpy` on top). They come with the P2 and P3 cores alike. Open.
* **Main-thread frames of 20 to 40 ms of CPU**: in the frame log these
  are the view's updates that allocate heavily and the texture uploads
  to the core's memory, which the frame log counts in the frame's copy
  (a `/dev/mem` copy at about 98 MB/s); they came with P1's binary too.
  Reported, not changed.

# 12. Phase P5: the core's frames at max(CPU, core) (2026-12-08)

The owner's goal after P3: a rasterized motion frame should cost the
larger of the CPU's and the core's times, not their sum; Hypermax-Plus-
PixN the test case (P3: about 50 ms of the CPU's translation, uploads and
list, then about 43 ms of the core's drawing). Four steps, each measured
on the board against main's binary at the P3 merge the same day (the
2.1 core `05c9002` at seed 3 throughout; the P5 binary's steps switched
by `MISTERSTATION_PERF_OFF` in its `perf-stats` build; those switches
were removed on 2026-12-14, the comparisons done)[^p5].

## The steps

1. **Overlap** (kept, `raster_start` / `raster_finish`): the core draws
   frame N while the main thread builds frame N + 1; the fbdev surface
   shows N when N + 1 is presented (a frame of the CPU's that comes next
   leaves it in its page). The arena already held two command lists and
   two row tables: no change to the ABI. A frame shows about as soon as
   before (the next frame's translation takes about as long as the
   core's drawing did), at up to twice the rate. The textures the frame
   in flight reads are not let go meanwhile.
   * **The uploads wait for the core** (kept): with the overlap, the
     uncached `/dev/mem` uploads of frame N + 1 ran beside the core's
     reads of frame N, and the scanout missed 30 to 50 lines a run (1 to
     3 lines in frames with an upload; P3: none). A texture is now
     written only while the core draws no frame.
2. **Cheaper turned rows** (kept): `triangle::raster_rows` tested every
   pixel of a row's span; the pixels the row bounds give as inside for
   sure are no longer tested (the same rows bit for bit, a test compares
   both on 3,000 random turned images). A Hypermax-like 640x480 picture
   turned at 960x540: 148 to 244 ns a row on the PC, 57 to 85 after.
3. **Uploads off the motion frames** (tried, not kept): the texture
   loader wrote a file's decode kept whole into the core's memory as it
   decoded it, keyed by the file, so that the neighbours Batocera's
   `preloadExtraNeighbours` queues were resident before a motion frame
   drew them. The writes land at any time, the screen at rest included
   (a 1080p page scanned out): one run counted a 356-line underrun, and
   the frame rates gained with it stayed within the runs' spread.
4. **The half-size copies for the core** (tried, not kept): a raster
   frame of a long motion built the motion's copies as a half-size frame
   of the CPU's does (`motion_mips`), and the core sampled them as their
   own textures (bit-exact by construction: the same `with_quad`
   choice). Hypermax's 1920x1080 background is then read at one texel a
   pixel; but building a 1080p copy takes 50 to 80 ms of the main thread
   inside the motion, which the overlap no longer hides behind the core
   (carbon-batocera's held carousel: 12.3, 15.8 and 17.9 fps with it,
   16.8 to 23.2 without).

Steps 3 and 4 together, with 1 and 2 (the runs `all`), against 1 and 2
alone on Hypermax-Plus-PixN: 15.8, 12.5, 14.7, 12.7, 12.2 fps against
13.8, 13.8, 11.9, 11.4, 11.3: about 5 % more, within the spread between
sessions (the same variant gave 13.8 and 11.4 hours apart), with the
underrun above. The patch is kept aside, not merged.

## Hypermax-Plus-PixN, the held carousel

Main's binary at the P3 merge (control) against the steps, in three
sessions of the day (each variant once per session, three interleaved
rounds in the third):

| Variant | fps | work p50 ms (main thread + the core's wait) | underrun lines in the run |
|---|---|---|---|
| control (P3) | 8.6, 7.6, 9.8, 8.8, 10.5, 9.4, 9.6 | 77 to 116 | 0 |
| overlap | 12.9, 14.3 | 50, 53 | 30 (uploads beside the core), 0 |
| overlap + rows | 13.8, 13.8, 11.9, 11.4, 11.3 | 49 to 67 | 41 (uploads beside), 4, 1, 3, 1 |

**+35 % on average** (9.2 -> 12.4 fps): the frames are now the main
thread's (about 50 ms: the view's update, the list, the translation and
the uploads), the core's 43 ms hidden behind them. What is left is the
CPU's: a frame of Hypermax's carousel costs its main thread about 50 ms
whatever draws it.

## The 8 themes, steps 1 and 2 against the control

The final binary (steps 1 and 2 on main `d0ce673b`) and the control,
theme after theme in one session (the held carousel; NeoGeo has no
carousel motion):

| Theme | fps, control | fps, P5 | underrun lines, control | underrun lines, P5 |
|---|---|---|---|---|
| carbon | 43.2 | **58.4** | 0 | 0 |
| carbon-2021 | 41.0 | **58.3** | 16 | 0 |
| art-book-next | 19.5 | **31.6** | 41 | 43 |
| carbon-batocera | 15.1 | 16.8 | 0 | **54** |
| knulli | 32.1 | 30.4 | 0 | 1 |
| Alekfull-ARTFLIX | 21.6 | 21.4 | 0 | 0 |
| Hypermax-Plus-PixN | 9.8 | 11.9 | 3 | **30** |

* **Where the core's drawing was the larger part, the frames reach the
  refresh's grid**: carbon and carbon-2021 at 58 fps (the held carousel's
  every refresh but a few), art-book-next from three refreshes a frame
  to two (19.5 -> 31.6 fps).
* **carbon-batocera stays on its grid of three refreshes**: its main
  thread's frame (the view's update, the list, the translation: about
  35 ms between two tables) is above two refreshes with the pacer's
  margin, whatever the core does; the overlap shortens its work, not its
  pace.
* **knulli and Alekfull-ARTFLIX**: their held carousels are mostly
  frames of the CPU's (a gradient, the video key, no half-size frame):
  unchanged.

## Underruns with the overlap: the cause and the core's fix

With the overlap the scanout misses lines more often than with P3: the
control counts none in nearly every run (2 events in 14 control runs
outside art-book-next, 16 and 3 lines), the overlap's runs one or a few
lines in most runs and, now and then, an event of 23 to 130 lines
(carbon-batocera 54 and 130, Hypermax-Plus-PixN 23, 104 and 122,
carbon-2021 24 at a run's start). Looked for on 2026-12-08 and 09
(runs `p5f` to `p5h`, `mstraster upload`, `flipload`; the menu core's
branch `raster-p5`):

* **Not the uploads' rate, nor the core's.** `mstraster upload` writes
  at 52 to 67 MB/s through `/dev/mem`, as MiSTerStation uploads its
  textures, beside the half-size page and beside a 1080p page: no line
  lost. The core's frames beside uploads or `memcpy` (`load`), and
  MiSTerStation's overlapped pattern itself (`flipload`: two half-size
  pages switched each frame, the next frame kicked once the table
  applied, uploads beside, a 1080p video plane under the page): no line
  lost either. A rate cap under the half-size page (8: 533 MB/s a port)
  keeps the lines and costs the gain (section above).
* **Pacing the uploads costs the gain.** In MiSTerStation, uploads in
  pieces of 16 KiB every 300 us (about 23 MB/s) lost no line in four
  runs but put Hypermax-Plus-PixN at 8.1 and 9.1 fps (the control 9.2
  and 9.3, the overlap 12.5 and 14.0): the uploads lie on the main
  thread's path. Pieces of 64 KiB every 500 us: 2 and 3 lines, 10.0 and
  10.2 fps. Not kept. Holding the core's start 2.5 ms after the flip:
  the same events (107 lines in one run). Not kept.
* **A motion's first frame** (kept, `fa71ae4b`): several big events came
  in the frame that follows a full-size frame, the core drawing the
  motion's first frame under the 1080p page (the rate cap's) while the
  main thread built the next one. That frame is now finished at once, as
  before the overlap. It did not remove the others: in the 8-theme
  check that followed (runs `p5h`, interrupted after 10 of 16 runs of
  each binary) carbon-batocera lost 130 lines in one event during its
  held carousel, in a frame whose next one came 130 ms later (the main
  thread busy elsewhere, the core idle), carbon-2021 24 at a run's
  start, Hypermax-Plus-PixN 3; the control none. The criterion (no worse
  than the control) is not met.

What triggers them was still not known then: the frame log only counts
the lines between two of the core's frames; the events fall in long gaps
of the main thread as well as in its uploads, with the core idle.

### The core's underrun events (core 2.2)

The 2.2 menu core records each run of late lines as an event (the menu
core's branch `raster-p5`, its ABI's status block from 0x128): its
first line and length, the layers it showed and the late ones, the
frame, the line being fetched and the fetch state at its first line,
each DDR port's longest wait for read data since the last line on time
(133.33 MHz clocks: clocks with data owed, or a read command waiting,
and none arriving), whether the UI layer was magnified (the half-size
page) and whether the rasterizer drew. The last four stay in the status
block with their count, written once per frame. The core cannot see the
HPS's own writes: MiSTerStation's `perf-stats` builds note theirs
(`perf_stats::DdrWrite`: the textures, the pages and their rows drawn
ahead, the pictures, the video frames, the backgrounds, the frames
copied to the framebuffer) and log each event with the writes around
it, at a time estimated from the status reads (`frame_clock`: each
frame's earliest read, 1080p60's lines). The bench checks the events
under a stalled port (their lines are the counter's, the wait as long as
the stall); the model's tests check the layout.

The 2.2 build meets every clock at seed 3 (`clk_mem` +0.037 ns, the
HDMI clock +0.488 ns, holds +0.228 ns and up): 19,368 ALMs (46 %, 329
more than 2.1), 492 of 553 RAM blocks and 97 of 112 DSP blocks (both
unchanged).

**On the board** (2026-12-09, first without the theme resources beside
the binary, see below; runs `p5ev`, `p5ew`: carbon-batocera,
carbon-2021 and Hypermax-Plus-PixN, five interleaved rounds of the
control, main's binary at the P3 merge, and of the event build, both on
the 2.2 core):

* **No big event came back** in 15 runs of the event build: carbon-2021
  lost no line, carbon-batocera one line in one run, Hypermax-Plus-PixN
  1 to 4 lines in each run; the control lost 0 to 7 lines on
  Hypermax-Plus-PixN (2, 3 and 7 in three runs of five) and none
  elsewhere.
* **Hypermax-Plus-PixN's lines are all alike**, in both binaries: one
  line, its video late (the UI and the video shown), the UI page at half
  size, the rasterizer drawing, the line after it being fetched (the
  fetcher one line ahead instead of three), and the core's port waiting
  at most 133 to 453 clocks (1 to 3.4 us) for its data: no stall of the
  memory, a fetcher that fell behind while the rasterizer took the
  port's turns between the scanout's bursts. No write of the CPU's
  around them.
* **carbon-batocera's line**: layer 2 late (the UI, the background and
  layer 2 shown), the half page, the rasterizer drawing, the fetcher
  three lines ahead, the second port's waits short (88 clocks): layer
  2's fetcher, the background's leftovers on the second port, behind the
  rasterizer's texel reads there.

* **The 8 themes** (runs `p5ex`, two interleaved rounds, the same
  core): the control lost 2 lines outside art-book-next, the overlap 13,
  all of the kind above (Hypermax-Plus-PixN 2 and 8, carbon 1, knulli 2);
  art-book-next 26 and 73 (control), 28 and 25 (overlap), its events 2
  to 14 lines long, the same kind again: the criterion was not met.
* **The theme resources** were missing beside the agent's binary for
  all these runs (the default fonts and icons not found: every
  default-font text skipped, about 1,100 error lines a second written
  to the SD card). With them (runs `p5rd`: carbon-batocera,
  Hypermax-Plus-PixN, carbon-2021, two rounds, and the other themes
  once): the control lost 1 line, the overlap 11 (Hypermax-Plus-PixN
  5, 4 and 2), art-book-next 3, every event of the same kind. No event of
  23 to 130 lines came back in about 50 runs of the overlap on the 2.2
  core, with or without the resources.

**The cause**: the compositor's commands on a port wait behind the
rasterizer's bursts (the arbiter gives it the port whenever the
scanout presents nothing, and the compositor waits for one burst of the
rasterizer's at most, each time); while the rasterizer draws, enough of
those waits in a row put a fetcher a line behind and the line comes
late. The control's core draws less often while the scanout runs (its
frames are not overlapped), hence its fewer lines; art-book-next, with a
video under the half page, has them in both binaries.

**The fix, in the core** (menu core `d62f95a`, still core 2.2, no ABI
change): each port's fetchers report when they are less than 2 output
lines ahead of the display with lines left to fetch, and the arbiter
gives the rasterizer no new command on that port meanwhile. In the
bench a port is short of lines 0.1 to 0.2 % of the clocks in most
scenes (up to 17 % with a background shrunk 3x). The build meets every
clock at seed 3 (`clk_mem` +0.158 ns): 19,514 ALMs, 492 RAM blocks, 97
DSP blocks. MiSTerStation changes nothing for it.

**On the board with the fix** (the 8 themes, two interleaved rounds of
the control and the overlap on the fixed core):

| Runs | Control's lines (outside art-book-next) | Overlap's lines | art-book-next (control / overlap) |
|---|---|---|---|
| without the resources (`p5et`) | 0 | 0 | 0, 0 / 1, 0 |
| with the resources (`p5rh`) | 0 | 0 | 0, 0 / 0, 0 |
| the overlap once more on 6 themes (`p5rh-ev-3`) | | 0 | 0 |

The criterion (no worse than the control) is met, and art-book-next's
underruns, there since P2, are gone in both binaries. The overlap's fps
with the fix against without it, the same day with the resources (mean
of the runs, 1 to 3 a theme): carbon 60.1 / 60.0, carbon-2021 60.0 /
59.7, Hypermax-Plus-PixN 13.4 / 13.4, Alekfull-ARTFLIX 23.4 / 21.4,
art-book-next 28.9 / 29.6 (-2 %), knulli 29.4 / 30.6 (-4 %),
carbon-batocera 23.1 / 25.0 (-8 %, its runs 20.7 to 27.2 either way;
-4 % with the two runs each made without the resources added), NeoGeo
with no motion frame measured. The control's fps unchanged.

## NeoGeo's bimodal runs: the rasterizer hung by two band ends in a row

The campaign of 2026-12-10 (1920x1080, the 2.2 core with its hold of
the rasterizer, NeoGeo's carousel held with Down, `perf-stats` builds)
gave NeoGeo two modes with main's binary at `bf03d455`[^bimodal]:

| Binary | Held carousel, fps (one run each) |
|---|---|
| control (`36071eba`, before P5) | 54.3, 51.2, 38.6, 54.1 |
| main (`bf03d455`) | 56.4, **19.6**, 55.5, **17.6** |

* **What the slow runs are.** A frame's wait for the core ended at its
  250 ms limit ("the rasterizer did not answer, frames back to the
  CPU"), and the rasterizer was given up for the session: every later
  motion frame was the CPU's, at half size, on the grid of three
  refreshes (interval p50 50 ms). The main thread's own CPU stayed
  about 3 ms a frame; the process's 25 ms were the CPU's draw on the
  renderer's two threads; `frame_us`, `swap_us` and the translation's
  timers near 0 because no frame was translated any more. Not the
  pacer, the overlap's pages or another thread (no thread of the
  process ran during the wait; the Sinden driver runs in every run).
* **A hang of the core, not a late frame.** Diagnostic builds waited
  3 s more: the core never reported the frame, its status unchanged
  while the scanout ran (its frame counter +186, no underrun); the same
  control block written again under a new sequence, twice, got no
  answer either; the frame's 25 quads, dumped, were ordinary. Each hang
  (2 of the 4 campaign runs, 2 of 10 diagnostic runs, `p5rh-ev-2` of
  2026-12-09) came in the frame kicked right after the frame's texture
  uploads, in the carousel or the transition into the game list: 4 of
  the 226 frames translated with uploads that day, none of the 1,935
  without. A pause of 200 us between the uploads and the kick (branch
  `neogeo-bimodal-pause`) saw no hang in 7 runs: a change of timing,
  not a cause; not kept.
* **The cause, in the core.** A core build exposing the rasterizer's
  state in the status block (words 0x170 - 0x17F, a diagnostic build
  only) caught one hang on the board: the control in its draw state,
  the sequencer done with the frame, the write-out idle with nothing
  pending, the pixel pipeline holding the frame's end, waiting for band
  copy 0, which was marked busy. The pipeline ends a band (`mark`) once
  it has drained and the next copy is free; the write-out takes a band
  a clock after its `band_done`, and a `band_done` blocks that start.
  Two band ends on consecutive clocks, the second an empty band's (no
  pixel to wait for), left the write-out with the second band only: the
  first band's copy stayed busy for good. NeoGeo's frames have empty
  bands at the bottom (rows 464 to 539 had no quad in the frame dumped);
  it happens when the last full band takes longer to draw than the band
  before it to write out (the write-out then idle), as after uploads
  (new texture rows to fetch). The raster bench, given frames with empty
  bands after full ones, stopped on every one of them; the themes that
  cover the whole frame (backgrounds) never meet it.
* **The fix, in the core** (the menu core's branch `raster-hang`): a
  band's end waits for the clock after a `band_done`. Two safety nets
  came with it: the routing FIFO of `mst_rast_arb` keeps room for the
  port's masters (the rasterizer's own bursts in flight bounded: on
  ram2 its fetcher and AFFINE tiles kept up to 12 beside the picture
  layers' 7, over the FIFO's 16 under long latencies), and a watchdog
  stops a frame that makes no progress for 126 ms and reports it (state
  bit 1) instead of holding the rasterizer.
* **MiSTerStation's recovery**: a frame the core does not report within
  250 ms now puts the motion frames back on the CPU only until the core
  answers a probe again (1 s later, then at doubling intervals up to
  60 s), and a frame the core's watchdog stopped is not shown, the
  rasterizer kept.

**On the board** (same evening, NeoGeo's held carousel with Down, each
run's 7 phases; the core's fix as built, `ng-core` runs):

| Core, binary | Runs | Held carousel, fps | Runs with the rasterizer lost |
|---|---|---|---|
| 2.2 + hold, control `36071eba` | 4 | 54.3, 51.2, 38.6, 54.1 | 0 |
| 2.2 + hold, main `bf03d455` | 7 | 56.4, **19.6**, 55.5, **17.6**, 54.5, 57.5, 56.1 | 2 |
| 2.2 + hold, main with the diagnostics | 10 | 52.2 to 58.9 (one hung at the motion's start) | 2 |
| the diagnostic core, the same binary | 6 | 55.8 to 58.9 (one hung at the motion's start) | 1 |
| **the fixed core**, main `bf03d455` | 8 | 53.3, 58.0, 59.0, 57.3, 57.2, 57.8, 56.5, 51.2 | **0** |

* No hang in the fixed core's 8 runs (110 frames kicked after their
  uploads, none lost; no underrun line in any phase); the carousel at
  56.3 fps on average, main's fast runs' 56.0 on the old core: the fix
  costs nothing measurable.
* **The frame itself, without MiSTerStation** (`mstraster run
  empty-tail`, the model's scene of eight solid layers over rows 0 - 99
  and empty bands below): the old core hung on its first frame (no
  status after 3 s); the fixed one drew 3,000 of them, every CRC the
  model's, 7.85 ms each, no underrun, then `random` (300 frames),
  `batocera` (300, 16.0 ms) and `turned-random` (200), every CRC the
  model's, no underrun.

* **The branch's binary** (the recovery and the watchdog's state; the
  fixed core): NeoGeo 57.6 and 55.8 fps, no frame lost, no probe needed.
* **The other themes** on the fixed core with main's binary, against
  main's on the old core the same day (`cam-bf-1`, `cam-bf-2`): carbon
  60.0 (60.0, 60.0), art-book-next 31.1 (31.2, 27.3; its 2 underrun
  lines in the carousel as in `cam-bf-1`), knulli 28.8 (24.1, 28.1; 2
  underrun lines before the run's first phase, at the start, none
  during it): unchanged.
* **What remains**: the watchdog and MiSTerStation's probes are safety
  nets that no run needed; the core's bench, with a busy port 70 % of
  the time, read gaps 40 % and a 3,000-clock latency, draws turned
  frames slower than its 60 M clock limit (exact, not stopped).

[^p0]: The rasterizer prototype P0
[^p1]: Board frame logs of MiSTerStation's motion frames
[^fpga-notes-p1]: MiSTer FPGA compositor porting notes: the rasterizer's motion frames
[^p2]: The rasterizer's rate cap on the board and the menu core's P2 build
[^p4]: The 2.0 core without the sprite layer, and the rasterizer's turned triangles
[^p5]: The core's frames overlapped with the next one's translation: board runs and sessions
[^bimodal]: NeoGeo's bimodal runs: the rasterizer hung by two band ends in a row
[^m4k]: m4k-system
[^layers]: A layered composition in the MiSTer's FPGA
[^bgl]: A background layer composed by the MiSTer's FPGA
[^study]: FPGA acceleration on the DE10-Nano
[^decisions]: Owner's decisions
[^fpga-notes]: MiSTer FPGA compositor porting notes
[^backend-notes]: Native platform backend notes
[^sw]: The software renderer
[^affine]: The software renderer's affine stepping
[^census]: The layer census
[^board]: Board frame logs and dumps
[^design]: MiSTerStation menu core design
[^abi]: MiSTerStation menu core: compositor descriptor ABI 1.6
[^layer2]: MiSTerStation menu core, branch layer2
[^sysmem]: MiSTerStation menu core: sys/sysmem.sv
[^main]: Main_MiSTer shmem.cpp and video.cpp
[^cv]: Intel Cyclone V device handbook
