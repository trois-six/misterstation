---
type: Reference
title: "Theme cost sweep: where the software renderer's time goes, across all themes"
description: "Host measurement of the software renderer's pixel loops on 25 themes (the theme sweep's 24 plus the owner's NeoGeo) at 1920x1080, per screen and per loop kind, the drawing patterns behind the top kinds, and the levers ranked by their reach across themes."
tags: [performance, software-renderer, themes, ranking, de10-nano, fpga]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-06T15:10:00Z }
sources:
  - { id: sweep, resource: ../es-reference.md, title: "Reference ES build and the theme sweep (tools/theme-sweep)" }
  - { id: perf, resource: ./performance-baseline.md, title: "Performance baseline: the perf-stats harness" }
  - { id: raster, resource: ./mister-fpga-rasterizer.md, title: "A textured-quad rasterizer in the MiSTer's FPGA" }
  - { id: bglayer, resource: ./mister-fpga-background-layer.md, title: "A background layer composed by the MiSTer's FPGA" }
  - { id: backend, resource: ../porting/backend-native.md, title: "Backend porting notes (half-size frames, kept box averages, the quality ladder)" }
---

# Theme cost sweep: where the software renderer's time goes

> Part of the [research notes](index.md).
> See also: [rasterizer study](mister-fpga-rasterizer.md) ·
> [background layer study](mister-fpga-background-layer.md) ·
> [performance baseline](performance-baseline.md)

The owner's goal (2026-12-05): the theme engine optimized as much as
possible, whatever the theme. This note ranks the software renderer's
pixel loops **across all themes**, so that the next optimizations are
chosen by their total reach. Optimizations trigger on drawing patterns,
never on a theme, file or view name: the patterns below are described as
such, the theme names only say who has them.

# 1. Method

* **Program**: a release build with `perf-stats` and `sdl` (the
  profiling harness's features[^perf]), run on the PC (x86-64, native)
  with `--video sdl --renderer software` at 1920x1080 under Xvfb. The
  binary was built at 17:29 the same day from the tree of the layer
  census agent (the build lock was held by a Quartus compile for the
  whole hour budget); host frames are all full-size frames (no half-size
  frames, no quality ladder: those exist only on the MiSTer's
  framebuffer[^backend]).
* **Home**: the theme sweep's generated home (5 systems, 12 games each
  with image, thumbnail and marquee)[^sweep], `GamelistViewStyle`
  `detailed` where the theme declares it (all 24), `video` for NeoGeo.
  No videos (the build has no decoder): NeoGeo's system videos and every
  game video are left out, as they go to the FPGA's video layer on the
  MiSTer anyway.
* **Script**: `tools/theme-sweep/cost_sweep.py` (new, small): the still
  system view (1 s), the carousel (Right held 2.5 s; Down for the four
  vertical carousels: cyber, epicnoir, ckau-book, NeoGeo), the main menu
  opening and closing, entering the game list, the list (Down held
  2.5 s), 2 s of rest between phases. About 25 s a theme, three themes
  at a time.
* **Two passes**: one with `MISTERSTATION_PERF_TIMERS` only (the loop
  timers of `frames.tsv`, both threads summed: the per-kind numbers of
  section 2), one with `MISTERSTATION_PERF_DUMP=1` as well (every draw
  command logged with its loop, its time, its clip, its bounds, its
  texture size and its texture coordinates: the patterns of section 3).
  The dump's own log writes inflate the frame timers, hence the first
  pass; the dump's per-command times are taken before the write, except
  for a run of flat commands, timed once and logged per command with the
  time since the run's start (the script counts the run once).
* **Scale to the board**: the 2026-11-21 board sweep's list phase (full
  size frames on both sides) gives board loop time / host loop time
  between 5 and 12 for most themes, median 7.7. Board numbers below are
  that ratio applied, rough estimates only; glyphs weigh relatively more
  on the board (the board's list is mostly glyph time, the host's 30 %).
* **Time used**: 22:04 to about 22:45 (local), within the hour; the
  optional board pass was not run.

# 2. Per theme and screen (host, timers pass)

Pixel loops per frame that drew something, both threads summed, in ms;
in brackets the frames that drew and the megapixels drawn per frame.
"still" is the system view at rest: only themes with an animation draw
there.

