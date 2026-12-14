---
type: Research Report
title: "The main thread's motion frame on the DE10-Nano"
description: "Where the main thread's time goes in a held carousel's motion frame once the menu core's rasterizer draws it (Hypermax-Plus-PixN, carbon-batocera, art-book-next at 1920x1080): the frame log's step timers, the steps' costs, what was changed (the uploads after the translation, the help bar kept, the decoded images' texels made on the loader thread, the turned rows' ends tested once, the glowing texts' coverage kept, a video's pictures converted at the half-size frames' size, the carousel's pictures made resident in the core's memory ahead, the motion kept through a held direction's pauses, the unchanged rasterized frames left undrawn, the uploads written through a write-combined window, a held carousel's step bursts kept from holding the pacer on two refreshes, the video layer's pictures shown by the decoder thread at their time, the layers under small animated areas cached, the infinite storyboards stepped every second refresh, the frames that change nothing ended on a refresh, a turned video's pictures converted in two passes and handed to its texture without a copy, the rasterizer's frames drawn in part) and their board measurements, the first round's runs without the bundled resources, the pacer after a slow step and what holds Alekfull-ARTFLIX on three refreshes, where its video's pictures were lost (taken once per loop of the UI), what its still view repaints and why it came every 45 to 50 ms, where Hypermax-Plus-PixN's turned video's pictures spent their time (the decoder's conversion, the UI's copy, the turned rows, the core's whole frames), what was tried and what is left."
tags: [research, performance, mister, de10-nano, rasterizer, main-thread, carousel, help, textures, video, uploads, half-size, pacing]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-14T21:00:00Z }
sources:
  - { id: raster, resource: mister-fpga-rasterizer.md, title: "A textured-quad rasterizer in the MiSTer's FPGA (sections 11 and 12: the turned triangles, the overlap of the core's frame with the next one's)" }
  - { id: runs, resource: "board campaign notes of 2026-12-08 to 10 (not published: runs cpu-a1, cpu-probe1, cpu-k1, cpu-k2, cpu-f1, hv-ctl, hv-hv1 on the DE10-Nano; MiSTerStation's branches cpu-frame on raster-p5 and hv-video)", title: "The main thread's motion frames: board runs" }
  - { id: perf, resource: ../../src/core/perf_stats.rs, title: "The frame log (perf-stats): the main thread's steps (Phase)" }
  - { id: help, resource: ../porting/core-components-base.md, title: "Base components porting notes: the help bar kept" }
  - { id: resources, resource: ../porting/core-resources.md, title: "Core resources porting notes: a decoded image's texels made on the loader thread" }
  - { id: video, resource: ../porting/core-video.md, title: "Video porting notes: half-size motion frames (MiSTer)" }
  - { id: theme, resource: "Hypermax-Plus-PixN's Menu-01.xml (the board's sweep copy, read only)", title: "Hypermax-Plus-PixN: the system view's backgroundvideo" }
  - { id: fast, resource: ../porting/mister-fpga.md, title: "Compositor porting notes: fast uploads (the rasterizer's memory write-combined through MiSTer_fb)" }
  - { id: runs7, resource: "board campaign notes of 2026-12-10 and 11 (not published: runs fu-ctl-n1, fu-1-n1, fu-ctl-n2, fu-1-n2 on the DE10-Nano; MiSTerStation's branch fast-uploads, the menu core misterstation-menu-ng-fix1.rbf; the micro-benchmarks wcbench and rastress)", title: "Write-combined uploads: board runs" }
  - { id: runs4, resource: "board campaign notes of 2026-12-10 (not published: runs cb-probe1, cb-probe2, cb-c, cb-d, cb-e, cb-f on the DE10-Nano; MiSTerStation's branch cb-uploads, the menu core misterstation-menu-tight.rbf)", title: "The pictures' uploads ahead: board runs" }
  - { id: runs6, resource: "board campaign notes of 2026-12-10 (not published: runs me-ctl, me-a, me-ctlc, me-c, me-ctld, me-d on the DE10-Nano with the 2.2 menu core's tight build; MiSTerStation's branch motion-end on main bf03d455, whose binary is the control)", title: "The ends of a held motion: board runs" }
  - { id: half, resource: ../porting/backend-native.md, title: "Native backend porting notes: half-size motion frames, a held direction" }
  - { id: pacing, resource: ../porting/mister-fpga.md, title: "Compositor porting notes: even frame pacing (P1080-5), held carousel steps" }
  - { id: runs9, resource: "board campaign notes of 2026-12-11 and 12 (not published: runs vcad-diag-1, vcad-fix1-1, vc-ctl-1, vc-ctl-2, vc-fix-1, vc-fix-2, vc-off-1, vc-off-2 on the DE10-Nano, the menu core misterstation-menu-ng-fix1.rbf, the converted videos' home; MiSTerStation's branch on main 0c075afc, whose binary is the control)", title: "A video's pictures and the UI's loop: board runs" }
  - { id: video9, resource: ../porting/mister-fpga.md, title: "Compositor porting notes: buffers and pictures, the pictures shown by the decoder thread" }
  - { id: runs10, resource: "board campaign notes of 2026-12-12 and 13 (not published: runs tr-cen-ctl (census), tr-dump-ctl (per-command dump), tr-gdb-ctl (gdb sampling of a profiling build), tr-new-0, tr-ctl-1, tr-ctl-2, tr-new-1, tr-new-2, tr-noref-1, tr2-ctl-1, tr2-ctl-2, tr2-new-1, tr2-new-2 on the DE10-Nano, the menu core misterstation-menu-ng-fix1.rbf, the converted videos' home; MiSTerStation's branch on main ed5fde84, whose binary is the control; Alekfull-ARTFLIX's systemview/6A.xml read on the board)", title: "Alekfull-ARTFLIX's still view: board runs" }
  - { id: runs10b, resource: "board campaign notes of 2026-12-13 (not published: runs tr3-ctl-1 to 4, tr3-new-1 to 4 on the DE10-Nano, the menu core misterstation-menu-ng-fix1.rbf, the converted videos' home)", title: "The final build of the tenth round: board runs" }
  - { id: final, resource: "board campaign notes of 2026-12-14 (not published: runs final-1 to 3 on the DE10-Nano, main 598ace49, the menu core misterstation-menu-ng-fix1.rbf, the converted videos' home, eight themes)", title: "The closing reference: board runs" }
  - { id: runs11b, resource: "board campaign notes of 2026-12-14 (not published: runs tw-ctl-1 to 3, tw-new-1 to 3 on the DE10-Nano, the menu core misterstation-menu-ng-fix1.rbf, the converted videos' home)", title: "Hypermax-Plus-PixN's turned video: the confirmation against main" }
  - { id: runs11, resource: "board campaign notes of 2026-12-13 (not published: runs tv-diag-1, tv-try-1 to 6, tv-ctl-1 to 3, tv-new-1 to 3 on the DE10-Nano, the menu core misterstation-menu-ng-fix1.rbf, the converted videos' home; the control is main 6ce40ad0 with the perf-video counters alone; bench_decode on the board with a 640x480 MPEG-2 snap of the converted home)", title: "Hypermax-Plus-PixN's turned video: board runs" }
  - { id: video11, resource: ../porting/core-video.md, title: "Video porting notes: two passes, the rounded corners on the renderer's texels, the perf-video counters" }
  - { id: runs8, resource: "board campaign notes of 2026-12-11 (not published: runs axc-1, axc-2, axo-1, axo-2, ax-ctl-1, ax-ctl-2, pc-ctl-1, pc-new-1, pf-ctl-1, pf-ctl-2, pf-new-1, pf-new-2 on the DE10-Nano, the menu core misterstation-menu-ng-fix1.rbf; MiSTerStation's branch pacer on main e68ffb94, whose binary is the control)", title: "The pacer's three refreshes: board runs" }
---

# The main thread's motion frame on the DE10-Nano

Since the menu core's rasterizer draws a motion's half-size frames and
draws frame N while the main thread builds frame N + 1 (the
rasterizer study's section 12)[^raster], a held carousel's frame rate
is set by the larger of the core's drawing and the main thread's work.
This study measures the main thread's work, step by step, on three
themes, and cuts what is generic.

## Method

* **The steps' timers** (`perf-stats` builds, `MISTERSTATION_PERF_TIMERS`):
  the frame log's lines gained the main thread's steps
  (`perf_stats::Phase`)[^perf], wall-clock time and the thread's own
  allocations: `update` (`Window::update`), `render` (`Window::render`,
  the components' draw calls), `swap` (`Renderer::swapBuffers` to the
  frame log's line) and, inside it, the rasterized frame's `halve`,
  `translate` (of which `rows`, the turned triangles' rows, and `upload`,
  the textures made resident in the core's memory, waits for the core
  included) and `present` (the frame before waited for, the list packed
  and kicked). The thread's CPU time per frame was already logged.
* **Probes** (temporary, not kept): the same timers around the cursor
  change's parts (the help bar, the media listings, the playlist, the
  extras' bindings and activation, the info text) and around texture
  creation and the components' `render`.
* **Board runs**: the P1 harness's sweep home at 1920x1080 on the 2.1
  core (`05c9002`), idle then Right held 2.4 s; the figures are the
  held carousel's last 1.3 s (fan.py's window), the steps' medians per
  presented frame. Control: raster-p5's tip (`d6915331`) with the
  timers' commit alone; the candidate: the branch's tip. The runs of a
  theme interleaved (control, candidate, candidate, control), on the
  same day[^runs].
* **Switches** (`perf-stats` builds, `MISTERSTATION_PERF_OFF=a,b`): each
  round's change could be turned off in the same binary for the board's
  comparisons. Once the performance chapter closed (2026-12-14) the
  switches of the comparisons done were removed (`defer`, `help`,
  `video-half`, `idle`, `ahead`, `first`, `overlap`, `rows`,
  `small-layers`, `video-direct`, `video-two-pass`, `raster-area`, and
  `MISTERSTATION_PERF_BAND_PIXELS`); the rounds below name them as the
  runs used them. `refresh` stays, its bound still to be measured
  ("Left"), as do the knobs the tools and the open measurements use
  (`MISTERSTATION_PERF_RASTER`, `_RASTER_PACE`, `_FAST`, `_RUNG`,
  `_PARALLEL_PIXELS`, `_PAGES`, `_PAGE_ABI`, `_PAGE_SLOTS`).

## Where the time goes (control)

| Theme | fps | interval | main thread CPU | update | render | swap | of which rows | upload (waits included) | present |
|---|---|---|---|---|---|---|---|---|---|
| Hypermax-Plus-PixN | 11.2, 10.9 | 92 ms | 55 ms | 0.2 | 11-16 | 74-77 | 21-27 | 47 | 3 |
| carbon-batocera | 20.5, 21.7 | 38-50 ms | 18-19 ms | 0.2 (steps: 23-30) | 5-11 | 24-26 | 0 | 3-6 | 5-18 |
| art-book-next | 30.5, 30.4 | 33 ms | 6 ms | 0.2 (steps: 15-34) | 0.5 | 27-29 | 0 | 0 | 25-28 |

(ms, medians of the presented frames; "steps": the frames where the
carousel moves to the next system, about every 150 to 250 ms.)

* **art-book-next** is the core's: the main thread works 6 ms a frame
  and waits for the core's previous frame in `present` (25 to 28 ms),
  on the grid of two refreshes. Its carousel steps cost 15 to 34 ms of
  `update`, beside the core's drawing.
* **carbon-batocera**: most frames cost the main thread 3 to 5 ms and
  wait for the core (about 30 ms a frame, at the edge of two
  refreshes); the carousel's steps cost 40 to 250 ms: `update` 12 to 36
  ms (the help bar: 12 to 30 ms and 3,766 allocations; the extras'
  activation and bindings 1 to 6 ms), `render` 40 to 115 ms (the new
  system's 1920 x 1080 picture made into a texture: 40 to 75 ms) and
  the uploads to the core's memory (an 8 MB picture at 98 MB/s, waiting
  for the core first: up to 190 ms).
* **Hypermax-Plus-PixN**: both cores are busy (99 % and 92 to 98 %; the
  process 1.4 cores: its video decoder besides the main thread). Every
  frame uploads a 640 x 480 texture (1.2 MB, about 12 ms of uncached
  writes), the video's new frame, after waiting for the core's previous
  frame; the turned triangles' rows (about 4,550 a frame) cost 13 to 27
  ms, `render` about 10 ms.

## Changes kept

| Change | Commit | What it does |
|---|---|---|
| The uploads after the translation | `c5cdb9a7` | `raster::translate` looks the textures up and gives a missing one a place holder at address 0 (its level remembered, `Deferred`); once the frame is translated, the missing ones are uploaded in the order they came (the uploads wait for the core as before) and their quads pointed at them. The translation runs beside the core's drawing instead of waiting at the frame's first missing texture; a texture uploaded early no longer evicts one the same frame looks up later. The same quads, rows and uploads (a test compares both orders). `MISTERSTATION_PERF_OFF=defer`: the old order |
| The help bar kept | `5d1c36a1` | `HelpComponent::show`: a bar that would be laid out as the one shown is kept[^help] |
| A decoded image's texels made on the loader thread | `1fab3fbd` | `RamPixels::Texels`: the conversion to `0xAARRGGBB` done where the image is decoded, the upload hands the texels over[^resources] |

The board, interleaved, the same day (a second pair of carbon-batocera and a third Hypermax-Plus-PixN run each an hour later)[^runs]:

| Theme | fps, control | fps, candidate | main thread CPU p50 | carousel steps' update | worst render | underrun lines (control / candidate) |
|---|---|---|---|---|---|---|
| carbon-batocera | 20.5, 21.7, 23.1, 21.3 (21.7) | **30.8, 26.6, 33.9, 23.5 (28.7)** | 19.0, 17.9 -> 11.2, 11.3 ms (first pair) | 22.8 -> 9.5 ms | 110 -> 44 ms | 0, 16, 9, 0 / 17, 0, 0, 0 |
| carbon-batocera, candidate with `defer` off | | 24.1, 24.0 | 9.5 ms | 11.2 ms | 64 ms | 0, 33 |
| Hypermax-Plus-PixN | 11.2, 10.9, 15.1 (12.4) | 11.9, 13.6, 12.3 (12.6) | 55.6, 54.8 -> 39.8, 37.2 ms (first pair) | (no step) | | 2, 1, 4 / 4, 1, 4 |
| art-book-next | 30.5, 30.4 | 30.0, 31.2 | 6.2, 5.6 -> 5.2, 6.0 ms | 24.0 -> 9.8 ms | | 61, 29 / 8, 26 |

* **carbon-batocera reaches the grid of two refreshes**: its median
  interval is 33 ms in the first pair's candidate runs (38 and 50 in the control's),
  the frames above it the carousel's steps. Of the 7 fps gained on
  average, the help bar and the texels give about 2.5 (the candidate
  with `defer` off: 24.0 and 24.1), the uploads after the translation
  the rest.
