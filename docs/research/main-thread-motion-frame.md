---
type: Research Report
title: "The main thread's motion frame on the DE10-Nano"
description: "Where the main thread's time goes in a held carousel's motion frame once the menu core's rasterizer draws it (Hypermax-Plus-PixN, carbon-batocera, art-book-next at 1920x1080): the frame log's step timers, the steps' costs, what was changed (the uploads after the translation, the help bar kept, the decoded images' texels made on the loader thread, the turned rows' ends tested once, the glowing texts' coverage kept, a video's pictures converted at the half-size frames' size) and their board measurements, the first round's runs without the bundled resources, what was tried and what is left."
tags: [research, performance, mister, de10-nano, rasterizer, main-thread, carousel, help, textures, video]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-10T14:00:00Z }
sources:
  - { id: raster, resource: mister-fpga-rasterizer.md, title: "A textured-quad rasterizer in the MiSTer's FPGA (sections 11 and 12: the turned triangles, the overlap of the core's frame with the next one's)" }
  - { id: runs, resource: "board campaign notes of 2026-12-08 to 10 (not published: runs cpu-a1, cpu-probe1, cpu-k1, cpu-k2, cpu-f1, hv-ctl, hv-hv1 on the DE10-Nano; MiSTerStation's branches cpu-frame on raster-p5 and hv-video)", title: "The main thread's motion frames: board runs" }
  - { id: perf, resource: ../../src/core/perf_stats.rs, title: "The frame log (perf-stats): the main thread's steps (Phase)" }
  - { id: help, resource: ../porting/core-components-base.md, title: "Base components porting notes: the help bar kept" }
  - { id: resources, resource: ../porting/core-resources.md, title: "Core resources porting notes: a decoded image's texels made on the loader thread" }
  - { id: video, resource: ../porting/core-video.md, title: "Video porting notes: half-size motion frames (MiSTer)" }
  - { id: theme, resource: "Hypermax-Plus-PixN's Menu-01.xml (the board's sweep copy, read only)", title: "Hypermax-Plus-PixN: the system view's backgroundvideo" }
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

## Left

* **Hypermax-Plus-PixN's decoder**: about one of the two cores for the
  1080p H.264 video (decoding alone: its P pictures are all
  references); the re-encoding option (off by default) is the answer for
  such videos; giving the main thread priority over the decoder would
  trade the video's smoothness for the UI's frames (an owner's call).
* **The core's turned rows for Hypermax-Plus-PixN**: with the video's
  upload smaller the main thread now waits for the core's frame (its
  `present` 8 to 12 ms a frame): the core's drawing of the turned
  triangles is the next bound of this view.
* **A write-combined mapping of the cores' DDR** (760 MB/s against 98
  MB/s): every rasterizer upload (this video's 0.69 MB, carbon-batocera's
  8 MB pictures) 7.7 times shorter. `MiSTer_fb`'s `mode` sets `smem_len =
  stride * height` with no limit and its `mmap` is write-combined, so a
  mode tall enough to reach the rasterizer's arena (`0x36000000` to
  `0x3E010000`: about 61,200 rows of 7,680 bytes) would map it; the
  console's 2160-row lesson (fbcon resizing to the mode in `KD_TEXT`, a
  kernel oops) applies, and the driver clears only its own 8 MB on a
  mode write. Not tried (a kernel-facing change, the owner's decision).
* **The turned rows** (about 3 µs a row on the board, 4,550 a frame): the
  span's ends are tested pixel by pixel with `f32` weights (some ten
  tests a row); an incremental test along the row, exact with the
  reference's, would cut most of them.
* **carbon-batocera's 8 MB picture uploads** (85 ms at 98 MB/s, in the
  carousel's steps): a half-size level for the core's half-size frames
  (the section 12's step 4, which built them inside the motion) made at
  rest, or on the loader thread with the texels.
* **The glow's bake for each new alpha** (2.9 ms a frame in
  carbon-batocera's fades): `glow_alpha` walks 8 x `glowSize` ring
  offsets per covered pixel.

[^raster]: A textured-quad rasterizer in the MiSTer's FPGA
[^runs]: The main thread's motion frames: board runs
[^perf]: The frame log (perf-stats): the main thread's steps (Phase)
[^help]: Base components porting notes: the help bar kept
[^resources]: Core resources porting notes: a decoded image's texels made on the loader thread
[^video]: Video porting notes: half-size motion frames (MiSTer)
[^theme]: Hypermax-Plus-PixN: the system view's backgroundvideo