| Theme | still | carousel | menu | menu close | enter list | list | top loops over its screens |
|---|---|---|---|---|---|---|---|
| Alekfull-ARTFLIX | 24.0 (69, 9.1) | 13.7 (141, 4.8) | 3.3 (28, 0.7) | 3.4 (55, 2.9) | 7.8 (33, 2.3) | 7.6 (79, 1.9) | image 50 %, image_linear 35 %, glyph 8 % |
| Alekfull-NX | - | 12.5 (70, 6.7) | 3.5 (18, 1.0) | 0.9 (16, 0.4) | 18.4 (10, 6.8) | 2.5 (27, 0.4) | image 71 %, image_linear 21 %, glyph 7 % |
| art-book | - | 1.5 (190, 2.8) | 0.6 (17, 0.2) | 0.2 (18, 0.2) | 1.8 (23, 3.0) | 1.4 (32, 0.4) | image 61 %, glyph 21 %, image_linear 17 % |
| art-book-next | - | 20.1 (72, 2.6) | 7.7 (16, 1.1) | 1.4 (16, 0.2) | 0.5 (17, 0.3) | 0.6 (49, 0.2) | image_linear 85 %, image 11 %, glyph 4 % |
| canvas | - | 12.1 (85, 2.2) | 4.3 (16, 0.7) | 0.5 (16, 0.2) | 4.7 (23, 0.5) | 1.9 (26, 0.3) | image_linear 69 %, image 17 %, glyph 8 % |
| carbon | - | 5.4 (188, 4.2) | 0.7 (18, 0.2) | 0.7 (17, 0.3) | 3.8 (22, 3.3) | 1.9 (29, 0.5) | image 66 %, glyph 15 %, image_linear 12 % |
| carbon-2021 | - | 5.7 (182, 4.3) | 0.8 (19, 0.3) | 0.6 (17, 0.4) | 5.1 (22, 4.2) | 2.4 (27, 0.5) | image 67 %, glyph 16 %, image_linear 10 % |
| carbon-batocera | - | 16.9 (147, 6.4) | 5.3 (20, 1.3) | 16.0 (1, 5.1) | 12.6 (19, 6.5) | 1.9 (65, 0.3) | image_linear 62 %, image 28 %, glyph 5 % |
| ckau-book | - | 4.2 (166, 1.5) | 3.1 (21, 1.5) | 4.6 (90, 2.6) | 4.0 (24, 5.6) | 0.7 (181, 0.2) | image 32 %, glyph 29 %, triangle 20 % |
| clean-look | - | 2.7 (190, 2.1) | 0.6 (17, 0.2) | 0.5 (18, 0.3) | 2.9 (23, 2.9) | 1.4 (31, 0.4) | image 62 %, image_linear 14 %, glyph 12 % |
| ComicBook | - | 7.3 (168, 5.0) | 1.2 (17, 0.3) | 1.1 (18, 0.4) | 5.3 (23, 3.6) | 1.8 (32, 0.5) | image 61 %, image_linear 17 %, glyph 13 % |
| cyber | - | 3.0 (192, 4.0) | 0.5 (18, 0.2) | 0.4 (17, 0.3) | 2.5 (23, 2.9) | 1.3 (34, 0.6) | image 55 %, image_linear 25 %, glyph 20 % |
| epicnoir | - | 2.4 (189, 3.8) | 0.3 (17, 0.2) | 0.2 (18, 0.2) | 2.3 (24, 3.1) | 1.7 (33, 0.9) | image 70 %, glyph 20 %, image_linear 10 % |
| eudora | - | 3.5 (187, 3.2) | 0.7 (17, 0.2) | 0.6 (18, 0.4) | 3.9 (23, 3.8) | 1.6 (31, 0.5) | image 49 %, solid 21 %, glyph 19 % |
| Hypermax-Plus-PixN | 11.5 (125, 5.3) | 17.4 (139, 6.5) | 17.8 (35, 4.6) | 20.0 (36, 7.2) | 14.9 (36, 5.5) | 1.4 (26, 0.5) | image 69 %, triangle 24 %, image_linear 4 % |
| iconic | 1.0 (68, 0.2) | 30.2 (68, 9.0) | 4.8 (21, 0.7) | 1.1 (16, 0.7) | 4.4 (16, 1.5) | 7.0 (29, 2.2) | image 56 %, image_linear 32 %, glyph 8 % |
| knulli | - | 22.2 (57, 6.4) | 7.2 (16, 1.5) | 37.4 (1, 9.5) | 7.7 (45, 2.1) | 1.9 (62, 0.5) | image 76 %, image_linear 18 %, glyph 3 % |
| minimal | - | 3.3 (98, 0.6) | 4.8 (20, 0.8) | 0.4 (14, 0.1) | 9.9 (16, 2.5) | 2.2 (24, 0.4) | image 48 %, image_linear 39 %, glyph 12 % |
| nbba | - | 2.4 (192, 1.7) | 0.7 (17, 0.2) | 0.4 (18, 0.2) | 5.2 (21, 3.9) | 2.3 (32, 0.7) | image 72 %, glyph 10 %, solid 8 % |
| **NeoGeo** | - | 4.5 (162, 3.9) | 1.8 (23, 1.0) | 0.9 (17, 0.3) | 3.3 (24, 4.9) | 1.2 (34, 1.0) | image 44 %, image_linear 34 %, glyph 12 % |
| pixel-metadata | - | 2.6 (187, 5.0) | 0.6 (18, 0.2) | 0.3 (18, 0.3) | 3.3 (23, 6.2) | 1.5 (29, 0.5) | image 82 %, glyph 17 % |
| retrorama | - | 2.3 (185, 2.7) | 0.6 (18, 0.2) | 0.3 (19, 0.2) | 3.0 (23, 2.6) | 1.7 (45, 0.2) | image 69 %, glyph 27 %, image_linear 3 % |
| simple | - | 2.7 (193, 2.1) | 0.7 (18, 0.2) | 0.5 (17, 0.3) | 2.7 (22, 2.8) | 1.3 (31, 0.4) | image 49 %, glyph 29 %, solid 12 % |
| switch | - | 5.5 (183, 3.8) | 0.4 (19, 0.2) | 0.6 (17, 0.2) | 2.4 (21, 2.7) | 3.5 (24, 0.6) | image_linear 41 %, image 35 %, glyph 23 % |
| tft | - | 4.0 (176, 2.8) | 0.8 (17, 0.2) | 0.4 (18, 0.2) | 2.7 (22, 4.9) | 2.5 (32, 1.2) | image 90 %, glyph 9 % |