* **Hypermax-Plus-PixN: within its spread** (12.4 against 12.6 fps on
  average, 10.9 to 15.1 a run): the first pair's main-thread CPU fell
  (55 -> 38 ms a frame) but the board's two cores stay saturated (the
  process takes 1.4 cores: its video decoder), so the frame rate follows
  the board's load more than the main thread's; its turned rows and its
  video frames' uploads are what is left.
* **art-book-next** is the core's at 30 fps: its steps' update falls from
  24 to 10 ms, hidden behind the core.
* **Underruns**: no worse than the control's (the same spread, 0 to 61
  lines a run in both).

On the previous base (raster-p5's `273d12fe`, before its first frame's
fix) the uploads after the translation alone were neutral on
Hypermax-Plus-PixN (13.7 and 13.1 fps against 13.5 and 13.2): with the
first frame finished at once, the order of the uploads matters more.

## Tried, not kept

* **The rows' crossings by multiply-adds** (`RowBounds`): where an
  edge crosses a row is linear in the row; taken with a multiply-add and
  an integer floor instead of a division and the C library's `floor` per
  edge and row (well inside the pixel of padding the bounds keep, so the
  same rows and pixels: a test compared them on 4,000 random turned
  images, and the bench's rows hash is the same), the bench
  `raster/rows` (Hypermax's turned layers, 4,530 rows a frame) went from
  190 to 205 ns to 182 ns a row on the PC: some 5 to 10 %, about 1 to 2
  ms of Hypermax-Plus-PixN's 37 to 40 ms of main-thread CPU, below its
  runs' spread (11.9 to 13.6 fps). Not kept; the rows' cost is in their
  ends' pixel tests (below).

## Second round: the bundled resources, the rows' ends

**The first round's runs had no bundled resources.** The board's test
folders (this study's and the rasterizer's, `raster-p2`) held the
binaries and the core but no `resources/` folder beside them, where the
built-in `:/` resources are looked up (the default fonts, the help bar's
icons). Every text drawn with the default font then looked its glyphs up
in vain, logging an error per character (about 1,100 lines a second in
art-book-next's held carousel): the help bar's and the info text's
layouts (12 to 30 ms and 3 to 12 ms a carousel step) were mostly those
errors' formatting and writes, and those texts were not drawn (`render`
lighter). The relative comparisons of the first round (control and
candidate in the same folder) hold; their absolute figures do not.
`resources/` (a copy of `main6c`'s) is now beside the binaries.

With the resources (the candidate of the first round, `MISTERSTATION_PERF_OFF=help`
for the help bar's own share, two runs each, interleaved)[^runs]:

| Theme | fps | carousel step's update | `render` p50 | the help bar kept, then laid out each step |
|---|---|---|---|---|
| carbon-batocera | 23.3, 24.9 | 3 to 5 ms (bindings 0.5 to 2.4, help 0.3 to 2.6, activation 0.1 to 0.5) | 11.8 ms | 24.1 against 24.9 fps: within the spread |
| art-book-next | 30.0, 30.0 | 3 to 6 ms (help 0.1 to 1.4, bindings 0.4, info text 0.1 to 0.3) | 0.7 ms | 30.0 against 29.9 fps |

* **The carousel step's update is 3 to 6 ms**, beside the core's
  drawing in both themes: what is left of it (the bound extras' texts
  laid out again, 0.4 to 2.4 ms; the first visit of a system's media
  folders, a thread started once, up to 0.7 ms) is below any frame rate
  measurable here; not changed.
* **carbon-batocera's `render` is 11.8 ms a frame** with its texts
  drawn (3.4 without the resources): the next lever there, to look at.
* The help bar kept still saves its layout (a step's update 14.9 -> 10.8
  ms on average in carbon-batocera), within the frame rate's spread.

**The turned rows' ends** (`5a71ec67`, MiSTer's rasterizer's rows only):
each pixel near a row's end is tested once (the first one taken, then
every one up to the pixels inside for sure, which were tested twice),
and the pixels inside for sure come from where each edge's `λ - margin`
crosses the row, a multiply-add without the pixel of padding
(`RowBounds::inside_tight`); the CPU's own turned images keep the padded
bounds (with the tight ones its bench took 20 % more instructions). The
same rows bit for bit (the 3,000-image test now against every pixel of
the box tested; a 4,000-image test against the padded divisions, nearly
flat and clipped images included; the replay against the CPU's pixels;
the bench's rows hash unchanged). `raster/rows` (Hypermax's turned
layers, 4,530 rows a frame): 5,341,984 -> 3,735,692 ARMv7 instructions
a frame under qemu-arm (-30 %; `triangles`, the CPU's draw, unchanged at
36.2 M). On the board, Hypermax-Plus-PixN's
held carousel (three runs against two, interleaved, with the resources
missing): the rows' step 19.2 -> 15.0 ms a frame (p50), the frame rate
13.1 against 13.5 fps, within its spread (the board's two cores stay
saturated).

**`bench_triangles`** failed on origin/main and since the assertion came
(`acb92794`, the stepped texel coordinates): its scene's magnified
character is sampled nearest from random texels, where the stepping's
1/256-texel difference takes the texel beside at a pixel on a texel's
edge: 8 pixels of 921,600, by up to 155 levels. Not a breakage of the
renderer: the bench now bounds those pixels (one in 10,000) and keeps
the three levels for the rest (`84781342`).

## Third round: carbon-batocera's render, the first round re-measured

**`render` is the glowing texts' glow** (probes in `Window::render`,
carbon-batocera with the resources)[^runs]: 13 ms a frame of which
`TextComponent::render` 11 ms, all of it baking the glow layer again
(`glow_layer`, 69 allocations a frame); the images 1 ms, the components'
commands recorded 0.8 ms, the help bar nothing. A text's glow depends on
the component's opacity (in the glow's alpha), and the carousel's fades
set the opacities of the systems' extras in every frame
(`render_with_opacity`), which dropped the layer: each frame drew the
glowing texts offscreen again (their coverage) and baked the glow from
it. The glyphs themselves go to the core as quads of the glyph atlas
(an alpha texture, resident once), as every motion frame here was the
core's: no text was drawn by the CPU, and a cache of laid-out lines
would serve nothing (the text caches are kept already).

**Kept** (`7d28e921`): the coverage stays with the text cache, and the
glow is baked again from it only when its alpha changes (a test compares
each opacity's layer with one baked from scratch). The glow's share fell
to 2.9 ms a frame (35 allocations), `render` p50 13 -> 3.5 ms. The board,
interleaved, same day:

| Theme | fps, before (`cpu-frame`) | fps, with it | main thread CPU p50 | work p50 |
|---|---|---|---|---|
| carbon-batocera | 21.4, 21.5, 24.9 (22.6) | **46.9, 30.2, 41.3 (39.5)** | 16.4 -> 9.3 ms | 21 to 23 -> 12 to 20 ms |

art-book-next and carbon have no glowing text: their `render` is 0.5 to
2.6 ms (images and the carousel), unchanged.

**The first round re-measured with the resources** (carbon-batocera, raster-p5's
tip with the timers against `cpu-frame` before the glow change, two
interleaved pairs, and the candidate with each change switched off,
`MISTERSTATION_PERF_OFF`):

| Variant | fps | worst `render` |
|---|---|---|
| control | 21.5, 27.7 (24.6) | 157 ms |
| candidate (defer, help bar, texels) | 22.5, 32.7 (27.6) | 52 ms |
| candidate, `defer` off | 21.3, 26.0 (23.6) | 40 ms |
| candidate, help bar laid out each step | 25.6, 23.5 (24.6) | 62 ms |

Within the spread with the resources: the glow's 10 ms a frame hid them.
The texels made on the loader thread still take the carousel steps' worst
frames down (157 -> 40 to 62 ms of `render`).

## Fourth round: Hypermax-Plus-PixN's video

**Why the video layer does not take it.** The theme's system view plays
`_inc/pixn.mp4` (the sweep home has no per-system video: 1920x1080
H.264 High at 30 fps, almost only P pictures) in a box of 0.486 x 0.682
of the screen (933 x 737 pixels at 1080p) with `rotation -4` and
`roundCorners 0.04`[^theme]. The menu core's video layer is a scaler
of axis-aligned rectangles (a step and an offset each way): the FFmpeg
player gives it a picture only when the quad is axis-aligned
(`fpga_placement`), so this video stays a texture, drawn by the
rasterizer as turned triangles. The hypothesis (show it in the layer)
does not hold for this theme; no change of the layer would without
turning the layer's scan (out of scope for the core's line memories).

**What its texture cost.** With `OptimizeVideo` (on by default) each
picture was converted at the drawn size, 933 x 737: 2.75 MB of texels
(not the 640 x 480 the first round assumed), converted by libswscale
and the rounded corners on the decoder thread, copied into the texture
on the main thread, then uploaded through `/dev/mem` by the rasterizer
in every frame (about 28 ms at 98 MB/s, the core idle meanwhile: no
texture is written while it draws); and the half-size frame sampled it
at two texels a pixel. Every frame of the view is a half-size motion
frame (`half_share` 100 %, the view never rests while the video
plays). Control, main `bf03d455`, three runs: `upload` (waits
included) 29 to 35 ms a frame in the idle view.

**Kept** (the FFmpeg player, `frame_output_size`): the backend tells the
views how the last frame was drawn (`renderer::frame_halved`, set for
each frame the software renderer draws, its rasterizer's included), and
a picture that follows the drawn size is converted at the size those
frames draw it, halved along each halved axis (467 x 368 here): a
quarter of the conversion, the copy and the upload, sampled at a texel a
pixel. Still frames are unchanged; the pictures already queued keep
their size (after a motion, up to three pictures converted for it, 100
ms, may show at the full size; see the video porting notes)[^video].
`MISTERSTATION_PERF_OFF=video-half` switches it off in `perf-stats`
builds.

The board (menu core 2.2 with the rasterizer hold,
`misterstation-menu-tight.rbf`), Hypermax-Plus-PixN alone, interleaved
control (main `bf03d455`) and candidate, the same day; fan.py's windows
(idle view, the held carousel's last 1.3 s), the steps' medians of the
idle view[^runs]:

| Run | idle fps | held carousel fps | `upload` (idle) | `present` (idle) | main thread CPU (idle) | process CPU a frame (idle) |
|---|---|---|---|---|---|---|
| control 1, 2, 3 | 14.0, 13.9, 13.8 (13.9) | 12.6, 13.5, 14.6 (13.6) | 28.9, 34.6, 29.9 ms | 4.9, 4.8, 4.2 ms | 33.8, 34.2, 34.4 ms | 100, 104, 101 ms |
| candidate 1, 2, 3, 4 | **15.0, 15.4, 14.9, 14.5 (15.0)** | 13.9, 14.4, 13.4, 12.7 (13.6) | 15.4, 16.5, 17.1, 14.6 ms | 12.4, 8.3, 10.6, 8.7 ms | 26.8, 28.8, 27.1, 31.3 ms | 96, 94, 98, 99 ms |
| candidate, `video-half` off | 13.5 | 12.3 | 29.2 ms | 4.6 ms | 34.8 ms | 99 ms |

* **The idle view gains 1 fps** (13.9 -> 15.0 on average, every
  candidate run above every control run): the upload's step halves (its
  copy is 0.69 MB, about 7 ms, the rest the wait for the core), the main
  thread's CPU falls by about 6 ms a frame; the switch-off run is the
  control's.
* **The held carousel is within its spread** (13.6 on average in
  both: 12.6 to 14.6 a run).
* **What bounds it now**: the main thread waits for the core in
  `present` (4 to 5 ms -> 8 to 12 ms) and in `upload`, and the board's
  two cores stay saturated (92 to 96 % and 87 to 92 % in the idle view):
  the decoder takes about one core (the process's CPU less the main
  thread's: 65 to 71 ms a frame, unchanged), decoding the 1080p H.264
  video's P pictures, all references (none can be skipped). That is the
  re-encoding option's case (1080p to 960x540, off by default).
* **Underruns**: 0 lines in the control runs but one (2 lines, the
  rasterizer's frame with no CPU write around it); 0 in the candidate's
  runs but the first (2 lines, the same kind: the core's own).
* **RSS**: VmHWM 176 to 183 MB in both; the idle view's RSS about 2 MB
  lower (the smaller texture and pictures).

## Fifth round: the pictures' uploads at the carousel's steps

**What a step costs now** (carbon-batocera at 1920x1080, the 2.2 core
with the underrun fix, main `bf03d455`; probes logging each texture
written into the core's memory, the core's time per frame and each
texture made by `uploadAndBind`)[^runs4]:

* **The core draws a frame in 14 to 15 ms** (its busy clocks, p50 and
  p90): below a refresh. Between the steps the held carousel's frames
  come every 15 to 17 ms when the pacer lets them (33 to 50 ms after a
  slow step, see "Left"); the half-size copy of `backfade.png` (8.3 MB read
  bilinear each frame) would make the core's frames shorter, but not
  the frame rate: not the lever here.
* **Making a texture costs nothing now** (no `uploadAndBind` above 1 ms
  in the held carousel): the texels made on the loader thread
  (`1fab3fbd`) took that part of the steps away.
* **The steps are the uploads**: the sweep home's systems' pictures
  are 1280x720 JPEGs (3.7 MB of texels; drawn 1920x1080, a half-size
  frame reads them at 1.33 texels a pixel: no half-size copy), written
  through `/dev/mem` at 40 to 75 MB/s in the frame that first draws
  them: 48 to 97 ms each, after the wait for the core's frame. With the
  logos' and texts' small textures, a step's frame takes 110 to 200 ms
  (`upload` 70 to 160 ms).
* **Writing beside the core's drawing still loses lines** (the uploads
  while the core draws, `MISTERSTATION_PERF_OFF=idle`, one run): 3
  underrun lines, all of layer 2 (the cross-fade's picture) late under
  the rasterizer while a texture was written; the control none. The
  uploads must stay in the core's pauses.
* Not the uploads: a motion's first frame and the frame that ends it are
  drawn at 1080p by the CPU (P1080-6's rule: a first frame stays
  1080p), 180 to 870 ms each, the largest frames of a hold. A held
  carousel's motion ends wherever the carousel rests between two of the
  key's repeats for `CALM` frames (3 frames below a quarter of the
  screen: 50 ms at 60 frames a second, 150 ms at 20), so the faster the
  frames, the more often a hold pays a 1080p end and a 1080p first
  frame: 0 to 4 more in a run, in either binary, which sets a run's mean
  frame rate more than anything else here.

**Kept: the pictures made resident ahead.** Batocera's carousel
preloads the pictures of the two systems on each side of the selected
one (`preloadExtraNeighbours`): the loader thread decodes them a step or
two before they are drawn. Now, on a core whose rasterizer draws the
motions, each such decode (a file kept whole, 1 MiB of texels or more)
is written into the core's memory by the loader's thread once it has
nothing to decode, 32 KiB at a time, only while the core draws no frame
and no frame waits for the compositor's state (the state held for each
chunk: no frame starts meanwhile; the half-size page's underrun rule
kept), and the frame that draws it finds it by its decode
(`RasterKey::source`: the file's path and its status as it was read, so
that a file written again is another decode). A frame
that needs it before it is all written writes the rest; a load queued
stops the writes, taken up again where they stopped. The pictures
decoded before the first motion (when the rasterizer answers, at the
first motion frame) are handed over then. Nothing is copied
in RAM (the texels are read under the texture's lock, the decode held
only while a chunk is read), no thread is added; free without that core
(one atomic load per decode).

**Tried first: a thread of its own** (`raster-ahead`, started by a
decode). It wrote the pictures as well (1.7 picture frames a hold
against the control's 3.5), but its uncached writes keep a core busy for
their whole length: beside the main thread and the loader's decodes, a
third busy thread on the two cores (the process at 91 % of a core in one
held carousel against 50 to 63 %); and a mutex is not fair: the thread
took the state again right after each chunk, when the main thread wanted
it to start the next frame. Now the loader's own thread writes them, in
the time a decode would take, and the main thread's calls count
themselves while they wait for the state (`MAIN_WAITS`): no chunk is
written meanwhile, the rasterizer's calls of a frame wait for one chunk
at most (the compositor's other calls, a chunk at a time). Its first
version also missed the pictures decoded before the first motion (the
rasterizer answers at the first motion frame): they are handed over
when it answers.

**The board** (carbon-batocera, the held carousel's 2.4 s; a "picture
frame" is a rasterized frame whose `upload` step took 40 ms or more, a
1280x720 picture taking 48 ms or more; the control is main `bf03d455`,
the candidate the branch's tip, three interleaved pairs and the
candidate once with `MISTERSTATION_PERF_OFF=ahead`, the same session;
four more control runs of the day for the spread)[^runs4]:

| Runs | fps of the hold (mean) | picture frames a hold | their mean, max | uploads a hold | CPU 1080p frames a hold | VmHWM |
|---|---|---|---|---|---|---|
| control (3) | 11.5, 15.8, 22.0 (16.4) | 3.7 | 190, 583 ms | 736 ms | 1, 3, 1 | 96.3 MB |
| control, earlier the same day (4) | 23.1, 31.4, 17.0, 20.6 (23.0) | 3.5 | 173, 272 ms | 720 ms | 1, 0, 1, 1 | 96.1 MB |
| uploads ahead (3) | 18.2, 21.5, 27.5 (22.4) | 2.0 | 151, 198 ms | 542 ms | 1, 1, 1 | 96.8 MB |
| the same binary, `ahead` off (1) | 19.6 | 4.0 | 161, 182 ms | 722 ms | 1 | 96.4 MB |

* **The steps lose their picture**: of the candidate's two picture
  frames a hold, one is the session's first rasterized frame (every
  texture the view draws written at once: 83 to 122 ms of `upload`,
  the control's 75 to 437 ms); then one step a hold still writes a
  picture (85 to 151 ms of `upload`: a decode that came too late) where
  the control's holds have two or three (58 to 158 ms each), and the
  other steps take 12 to 25 ms of `upload` (the logos' and the texts'
  small textures). The worst rasterized frame of a hold: 172 to 198 ms
  against 161 to 583 ms.
* **The frame rate** follows the 1080p frames of the motions' ends more
  than the steps (above): the candidate's mean is within the day's
  spread of the control (11.5 to 31.4 fps a run).
* **Underruns**: 1 line in one candidate run (layer 2 late, no CPU write
  around it), 0 to 6 lines in the control's runs: no worse.
* **Memory**: `VmHWM` 96.2 to 97.8 MB against 95.7 to 96.4 MB: nothing is
  kept in RAM by it (the chunk's 32 KiB on the loader's thread); the
  core's memory holds the pictures within `MaxVRAM`, as before.
* **The other themes** (one run each, against the control's runs of
  the morning): carbon 52.1 -> 57.7 fps (its tiled backgrounds: no
  picture written ahead), art-book-next 23.9 -> 23.7 (its arts are
  rescaled at load, Batocera's: not a file's whole decode, none written
  ahead), knulli 24.3 -> 25.5 (its motions mostly the CPU's): unchanged;
  no underrun; `VmHWM` 56.9 -> 57.9, 70.8 -> 72.6, 77.5 -> 79.7 MB,
  sessions hours apart (knulli wrote nothing ahead).

## Sixth round: the ends of a held motion

**A metric for holds.** The mean frame rate of a hold's last 1.3 s (the
tables above) swings by a factor of two between runs of one binary
(carbon-batocera 11.5 to 31.4 fps in the earlier controls) and leaves
out the hold's start, where the first repeat comes. This round also
reads the whole hold (the key's 2.4 s, from its first frame to the
release): its frame rate, the 90th percentile and the largest of the
intervals between frames, the intervals above 50 ms, and the 1080p
frames after the first one (`presented_px` of a whole 1920 x 1080 frame
after half-size ones), the costliest frames of a hold[^runs6].

**Where the motion ended.** In the 2026-12-09 and 10 runs on the 2.2
core, before this round, a hold drew 1080p frames after its first one in
5 of 7 art-book-next runs, 2 of 10 knulli runs and 4 of about 22
carbon-batocera runs: each time the whole 1080p repaint that ends the
motion (136 to 230 ms) and the next step's 1080p first frame (150 to 390
ms), 234 to 453 ms a pair; one carbon-batocera run did it four times
(1,131 ms, 21 fps). Two places:

* **The first repeat.** ES's scroll tiers step at the press, 500 ms
  later, then every 200 ms on the carousel. A step's animation (500 ms,
  eased out) shows nothing new in its last 100 ms or more (its positions
  rounded to the pixel), and the three calm frames ended the motion a
  frame or two before the repeat (art-book-next: the repaint started 465
  ms after the press, the repeat came 35 ms later).
* **A loop after a slow frame.** A 1080p first frame of 300 to 400 ms
  moves the step's animation to its end at once (ES's update gets the
  frame's whole time), the next frames are calm, the motion ends, and
  the next step's first frame is at 1080p again.

**Kept: the motion goes on through a held direction's pauses**
(`renderer::hold_motion`[^half]). An `IList` update that leaves its next
step to come says so; a calm frame of such an update counts neither as
calm nor as small in the motion's rule. The steps' own frames count as
before, a release (or a list stopped at its end) ends the motion after
its three calm frames as before, and a held direction starts nothing.

**Kept: a rasterized motion frame that changes nothing draws nothing.**
The first board runs of the change showed NeoGeo's game list, held Down,
presenting 60 frames a second through the first repeat's pause: the
core's rasterizer drew every frame of a motion again, unchanged ones
included (the CPU's half-size frames show nothing new). Such a frame now
shows the core's last frame if it is not yet, and draws nothing
(`Surface::raster_shown`). The frame after the pause is not paced
against the frame before it: a first build counted the pause as that
frame's work, which held carbon-batocera's carousel on three refreshes
(50 ms) for half a second.

The board, the control (main's binary) and the branch interleaved, the
same afternoon; runs where the core's rasterizer did not answer are
left out (below). The motion kept alone (`me-a`, three rounds against
four control runs):

| Theme | Build | Runs | fps, last 1.3 s (each) | fps, whole hold | interval p90 (ms) | interval max (ms) | intervals > 50 ms | 1080p frames after the first (ms) |
|---|---|---|---|---|---|---|---|---|
| carbon-batocera | control | 4 | 32.4 (32.5, 33.6, 34.4, 28.9) | 27.2 | 35.3 | 293 | 4.0 | 0 |
| carbon-batocera | motion kept | 3 | **41.9** (42.7, 35.6, 47.4) | **35.3** | 38.5 | 218 | 4.3 | 0 |
| art-book-next | control | 4 | 30.2 (30.0, 30.8, 30.0, 30.0) | 29.4 | 34.4 | 246 | 2.8 | 2 (358) |
| art-book-next | motion kept | 3 | 31.6 (31.2, 32.3, 31.2) | 30.7 | 34.4 | **120** | 1.7 | 0 |
| knulli | control | 4 | 28.3 (28.8, 26.7, 28.8, 28.8) | 29.4 | 47.8 | 157 | 6.2 | 2 (244) |
| knulli | motion kept | 3 | 29.8 (32.4, 30.3, 26.8) | 31.4 | 43.4 | 124 | 5.0 | 0 |
| NeoGeo (Down) | control | 3 | 56.9 (55.0, 58.6, 57.1) | 46.2 | 24.0 | 165 | 6.0 | 4 (493) |
| NeoGeo (Down) | motion kept | 3 | 56.3 (56.1, 57.2, 55.6) | 46.3 | 18.3 | 373 | 5.0 | 0 |

Both changes (`me-c`, three interleaved pairs):

| Theme | Build | Runs | fps, last 1.3 s (each) | fps, whole hold | interval p90 (ms) | interval max (ms) | intervals > 50 ms | 1080p frames after the first (ms) |
|---|---|---|---|---|---|---|---|---|
| carbon-batocera | control | 3 | 42.4 (40.5, 48.1, 38.7) | 33.1 | 44.7 | 283 | 4.3 | 2 (461) |
| carbon-batocera | both | 3 | **50.4** (37.4, 59.6, 54.1) | 35.4 | **30.7** | 408 | 3.7 | 0 |
| art-book-next | control | 3 | 30.1 (30.0, 30.4, 30.0) | 28.8 | 35.1 | 193 | 3.0 | 2 (330) |
| art-book-next | both | 3 | 31.6 (31.3, 32.4, 31.1) | 30.8 | 33.9 | **106** | 1.7 | 0 |
| knulli | control | 3 | 29.6 (29.6, 30.0, 29.2) | 30.4 | 41.9 | 159 | 5.3 | 4 (485) |
| knulli | both | 3 | 30.0 (31.6, 29.2, 29.2) | 29.9 | 44.5 | 159 | 5.3 | 0 |
| NeoGeo (Down) | control | 2 | 58.5 (58.2, 58.7) | 46.2 | 17.8 | 370 | 4.0 | 0 |
| NeoGeo (Down) | both | 1 | 59.6 | 44.6 | 19.2 | 226 | 5.0 | 0 |

* **No 1080p frame inside a hold any more**: 0 in the 25 runs of the
  branch, against 16 such frames (2,371 ms) in 8 of the 28 control runs.
  The holds' largest intervals left are the motion's first frames and
  the textures' uploads (carbon-batocera's 408 ms and NeoGeo's 373 ms:
  a hold's second frame, uploading what the motion shows).
* **carbon-batocera** gains the most: 32.4 -> 41.9 and 42.4 -> 50.4 fps
  over the last 1.3 s (two campaigns, the controls' own level moving by
  10 fps between them), its whole hold 27.2 -> 35.3 and 33.1 -> 35.4.
  **art-book-next** loses its first repeat's stall (its largest interval
  246 -> 120 and 193 -> 106 ms) and gains 1.4 to 1.5 fps. knulli and
  NeoGeo are within their spread on the means; their stalls are gone.
* **The game lists** (Down held 2.4 s in the system's list) are within
  their spread with both changes (their whole holds 10 to 18 fps on
  both sides); they draw their 1080p frames outside motions.
* **At rest it is as before**: after the release the 1080p repaint comes
  when the step's animation is over, 391 to 690 ms after the release's
  mark on both sides. During a hold, a screen still between two steps
  stays at half the size until the next step (at most 500 ms, the first
  repeat's delay; 200 ms on the carousel after it) instead of a 1080p
  repaint shown for a few frames. The core's underruns: 0 to 2 lines a
  run on both sides.
* **The rasterizer's timeouts on NeoGeo**: the core's rasterizer did
  not answer within 250 ms at the same carousel step (about 1.2 s before
  the release, the frame after a small upload) in 3 of 10 control runs
  and 2 of 9 runs of the branch (three more interleaved pairs, `me-d`,
  checked the branch's first 2 of 3: 1 control run of 3, none of the
  branch's 3; the branch's three there: 56.7 fps over the last 1.3 s
  against the control's 57.2, no 1080p frame inside the holds). The
  frames then go back to the CPU (20 fps) for the rest of the run: a
  frame the core does not finish, in both binaries.
* **Instruction counts**: `half/carbon slide` 19,057,848 ARMv7
  instructions a frame under qemu-arm against main's 19,058,156 (its
  layer and margin variants within 2,500 of main's): unchanged.

**The pacer after a slow step: not changed.** In carbon-batocera's held
carousel the pacer (P1080-5) holds 2 to 12 frames of each 1.3 s on two
refreshes although their work is 14.2 to 15.5 ms (the core's 14 ms
draw), 30 to 200 ms a window; the other themes' frames do need two
refreshes. Two causes, both in its design: the margin that brings it
down (6 frames in a row within 90 % of a refresh, 15.0 ms) falls in the
middle of those frames' times, and its window of 16 frames spans twice
the time on two refreshes, so the carousel's slow step frames (two or
three every 200 ms) keep more of them there than the 2 its other way
down allows. Tried in its simulation (a held carousel, 13 to 15.5 ms
frames, two slow ones every 200 ms, after a burst): letting the window
hold as many slow frames per refresh shown (2 n, at most 4) took the
trace from 37 to 40 fps and broke `trace_carbon_carousel_lands_on_three_refreshes`
(carbon-2021's 40-ms frames no longer settle). Not kept: the held
frames are within the spread of the frame rate (the branch's runs 3.7
to 5.0 frames a window, the controls' 2.0 to 9.5).

## Seventh round: write-combined uploads

Every texture written into the menu core's memory went through
`/dev/mem`, which maps the FPGA's half of the DDR strongly ordered (any
page outside the kernel's RAM gets `pgprot_noncached` on ARM, with or
without `O_SYNC`): each store waits for the memory's answer. The stock
MiSTer kernel's one write-combined mapping of that memory is
`MiSTer_fb`'s `mmap` of `smem_start .. +stride * height`, the driver
taking any `mode`. Now, once a process, at a screen acquisition on a
core with the rasterizer and with the console held in graphics mode in
front (the two pages' rules), Main's mode is written with a stride wide
enough to reach the end of the rasterizer's memory (Main's rows: fbcon
resizes no VT), the rasterizer's 128.6 MiB are mapped from `/dev/fb0`,
and Main's mode is written back at once; each doorbell first drains the
write-combined stores (`dsb st` and the PL310's cache sync, the kernel's
`wmb()`). The [compositor notes](../porting/mister-fpga.md), "Fast
uploads", have the design, the ordering and the fallbacks[^fast].

**The writes** (an 8 MB copy into `0x3C000000`, best of five): `/dev/mem`
91.5 ms (92 MB/s) with the NEON stores, 101.7 ms with `memcpy`; the
window 13.1 ms (642 MB/s) with the NEON stores, 19.3 ms with `memcpy`,
13.1 ms with the barrier and the cache sync (15 us after the copy, 0.1
us idle). Each mode write takes about 6 ms. No stale texel in 46,000
frames of an ordering stress (a texture written, the rasterizer kicked
at once, its frame compared with the texels and with a redraw), with
the full barrier and with none: the barrier is the design's guarantee,
not a fix of something seen.

**The board** (the held carousel's fps; the idle view's for
Hypermax-Plus-PixN-conv, whose video is a texture written every frame;
`upload`: the step timer of a rasterized frame's missing textures,
which also waits for the core's frame in flight; the control is main
`377ebf9c`, the candidate the branch, two interleaved rounds, the menu
core `ng-fix1` for both, Hypermax-Plus-PixN with its video converted by
`tools/convert-videos` as users are told to)[^runs7]:

| Theme | Binary | held carousel fps | carousel's `upload`: sum, max (ms) | the run's `upload` (ms) | largest carousel interval (ms) | VmHWM (MB) |
|---|---|---|---|---|---|---|
| carbon-batocera | control | 37.8, 37.6 | 668 / 124, 733 / 159 | 853, 865 | 239, 224 | 94.8, 96.1 |
| carbon-batocera | window | 51.5, 48.4 | 448 / 36, 434 / 11 | 490, 469 | 350, 239 | 96.3, 95.2 |
| Hypermax-Plus-PixN-conv | control | 14.6, 13.2 (idle 15.8, 14.9) | 4,026 / 70, 4,062 / 66 | 70,867, 70,337 | 147, 117 | 180.2, 171.1 |
| Hypermax-Plus-PixN-conv | window | 19.9, 16.6 (idle 18.3, 17.4) | 1,980 / 32, 1,736 / 29 | 32,289, 31,667 | 106, 134 | 173.1, 170.9 |
| art-book-next | control | 30.0, 31.2 | 98 / 18, 79 / 19 | 261, 268 | 138, 208 | 68.2, 68.4 |
| art-book-next | window | 30.0, 30.0 | 31 / 11, 29 / 8 | 89, 66 | 154, 150 | 68.9, 68.9 |
| knulli | control | 29.2, 30.2, 29.2 | 47 / 31, 73 / 58, 74 / 48 | 76, 115, 100 | 143, 147, 167 | 78.6, 78.6, 75.0 |
| knulli | window | 15.9, 32.6, 29.9 | 71 / 61, 14 / 9, 21 / 14 | 71, 21, 45 | 423, 173, 196 | 79.1, 75.1, 79.0 |

* **carbon-batocera**: the steps' picture writes (a 1280x720 picture
  124 to 159 ms of a frame in the control) take 11 to 36 ms; the held
  carousel 37.7 -> 50.0 fps on average. The largest intervals left are
  the CPU's 1080p frames of the motions' ends and first frames (180 to
  350 ms in both binaries, no upload in them).
* **Hypermax-Plus-PixN-conv**: its video, a texture written every frame
  (it cannot use the video layer: `rotation -4`), costs 7.5 ms of
  `upload` a frame instead of 24 (the run's total 70.6 -> 32.0 s); the
  held carousel 13.9 -> 18.3 fps, the idle view 15.4 -> 17.9.
* **art-book-next** sits on its grid of two refreshes (30 fps) in both;
  its uploads are a third.
* **knulli**: its motions are mostly the CPU's; the uploads a third to
  a fifth. The first candidate run (15.9 fps) had both cores 96 % busy
  with the process at 61 % (something else on the board); the third
  pair, run to check it, is within the control's spread.
* **Underruns**: 0 lines in all 18 runs, the phases' and the logged
  ones. No oops; Main's mode (`8888 1 1920 1080 7680`) back after every
  run; the window mapped in every candidate run ("the rasterizer's memory
  mapped write-combined"), before the two pages.
* **Memory**: `VmHWM` within the control's spread (no RAM kept: the
  window is device memory).


## Eighth round: the pacer's three refreshes

Two observations had the pacer (P1080-5)[^pacing] holding frames on more
refreshes than their work needs: Alekfull-ARTFLIX's held carousel on
the grid of three refreshes (interval p50 50.0 ms, p90 50.1) with 16.5
to 17.3 ms of main-thread work a frame, and carbon-batocera's 14 to
15.5 ms frames held on two refreshes after a step (the sixth round)[^runs8].

**Alekfull-ARTFLIX: the pictures, not the pacer nor the core.** The
frame log of the control runs (`axc`, `axo`, `ax-ctl`, this round's
controls) shows what `present` waits for:

* the frames of its held carousel and of its still view are the same:
  full-size frames repainting about 132,000 pixels (the game video's
  area), no half-size frame, no rasterized frame (the core's rasterizer
  draws nothing in them, so its draw is not the floor);
* the main thread's CPU is 8 to 13 ms a frame; fan.py's "work" (16.5 to
  17.3 ms) is the frame's time less the copy, the wait for the core to
  leave the page (about 10 ms after a held frame) included; the rest of
  the 50 ms is the pacing's hold (`vsync` 12 to 26 ms at the median);
* the still view (no key, 5 s) presents 97 to 116 frames in every run,
  a frame every 43 to 52 ms on average, with the originals or the
  converted videos (`tools/convert-videos` keeps their 30 fps: 640x480
  MPEG-2, 600 pictures in 20 s); the decoder's thread takes 31 to 43 %
  of a core (`axc-1`), not all of one.

So the screen changes every 44 ms or so (2.6 refreshes): the video's
pictures reach the UI about 22 times a second, and the pacer, measuring
the time from a table to the next frame ready, holds them on three
refreshes with a catch-up frame on two now and then. A build that takes
the main loop's waits out of the frames' time (below) confirms it: its
pace stays on one refresh (`vsync` 0), and its still view presents the
same 113 frames in 5 s as the control's (mean interval 44.3 against
44.7 ms), less evenly (p90 54.0 against 50.1 ms). The floor is upstream
of the pacer: why a 30 fps video's pictures reach the UI every 44 ms
(the decoder's drops when late, its thread's share of the two cores) is
left to the video pipeline.

**Tried, not kept: the main loop's waits out of the frames' time.** The
time a frame is measured from the last table includes the main loop's
waits after frames that changed nothing (16 ms steps until the next
picture is due). Taken out (the waits summed by the loop's hooks), with
the pictures' cadence measured between the loop's wake-ups standing in
for frames that waited, a simulated 30 fps video went from 0.38 to 0.90
steadiness at 30 fps (0.87 at 28.4 fps once the decoder drops its late
pictures, the previous rule dropping none); on the board (one pair, `pc-*-1`) ARTFLIX's held
carousel went 27.4 -> 23.2 fps and its still view kept its 113 frames,
on one refresh, less evenly. Not kept: the pictures come every 44 ms,
and the control's three-refresh grid shows them more evenly.

**carbon-batocera: a step's burst of slow frames.** In the control's
frame log the pace rises at a step whose first three frames take 23 to
28 ms (three in a row needing two refreshes: a "sustained" change), and
stays on two refreshes until the hold ends: the frames' 15 to 24 ms at
two refreshes (the core's 14 ms draw, the uploads waiting for it) are
above the margin that brings the pace down (15.0 ms), six frames in a
row at two refreshes (200 ms) always hold the next step, and the window
of sixteen frames, spanning twice the time, holds more step frames than
the other way down allows. Changed (`fbdev/pacing.rs`):

* a sustained change needs four slow frames in a row (three before): a
  step's burst of two or three is late, not a new pace;
* the try of `n - 1` also comes when the window's frames that need more
  than `n - 1` refreshes are too few for the refreshes they span to
  raise the pace at `n - 1` (bursts, as many a second at any pace, are a
  larger share of the window at a slower pace), and four times sooner
  than the others (after 7 frames, once the window is full) until such
  a try fails: a first build waited the others' 30 frames, and on the
  board (`pf` runs, four interleaved pairs) the held carousel still
  spent a second on two refreshes after the hold's first frames raised
  the pace, the try then bringing it back to one for good.

The simulation (`fbdev/pacing/tests.rs`, 13 to 15.5 ms frames, a step
every 200 ms with two or three 20 to 28 ms frames, one step in five with
a 60 to 90 ms frame, after a burst of 25 to 30 ms frames): 32.9 fps with
the previous rule, 34.8 with the four-frame run alone, 36.8 with the
first build's try, 42.8 with the sooner try; with two-frame steps 54.8
and 55.5. The existing traces are unchanged (carbon-2021's 40 ms frames
on three refreshes, 19.3 fps; the menu after a slow frame at 60; the
half-slow mix on two, 31.4 fps, 0.980 steady). The rule that "measures over time" (the window's slow
frames per refresh) is the try's new condition; as a way down it is not
enough by itself: half the frames slow at random look the same per
refresh as a burst per step, and a run of three frames at two refreshes
(100 ms) brought such a mix down (`trace_half_slow_frames_stay_paced`
failed), so it is a try, judged on its own frames and backed off.

**The board** (the menu core `ng-fix1`, the converted videos' home
for every theme, the control main `e68ffb94` and the branch interleaved;
the held carousel's last 1.3 s as in the earlier rounds: fps, the
intervals' p50 and p90, fan.py's work p50; carbon-batocera also over the
whole 2.4 s hold: fps, the frames held by the pacer, the intervals on
two refreshes; runs `pg-ctl-R` and `pg-new-R`)[^runs8]:

| Theme | Binary | Runs | fps, last 1.3 s (each) | interval p50 / p90 (ms) | work p50 (ms) |
|---|---|---|---|---|---|
| Alekfull-ARTFLIX | control | 2 | 22.8, 25.3 (still view 21.5, 22.3) | 49.2 / 50.4, 33.4 / 50.1 | 16.2, 15.8 |
| Alekfull-ARTFLIX | branch | 2 | 23.4, 23.6 (still view 23.0, 22.9) | 46.5 / 51.9, 43.1 / 50.3 | 14.1, 15.4 |
| carbon-batocera | control | 4 | 44.2 (40.3, 41.7, 46.7, 48.2) | 16.7-24.6 / 33.4-33.7 | 9.0-11.5 |
| carbon-batocera | branch | 4 | **51.6** (47.7, 53.9, 52.6, 52.2) | 16.6-16.7 / 31.2-33.5 | 9.7-11.9 |
| carbon-2021 | control | 2 | 60.0, 60.0 | 16.7 / 17.3, 16.7 / 17.2 | 15.2, 15.0 |
| carbon-2021 | branch | 2 | 60.0, 60.0 | 16.7 / 17.1, 16.7 / 17.0 | 14.9, 15.0 |
| art-book-next | control | 2 | 31.6, 33.5 | 33.3 / 34.0, 33.3 / 33.5 | 16.6, 16.9 |
| art-book-next | branch | 2 | 34.0, 31.6 | 33.3 / 33.7, 33.3 / 33.7 | 16.5, 17.3 |
| carbon | control | 2 | 60.0, 57.6 | 16.7 / 17.0, 16.7 / 17.1 | 15.1, 15.0 |
| carbon | branch | 2 | 60.0, 60.0 | 16.7 / 17.4, 16.7 / 17.0 | 15.2, 15.1 |

carbon-batocera's whole hold: the control 40.6 fps on average (36.3,
45.3, 39.4, 41.5), 21 frames held by the pacer and 24 intervals on two
refreshes a hold; the branch **46.1** (42.8, 48.3, 47.5, 45.8), 14 frames
held and 17 intervals on two refreshes. The first build (the try after
30 frames, `pf` runs, four pairs) was within the control's spread: 40.2
against 41.4 fps over the last 1.3 s, 36.8 against 37.5 over the hold.

* **carbon-batocera**: 44.2 -> 51.6 fps over the last 1.3 s, 40.6 ->
  46.1 over the whole hold; a third fewer frames held on two refreshes.
  What still raises the pace is a hold's first frames (the first frame
  at 1080p, the uploads of what the motion shows, then 20 to 55 ms
  frames: a partial window's fourth slowest needs two refreshes), now
  left once the window is full (16 frames, 7 at least at the new pace)
  instead of after 30 frames.
* **Alekfull-ARTFLIX**: unchanged (its still view 21.9 -> 23.0 frames a
  second, within the spread of the runs above, 19.4 to 23.2): the
  pictures' cadence, not the pacer (above).
* **carbon-2021 and carbon** stay at 60 fps (one control run of carbon
  at 57.6), **art-book-next** on its two refreshes (31.6 to 34.0 fps in
  both).
* **Underruns**: 0 to 3 lines a run in both binaries (the branch's first
  carbon-batocera run 3, the control's second 1, the branch's second
  art-book-next 1, none in the others). No oops; Main's mode (`8888 1
  1920 1080 7680`) back after each of the 24 runs.

## Ninth round: a video's pictures and the UI's loop

The eighth round left Alekfull-ARTFLIX's still view at a picture every
44 ms or so, held by the pacer or not, and the video pipeline to be
measured. This round counts the pictures from the decoder to the
screen, finds where they were lost, and changes it[^runs9].

**Counting the pictures.** `perf-stats` builds now log a `perf-video`
line about once a second while a video plays[^video9]: the pictures
decoded, dropped late by the decoder, converted to RGBA or copied into
the menu core's video layer, taken by the UI, superseded (due together
with a newer one: never shown), the UI's calls and those finding the
queue empty, the decoder thread's time decoding, copying and waiting,
and how late the pictures were shown. A first build with the counters
alone (0c075afc's behaviour, run `vcad-diag-1`) on ARTFLIX with the
converted videos (640x480 MPEG-2 at 30 fps, no sound track), each
line a second:

| A second of | decoded | late | copied to the layer | converted to RGBA | taken by the UI | superseded | UI calls (queue empty) |
|---|---|---|---|---|---|---|---|
| the still view | 30 to 31 | 0 | 30 to 31 | 0 | 15 to 18 | 13 to 16 | 30 to 35 (0 to 8) |
| the game list's video view | 30 | 0 | 30 | 0 | 30 | 0 | 121 to 131 (0) |

* **The decoder keeps up**: no picture late once a playback's first
  second is past; 7 to 14 ms of decoding and 9 to 16 ms of copying into
  the layer's buffer a picture, the rest of its time waiting for room
  in its queue (which held 1.5 to 2 pictures when the UI came).
* **Nothing is converted**: ARTFLIX's still view plays its game video
  in the menu core's video layer (a plain quad with rounded corners,
  which the layer takes): the planes are copied as they are.
* **No sound clock**: the converted videos have no sound track (no
  `audio` thread in the runs): the pictures follow the system clock.
* **The loss is the hand-off**: the UI took the due picture only in its
  loop (the player's update, then its render), once per iteration; of
  the pictures due in between, all but the newest were superseded.
  ARTFLIX's still view repaints some 132,000 pixels every frame for
  something else than its video (the branch below keeps those frames
  while its video asks for none), 15 to 17 ms of work plus the wait for
  the core to leave the page: the pacer holds the loop on three or four
  refreshes (about 45 to 67 ms), 15 to 23 iterations a second, about
  one picture each. The frames the eighth round counted (97 to 116 in 5 s) are
  those repaints, not the video's pictures, which is why a loop with no
  hold presented as many; in the game list's video view, where nothing
  else moves, the loop runs at every refresh and takes all 30 pictures.

**The change: the decoder thread shows the layer's pictures.** The
player already sent the due picture to the core without a frame once
the layer showed the video through the key of the last rendered frame
(its steady state)[^video9]. There it now also turns the session's
direct presentation on: the decoder thread shows each next picture
itself, at its time (8 ms early, half a refresh: the core applies a
table at its next frame start), writing the last written table again
with only the video layer's buffer changed (`Compositor::present`: the
page shown and the other layers as published, the video where that
table showed it), and sleeps until the next picture's time in between.
The UI keeps the first picture of a playback (it starts the clock), the
pictures of a player not steady (a fade, subtitles, a pause, the end of
the media) and any picture converted to RGBA; a picture the thread
cannot show so goes back to the UI. Free when unused: nothing runs
without a video in the layer; the decoder thread wakes once a picture,
as it did when the UI took one; one more table write a picture (the
descriptor's few hundred bytes through `/dev/mem`).

**The board** (the menu core `ng-fix1`, the converted videos' home,
three binaries interleaved over two rounds: the control 0c075afc, the
branch, and the branch with `MISTERSTATION_PERF_OFF=video-direct`, the
control's behaviour with the counters; the presented frames' fps and
intervals as fan.py reads them, the pictures shown a second from the
counters, none in the control's binary)[^runs9]:

Pictures shown a second (the phase's average, each run; the median
second in parentheses where it differs by more than one), the branch
with the change off (the control's behaviour) and on:

| Theme | Phase | change off | branch |
|---|---|---|---|
| Alekfull-ARTFLIX | still view (5 s) | 24.9 (25.7), 24.3 (25.0) | **27.9 (30.0), 24.1 (26.8)** |
| Alekfull-ARTFLIX | held carousel (13 s) | 24.9, 24.8 | **29.8, 29.3** |
| Alekfull-ARTFLIX | game list held (14 s) | 22.1, 24.3 | **26.3, 26.7** |
| Alekfull-ARTFLIX | back to the still view (31 s) | 19.8, 19.2 (16.0) | **28.4 (30.0), 29.1 (30.0)** |
| Hypermax-Plus-PixN | still view, carousel, back | 14.0 to 15.4 | 14.0 to 15.9 |
| Hypermax-Plus-PixN | game list held | 7.0 (9.3), 6.5 | **18.5 (22.7), 18.3** |
| carbon-batocera | game list held | 15.4, 14.6 (15.9) | **25.4 (30.0), 25.4 (30.0)** |
| carbon | game list held | 23.7, 25.5 (30.0) | 25.8 (30.0), 26.0 (30.0) |

The presented frames (fan.py; the control, the change off, the branch,
each run):

| Theme | still view fps | interval p50 / p90 (ms) | held carousel fps |
|---|---|---|---|
| Alekfull-ARTFLIX, control | 22.1, 21.4 | 37.6 / 50.3, 45.0 / 50.9 | 22.9, 22.4 |
| Alekfull-ARTFLIX, change off | 23.5, 22.9 | 48.1 / 50.1, 42.7 / 50.5 | 23.0, 21.9 |
| Alekfull-ARTFLIX, branch | 21.1, 22.1 | 46.9 / 55.2, 38.1 / 51.3 | 22.8, 24.9 |
| Hypermax-Plus-PixN, control | 17.6, 18.1 | 51.4 / 70.4, 50.8 / 67.8 | 18.2, 16.3 |
| Hypermax-Plus-PixN, change off | 19.3, 17.7 | 50.1 / 59.6, 52.2 / 67.9 | 14.9, 18.2 |
| Hypermax-Plus-PixN, branch | 18.0, 19.3 | 50.7 / 68.5, 50.2 / 61.3 | 18.5, 16.2 |
| carbon-batocera, control | (none: static) | | 46.0, 35.9 |
| carbon-batocera, change off | | | 48.6, 38.8 |
| carbon-batocera, branch | | | 43.5, 39.2 |
| carbon, control / off / branch | (none: static) | | 60.0 in all six |

* **Alekfull-ARTFLIX**: its game video's 30 pictures a second reach the
  screen (every second at 30 but a playback's start and its loop: the
  branch's second still view holds the video's loop), against 19 to 25
  with the change off (and 15 to 18 in the first diagnostic run, whose
  loop ran on four refreshes more often); the decoder thread shows them
  6 to 7 ms before their time on average (the 8 ms lead less its
  wake-up), at worst 14 to 112 ms late (a playback's start), where the
  UI's frames showed them 5 ms early to 3 ms late on average and at
  worst 64 to 275 ms late. The presented frames
  (the still view's repaints) are unchanged: 21 to 24 fps in the three
  binaries, the same intervals.
* **Hypermax-Plus-PixN**: its system view's video stays on the software
  path (turned, the layer cannot take it): 14 to 16 pictures a second
  either way, its decoder busy all the time (about 40 ms to convert
  each picture to RGBA at its drawn size, a third of the pictures
  dropped late).
  Its game list's video goes to the layer: 6.5 to 7 -> 18.3 to 18.5
  pictures a second while the list scrolls (the UI's loop slow there).
* **carbon-batocera**: its game list's video while the list scrolls,
  14.6 to 15.4 -> 25.4 pictures a second (30 in most seconds); its held
  carousel (no video) within the spread of the six runs (35.9 to 48.6
  fps).
* **carbon**: unchanged (its game list's loop already ran at every
  refresh: 25.5 to 26.0 pictures a second, the rest the playbacks'
  starts as the list moves; 60 fps held).
* **The decoder thread's share** is the same (ARTFLIX 35 to 42 % of a
  core with the change on or off, threads.py), and so is the main
  thread's; `VmHWM` within the runs' spread (ARTFLIX 127 to 130 MB in
  the three binaries).
* **Underruns**: the core's counter moved during carbon-batocera's runs
  (1 to 120 lines a run, the change off included), by 2 in a control
  run of Alekfull-ARTFLIX and by 7 in a run of Hypermax-Plus-PixN with
  the change off; none in the others. No oops; Main's mode (`8888 1
  1920 1080 7680`) back after each of the 24 runs.
* **The board rebooted once** during this campaign, in a run of the
  branch with the change off (`vc-off-1` on Alekfull-ARTFLIX, about 5
  minutes in); the cause is unknown (nothing persists across a reboot
  there), the run was made again and the 24 runs completed.

## Tenth round: what Alekfull-ARTFLIX's still view repaints

The ninth round left Alekfull-ARTFLIX's still view presenting 21 to 24
frames a second, each repainting some 132,000 pixels for something else
than its video, 15 to 17 ms of work, the pacer holding the loop on three
refreshes. This round names what is repainted, why it took that long and
why it came at that pace, and changes three things[^runs10].

**What changes.** The display list census (`MISTERSTATION_PERF_CENSUS`)
of the control's still view (5 s, 105 frames presented) has 49 or 50
commands a frame, the video's key among them (the game video plays in
the menu core's layer, shown by the decoder thread since the ninth
round). Three commands change from a frame to the next, all three
elements of the theme's default system view (the subset `systemview`'s
first entry, `Cobalto`, with `iconanim` on), each animated by a storyboard
repeating forever:

| Element | Place (1920x1080) | Storyboard | What the frame log sees |
|---|---|---|---|
| `logohue`, a 184x94 picture tinted `ff6060` | 108,39, 180x89 | opacity 0 -> 1, 3 s, back, forever | its alpha |
| `playbutton`, a 131x123 picture at 80x75 | about 131,673, up to 108x104 turned | a turn from -360°, 0.8 s, forever | its angle and bounds |
| `play2`, the same picture size | 147,689, 79x72 | opacity 0.7 -> 0.2, 1.8 s, back, forever | its alpha |

So the screen legitimately changes: the animations are the theme's, at
the 30 steps a second MiSTerStation gives infinite storyboards (Batocera
steps them every frame). The frame repaints two rectangles, about 16,000
and 11,000 pixels; the frame log's 132,000 "presented" pixels are their
bounding box (180x738 pixels), not what is drawn or copied (the
rectangles alone go to the page).

**Why 15 ms for 27,000 pixels.** Under the two rectangles lie the
theme's two full-screen pictures (the system's art and
`overlaycobalto.png`, 1920x1080 drawn filtered into the screen's
1842x1002 inside, the theme's border around), a full-screen
`strglow.png` (a transparent picture whose storyboard ended, still
drawn) and the logo or the play buttons over them: four to five layers
of `GL_LINEAR` pixels, about 37 ns a pixel for each full-screen picture
and 67 ns for the tinted logo (the per-command dump,
`MISTERSTATION_PERF_DUMP`: 165, 170 and 140 µs for a 180x25 band of the
three full-screen pictures, 300 µs for the logo's). The layer cache,
which copies the layers under a moving element instead of drawing them,
took no rectangle under 32K pixels. The control's main thread spent 10.5
to 13.6 ms of CPU a frame at the median (`GL_LINEAR` loops 5 ms, the
turned play button 1.4 ms, making the display list 0.7 to 1.3 ms), and
2.5 to 3 ms for each frame between two steps that changed nothing.

**Why three refreshes.** A sampling of the main thread through `gdb`
(400 stops over the still view, a profiling build of the control)
found it running 38 % of the time, holding its frames for the pacer
(the vertical blank's `ioctl`) 36 %, and waiting for input with nothing
to draw 26 %. The infinite storyboards stepped once 33 ms had passed.
After a step's frame (10 to 13 ms), the next frame changed nothing (13
ms passed) and the loop waited a frame period (16 ms) from that frame's
own start; the next one changed nothing either (29 ms) and waited again;
the step came 45 ms after the last. Two 60 Hz refreshes, 33.3 ms, are 32
to 34 whole milliseconds of the loop's ticks: even with frames on the
refreshes a 33-ms step missed its second refresh about every other time.
The pacer counted those waits as the next frame's work (15 to 17 ms
"work" in fan.py, 29 to 45 ms from the last table to a step's frame
ready) and held the frames on three refreshes (50 ms) or let them come
every 45 ms: 21 to 24 frames a second either way. (The eighth round
tried leaving the loop's waits out of the frames' time with the video's
pictures then the bound; the waits themselves, not on the refreshes,
were the cause.)

**The changes.**

* **The layer cache takes small areas over costly layers**
  (`software/layer_cache.rs`, `MIN_WORK`): a dirty rectangle is cached
  when the layers under it amount to 40K pixels of one plain layer (a
  scaled or filtered picture counting twice; 32K pixels under 1.25
  layers, the floor before), so a small area over many or filtered
  layers qualifies; a cursor or a few glyphs over a background are still
  drawn. Bit for bit the same pixels (the cache's randomized tests, and
  `layer_cache_takes_small_areas_under_filtered_layers`). The buffer is
  the cache's frame-sized one (8.3 MB at 1080p), kept while the
  animation runs, as for a larger one.
* **Infinite storyboards step every second refresh**
  (`storyboard_animator::INFINITE_PERIOD_MS` 33 -> 30 ms, the nine-patch
  pulse's too): still at most every second refresh at 60 Hz (30 a
  second), now evenly; `infinite_storyboards_step_every_second_refresh`
  replays the loop on a paced 60 Hz display, with a millisecond of
  wake-up jitter (every step two refreshes apart; with 33 ms, more than
  ten steps of 300 three refreshes apart).
* **The frames that change nothing end on a refresh** (MiSTer's menu
  core with two pages, `Surface::wait_refresh`): such a frame waits for
  the next vertical blank, as ES's swap with `VSync` does, so the next
  frame starts on one; the next frame's own time, for its pacing,
  starts at the end of that wait while it comes within the four
  refreshes the pacer holds (`Pacer::refreshed`; a first build that
  only took the waits out still counted the frames' few milliseconds
  before them, below; `frames_after_waits_for_a_refresh_are_timed_from_the_wait`).
  The
  frames elided as static keep the loop's wait, which an input ends
  early. `perf-stats` builds: `MISTERSTATION_PERF_OFF=refresh` and
  `small-layers` turn the first and last change off, for the board's
  comparison.

**The board** (the menu core `ng-fix1`, the converted videos' home, the
control ed5fde84 and the branch interleaved, two rounds; fps and the
intervals' p50 / p90 as fan.py reads them, fan.py's work p50, the main
thread's CPU a presented frame (p50), the pixels drawn a frame (p50);
the held carousel's last 1.3 s; runs `tr2-ctl-R`, `tr2-new-R`)[^runs10]:

| Theme | Phase | Control | Branch |
|---|---|---|---|
| Alekfull-ARTFLIX | still view (5 s) fps | 22.9, 22.4 | **27.8, 28.4** |
| Alekfull-ARTFLIX | still view interval p50 / p90 (ms) | 34.8 / 50.0, 39.8 / 51.1 | 33.6 / 47.0, 33.4 / 48.6 |
| Alekfull-ARTFLIX | still view intervals on 2 / 3 refreshes | 56 / 49, 60 / 46 | **97 / 19, 98 / 16** |
| Alekfull-ARTFLIX | still view work p50, main CPU p50 (ms) | 15.0, 8.7; 15.4, 10.0 | **5.5, 7.6; 8.5, 11.1** |
| Alekfull-ARTFLIX | still view pixels drawn p50 | 137,000, 139,000 | **87,000, 88,000** |
| Alekfull-ARTFLIX | held carousel fps | 23.6, 22.5 | **29.8, 29.6** |
| Alekfull-ARTFLIX | game list (whole phase) fps | 11.4, 11.6 | 12.0, 12.2 |
| art-book-next | held carousel fps | 32.8, 33.6 | 33.9, 31.6 |
| art-book-next | game list (whole phase) fps | 16.8, 17.0 | 16.8, 16.9 |
| carbon-batocera | held carousel fps | 46.0, 39.4 | 41.1, 44.4 |
| carbon-batocera | game list (whole phase) fps | 15.8, 15.7 | 17.1, 16.0 |
| Hypermax-Plus-PixN | still view fps | 19.6, 19.5 | 17.9, 18.9 |
| Hypermax-Plus-PixN | held carousel fps | 18.9, 16.0 | 18.5, 18.0 |
| carbon | held carousel fps | 60.0 (and 60.0, 60.0 in the first build's rounds) | 60.0 (and 60.0, 60.0) |

* **Alekfull-ARTFLIX**: its still view 22.4-22.9 -> 27.8-28.4 frames a
  second, on the grid of two refreshes (97 and 98 intervals of 137 and
  138, against 56 and 60 of 114 and 112): the 30 steps a second of its infinite storyboards, a
  step's frame now and then late (on three refreshes) or a video's
  start (below); the work a frame 15 -> 5.5 to 8.5 ms, the pixels drawn
  137,000 -> 87,000 (the two filtered pictures copied from the layer
  cache under the logo and the play button). Its held carousel 22.5-23.6
  -> 29.6-29.8 fps (its animations keep running there too). The main
  thread's share of a core over the still view 33-35 % -> 35-38 % (more
  frames, each cheaper); `VmHWM` 129.4 -> 130.2 to 131.4 MB (the layer
  cache's buffer, which its carousel and transitions made in the control
  too).
* **A first build** (`tr-ctl-R`, `tr-new-R`, two rounds the day before)
  only took the refresh waits out of the next frame's time: ARTFLIX the
  same (22.0, 22.2 -> 29.4, 27.4 fps), but on art-book-next's game list
  the frames of a list's step, five or six refreshes after the last one,
  counted the frames that changed nothing before them (2 to 4 ms each),
  needed two refreshes, and raised the pace to three for the short
  animation after the step (the held list's last 1.3 s 21.2, 18.3 ->
  12.3, 11.9 fps). The final rule times a frame from the last refresh
  wait only while it comes within the four refreshes the pacer holds:
  a frame further from the last one is not paced, as before. The board
  runs above are of a build between the two (`tr2-new-R`: the time from
  the last wait, without that bound): the held list's last 1.3 s 17.2,
  18.7 -> 13.6, 14.4 fps there (its whole list phase 16.8 to 17.0 in
  both); the bound, which gives such frames the control's own path, is
  not measured on the board (the campaign's last runs were stopped,
  below).
* **The changes apart** (first build, one run, `tr-noref-1`): the layer
  cache and the 30-ms step without the refresh waits gave ARTFLIX's
  still view 24.8 fps (42 intervals of 125 still on three refreshes).
* **Hypermax-Plus-PixN** (its video on the CPU's path, 38 ms of work a
  frame): the still view within its spread (17.1 to 19.6 fps in the
  control's four runs of both campaigns, 17.9 to 19.6 in the branches'),
  more intervals on four refreshes (17 to 26 against 3 to 9 of the
  control's two final runs: a frame without the video's picture now
  ends on a refresh, the next one's 38 ms then miss a slot more often);
  its held carousel within its spread.
* **carbon-batocera, art-book-next, carbon**: within their spread (their
  system views are still; no infinite storyboard).
* **Underruns**: the core's counter moved during carbon-batocera's runs
  in both binaries (14 to 125 lines a run for the control, 1 to 57 for
  the branches), by 1 to 9 on art-book-next in both, none elsewhere. No
  oops; Main's mode (`8888 1 1920 1080 7680`) back after the runs.
* **Not run**: the final rounds' last pairs (carbon's second round,
  Hypermax-Plus-PixN's second round's branch run came through) and the
  final build's changes apart were stopped with the campaign (the PC
  ran low on memory); the theme sweep was not run (the layer cache's
  pixels are bit for bit the same, by its randomized tests; the other
  changes are timing).

**The final build on the board** (the integrator's campaign of
2026-12-13: the branch's last commit against main ed5fde84, both
`perf-stats` builds, the menu core `ng-fix1`, the converted videos'
home, interleaved; four rounds on Alekfull-ARTFLIX, art-book-next and
Hypermax-Plus-PixN, two on carbon-batocera and carbon; runs
`tr3-ctl-R`, `tr3-new-R`)[^runs10b], fps per phase (`fan.py`):

| Theme, phase | Control (ed5fde84) | Branch |
|---|---|---|
| ARTFLIX still view | 21.5, 21.8, 22.0, 23.1 | 26.2, 26.9, 29.3, 29.6 |
| ARTFLIX held carousel | 22.6, 22.8, 23.6, 24.1 | 29.0, 29.4, 29.6, 29.7 |
| ARTFLIX back to the system view | 18.6, 18.6, 18.7, 19.2 | 21.2, 21.2, 21.3, 21.4 |
| art-book-next held carousel | 31.6, 31.6, 32.7, 34.0 | 33.2, 33.2, 33.6, 33.9 |
| art-book-next held list | 18.6, 20.0, 20.5, 21.5 | 16.7, 18.1, 18.7, 21.6 |
| art-book-next back to the system view | 25.0, 26.4, 27.9, 29.7 | 14.5, 28.8, 30.2, 31.7 |
| art-book-next whole list | 16.5, 16.8, 16.8, 16.9 | 16.7, 16.9, 17.0, 17.4 |
| carbon-batocera held carousel | 41.9, 49.9 | 42.6, 53.8 |
| carbon-batocera held list | 20.5, 21.9 | 24.9, 25.2 |
| Hypermax-Plus-PixN still view | 17.4, 18.0, 18.4, 19.9 | 18.7, 18.9, 19.0, 19.8 |
| Hypermax-Plus-PixN whole list | 10.7, 10.7, 10.8, 11.1 | 8.6, 10.6, 10.9, 11.1 |
| carbon held carousel | 60.0, 60.0 | 60.0, 60.0 |

* The art-book-next held list's regression of the build between the two
  is gone with the bound: one run of four lower (16.7, the same run's
  return to the system view 14.5, Hypermax-Plus-PixN's list 8.6 in the
  same round), the other three within the control's spread.
* `VmHWM`: ARTFLIX 129.5 to 130.5 MB in both (one branch run 139.5),
  Hypermax-Plus-PixN 176.6 to 177.3 MB against 171.1 to 173.7 (about
  4 MB more: the layers the cache now keeps under small areas), the
  others unchanged.

## Eleventh round: Hypermax-Plus-PixN's turned video

Hypermax-Plus-PixN's system view plays a game video (the converted
home's `{random}` snap: 640x480 MPEG-2 at 30 fps, no sound track) in a
box turned by 4 degrees with rounded corners[^theme]: the menu core's
video layer, which scales axis-aligned rectangles, cannot take it, so
each picture is converted to RGBA, copied into a texture and drawn by
the rasterizer as two turned triangles. The tenth round's runs showed
14 to 16 of its 30 pictures a second; this round finds where a picture's
time goes and cuts it[^runs11].

**Counting a picture's costs.** `perf-stats` builds' `perf-video` lines
now also carry, a second at a time, the decoder thread's own CPU time
decoding and converting (`CLOCK_THREAD_CPUTIME_ID`: without its waits
for a core), the UI thread's copies of the pictures into the texture,
and the menu core's side (`perf_stats::raster`): its frames and their
time from its busy clocks (133.33 MHz), the main thread's waits for it
before an upload, the uploads' writes and bytes, and the half-size
frames' areas[^video11]. A build of the control with the counters alone
(6ce40ad0's behaviour, run `tv-diag-1`), the still view (5 s) and the
return to the system view (31 s), per picture shown or per frame:

| Where | Step | Still view | Back to the system view |
|---|---|---|---|
| decoder thread | decode (wall / own CPU) | 7.9 / 3.8 ms | 8.3 / 3.8 ms |
| decoder thread | convert to RGBA at 467x368, the rounded corners (wall / own CPU) | **39.4 / 30.2 ms** | 38.6 / 30.3 ms |
| decoder thread | pictures dropped late, a second | 9.2 of 28.3 | 9.9 of 29.1 |
| main thread | copy into the texture (RGBA to `0xAARRGGBB`) | **10.8 ms** | 10.1 ms |
| main thread | the turned triangles' rows (every turned picture of the view) | **15.6 ms** | 15.1 ms |
| main thread | the upload: waiting for the core, writing (0.55 MB) | 6.3, 2.4 ms | 7.6, 2.4 ms |
| main thread | `present` (the previous frame waited for, the refresh) | 7.4 ms | 8.1 ms |
| menu core | a frame (960x540, everything redrawn) | **38.6 ms** | 38.5 ms |
| screen | frames a second, pictures shown a second | 19.7, 15.7 | 18.6, 15.0 |

Three bounds of about 40 ms each, one after the other: the decoder
(decode and convert, 47 ms a picture: it drops a third of them late),
the main thread (38 ms of work a frame) and the core's frame (39 ms).
The 40 ms "to convert" of the ninth round is libswscale scaling and
converting in one pass: 26.9 ms a picture on an idle board, 30 in the
process (the bench below).

**The changes**, each generic (a video drawn as a texture, a picture
converted to another size, a rasterized frame that changes a part of
the screen), none tied to a theme:

* **Two passes** (`ffmpeg_shim.c`'s `ms_video_convert`): 8-bit 4:2:0
  pictures converted to another size are scaled as planes first, then
  converted at their new size. On the board (`bench_decode`, one thread,
  idle, ms a picture): 640x480 to 467x368 `0xAARRGGBB` 26.9 in one pass,
  **17.4** in two (RGBA 13.9; the unscaled 640x480 8.4; a width multiple
  of 16 gains nothing, the second pass is not libswscale's NEON path).
  The colors are the one pass's within a few levels (the planes'
  rounding)[^video11].
* **Rounded corners on the renderer's texels**: `roundCorners` alone
  changes the alpha byte, which RGBA and `0xAARRGGBB` both have
  (`PictureEffects::alpha_only`, `apply_alpha`): such pictures are
  converted to the texture's texels, no reordering on the UI thread.
* **The pictures handed over, not copied**: the decoder's buffers are
  words, and the UI thread swaps a whole `0xAARRGGBB` picture into the
  texture (`Texture::swap_argb`: the texels, the version, the change,
  the opacity the decoder knows), the texture's previous texels going
  back to the decoder for its next picture; RGBA pictures and released
  textures (GPU backends) are copied as before.
* **Rasterized frames drawn in part** (`raster::translate_area`,
  `HalfPages::drawn_area`): a frame that changes a part of the screen
  has the core draw the part its page misses (its changes and the
  previous frame's), the commands clipped to it, those outside left out
  (no row computed, no upload); the core's `area` words, until now the
  whole frame ([compositor notes](../porting/mister-fpga.md), "Frames
  drawn in part"). A bottom image moving in the FPGA's layer changes no
  pixel of these frames. Hypermax-Plus-PixN's view animates more than its
  video (its logo, its character and its console pictures move all the
  time): the part is 60 to 70 % of the frame, not the video's 38 %.

**Each change on the board** (single runs of the branch as it grew, the
still view, against `tv-diag-1`; the campaign below has the spread):

| Build | pictures shown a second | convert, own CPU (ms) | copy (ms) | rows (ms) | core frame (ms) | fps |
|---|---|---|---|---|---|---|
| control (`tv-diag-1`) | 15.7 | 30.2 | 10.8 | 15.6 | 38.6 | 19.7 |
| two passes, corners on the texels (`tv-try-1`) | 18.0 | 18.8 | 7.3 | 14.5 | 38.8 | 19.7 |
| and the frames in part (`tv-try-4`) | 19.7 | 17.0 | 6.1 | 9.4 | 29.4 | 21.2 |
| and the pictures handed over (`tv-try-5`) | 19.7 | 17.9 | 0 | 8.5 | 28.6 | 25.3 |

(`tv-try-2` and `tv-try-3`, with counters of why a frame's changes were
unknown, found every frame drawn whole: the moving wallpaper in the
FPGA's layer had been taken for a change of the frame.)

**The board** (the menu core `ng-fix1`, the converted videos' home;
the control is 6ce40ad0 with the counters alone, `tv-ctl-R`, the
branch's final build `tv-new-R`, three interleaved rounds; fps per phase
as fan.py reads them, the held phases their last 1.3 s; pictures shown
a second from the `perf-video` lines)[^runs11]:

| Theme, phase | Control | Branch |
|---|---|---|
| Hypermax-Plus-PixN still view fps | 19.9, 19.2, 19.7 | **27.1, 21.7, 26.1** |
| Hypermax-Plus-PixN still view, pictures shown a second | 16.3, 16.0, 14.8 | **25.8, 21.3, 21.8** |
| Hypermax-Plus-PixN held carousel fps | 18.4, 19.1, 19.2 | **20.0, 24.7, 26.1** |
| Hypermax-Plus-PixN carousel, pictures shown a second | 16.6, 16.4, 16.9 | **24.2, 21.4, 23.2** |
| Hypermax-Plus-PixN back to the system view fps | 18.7, 19.0, 19.4 | **26.1, 25.6, 24.7** |
| Hypermax-Plus-PixN back, pictures shown a second | 15.7, 16.7, 16.7 | **24.5, 24.5, 23.7** |
| Hypermax-Plus-PixN pictures dropped late a second (still view) | 9.1, 7.3, 10.6 | 0.0, 0.0, 2.4 |
| Hypermax-Plus-PixN core frame (ms) | 38.5 to 38.7 | 28.7 to 29.1 |
| Hypermax-Plus-PixN main thread CPU a frame, still view (ms) | 20.9, 27.5, 23.7 | 17.0, 14.2, 14.4 |
| Hypermax-Plus-PixN whole list fps | 10.7, 11.6, 10.9 | 10.4, 9.5, 11.3 |
| Hypermax-Plus-PixN `VmHWM` (MB) | 173.6, 172.3, 183.6 | 174.8, 175.8, 171.3 |
| Alekfull-ARTFLIX still view fps | 27.9, 29.9, 29.9 | 29.0, 27.8, 29.8 |
| Alekfull-ARTFLIX held carousel fps | 29.9, 29.8, 29.0 | 30.0, 29.2, 29.7 |
| Alekfull-ARTFLIX back fps | 21.6, 21.6, 22.0 | 21.7, 21.6, 21.6 |
| Alekfull-ARTFLIX whole list fps | 11.9, 12.7, 12.1 | 12.5, 12.0, 12.6 |
| Alekfull-ARTFLIX held list fps | 19.1, 21.8, 14.6 | 11.6, 9.7, 13.0 |
| art-book-next held carousel fps | 34.4, 34.0, 33.2 | 31.6, 33.9, 33.5 |
| art-book-next back fps | 29.1, 33.3, 29.5 | 28.6, 27.2, 27.9 |
| art-book-next whole list fps | 17.4, 18.4, 17.7 | 16.9, 16.8, 17.2 |
| carbon-batocera held carousel fps | 46.0, 41.1, 43.5 | 42.3, 54.3, 55.3 |
| carbon-batocera back fps | 10.4, 10.6, 15.1 | 17.0, 16.7, 17.3 |
| carbon-batocera whole list fps | 17.0, 17.0, 17.6 | 17.5, 16.9, 17.1 |
| carbon held carousel fps | 60.0, 60.0, 60.0 | 60.0, 60.0, 60.0 |
| carbon back fps | 11.1, 11.6, 10.7 | 10.7, 10.6, 10.2 |

* **Hypermax-Plus-PixN**: its turned video's pictures 15 to 17 a second
  -> 21 to 26 in every phase where it plays (the decoder drops almost
  none: its conversion 30 -> 17 to 19 ms of CPU a picture), the still
  view and the return 19 to 19.9 -> 21.7 to 27.1 fps (on the grid of two
  refreshes in five of the six: intervals of 33.5 to 34 ms at the median, the
  frames 30 to 32 ms of work; one still view on three, 45 ms), the held carousel 18.4 to 19.2 ->
  20.0 to 26.1. Per frame: the copy gone (render 9 -> 1 ms), the rows
  14 -> 9 ms, the core's frame 38.6 -> 29 ms (its part, 60 to 70 % of the
  screen, drawn), the process's CPU 66 to 70 -> 40 to 54 ms a frame.
  What bounds it now: the core's 29 ms, which the main thread's upload
  waits for (11 to 16 ms a frame, the video's texture written once the
  core is done with the frame before). Its game list (the CPU's frames)
  within its spread.
* **Alekfull-ARTFLIX** (its videos in the FPGA's layer, its frames the
  CPU's): every phase within the control's, but the held list's last
  1.3 s (11 to 16 frames): 9.7 to 13.0 against 14.6 to 21.8 this time;
  the tenth round's eight runs of the same code as the control gave 11.3
  to 17.1 there (work 23 to 35 ms a frame, as the branch's 29 to 30),
  and the whole list phase is the same (12.0 to 12.6 against 11.9 to
  12.7 fps, 25 pictures a second shown in both): the window's spread,
  nothing of the branch runs in those frames (no rasterized frame, no
  converted picture).
* **art-book-next** (the CPU's frames in its return and list): within
  the tenth round's spread (its return 14.5 to 31.7, its list 16.5 to
  17.4 fps over eight runs), the branch's runs on its low side.
* **carbon-batocera**: the held carousel within its spread (41 to 55
  fps a run); its return to the system view 10.4 to 15.1 -> 16.7 to
  17.3 fps (more frames in its transition; not looked into further). **carbon**: unchanged
  (60 fps held; its return's transition is shown in fewer, earlier
  frames: 432 against 578 ms to its 1080p frame in the first pair).
* **Underruns**: the core's counter moved in art-book-next's runs (3 to
  10 lines a run, both binaries) and carbon-batocera's (7 to 20, both),
  none elsewhere. No oops; Main's mode (`8888 1 1920 1080 7680`) back
  after the runs. `VmHWM` within the control's spread.

**A confirmation against main itself** (the integrator's campaign of
2026-12-14: the branch against main 6ce40ad0 without the counters, both
`perf-stats` builds, three interleaved rounds on the themes whose
spread was in doubt; runs `tw-ctl-R`, `tw-new-R`)[^runs11b], fps per
phase (`fan.py`):

| Theme, phase | Control (6ce40ad0) | Branch |
|---|---|---|
| Hypermax-Plus-PixN still view | 19.0, 19.2, 19.9 | 24.8, 25.4, 25.1 |
| Hypermax-Plus-PixN held carousel | 16.2, 17.1, 19.7 | 23.9, 20.8, 23.7 |
| Hypermax-Plus-PixN back to the system view | 19.1, 18.4, 18.3 | 23.7, 23.0, 26.0 |
| Hypermax-Plus-PixN whole list | 11.1, 11.1, 11.2 | 10.7, 10.4, 11.0 |
| ARTFLIX still view | 27.4, 27.2, 27.0 | 29.8, 29.3, 26.6 |
| ARTFLIX held carousel | 28.5, 29.3, 29.1 | 29.0, 29.1, 30.5 |
| ARTFLIX held list | 12.5, 12.1, 13.9 | 13.1, 13.2, 11.8 |
| art-book-next held list | 19.8, 18.1, 20.4 | 21.4, 20.3, 20.5 |
| art-book-next back to the system view | 30.6, 27.4, 30.2 | 31.5, 29.1, 29.5 |
| art-book-next whole list | 17.1, 16.9, 17.2 | 17.1, 16.7, 16.9 |

ARTFLIX's held list and art-book-next's return and list, low in the
campaign above, are within main's spread here: the counters' control
had drawn them high. `VmHWM` within each other's spread.

## The closing reference

The owner closed this study on 2026-12-14: no further optimisation, a
last campaign of main as it stands as the reference (main 598ace49, a
`perf-stats` build, the menu core `ng-fix1`, the converted videos'
home, three rounds over every campaign theme; runs `final-R`)[^final],
fps per phase (`fan.py`; the held carousel is its last 1.3 s):

| Theme | Still view | Carousel | Held carousel | Whole list | Back to the system view | `VmHWM` (MB) |
|---|---|---|---|---|---|---|
| carbon | static | 55.0-56.8 | 56.9-60.0 | 10.5-10.6 | 10.3-11.5 | 54.7-56.3 |
| carbon-2021 | static | 56.1-56.3 | 60.0-60.2 | 6.1-9.3 | 10.2 | 54.9-56.4 |
| art-book-next | static | 30.0-32.1 | 32.0-33.3 | 16.9-17.2 | 27.0-29.5 | 66.0-66.4 |
| carbon-batocera | static | 32.5-41.8 | 44.9-53.8 | 16.7-17.4 | 7.1-21.5 | 94.4-97.1 |
| knulli | static | 28.4-29.5 | 30.1-32.7 | 5.6-6.0 | 8.8-25.9 | 72.8-76.6 |
| NeoGeo | static | (none) | (none) | 4.4 | 11.4-14.8 | 79.4-79.9 |
| Alekfull-ARTFLIX | 26.7-29.4 | 28.7-29.5 | 29.2-29.9 | 11.7-12.3 | 21.2-21.6 | 130.3-133.0 |
| Hypermax-Plus-PixN | 21.6-25.3 | 22.5-23.8 | 20.0-24.3 | 9.9-10.8 | 23.1-24.7 | 171.2-174.9 |

No oops in any run; Main's mode back after each. Every theme's held
carousel is at 30 fps or above but Hypermax-Plus-PixN's, whose system
view is drawn in half-size frames throughout (its turned video and
animations change every frame): a known limit. The items below are
kept as notes, not as work to do: a half-size level would speed up
frames already shown at half size, while the way out of them (a turned
video layer and the animations composed by the menu core over a still
1080p page) is a core change the closing leaves for later.

## Left

Not pursued since the closing (above); kept for whoever reopens the
study.

* **Hypermax-Plus-PixN's core frame** (eleventh round): 29 ms for the
  part its animations change; most of it the 1080p pictures under them
  (the full-screen `background13` and `player.png`, the character) read
  at two texels a pixel: a half-size level of a still picture for the
  core (the section 12's step 4, below) is the next lever, then the
  main thread's uploads waiting for the core (10 to 15 ms a frame).
* **Hypermax-Plus-PixN's decoder**: about one of the two cores for the
  1080p H.264 video (decoding alone: its P pictures are all
  references); the re-encoding option (off by default) is the answer for
  such videos; giving the main thread priority over the decoder would
  trade the video's smoothness for the UI's frames (an owner's call).
* **The core's turned rows for Hypermax-Plus-PixN**: with the video's
  upload smaller the main thread now waits for the core's frame (its
  `present` 8 to 12 ms a frame): the core's drawing of the turned
  triangles is the next bound of this view. (Eleventh round: the core's
  frame measured, 38.6 ms whole, 29 ms for the part that changes; see
  "Hypermax-Plus-PixN's core frame" above.)
* **The other regions the CPU writes** (the picture layers' slots, the
  camera pages, the sprites, the video ring) still go through
  `/dev/mem`: the window could map them too (all after `smem_start`),
  at the cost of their page tables from the first acquisition; they are
  written at rest or on the decoder's thread, not in the motion frames
  (the sixth round).
* **The turned rows** (about 3 µs a row on the board, 4,550 a frame): the
  span's ends are tested pixel by pixel with `f32` weights (some ten
  tests a row); an incremental test along the row, exact with the
  reference's, would cut most of them.
* **The motions' ends in a held carousel** (above): `CALM` counts
  frames, not time; each end costs a 1080p repaint and the next step a
  1080p first frame, 180 to 870 ms each on the CPU. The largest frames a
  hold has now.
* **The pacer after a slow frame** (eighth round): a held carousel's
  step bursts no longer hold the pace on two refreshes; a hold's first
  frames still raise it until the window is full.
* **A step's `render`** (15 to 48 ms): the new system's glowing texts'
  coverage and SVG logos made on the main thread.
* **A half-size level for the core** (the 1080p pictures read at two
  texels a pixel, the section 12's step 4) is not the lever on
  carbon-batocera (its core frame is 14 to 15 ms); it would be for the
  1080p pictures of a theme or a scrape (an 8 MB upload, 2 MB at half
  size), made on the loader thread with the texels.
* **The glow's bake for each new alpha** (2.9 ms a frame in
  carbon-batocera's fades): `glow_alpha` walks 8 x `glowSize` ring
  offsets per covered pixel.
* **A motion's first frames**: the 1080p first frame (150 to 500 ms) and
  the uploads of what the motion shows (130 to 430 ms in the second
  frame) are now a hold's largest intervals.
* **The pacer's hysteresis in a held carousel** (eighth round): the
  slow frames counted per refresh, as a try of one refresh less, sooner
  for bursts; the margin of the way down (15.0 ms) still cuts through
  frames bound by the core's draw (14 to 15.5 ms).
* **A video's pictures on the software path** (ninth round): a video
  the menu core's layer cannot take (Hypermax-Plus-PixN's turned one)
  is drawn by the UI's frames, one picture a frame: its pictures are
  still bound to the loop's pace (14 to 16 a second there; the eleventh
  round's frames are faster, the pictures still one a frame). The
  decoder thread could make the picture resident in the core's memory
  itself (as the loader's uploads ahead), but the frame that draws it is
  still the UI's.
* **Alekfull-ARTFLIX's video starts** (tenth round): each new random
  video (`slideRight`, after 0.2 s) repaints its sliding area, 446,000
  pixels a frame (30 to 60 ms), and the key's appearance the whole
  screen (100 to 250 ms): the layers under the slide could be cached, or
  the slide done by the video layer's place.
* **The frames between two steps** (tenth round): an infinite
  storyboard's two frames a step that change nothing still cost an
  update, a display list and its comparison (2 to 3 ms each, 60 a
  second); the throttled storyboards could let those frames be elided,
  if the loop's wait then still ended on a refresh.
* **The refresh waits' bound on the board** (tenth round): the final
  rule (a frame timed from the last refresh wait only within four
  refreshes) and the changes apart are to be measured on the board;
  Hypermax-Plus-PixN's still view, whose 38-ms frames miss a slot more
  often after a frame without a picture, to be looked at with it (the
  refresh wait could be kept to paces of one refresh).
* **NeoGeo's rasterizer timeout** (above): the frame the core does not
  finish, to be captured (`MISTERSTATION_PERF_DUMP`) and replayed
  against the core's model.

[^raster]: A textured-quad rasterizer in the MiSTer's FPGA
[^runs]: The main thread's motion frames: board runs
[^perf]: The frame log (perf-stats): the main thread's steps (Phase)
[^runs10b]: The final build of the tenth round: board runs
[^help]: Base components porting notes: the help bar kept
[^resources]: Core resources porting notes: a decoded image's texels made on the loader thread
[^video]: Video porting notes: half-size motion frames (MiSTer)
[^theme]: Hypermax-Plus-PixN: the system view's backgroundvideo
[^runs4]: The pictures' uploads ahead: board runs
[^runs6]: The ends of a held motion: board runs
[^half]: Native backend porting notes: half-size motion frames, a held direction
[^fast]: Compositor porting notes: fast uploads
[^runs7]: Write-combined uploads: board runs
[^pacing]: Compositor porting notes: even frame pacing (P1080-5), held carousel steps
[^runs8]: The pacer's three refreshes: board runs
[^runs9]: A video's pictures and the UI's loop: board runs
[^video9]: Compositor porting notes: buffers and pictures, the pictures shown by the decoder thread
[^runs10]: Alekfull-ARTFLIX's still view: board runs
[^runs11]: Hypermax-Plus-PixN's turned video: board runs
[^runs11b]: Hypermax-Plus-PixN's turned video: the confirmation against main
[^final]: The closing reference: board runs
[^video11]: Video porting notes: two passes, the rounded corners on the renderer's texels, the perf-video counters