`image` is the RGBA loop sampling the nearest texel (or a mip level),
`image_linear` the `GL_LINEAR` loop, `triangle` turned quads, `solid`
untextured and flat-texel fills.

# 3. The ranking across themes

## 3.1 Loop kinds

Each theme's per-frame loop time on each of its six screens, summed over
the 25 themes (a typical frame of every screen of every theme counted
once; host ms):

| Loop kind | Sum (ms) | Share |
|---|---|---|
| image (nearest / mip) | 330 | 55.0 % |
| image_linear | 170 | 28.2 % |
| glyph | 54 | 8.9 % |
| triangle (turned quads) | 27 | 4.5 % |
| solid | 14 | 2.4 % |
| clear | 6 | 0.9 % |
| general, solid_blend | 0 | 0 % |

Per screen:

| Screen | Sum (ms) | Top kinds |
|---|---|---|
| carousel (motion) | 208 | image 48 %, image_linear 42 %, triangle 4 %, glyph 3 % |
| enter the list (transition, full repaint) | 135 | image 61 %, image_linear 20 %, glyph 11 %, solid 3 % |
| menu close (repaint under the menu) | 94 | image 60 %, image_linear 22 %, triangle 8 %, glyph 6 % |
| menu opening | 73 | image 57 %, image_linear 27 %, glyph 9 %, triangle 5 % |
| list scrolling | 55 | image 56 %, glyph 30 %, image_linear 11 % |
| still (animations only) | 37 | image 54 %, image_linear 27 %, triangle 10 %, glyph 9 % |

**Images are 83 % of all pixel-loop time, on every screen.** Glyphs come
next (9 %, 30 % of a list step and more on the board), turned quads only
matter for three themes (Hypermax-Plus-PixN, ckau-book, Alekfull-ARTFLIX).
Solid fills and clears are no longer a cost anywhere (the one-colour
tiled backgrounds and the flat-texel paths already took them).

## 3.2 Drawing patterns (dump pass)

Each command classed by its texels per pixel (the texture's extent
between its texture coordinates over its size on screen), whether it
covers half the screen or more, whether it is tiled, opaque or blended.
Shares of the loop time summed per frame over all themes and screens:

| Pattern | Share | Themes where it costs > 0.5 ms a frame |
|---|---|---|
| image at 1:1, full-screen, blended (overlays, frames, vignettes) | 18.8 % | 7 (Hypermax, ARTFLIX, iconic, Alekfull-NX, carbon-batocera...) |
| image upscaled, full-screen, blended (720p art scaled to 1080p) | 11.6 % | 18 |
| glyphs | 10.8 % | all 25 |
| image upscaled, full-screen, opaque (backgrounds) | 7.7 % | 14 |
| image_linear at 1:1, blended (logos, art) | 5.6 % | 11 |
| image_linear downscaled 1.05-1.8, blended (logos, box art) | 5.6 % | 15 |
| image upscaled, blended (system art, marquees) | 5.2 % | 12 |
| image_linear upscaled, blended | 4.0 % | 3 |
| image_linear upscaled, full-screen, blended | 3.4 % | 2 |
| image tiled, full-screen, opaque (carbon fiber, patterns) | 3.4 % | 6 |
| turned quads (all ratios) | 4.6 % | 3 |
| everything else | < 10 % | |

Summed, **images covering half the screen or more are about 51 % of all
pixel-loop time**: full-screen backgrounds, overlays and art, most of
them still while the rest moves. Per theme, their share over all screens:
iconic 78 %, ARTFLIX 74 %, carbon-batocera 71 %, Hypermax 69 %, knulli
64 %, nbba and pixel-metadata 61 %, Alekfull-NX 57 %, minimal 52 %, tft
51 %, retrorama 49 %; under 20 % only for art-book-next, ckau-book and
switch.

In the carousel, by the texels per pixel a half-size (960x540) frame
would read (twice the full-size ratio):

| Carousel loop time | Share |
|---|---|
| image_linear, >= 1.8 texels per pixel at half size | 32.8 % |
| image, >= 1.8 at half size | 25.3 % |
| image, < 1.8 at half size | 17.9 % |
| image_linear, < 1.8 at half size | 8.0 % |
| image, tiled | 5.5 % |
| glyph | 3.3 % |
| triangle, >= 1.8 at half size | 3.0 % |
| solid | 2.8 % |

At full size almost nothing is read at 1.8 texels per pixel or more (the
sweep's art is drawn at or above its size at 1080p); **at half size,
everything drawn at its size or smaller is**: 61 % of the carousel's
loop time. Per theme, that share of the carousel: iconic 98 %,
Alekfull-NX 96 %, ARTFLIX 91 %, minimal 89 %, canvas 87 %, cyber 85 %,
switch 83 %, Hypermax 76 %, NeoGeo 73 %, ckau-book 71 %, epicnoir 55 %,
ComicBook 51 %; 20 to 45 % for carbon, carbon-2021, simple, eudora,
art-book, clean-look, nbba, tft; under 20 % for carbon-batocera (its
cross-fading backgrounds are 720p art upscaled), knulli, art-book-next
(its arts sit at 0.9 texels per pixel at 1080p, 1.8 at half size: on the
threshold), pixel-metadata, retrorama.

## 3.3 NeoGeo (the owner's cabinet theme)

Light on the CPU without its videos: carousel 4.5 ms a frame (3.9 Mpx
drawn), list step 1.2 ms, entering the list 3.3 ms; image 44 %,
image_linear 34 %, glyph 12 %. Its carousel time is its system logos at
1:1 through `GL_LINEAR` (2.6 ms of 4.5) and its upscaled full-screen
blended background (0.8 ms); 73 % of the carousel is art a half-size
frame would read at 1.8 texels per pixel or more. Its real costs on the
cabinet are the system and game videos (FPGA video layer, not measured
here) and, on the board, glyphs. Roughly 35 ms of carousel loops a
frame on the board by the host ratio: in the 30 fps budget once halved.

# 4. Levers, by reach

Host shares; board milliseconds are the host numbers times about 8
(section 1), to be confirmed.

1. **Full-screen still images out of the CPU's frames (FPGA picture
   layers, and a kept composite of still stacks).** 51 % of all loop
   time over all screens and 21 of 25 themes above 25 %. The FPGA's
   background layer[^bglayer] already takes one bottom image; the
   biggest single pattern is not the bottom image but **blended
   full-screen overlays at 1:1** over moving content (18.8 %: Hypermax,
   ARTFLIX, iconic, Alekfull-NX, carbon-batocera), then **720p art
   upscaled to 1080p** (19 % opaque and blended, 18 themes). Generic
   rule: a still image covering half the screen or more, whether under
   or over the moving elements, goes to a layer (a second layer above the
   UI for overlays, or the still stack composed once into one picture
   while the screen moves). Estimated saving: 40 to 50 % of the
   carousel's loops and of full repaints for the themes listed, about a
   third of all loop time across themes. It also helps still frames and
   full-size repaints, which the rasterizer does not take.
2. **2x2-averaged copies of images in half-size motion frames (the
   owner-approved generic lever).** Reach: 61 % of the carousel's loop
   time over all themes (section 3.2), 12 themes above half of their
   carousel. The kept box averages already do it for still images drawn
   at their size[^backend]; extending it to moving images (system logos,
   art, the carousel's own entries) and to every image sampled at 1.8
   texels per pixel or more turns four texel reads and a filter into one
   read. Estimated saving: 30 to 50 % of those loops, so 20 to 30 % of a
   carousel frame's loops across themes (iconic, Alekfull-NX, ARTFLIX,
   minimal, canvas, cyber, switch, Hypermax, NeoGeo, ckau-book most);
   little for carbon-batocera, knulli, art-book-next, pixel-metadata,
   retrorama, whose carousel art is upscaled. Memory: a quarter of each
   texture, bounded by `MaxVRAM`. **Done** (2026-12-05, the owner's decision
   in [decisions](decisions.md), "Quality while the screen moves"; see
   the [backend notes](../porting/backend-native.md), "Half-size copies
   of minified images"): the threshold is 1.8 texels per pixel along
   both axes, and art-book-next's arts (1.82 each way) qualify.
3. **The FPGA rasterizer for half-size motion frames.** It takes the
   carousel and every half-size motion[^raster]: the carousel is 35 % of
   the summed per-frame cost and the most frequent frame. What stays on
   the CPU: **full-size frames** (entering the list 22 %, menu close
   16 %, menu 12 %, list steps 9 %, still animations 6 % of the summed
   per-frame cost: 65 %), which levers 1 and 4 target. Of those,
   images are 56 to 61 % (full-screen ones most), glyphs 6 to 30 %
   (list steps), turned quads 8 to 10 % (still animations and menus,
   three themes).
4. **Glyphs on list steps.** 30 % of a list step on the host, the
   majority on the board (2026-11-21: 8 to 24 ms of 10 to 35 ms list
   loops on 12 themes). List steps stay full-size frames. A kept
   rendering of each text line (the line's pixels at its colour, kept
   while its text, font and colour do not change, moved by the scroll
   instead of re-blended glyph by glyph) would cut most of it; the same
   pattern serves menus (glyphs 9 %).
5. **Still animations (full-size, CPU).** ARTFLIX 24 ms a frame and
   Hypermax 11.5 ms on the host at rest (about 190 and 90 ms on the
   board), iconic 1 ms: a small animated element under full-screen
   blended overlays makes every frame re-blend the overlays over its
   dirty area. Lever 1's layers remove the overlays from those frames;
   otherwise a kept composite of the still layers above and below the
   animated element.

Not worth a lever now: solid fills (2.4 %), clears (0.9 %), the general
loop (0 %).

# 5. Limits

* Host x86 timings: shares between kinds hold roughly; the board's
  glyph and `GL_LINEAR` costs weigh more (no hardware gather, narrower
  NEON), and its frames in motion are half-size. The ratio of 8 is a
  median over different code (2026-11-21 board against 2026-12-05 host).
* One pass, a sweep home with small generated art (320x240 images,
  400x150 marquees): real scrapes with large images make "downscaled"
  patterns, which lever 2 takes, more frequent than here.
* No videos; the binary was borrowed from another agent's worktree
  (built at 17:29 on 2026-12-05, its exact commit not recorded): a rerun
  on `main` with `cost_sweep.py` is the first thing to do before acting
  on a lever.
* The dump's per-command times are those of a frame whose commands are
  also logged; the pattern shares are relative within that pass.

[^sweep]: Reference ES build and the theme sweep (tools/theme-sweep)
[^perf]: Performance baseline: the perf-stats harness
[^raster]: A textured-quad rasterizer in the MiSTer's FPGA
[^bglayer]: A background layer composed by the MiSTer's FPGA
[^backend]: Backend porting notes (half-size frames, kept box averages, the quality ladder)
