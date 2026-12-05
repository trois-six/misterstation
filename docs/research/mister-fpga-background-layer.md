---
type: Research Report
title: "A background layer composed by the MiSTer's FPGA"
description: "Whether and how MiSTerStation should move a theme's bottom full-screen image into a layer the menu core composes and scales at scanout, starting with Hypermax-Plus-PixN's forever-scaling wallpaper: the element classes of the sweep themes, the DDR bandwidth of each pixel format, the composition math, the RTL and its resources, the renderer's side, the estimated gains, the plan, the risks and the owner's decisions."
tags: [research, mister, fpga, compositor, background, bandwidth, de10-nano, renderer, hypermax]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-05T18:00:00Z }
sources:
  - { id: study, resource: mister-fpga-acceleration.md, title: "FPGA acceleration on the DE10-Nano (§3.3 composition at scanout, §3.5 memory, the plan)" }
  - { id: fpga-notes, resource: ../porting/mister-fpga.md, title: "MiSTer FPGA compositor porting notes (UI layer, two UI pages, half-size motion frames, video key, costs)" }
  - { id: backend-notes, resource: ../porting/backend-native.md, title: "Native platform backend notes (idle screens and Hypermax's frame element by element, kept sources of turned images, half-size motion frames, layer cache)" }
  - { id: decisions, resource: decisions.md, title: "Owner's decisions (FPGA composition of RetroPie themes, ambient animations at rest, 2026-11-27)" }
  - { id: sweep, resource: ../es-reference.md, title: "Reference comparison and theme sweep" }
  - { id: abi, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/docs/compositor-abi.md", title: "MiSTerStation menu core: compositor descriptor ABI 1.2 (private repository, not published yet)" }
  - { id: design, resource: "https://github.com/trois-six/misterstation-menu/blob/223ced7/docs/design.md", title: "MiSTerStation menu core: design (line fetching, DDR budget, build results, timing)" }
  - { id: rtl, resource: "https://github.com/trois-six/misterstation-menu/tree/223ced7/rtl/mst", title: "MiSTerStation menu core: compositor RTL (mst_compositor.sv, mst_rgb_layer.sv, mst_yuv_layer.sv, mst_bilin_plane.sv, mst_blend.sv)" }
  - { id: fit, resource: "https://github.com/trois-six/misterstation-menu/tree/223ced7", title: "MiSTerStation menu core: Quartus 17.0.2 fitter report of the 2026-11-14 build (output_files/menu.fit.rpt, kept locally, not in the repository), resources by entity" }
  - { id: hypermax, resource: "https://github.com/PixelNostalgia/Hypermax-Plus-PixN/blob/8856b6522acc1fdb5134a3f7d5a4f79839b90b1b/Animation-on.xml", title: "Hypermax-Plus-PixN at the sweep's pin: Animation-on.xml (the system view's and game lists' storyboards)" }
  - { id: carbon-batocera, resource: "https://github.com/fabricecaruso/es-theme-carbon/blob/b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a/subsets/systembackground/animatedbackground.xml", title: "carbon-batocera at the sweep's pin: the \"carbon controllers\" background subset (a full-screen image turning forever)" }
  - { id: es-vc, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/ViewController.cpp", title: "EmulationStation ViewController.cpp (the fade transition's full-screen rectangle)" }
  - { id: es-window, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp", title: "EmulationStation Window.cpp (only the top GUI updates; the background overlay under a menu)" }
  - { id: es-list, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ComponentList.cpp", title: "EmulationStation ComponentList.cpp (the selector bar drawn with ONE_MINUS_DST_COLOR / ZERO, then ONE / ONE)" }
---

# A background layer composed by the MiSTer's FPGA

> Part of the [research notes](index.md). Status: design study; steps 0
> and 1 done (section 9), step 2 (a second picture layer, ABI 1.7) in section 10. It follows the [FPGA acceleration study](mister-fpga-acceleration.md)[^study],
> whose step 3 left "the background layer" undone, and the owner's
> decision of 2026-11-27 that what the FPGA composes may differ from ES's
> pixels by its filtering and rounding, RetroPie themes included (the
> software and GL renderers stay exact)[^decisions].

## Recommendation, in short

* **Yes, but narrowly**: one layer, under the UI, for the **bottom-most
  full-screen image of a frame while it moves** (scale, position,
  opacity), axis-aligned, with nothing visible under it but a flat
  colour. That is the only class of theme element where the FPGA removes
  work software cannot avoid; static backgrounds are already free in
  software (dirty rectangles, layer cache), and everything above the
  bottom stays in the UI layer.
* The core already has a background layer (ABI 1.2, at `0x060`), but
  with **nearest** sampling only: fine for a still or whole-pixel
  translated image, visibly crawling for Hypermax's 1.0 to 1.2 zoom. The
  RTL work is **bilinear sampling on that layer** (the video layer's
  bilinear plane, three times) and a **master fade** register, as ABI
  1.3 (minor version, table layout unchanged).
* A **prototype needs no RTL**: the wallpaper converted once to I420 and
  shown by the existing bilinear video layer (when no video plays on
  that view), to measure the CPU and DDR effects on the board before
  any core work.
* **Format**: full-resolution XRGB8888 while the UI shows its half-size
  motion frames (622 MB/s at most, within the core's 853 MB/s cap); a
  1080p UI over a full-resolution background fits only in RGB565 (747
  MB/s, too close to the cap) or from a 960x540 source.
* **Estimated gain** on Hypermax-Plus-PixN's system view: the half-size
  frame from 26.6 M to about 13.6 to 14.9 M ARMv7 instructions (-44 to
  -49 %), to about 9.1 to 9.5 M (-65 %) if the layer cache also keeps
  the two static overlays; about 10 frames a second today (estimate) to
  about 17 to 20, then about 30. The idle CPU does not drop much: the theme's frames
  still come as fast as they are drawn. A fade transition becomes free
  (a table write per frame). Carousel slides and Batocera's default
  slide transition gain nothing (two backgrounds move at once).

# 1. What exists today

* **The core** composes, bottom to top: `bg_color`, the background RGB
  layer, the video (I420, bilinear, colour matrix), the UI (by default
  Main's framebuffer; `VIDEO_ABOVE_UI` swaps the last two), each with an
  opacity, at the HDMI pixel clock after `ascal`[^abi][^design].
* **The background layer** is described in the table (`0x060`, 64
  bytes, the UI's layout): formats XRGB8888, ARGB8888 straight or
  premultiplied, RGB565, ARGB1555, `SWAP_RB`, a position, a size, 16.16
  steps and offsets, an opacity. Its pixel path is `mst_rgb_layer`, the
  UI's: four line slots of 1024 x 64 bits, **nearest-neighbour**
  sampling, source lines up to 2,040 pixels[^rtl][^abi]. The 2026-11-15
  board test showed it (an RGB565 test layer from `mstctl`) with `verify`
  MATCH and no underrun[^design]. MiSTerStation never enables it: its
  table has the background off[^fpga-notes].
* **The fetcher** reads each source line once (`src_w` times the pixel
  size), even when several output lines show it, up to three output
  lines ahead when lines are shared and one line ahead when every
  output line needs new ones; at most three bursts in flight, and the
  line bursts are spaced so that the compositor never reads more than
  853 MB/s on average (80 % of its port's 1.07 GB/s)[^design][^rtl].
* **Memory the layer can use**: the region `0x21801000` -
  `0x21FFFFFF` (8,384,512 bytes) is free (the video ring lives in the
  second region, the UI's second page in Main's buffers). CPU writes go
  through the uncached `/dev/mem` mapping: 98 MB/s measured[^design].
* **The UI side**: the software renderer writes `0xFF` in every pixel's
  top byte; only the video key's second pass computes an alpha (the
  premultiplied "hole" the video shows through)[^fpga-notes]. While a
  full-screen animation runs at 1080p, the UI is a 960x540 frame shown
  2x by the core (P1080-6)[^fpga-notes][^backend-notes].

# 2. Element classes (question 1)

Method: the XML of the 23 themes pinned by the theme sweep (13 RetroPie,
10 Batocera, `tools/theme-sweep/theme_sweep.py`)[^sweep], fetched at
their pins for the sweep's systems, read without ES's include, variable
and subset resolution: a theme counts when one of its files gives the
element in that view. "Full screen" is a `size`, `maxSize` or `minSize`
of at least 1 x 1 placed over the whole screen; "bottom" is the lowest
`zIndex` (or, without one, the first defined). Heuristic, enough to rank
the classes; the per-view truth is the display list (section 6).

| Class | Themes (of 23) | Which | What the FPGA can do |
|---|---|---|---|
| A. Static full-screen image at the bottom (system view or game lists) | 22 | all but knulli (gradients and colour masks); simple, nbba and clean-look in their game lists only; **tiled** in 12: carbon-2021, pixel-metadata, tft, ComicBook, art-book, art-book-next, retrorama, eudora, switch, epicnoir, carbon-batocera, ckau-book | nothing to gain while it is still: no frame redraws it, and the layer cache copies it under what moves[^backend-notes] |
| B. Bottom full-screen image animated in scale, position or opacity | 2 | **Hypermax**: `wallpaper1` scales 1 to 1.2 and back forever (3.2 s) after a 350 ms fade-in, in the system view; `md_fanart` and `wallpapaer001`-`005` the same in game lists[^hypermax]. **Alekfull-ARTFLIX**: `art` moves and scales at the view's activation (transient) | the background layer: a scale and an offset per frame, the opacity register for the fade-in |
| C. Static full-screen overlays above the bottom | 14 | carbon-2021 (`top`), nbba (`filter`), pixel-metadata, ComicBook, eudora, retrorama, carbon-batocera, ckau-book, Alekfull-NX, Alekfull-ARTFLIX (`background`, `hue`, `crt`, `phosphore`), Hypermax (`player`, `fondos/batocera.png`...), minimal, iconic, knulli (`colorMask` at 0.5, frame shadows) | stay in the UI layer; with class B under them they are no longer redrawn where nothing above them moves |
| D. Full-screen moving layers not at the bottom | 3 | Hypermax game lists (`system-background`, a translucent full-screen character, bobs forever over other full-screen images); carbon-batocera's optional "carbon controllers" subset (`animBk`, translucent, turns forever)[^carbon-batocera]; ckau-book's `transitionMaskUp/Down` (top-most masks sliding at activation) | nothing in version 1: a second RGB layer would be needed under the UI, and the core does not rotate |
| E. Full-screen videos as backgrounds | 3 | Hypermax and carbon-batocera (subsets), Alekfull-ARTFLIX | already the video layer, when no effect needs the software path[^fpga-notes] |
| F. View transitions | all | ES's `fade` (RetroPie's default; Hypermax's `defaultTransition` in 5 layouts): a full-screen black rectangle whose alpha moves[^es-vc]; `slide` (Batocera's `auto`, Alekfull-NX, carbon-batocera, iconic, art-book-next as `fade & slide`): two views move; `instant` (Alekfull-ARTFLIX in 19 layouts, canvas, ckau-book) | `fade`: a master fade register; `slide`: nothing (two backgrounds on screen) |
| G. Carousel slides of the system view | all | the selected and next systems' extras slide together, backgrounds included | nothing: two backgrounds on screen; half-size software frames as today |
| H. Screensaver dim and black, the menu's background overlay | all | a full-screen translucent rectangle fading in | the master fade for the screensaver; the menu's overlay stays in the UI |

Storyboards that repeat forever on the system view (the 2026-11-27
review's counts): Hypermax 38, carbon-batocera 21 (in its subsets),
ckau-book 19, Alekfull-ARTFLIX 12, canvas 4, knulli 2[^backend-notes];
only Hypermax animates its bottom image forever.

# 3. Bandwidth (question 2)

1080p60 (CEA timing, a line every 14.81 us), each source line read once
per frame[^design]. A layer reads `src_w x src_h x bytes x 60`; a zoomed
background can be fetched cropped (the base moved to the first visible
column, `src_w` the visible width), so at 1.2 it reads 1600 x 900.

| Layer | at 1.0 | at 1.2 |
|---|---|---|
| UI 1920x1080 (X/PARGB8888, two pages) | 498 MB/s | |
| UI half-size motion frame (960x540 shown 2x) | 132 MB/s (measured figure of the notes)[^fpga-notes] | |
| Background 1920x1080 XRGB8888 | 498 | 346 |
| Background 1920x1080 RGB888 packed (needs RTL) | 373 | 259 |
| Background 1920x1080 RGB565 | 249 | 173 |
| Background 1920x1080 I420 (the video layer) | 187 | 130 |
| Background 1920x540, lines doubled, XRGB8888 / RGB565 | 249 / 124 | 173 / 86 |
| Background 960x540 XRGB8888 / RGB565, upscaled 2x to 2.4x | 124 / 62 | 86 / 43 |
| Video 640x480 I420 | 28 | |

Against the compositor's cap of 853 MB/s, and per output line (at 1.0
every output line needs a new background line; the budget is 12.6 KB a
line at the cap):

| Combination | Average | Per line, worst | Verdict |
|---|---|---|---|
| UI 1080p + XRGB8888 1080p background | 996 MB/s | 15,360 B (122 %) | impossible: underruns every line |
| UI 1080p + RGB565 1080p | 747 (88 %) | 11,520 B (91 %) | fits on paper; no margin for latency and the other masters |
| UI 1080p + I420 1080p (prototype) | 685 (80 %) | 11,520 B on luma-and-chroma lines | fits, tight |
| UI 1080p + 960x540 XRGB8888 | 622 (73 %) | 11,520 B every other line, 9,600 average (the background's lines are shared, fetched ahead) | fits |
| UI half-size + XRGB8888 1080p | 630 (74 %) | 11,520 B on even lines, 9,600 average (the UI's lines are shared, fetched ahead) | fits |
| UI half-size + RGB565 1080p | 381 (45 %) | 5,760 B average | comfortable |

For scale: the official menu showing a 1080p framebuffer reads 530 MB/s;
the CPU's cached RAM gives 760 MB/s of reads and 1.35 GB/s of fill on
the same DDR3, and the renderer is bound by memory[^study]. Every MB/s
the FPGA reads is shared with the CPU: section 8's first board step
measures how much it slows the renderer.

**What each format looks like** (Batocera, for comparison, draws the
wallpaper's RGBA8888 texture with `GL_LINEAR` at the output resolution,
8 bits per channel, every frame):

* **XRGB8888, full resolution, bilinear**: Batocera's picture to within
  the rounding of 8-bit fractions (a level or two per channel). No
  banding.
* **RGB888 packed**: the same picture for three quarters of the
  traffic; needs a 3-byte unpacking across 64-bit words in the RTL (two
  neighbours span at most two words, which the even and odd banks
  already give).
* **RGB565**: 32 levels of red and blue, 64 of green: bands of 8 and 4
  levels on smooth gradients (dark vignettes, skies). An ordered dither
  at upload turns them into a fixed fine pattern of 2 to 4 levels,
  which the bilinear zoom smooths partly; photographic wallpapers hide
  it, flat gradients show it.
* **I420** (the prototype): luma at full resolution and 8 bits, chroma
  at 960x540: coloured edges (pixel art, text drawn into the wallpaper)
  bleed by a pixel; the full-range BT.601 matrix of the core gives back
  the colours to a level or two. No banding.
* **960x540 source upscaled**: half of Batocera's detail, uniformly
  soft. Under Hypermax's two overlays and a half-size UI it still beats
  what the MiSTer shows today: the wallpaper inside today's half-size
  frames is a 960x540 picture shown 2x2 by nearest.
* **Lines doubled (1920x540)**: full horizontal detail, half vertical:
  horizontal edges soft, a visible vertical staircase while zooming. Not
  recommended.

# 4. Composition order and correctness (question 3)

## The UI over the background is the video key's "over"

The core draws the UI (premultiplied, opacity 255) over what is under
it as `out = min(255, (UI * 256 + d * (256 - a9) + 128) >> 8)`, `a9 = a
+ (a >> 7)`, for `d` the video or, without one, the background (the
blend chain is base, background, lower, upper)[^abi][^rtl]. With ES's
`SRC_ALPHA, ONE_MINUS_SRC_ALPHA` blending, every pixel of the frame is
affine in the bottom image's value `W`: `P(W) = B + W * k`, with `B` the
frame drawn without the bottom image (over transparent black) and `k`
the product of `1 - alpha` of every layer above it. So the UI layer must
hold `B` and `a = 255 * (1 - k)`: exactly what the video key gives the
video layer, whose test checks 20,000 random stacks to within 3 levels
(two roundings instead of one)[^fpga-notes]. The same test with `W` in
place of the video's value covers the background.

**One pass, not two.** The key draws its area twice (black, then white)
because the video sits in the middle of the stack. For a bottom image,
`k` is what an "over" of the alphas accumulates from 0:
`A' = a + A * (255 - a) / 255`. The renderer's blend `mix` already
computes the alpha lane of each pixel pair and drops it (it writes
`0xFF`); forcing the source's alpha lane to 255 before the blend makes
that lane exactly `A'`. So the UI is drawn once, from a transparent
black clear (`0x00000000`) instead of the bottom image, with a variant
of the blend that keeps the lane; the opaque copy (`a = 255`) and the
transparent skip (`a = 0`) are already right. The variant has to reach
every pixel loop (scalar, NEON kernels, box filter, stepped triangles,
kept sources, glyphs): one more monomorphization per loop, chosen per
frame, so that frames without the layer run today's code (the insn
guard checks it).

## Cases

* **Elements under the background.** An opaque full-screen image hides
  them: the renderer's skip of layers hidden under an opaque one already
  leaves them out (they still update). Under a translucent one (a
  fade-in, an image with alpha), only a flat colour can show through:
  it becomes `bg_color`; anything else visible below makes the frame
  ineligible (drawn in software, as today).
* **A background that is not at the bottom** (class D) is ineligible in
  version 1. It would take a second RGB layer under the UI (the video
  layer is opaque YUV) and up to another 498 MB/s.
* **Elements that read what is under them.**
  * ES's menu selector bar draws with `ONE_MINUS_DST_COLOR, ZERO` and
    then `ONE, ONE`[^es-list] (the tab bar alike): over a pixel whose
    UI alpha is below 255 the destination is a partial sum without the
    background, and the inversion would be wrong.
  * Batocera's `screenshader`, the menu theme's `fadeShader` and blur,
    and the screenshots read the composed frame.
  * Rule: a frame with a destination-reading blend over pixels that
    are not opaque in the UI, with a screen effect, or asked for a
    capture, draws the background in software (the layer off for that
    frame; a capture renders once with it, as the half-size frames'
    captures already re-render at full size)[^backend-notes].
* **Menus and popups.** ES updates only the top GUI[^es-window], so the
  view freezes under a menu, and the background with it. Simplest
  exact rule: while a GUI other than the view is open, the layer is off
  and the bottom image is drawn in software. The menu's first frame
  repaints the whole screen anyway (the background overlay covers it).
  Batocera's toasts and progress cards draw source-over and keep the
  layer.
* **Videos.** An opaque video in the video layer hides the background
  under it, and the key's alpha there is `1 - k_above`: one alpha
  channel serves both layers, since they never show at the same pixel.
  A translucent video (Batocera's snapshot fading out) would lose the
  background under it in hardware: while the layer is on, such a video
  takes the texture path, where the one-pass alpha handles it.
* **The Sinden border** around a half-size frame uses `bg_color` and a
  smaller UI window[^fpga-notes]: the background layer gets the same
  inner window.
* `ScreenOffset`, `ScreenRotate`, other framebuffer layouts and the
  official menu core keep the software path, as for the two UI pages.

## The master fade

ES's fade transition, the game launch fades and the screensaver's dim
draw a black rectangle over everything[^es-vc]. The layers' own
opacities cannot do it once a background is in hardware: the UI at
opacity `op` over the background at `op` gives `op * UI + op * W * (1 -
a * op)` instead of `op * (UI + W * (1 - a))`, up to a quarter of `W`
too bright under translucent overlays mid-fade. One more blend stage
after the UI's (towards black, an 8-bit factor in a reserved header
word, `0x018`) gives the exact fade, and a still view needs no repaint
while it fades. Without a hardware background, the UI's opacity alone
already does it (an opaque UI over black).

# 5. Hardware cost (question 4)

Current core (ABI 1.2, build of 2026-11-16): 10,996 of 41,910 ALMs (26
%), 163 of 553 M10K blocks (29 %), 62 of 112 DSP blocks (55 %); the
compositor 3,724 ALMs, 103 M10K, 29 DSP. Timing at the slow 100 C
corner: worst setup slack +0.099 ns on the 148.5 MHz HDMI clock (in
`ascal`, framework code), the compositor's own paths +0.816 ns; modes 12
and 13 (185 and 209 MHz) already fail in `ascal` and in the UI layer's
line address into its 32 M10K blocks[^design]. By module (fitter report
of the 2026-11-14 build, the last one kept)[^fit]: background
`mst_rgb_layer` 143 ALMs, 34 M10K (32 for its line slots), 0 DSP; video
`mst_yuv_layer` 655 ALMs, 35 M10K, 15 DSP, of which each
`mst_bilin_plane` about 160 ALMs, 3 DSP and 8 to 16 M10K; each
`mst_blend` about 60 ALMs and 4 DSP.

| Option | RTL | Added | Notes |
|---|---|---|---|
| N. The existing layer, nearest | none | none | exact for a still image at 1:1 and for whole-pixel moves; a zoom crawls (rows and columns doubled at moving places): not for class B |
| P. Prototype: I420 in the video layer | none | none | bilinear and opacity exist; no video on that view meanwhile; chroma at half resolution |
| B1. Bilinear background (`BILINEAR` bit in the layer's `ctrl`) | a `mst_bilin_rgb`: the bilinear plane's even and odd banks and two copies (top and bottom lines) over packed pixels, three channels (four with alpha) | +32 M10K for 32-bit pixels (64 instead of 32; none for 16-bit only), +9 DSP (+12 with alpha), about +600 ALMs | totals about 195 M10K (35 %), 71 to 74 DSP (63 to 66 %), 11,600 ALMs (28 %); latency 7 to about 12, under the video path's 15, so the existing pipeline length holds |
| B2. A second YUV layer as the background | a copy of `mst_yuv_layer` | +35 M10K, +15 DSP, +655 ALMs | opaque only, chroma at half resolution; no gain over B1 |
| Master fade | one blend stage after the UI's | about +60 ALMs, +4 DSP, +5 clocks of latency | ABI header word `0x018` |

Scaler reuse: the video layer's bilinear path is a full pipeline for one
layer, one pixel per clock; sharing it between two layers would need it
at twice the HDMI clock (297 MHz), out of reach. B1 reuses its design
(`mst_bilin_plane`, already timed at 148.5 MHz) as a second instance,
not its logic.

Timing risk, B1 and the fade: moderate at 148.5 MHz. The logic depth is
that of paths that already close (+0.816 ns), but 32 more M10K and up to
16 more DSP blocks spread the placement, and the background's line
address would fan out to 64 blocks: pipeline it one more stage from the
start (the design already lists that change for the UI layer), and
sweep fitter seeds, since `ascal`'s +0.10 ns is the global margin.
Modes 12 and 13 stay as they are (failing in `ascal` already).

# 6. MiSTerStation's side (question 5)

## Choosing the element: per frame, from the display list

A decision per view from the theme cannot see what runs: subsets,
`ifSubset`, the selected system, a storyboard's state, an image still
loading, a video starting. The video key is decided frame by frame from
the display list; the background should be too, with the theme only as
a hint (upload the image when the view activates). The first visible
command of the frame is taken when:

* it is a textured axis-aligned quad (scale and translation only, not
  mirrored), source-over, of one flat colour (white with an alpha
  becomes the layer's opacity; a grey or coloured tint is baked into
  the upload, or makes it ineligible), with no picture effect
  (Batocera's `saturation`, `roundCorners`, `tint`, `pixelate`), and it
  covers the screen (or what it does not cover shows a flat colour);
* its texture is opaque (the textures' alpha runs already tell), or
  only a flat colour is under it;
* it is not tiled, or the tiles are rendered once into the upload
  (12 themes tile their backgrounds, class A);
* its texture is at most 2,040 pixels wide (else downscaled at upload);
* the frame has no screen effect, no capture, no destination-reading
  blend over a non-opaque pixel, no menu open, and the core reports
  ABI 1.3 (B1) or the prototype applies (P: no video in the layer);
* and **it moves**: its transform or opacity changed in two frames in a
  row. A still bottom image stays in software: no frame redraws it,
  the still frames stay ES's pixels at 1080p, and the bandwidth stays
  today's. The layer stops a few frames after the motion stops (the
  half-size frames' `CALM` rule), with one full repaint that puts the
  image back into the frame. (Since 2026-12-04, also a still image
  under the frames of a motion that repaint most of the screen: see
  "Step 1b" below.)

Hypermax's wallpaper moves forever, so it is taken from its second
moving frame and kept; Alekfull-ARTFLIX's `art` only during its
activation motion.

## The upload

* The texture stays in RAM (counted under `MaxVRAM`): the software path
  still needs it (carousel slides, menus, captures, the frames before
  the upload ends). The layer's copy lives in the reserved DDR region,
  which costs no RAM.
* Uploaded only when the image (texture id and version) changes, from a
  helper thread, row by row from the cached texture into the mapping
  (no scratch buffer): XRGB8888 1080p 8.3 MB in about 85 ms at 98 MB/s,
  RGB565 4.1 MB in about 42 ms (dither and conversion on the way), I420
  3.1 MB in about 32 ms. A source smaller than the screen (carbon-batocera's
  1280x720 JPEGs) is uploaded at its own size and scaled by the core.
* Room: the free region holds one XRGB8888 1080p image (8,294,400 of
  8,384,512 bytes), two RGB565 or I420 ones. With one buffer, the layer
  is off while a new image uploads (the software draws it meanwhile), so
  nothing tears.
* Faster uploads need a write-combined mapping (760 MB/s: 11 ms for
  8.3 MB). The two UI pages get theirs from `MiSTer_fb`'s mode with
  twice the rows[^fpga-notes]; a mode with three would map Main's third
  buffer too, with that page's rules (the console's 8 MiB, Main drawing
  its menu background there while the OSD is open) and a 4 KiB move of
  the video ring, or a kernel change[^study]. An owner's decision; the
  helper thread makes the slow path acceptable.

## Dirty rectangles, frame elision, the two pages, half-size frames

* The background command leaves the display list's comparison: its
  transform and opacity go to the table at `frame_end`, in the same
  sequence as the UI's page flip, so the background and the UI change
  on the same output frame (no skew, unlike a moving video in one-page
  mode).
* A frame where only the background moved repaints and copies nothing:
  the table alone, as `publish_unrendered` does for video pictures
  (Alekfull-ARTFLIX's activation, the fade-in of a wallpaper over a
  still view).
* Turning the layer on or off makes the whole screen dirty once (the
  UI's alpha changes everywhere).
* **The half-size rule must count the hardware background's motion as
  the screen moving.** Without the wallpaper, Hypermax's UI changes on
  about half the screen (the turned character's box alone is about 783
  x 1080 pixels): around the rule's 1/2 threshold, it would switch
  between 1080p and half-size frames, and a 1080p repaint of half the
  screen costs more than today's whole half-size frame (two overlays
  and the character at four times the pixels). With the background's
  motion counted, the UI keeps its half-size frames while the
  background moves (P1080-6's intent: the screen moves), and the
  background itself stays sharp, at full resolution.
* The layer cache keeps what the first commands draw "over black"; with
  the bottom image gone and the alpha kept, that is the premultiplied
  form the UI layer wants, so it can keep Hypermax's two static
  overlays (to check: it must accept a frame-sized prefix and the
  half-size frames)[^backend-notes]. The kept sources of turned images
  blend through the same variant and keep their pixels.

## Fallbacks and free when unused

* Official menu core, or no compositor: nothing of this runs (today's
  path). A core of ABI 1.2: the prototype path P or nothing.
* Per frame without an eligible bottom command: a few comparisons on
  the first command of the list. No thread, no mapping, no allocation
  until a background moves; the helper thread lives for an upload.

# 7. Estimated gains (question 6)

## Hypermax-Plus-PixN, the system view's half-size frame

From the per-element instruction counts of `bench_half_hypermax` after
the kept sources (ARMv7, one steady half-size frame, each element alone
including about 1.0 M of per-frame constant)[^backend-notes], with the
UI's dirty area `f` = 0.5 to 0.6 of the screen (the character's turned
box, the console, the pulsing logo and text):

| Part | Today (M) | Background in the layer (M) | + overlays in the layer cache (M) |
|---|---|---|---|
| per-frame constant | 1.0 | 1.0 | 1.0 |
| wallpaper (moves) | 6.85 | 0 | 0 |
| two overlays (static) | 9.92 | 9.92 x f = 5.0 to 6.0 | copied: about 0.4 to 0.5 |
| boxer (turns, scales) | 4.30 | 4.30 | 4.30 |
| ten logos (kept sources) | 0.39 | at most 0.39 | at most 0.39 |
| system logo, text, console | 1.28 | 1.28 | 1.28 |
| the rest (bands, alpha runs, the list) | 2.82 | 2.82 x f = 1.4 to 1.7 | 1.4 to 1.7 |
| alpha-keeping blend (estimate) | | +0.3 | +0.3 |
| **frame** | **26.56** | **13.6 to 14.9 (-44 to -49 %)** | **9.1 to 9.5 (-64 to -66 %)** |

On the board, if the time follows the instructions as it did for the
last fixes (142 to 152 ms per frame measured at about 37 M; about 92 ms
estimated at 26.6 M)[^backend-notes], 3.5 to 4 ms per million: from
about 92 to 105 ms (9 to 11 frames a second) to about 48 to 58 ms (17
to 21), then 32 to 37 ms (about 30, the even pacing's step). The board may gain more than the count: the wallpaper's texels
(8 MB of a 1080p texture filtered at 1.7 to 2 texels a pixel) are the
loads it no longer makes; the FPGA's 249 to 498 MB/s of new reads may
take some back. Both are to measure (section 8, step 0).

What the motivating case expected, checked:

* "each frame would only update a scale register": yes for the
  wallpaper (one table per frame, already written for the page flip);
* "the static overlays would stop being repainted": only where nothing
  moves over them; under the character's box (half the screen) they are
  drawn again, unless the layer cache keeps them;
* "the CPU would redraw only what really moves": yes, plus the overlays
  under it.

## Its still system view

The CPU stays high: the theme's storyboards never stop, the frames
come as fast as they are drawn, and a rate limit at rest is rejected by
the owner[^decisions]. What changes is the frame rate (6.5 measured
today, 9 to 11 estimated after the kept sources, 17 to 30 with the
layer) and the wallpaper's sharpness. The CPU falls only when a frame
fits a pacing step: at about 33 ms, the even pacing at 30 frames a
second (P1080-5) would leave the cores some idle time; from about 155 %
to perhaps 110 to 150 %. `Animation off` stays the theme's 1 % floor.

## Other themes and transitions

| Case | Today | With the layer | Themes |
|---|---|---|---|
| A bottom image that moves alone (activation Ken Burns, a wallpaper's fade-in) | a full half-size repaint per frame | a table per frame, no UI frame | Alekfull-ARTFLIX (`art`), Hypermax (the 350 ms fade-ins) |
| ES `fade` transition, screensaver dim (master fade) | a full half-size repaint per frame for about 0.6 s (carbon's half-size frames cost about 20 ms of work[^backend-notes]) | a table per frame: 60 frames a second, cores idle, with or without a hardware background | every theme with `TransitionStyle` = `fade` (RetroPie's default under ES defaults); Hypermax's 5 `fade` layouts |
| Carousel slides, `slide` transitions (Batocera's `auto`) | half-size software frames | unchanged (two backgrounds on screen) | all |
| Still views, list scrolling, menus | dirty rectangles and the layer cache | unchanged | all |
| Hypermax's game lists | the full-screen character bobbing over other images (class D), `md_fanart` zooming (class B) | `md_fanart` when it is the visible bottom, the bobbing layer not | Hypermax |

# 8. Plan, risks and decisions (question 7)

## Steps

| Step | Work | Where | Checks |
|---|---|---|---|
| 0 | Measure on the board, no new code: `bench_half_hypermax` and `devmem_bw` while `mstctl` shows a 1080p XRGB8888 test background under the UI (and RGB565, and the half-size UI case): the CPU slowdown from the FPGA's reads, underruns | board | underruns 0; the renderer's time with and without the layer's reads |
| 1 | Prototype P (no RTL): the eligibility rule, the alpha-keeping blend variant, the transparent clear, the half-size rule's change, the upload thread, the wallpaper as I420 in the video layer | MiSTerStation | tests: the one-pass alpha against the software frame (the key's 20,000-stack test with `W`), eligibility cases, frames identical without a layer, insn and allocation guards; board: Hypermax's frame rate, CPU, underruns, the webcam |
| 2 | Core: `BILINEAR` on the background layer (32 and 16 bits), the master fade (`0x018`), ABI 1.3 (`0x00010003` in the status block), the C model and its tests | core | Verilator: bilinear backgrounds at 1.0 to 1.2 with fractional offsets, the half-size UI over a 1080p XRGB8888 background, a 1080p UI over RGB565 at the cap, with a video, fades, DDR stress (`MST_BUSY`, `MST_LAT`); `ascal`'s load; lint |
| 3 | Core build: Quartus 17.0.2, fitter seeds, `sta-hdmi.tcl` at 148.5, 185 and 209 MHz; resources against section 5 | core | timing met at 148.5 MHz |
| 4 | MiSTerStation: ABI 1.3 port and its fixture regenerated from the new model; the layer instead of the prototype when the core reports 1.3; the fade register for ES's fades and the screensaver; the deviations documented | MiSTerStation | tests as step 1, the ABI fixture |
| 5 | Board: `mstctl verify` MATCH with a bilinear background; the 1080p campaign on Hypermax, Alekfull-ARTFLIX and a fade-transition theme; the theme sweep's FPGA pass on all 23 themes (no change at rest); audio over 60 s; underruns | board | the webcam, `mstctl status` |

Steps 0 and 1 decide whether 2 to 5 are worth doing.

## Risks

* **The shared DDR.** The renderer is memory-bound; 250 to 500 MB/s
  more of FPGA reads may eat part of the gain. Step 0 measures it
  before any work.
* **The port's margin.** The 1080p UI with a full-resolution background
  leaves 9 to 12 % of the cap; latency spikes from the other masters
  (ALSA on its own port, the CPU) would show as underruns (late lines
  shown without their layer).
* **Timing** at 148.5 MHz (section 5), and the core's untested modes 12
  and 13.
* **The renderer's blend variant** touches every pixel loop: a slowdown
  of the frames without the layer (as hooks in those loops did before,
  2 to 3 %) must be avoided by monomorphization and watched by the insn
  guard; code size grows.
* **Visible switches**: the frames before the upload ends draw the
  wallpaper in software (half-size, softer), then the layer shows it
  sharp: a step in sharpness once per image, and at the end of the
  motion, when the 1080p software frame takes it back.
* **Correctness corners**: destination-reading blends, captures, screen
  effects, translucent videos, the Sinden border, layout changes; each
  has a rule above, each needs a test.
* **Uploads at 98 MB/s**: 42 to 85 ms per image on a helper thread,
  competing for the bus while the carousel settles.

## What the owner must decide

1. **Go or no-go**: the prototype only (steps 0 and 1), or the RTL work
   too (bilinear background, master fade, ABI 1.3).
2. **When the layer is used**: only while the bottom image moves (the
   recommendation: still frames keep ES's exact pixels and today's
   bandwidth), or whenever a frame is eligible.
3. **The pixel format**: XRGB8888 only with half-size UI frames
   (recommended), RGB565 dithered (any UI size, banding), or a
   960x540 source (soft, cheapest).
4. **The half-size rule**: whether a moving hardware background counts
   as the screen moving (recommended; the UI keeps its half-size motion
   frames under Hypermax's wallpaper).
5. **Menus**: the layer off while a menu is open (simple and exact,
   recommended) or the per-pixel opacity checks needed to keep it.
6. **The write-combined upload path** (`MiSTer_fb` with a third page,
   a 4 KiB move of the video ring) or the slow `/dev/mem` copies on a
   helper thread.
7. **Class D** (a moving full-screen layer over another image, a
   second RGB layer under the UI): left out, or a later step.
8. The deviations to document: the core's bilinear rounding and, with
   the prototype, its chroma at half resolution, only while the
   background moves.

# 9. Results of steps 0 and 1

## Step 0: what the FPGA's reads cost the renderer (board, 2026-11-27)

Method: the armv7 test binary of `bench_half_hypermax` (the insn
guard's build: release, `target-cpu=cortex-a9`, NEON; 20 steady
half-size frames of the Hypermax scene, one thread) and the menu core's
`devmem_bw` (its cached-RAM lines: a `memcpy` copy, NEON stores, NEON
loads of 4 MiB), on the menu core with MiSTerStation stopped, Main's
console shown (the framebuffer on, nothing drawing), the Sinden driver
not running. A test tool (not kept: the core's `mstctl` has no such
case) wrote tables with the UI layer explicit (Main's framebuffer,
opaque, 1920x1080 or its 960x540 corner shown 2x) and a test picture in
`BUF0` as the background layer (XRGB8888 or RGB565 1920x1080, nearest
1:1) or as the video layer (I420 1920x1080, the prototype's case). Each
case three times, interleaved; the bench also ran as two copies at once
(both cores loaded, as the renderer's two threads are), whose mean is the
steadier figure. The UI's layer reads the same whatever it shows, so an
opaque UI over the test layers measures the reads, not the picture.

| FPGA reads (MB/s, section 3) | bench, one copy (ms, median of 3) | two copies at once (ms, mean of the pair, median of 3) | `memcpy` / NEON store / NEON load (MB/s, median of 3) | underruns |
|---|---|---|---|---|
| none (layers off) | 95.3 | 97.5 | 408 / 502 / 723 | 0 |
| UI 1080p (498) | 101.8 | 111.4 | 333 / 423 / 702 | 0 |
| UI half-size (124) | 96.8 | 101.7 | 387 / 478 / 738 | 0 |
| UI 1080p + XRGB8888 1080p (996) | 107.1 | 126.9 | 278 / 367 / 675 | **about 730,000 per run** (every line) |
| UI 1080p + RGB565 1080p (747) | 105.9 | 124.3 | 283 / 337 / 579 | 0 |
| UI 1080p + I420 1080p (685) | 104.8 | 119.9 | 299 / 392 / 661 | 0 |
| UI half-size + XRGB8888 1080p (622) | 95.1 (noisy: 94.8 to 104.3) | 118.3 | 334 / 403 / 703 | 0 |
| UI half-size + RGB565 1080p (373) | 100.2 | 110.2 | 320 / 379 / 557 | 0 |
| UI half-size + I420 1080p (311, prototype P) | 98.7 | 108.2 | 323 / 387 / 610 | 0 |

What it says:

* **The section 3 bandwidth table holds on the board.** The 1080p UI
  over a full-resolution XRGB8888 background (996 MB/s) underruns on
  every line; every other combination, RGB565 at 1080p (747 MB/s)
  included, shows none over three runs of about 20 s (the status
  block's counter is cumulative: 2,280,191 after the overload case).
* **The renderer pays for the FPGA's reads**, roughly in proportion to
  them, more with both cores loaded: with two copies of the bench, the
  half-size UI alone (today's motion frames) costs 4 % over no reads,
  the prototype's I420 background on top of it 6 % more (108.2 against
  101.7 ms), the RTL's recommended XRGB8888 background 16 % more (118.3),
  RGB565 8 % more (110.2). The cached `memcpy` drops from 387 to 323 MB/s
  (I420) and 334 MB/s (XRGB8888). So the 30 % of Hypermax's half-size
  frame that the wallpaper takes (7.85 M of 26.6 M instructions) comes
  back as 6 to 16 % of the rest: the layer still pays, less than the
  instruction count says.
* **Between the formats**: per frame, at the same quality class, I420
  (the prototype) costs the renderer least; XRGB8888 at full resolution
  costs about twice as much as RGB565 for the renderer (16 against 8 %).
  The owner's choice of XRGB8888 quality (decisions) holds, with that
  price; RGB565 dithered would halve it.

## Step 1: prototype P

Implemented as section 6 and the owner's decisions describe, with the
existing video layer as the background (the [backend
notes](../porting/backend-native.md), "Frames drawn over the FPGA's
background layer", and the [compositor notes](../porting/mister-fpga.md),
"A moving background in the video layer (prototype P)"):

* **The one-pass alpha** needed no new loop: `mix`'s alpha lane, which
  the renderer computed and dropped, is kept with the source's alpha
  taken as 255, so it is the "over" of the coverages; over an opaque
  pixel that is 255, so every other frame is unchanged bit for bit from
  the same code, with no monomorphization. `blend`'s source-over keeps
  it too. What stores opaque pixels whatever the destination (the NEON
  `over`, `over_const` and `lerp_tint_over` kernels, the flat runs'
  tables) takes its existing Rust twin in such a frame, per quad
  (`Target::keep`); the clear is `0x00000000`. A NEON variant that keeps
  the alpha would be new `unsafe` (not done, see below).
* **Eligibility** per frame from the display list (`candidate`): the
  first command after the hidden head, a single axis-aligned opaque RGBA
  quad, white with an alpha, not mirrored or tiled, over half the screen
  or more; every command source-over; no video key; no screen effect;
  the view alone (`renderer::allow_background_layer`, set by the window:
  no menu, no screensaver). An image's texels are stored bottom row
  first (ES flips them at load, its top vertex samples `v` = 1): the
  upload turns them over and the texture coordinates follow (the first
  board run took no image until this was seen in a perf dump).
* **Only while it moves**: from its second moving frame to three frames
  without a move; a switch repaints everything and empties the layer
  cache. The half-size rule counts the screen as moving while the layer
  shows the image.
* **The picture**: the texels copied on the UI thread, converted to
  full-range 4:2:0 and written into one of two 4 MB buffers in `BUF0`
  by a thread living for the upload (1920x1080: 194 ms on the board,
  the conversion included, while the frames draw the image themselves);
  shown by the video layer with its opacity, clipped inside a light gun's
  border, in the same table as the UI's page.
* **Fallbacks**: the official menu core, no two UI pages, a video on the
  view, a menu, a screen effect, a capture (drawn again with the image),
  a non-source-over blend: today's frame.
* **Free when unused**: one virtual call per frame off the menu core, a
  thread-local per frame and per band, a flag per quad; nothing mapped,
  allocated or started before an image moved twice.

**Pixel checks** (`software/background/tests.rs`,
`compositor/background/tests.rs`): `mix` gives the opaque pixel it
always gave over an opaque destination and the coverages' "over" in its
alpha lane, on 20,000 random pairs; 20,000 random stacks of up to four
source-over layers drawn over transparent black and composed over a
random `W` by the core's model (`abi::blend`, premultiplied) are within
3 levels of the stack drawn over `W` (the video key's check); whole
frames (a wallpaper at 1.0, 1.13 and 1.2, opaque and faded, under an
overlay of alpha runs 1:1, a scaled translucent image, a shrunk image
(box filter), a turned image, a glyph atlas, stacked flat layers, a
gradient, an opaque box and lines), drawn with the wallpaper and drawn
without it then composed over the wallpaper drawn alone, are within 3
levels everywhere, on one thread and with bands of 7 rows on two
threads; a frame drawn without anything is transparent black; frames
without a layer (no layer on the surface, not allowed, declined) are
bit for bit the reference backend's, and so is the frame after the
layer stops; a capture is the full frame with the image; the choice's
cases (faded, image, cropped, tinted, texels with alpha, untextured,
mirrored, tiled, small, turned, a destination-reading blend, a video
key, a border); the upload's planes, rows turned over for an image, the
table (`PARGB8888` UI, the layer's opacity, placement off screen, the
full-range matrix), the layer off with a video or without two pages,
pictures too large not tried again; the YUV round trip through the
core's matrix within 2 levels.

**On the board**: a first run of Hypermax-Plus-PixN with the prototype
(2026-11-27, `--debug`) took the wallpaper from its second moving frame:
"1920x1080 background uploaded in 194 ms", the table showing the
1920x1080 picture from `BUF0` in the video layer inside the gun's border
(1842x1002 at 39, 39), the UI in `PARGB8888`, no underrun, the picture
looking as before through the webcam; about 8.7 frames a second in the
still system view against 6.9 without it (two single runs, not
interleaved).

**The board campaign** (2026-11-28, run by the integrator: build
d3a9e8b0, the prototype with the Rust twins of the NEON kernels, against
main c6295625 with the half-size box cache; Hypermax-Plus-PixN at 1080p
with half-size motion frames, two interleaved passes; the runs
`pr-*` of the 1080p campaign, not in the repository):

| Phase | main | prototype |
|---|---|---|
| Still system view | 9.2 / 8.9 fps, frame 97-101 ms | 11.4 / 12.0 fps, 72-80 ms (+30 %) |
| Carousel | 7.6 / 8.2 fps | 9.9 / 10.7 fps |
| Back transition | 8.1 / 8.5 fps | 10.2 / 9.9 fps |
| Game lists | | unchanged |

No underrun; carbon-batocera unchanged. The gain on the board (+30 %)
is larger than the instruction counts said (the frame over the layer
cost a few percent more instructions than the frame with its wallpaper
before the NEON variants): the dirty rectangles no longer cover the whole
screen when only the wallpaper and a few elements move, and the
wallpaper's texel loads are gone. The owner then approved the NEON
kernels' variants keeping the alpha: the same frame 21.76 M to 14.92 M
instructions (-30 %), their board measurement before the merge.

The NEON variants on the board (2026-11-28; d3a9e8b0, the Rust twins,
against 28c7485d, the variants; Hypermax-Plus-PixN, two passes
interleaved, no underrun), kept by the unsafe policy as measured faster:

| Phase | Rust twins | NEON variants |
|---|---|---|
| Still system view | 10.3 / 11.3 fps | 12.3 / 12.0 fps |
| Carousel | 10.8 / 9.5 fps | 11.2 / 10.6 fps |
| Back transition | 10.1 / 9.8 fps | 10.9 / 10.8 fps |
| `image_linear` (two threads) | 70 to 76 ms | 48 to 54 ms (-30 %) |
| `triangle` (two threads) | 60 to 62 ms | 65 to 72 ms |

The `triangle` timer's rise is not in the instructions (the turned
images run 1.3 % fewer over the layer than before); likely the two
cores' turned-image work overlapping more and sharing the L2 and the
DDR with the FPGA's reads, to confirm with one thread
(`MISTERSTATION_PERF_PARALLEL_PIXELS`). The whole frame is faster.

## Step 1b: a still background under the frames of a motion (2026-12-04)

carbon-batocera (the owner's measurement, menu core ABI 1.6, the
carousel held on the system view, half-size motion frames) ran at about
10 frames a second, its frame's work at 72-80 ms (p50), nearly all of it
in the `GL_LINEAR` RGBA loop (`image_linear`, 115-120 ms summed over the
two threads), with about 2.06 M pixels drawn for a 518 k pixel frame.
Its system view keeps a still `bg.png` under the carousel
(`extra="static"`, tinted by `${backgroundColor}`, `<scale>1.10</scale>`
from the screen's corner, so larger than the screen and cropped), which
every half-size frame repaints under what slides: about 2.2 texels per
pixel, through the linear filter, over the whole frame. Section 6 kept a
still image in software because a still view does not redraw it; under
a carousel's motion every frame does. So (the [backend
notes](../porting/backend-native.md) and the [compositor
notes](../porting/mister-fpga.md) give the details):

* **The rule.** While the half-size frames' motion is on (any rung of the
  quality ladder), a still bottom image goes to the layer from the
  motion's first frame after the one that starts it, and leaves it a
  frame before the motion could end (two calm frames in a row, or seven
  small ones), so the full-size frame that ends the motion draws it as
  before: still frames keep ES's pixels. The switch back repaints the
  whole screen and the motion counts it as a large frame: once per
  motion, so that it does not come back every few frames.
* **Tinted.** One color on the four vertices: its tint is baked into the
  uploaded picture (the renderer's `mul255` per channel on the copied
  texels, in the upload thread), part of the picture's key; its alpha
  stays the layer's opacity.
* **Two copies while the carousel slides.** Batocera draws a `static`
  extra once per system on screen, each clipped to its system's part
  of the screen: the same quad twice, side by side. A later copy beside
  the parts taken so far, where nothing was drawn before it, goes to the
  layer with the first one (blanked in the frame, the layer clipped to
  the union): without it the first part alone would fall under half the
  screen halfway through each step and the layer would switch off and on
  at every system.
* **Scaled and cropped**: the video layer's placement already shows the
  part inside the clip from the texel the frame samples there.

**Expected gain.** A model of the view (`half/batocera static` in the
insn guard: the tinted 1280x720 image at 1.10 drawn once per system on
screen and clipped to its part, the controller overlays, five logos,
the bottom bars, Batocera's rendering, half-size frames of a slide): a
frame costs 10,173,885 ARMv7 instructions with the image in it and
3,273,474 with the image in the layer (-68 %). Two things add up: the
image's linear sampling over the whole frame is gone, and the frame no
longer repaints the whole screen (the image's two parts change their
clips at every step of the slide, so the frame with them is dirty
everywhere; without them only the logos, the overlays and the bars
are). On the board the frame's time should drop by about as much as its
`image_linear` work and its untouched pixels (the owner's figures: 72 to
80 ms of work at 10 frames a second); to measure, with `bg.png` opaque
(an image whose texels have alpha stays in the frame: to check on the
board's log, "moves to the FPGA's layer (still, under the frames of a
motion)").

## Step 1c: what the real themes draw (2026-12-04)

The board's run of step 1b (carbon-batocera held on the system view)
took nothing: no "moves to the FPGA's layer" line, 8.5 frames a second.
A probe driving the real theme sets' system view in a test (the backend
notes, "Why the board took nothing at first") showed why: with its
default subsets carbon-batocera hides `bg.png` (the `systembackground`
subset "consoles" sets it invisible) and draws each system's own
1280x720 picture translated with its system, so a slide has two
different pictures side by side, and the first command, the left
system's, covers under half the screen half the time; the other one was
never looked at. carbon (RetroPie) tiles a 32x32 `carbon_fiber.png`
over the screen, one copy per system translated with it, and the layer
refused tiled textures.

* **The larger part.** Every bottom image of the frame (the first
  command, and later ones where nothing was drawn before them, measured
  on the exact pixels an axis-aligned quad draws) is looked at; copies
  of one quad beside each other form a group; the layer shows the group
  covering the most of the screen (its picture uploaded only once it
  stays: below).
* **Tiled pictures.** A tiled texture drawn one texel per pixel is
  uploaded as the tile repeated over the screen plus one tile, placed on
  the tiles, shown 1:1: one picture for the whole held carousel.
* **The motion.** A background in the layer that moved or changed this
  frame counts as the screen moving for the half-size rule.

**Expected gain** (insn guard, ARMv7 instructions of a half-size frame
of each model's slide; the board to measure): carbon-batocera with its
default subsets, 17.68 M with both systems' pictures in the frame,
13.05 M with the larger one in the layer (-26 %); carbon, 19.01 M with
its tiled fiber in the frame, 9.41 M with it in the layer (-51 %: the
fiber was the frame's largest layer, and the systems' sliding copies
made every pixel dirty). On the board carbon's carousel was at 31 ms of
work for a 30 ms budget (20 frames a second, `image_linear` 33-36 ms
over the two threads): the fiber's share leaving the frame should bring
it under the budget, 30 frames a second when the pacing allows.
carbon-batocera's held carousel was at 8.5 frames a second; a quarter
of the instructions less, plus the uploads of each system's picture on
their own thread (about 90 ms for 1280x720, one per step of the held
carousel, ahead of the step) on the other core.

## Step 1i: carbon-batocera's held carousel, measured (2026-12-05)

carbon-batocera held on the system view stayed at about 10 frames a
second (board, main, border shown: work p50 71 to 77 ms, `image_linear`
95 to 118 ms over the two threads, 100 % half-size frames). A dump of
every command (`MISTERSTATION_PERF_DUMP=1`, main 3d10820e) showed what a
held half-size frame draws: 2.07 M pixels for 518 k shown.

* **Not a slide**: its default subsets (`systemview` "darkened",
  `systembackground` "consoles", whose carousel sets Batocera's
  `fade & slide`) hide `bg.png` and **cross-fade** each system's own
  background (`backgroundMachines`, a 1280x720 JPEG stretched over the
  screen, 1.33 texels per half-size pixel): the outgoing system's at
  rest, fading out (`col` alpha `0x1B` to `0x77`), the incoming one
  over it, fading in and sliding in from about 12 half-size pixels (the
  two alphas always summing to `0xFE`), both over the whole screen. A
  held carousel steps every 200 ms (ES's held tier): two or three frames
  per step at 10 to 15 frames a second. The models of steps 1b and 1c
  (`bg.png` still under a slide, the systems' pictures side by side) are
  not what the board draws.
* **Then**, still over the whole screen: `backfade.png` (1920x1080, two
  texels per pixel, kept averages: its middle transparent),
  `centerfade.png` (320x320 stretched to 960x272, black at `0xB0`), the
  carousel's band (`00000060`), the bars, the logos and the text.

What each costs, measured by leaving one out of the half-size frames
(an experiment binary, `MISTERSTATION_PERF_SKIP`, one run each, held
carousel; work and loops p50, ms):

| Left out | work | loops | interval p50 |
|---|---|---|---|
| nothing | 71.2 | 119.2 | 83.5 |
| `backfade.png` | 60.5 | 97.8 | 73.1 |
| `centerfade.png` | 69.9 | 116.6 | 80.7 |
| the incoming system's picture | 54.5 | 80.0 | 67.7 |
| the outgoing system's picture | 56.0 | 88.2 | 66.7 |
| both systems' pictures | 42.1 | 64.8 | 66.7 |

The two pictures are about 30 ms of the frame's work, `backfade.png`
about 11; either picture gone gives 15 frames a second (66.7 ms, four
refreshes), both gone still four refreshes (42 ms of work and the 5 ms
copy just over three).

**The layer for the outgoing picture** (the frame's first command, at
rest, one color: what the layer can show) was tried: the picture drawn
right over the bottom image, fading in, uploaded while it does from the
motion's second step on, shown as soon as it becomes the bottom one,
the upload at the frames' priority. On the board (main 6cea75c5 with
the HalfNearest rung, `--debug`) each upload took 94 to 197 ms (47 to
100 ms of CPU; 125 to 240 ms at nice 19) for steps of 200 ms: the
picture arrived after it became the bottom one, the layer showed it for
the rest of its step and left at the next, and the third thread's CPU
cost the frames what the layer saved (held carousel, two passes:
9.9 / 8.2 frames a second against 10.1 / 10.4 on main). Not merged
(branch `cbato1-prefetch-dropped`, local). It would pay only with a
much cheaper upload: the decoder's own YCbCr planes kept for the layer
(a JPEG is 4:2:0 already: the writes alone, about 14 ms for 1280x720),
or a picture at the half-size frame's resolution; both are decisions
(memory per picture, a softer picture under the motion).

**Kept** (exact, the same pixels): the kept averages' transparent spans
are not blended (the [backend notes](../porting/backend-native.md),
"Kept box averages of still images"): `backfade.png`'s middle. On the
board (main 6cea75c5 -> branch, held carousel, four runs each in two
interleaved campaigns): work p50 77.0, 71.1, 76.3, 77.1 -> 66.5, 72.8,
70.8, 81.7 ms (means 75.4 -> 73.0), 10 frames a second either way:
within the runs' noise (12 to 14 frames each). carbon, carbon-2021,
knulli and art-book-next unchanged (carousels at 30, 25 to 30, 26 to 31
and 15 frames a second on both). The insn guard's `half/hypermax`:
21,348,994 -> 20,918,318 (-2.0 %).

**Verdict**: no worthwhile gain is in reach for this view without a
decision. Its frame is two full-screen pictures cross-fading under
still layers, about 30 ms of the 71 to 77 ms of work; the CPU path
already draws them with the NEON kernels, and the FPGA's one layer
cannot follow a picture that changes every 200 ms with uploads of 94 to
197 ms. The options, each the owner's to weigh: keep a JPEG's decoded
4:2:0 planes beside its texture for the layer (memory: 1.38 MB per
1280x720 system picture while it is loaded; the upload then the writes
alone); upload the outgoing picture at the half-size frame's resolution
(a softer picture under the motion, about half the work); or a second
picture layer in the menu core (RTL), so that both systems' pictures
cross-fade in hardware. A preload of the `over`
kernel's source (the averages stream from memory) cost 1 % more
instructions on `menu/carbon` and showed no gain on the board: dropped.
`centerfade.png` is cheap (1.3 ms of work): its rows are not of one
value (dithered), so the flat layers cannot take it anyway.

## Step 1h: art-book-next's carousel (2026-12-05)

art-book-next's held carousel stayed at 15 frames a second through the
steps above (work p50 54-63 ms, pixel loops 85-108 ms over the two
drawing threads, nearly all `image_linear`, every frame half-size). A
dump of its frames (`MISTERSTATION_PERF_DUMP=1`, main 3d10820e) shows
what each half-size frame draws (1.74 million pixels):

| Layer | Pixels | Loops (ms) | Note |
|---|---|---|---|
| `space.png` tiled over the screen, tinted `000000` | 490,000 | 20-26 | a 16x16 white tile; `GL_LINEAR` at two texels per pixel, every window wrapping in its tile |
| the carousel's `color` (`00000000`) | 490,000 | 0.1 | transparent: nothing drawn |
| seven system arts (454x1080, drawn about 250x594, alpha `6e` to `dd`) | 650,000 | 65-80 | 1.8 texels per pixel each way: every texel row read, 10 MB a frame |
| the system logo, the help bar (`space.png` again), glyphs | 120,000 | 6-8 | |

**Why the layer takes nothing.** The bottom image is the tinted tile:
the layer takes it at a motion's first frame (`--debug`: "moves to the
FPGA's layer (16x16 tiled, 1 part)") and lets it go within the second,
when the carousel's steps make the motion's end possible (`steady`
false between two steps), then not again before the next motion. Its
cost was not the layer's to save: a tile of one texel value is a solid
color, now drawn as one (`uniform_texel` takes tiled textures, bit for
bit; see the backend notes, "Flat texels"): 20-26 ms of each half-size
frame's loops, and 70 ms of a 1080p repaint, become a fill.

**The arts.** Since main 6cea75c5 the ladder's HalfNearest rung draws
the moving arts with the nearest texel (`moving_rows`); each row now
skips the columns at its ends whose texels are transparent (the art is
a parallelogram, a quarter of each texel row transparent), with the
texture's alpha runs (backend notes, "Alpha runs"). Two other exact
changes of the `GL_LINEAR` loop were measured and left out: the same
skipping there and prefetching the next texel rows (`pld`) took 77 to
61 ms of loops at the Half rung, but at HalfNearest the arts no longer
take that loop, and both added 1 to 9 % of ARMv7 instructions to the
insn guard's benches (its ratchet).

**Board** (border shown, 1.6 core, held carousel, main 6cea75c5 ->
this change, two passes):

| Theme | fps | work p50 ms | loops p50 ms |
|---|---|---|---|
| art-book-next | 14.7 -> 17.5, 13.2 -> 16.0 | 50.1 -> 38.2, 54.7 -> 36.8 | 77.5 -> 54.4, 87.2 -> 56.0 |
| carbon | 30.0 -> 30.0, 29.7 -> 29.6 | 22.7 -> 23.8, 23.0 -> 23.9 | 22.9 -> 23.2, 24.1 -> 26.1 |
| carbon-2021 | 30.0 -> 20.0, 26.4 -> 30.0 | 22.9 -> 22.8, 23.1 -> 23.2 | 24.9 -> 25.3, 24.9 -> 24.4 |
| knulli | 30.1 -> 29.7, 29.9 -> 28.8 | 21.8 -> 21.2, 20.0 -> 19.9 | 19.9 -> 20.2, 18.0 -> 17.2 |
| carbon-batocera | 8.7 -> 9.9, 9.8 -> 9.9 | 73.4 -> 77.9, 70.7 -> 69.7 | 114.7 -> 130.3, 116.9 -> 117.4 |

art-book-next's work drops by a third; it still needs four refreshes
for most frames (work plus copy over the three-refresh budget of 45 ms
at times). The other themes are within their run-to-run spread
(carbon-batocera's main measured 69-77 ms of work over six runs).

**Left.** The arts still cost about 45 ms of loops a frame: every cache
line of the texel rows a half-size frame samples is read from the
memory (the pictures are sampled from their full size, 1.8 texels per
pixel, P1080-6: no mip level is built for a motion). Sampling a 2x2
average of them instead (a level of 227x540 kept while the motion
lasts, a quarter of the bytes) would bring them near the 1080p loop's
cost per pixel, but changes the motion frames' pixels: the owner's
decision, not taken here.

## Step 1g: knulli's game list (2026-12-05)

With its carousel at 30 frames a second (Step 1f), knulli's game list
still read as slow in the campaign's tables (m35: the list phase at
about 11 frames a second, work p50 58 ms, copy p50 17 ms; other themes
copy about 2 ms there). Split at the key's release, the phase holds two
different things:

* **The list held** (`Down` for 2.4 s): about 11 ms of work and 90,000
  pixels a step, one step every 114 ms (ES's scroll tier): the rate the
  table read is ES's, not the renderer's. The layer cache already copies
  the layers under the list.
* **After the release**: the selected game's video (640x480, 30
  pictures a second) played for 10 s, on the **software path**: knulli
  gives its videos `saturation="0.75"` and `roundCorners="0.018"`, two
  picture effects the FPGA's video layer refused. Each picture was
  converted by the decoder thread to RGBA at its drawn size (1037x778 on
  the layout screen), saturated and cut, then drawn into the 995x721 box
  inside the Sinden border (one linear quad, 722,000 pixels, 69-77 ms of
  the two threads) and copied to the page (18-23 ms): 3.3 pictures a
  second shown, the process at 126 % of a core. Those frames were the
  phase's p50. A copy of the theme without the two attributes (board,
  `knulli-nofx`) put the video in the layer and left the UI idle while
  it played.

The layer now takes them (the [compositor notes](../porting/mister-fpga.md),
"Saturation and rounded corners"): the saturation folded into the
layer's colour matrix, the corners carried by the key, drawn through an
alpha mask that is the picture's own alpha. Board, m36, border shown,
1.6 core, knulli1 (main) -> klist, two passes:

| | pass 1 | pass 2 |
|---|---|---|
| UI frames after the release (10 s of video) | 33 -> 5 | 27 -> 4 |
| Their work | p50 65 ms, a frame every 308 ms, for as long as the video plays -> its start only (5 frames of 50-220 ms), then none | p50 62 ms, every 354 ms -> its start only (4 frames of 160-290 ms), then none |
| Process CPU while the video plays | 126 % -> 72 % of a core | 122 % -> 72 % |
| Board's cores busy while it plays (cpu0 / cpu1) | 87 / 80 % -> 66 / 58 % | 90 / 74 % -> 60 / 52 % |
| List phase (tab.py): frames, work p50, interval p50 | 71 -> 41, 48.2 -> 11.0 ms, 124 -> 50 ms | 58 -> 33, 54.1 -> 13.1 ms, 124 -> 84 ms |
| The list held (steps) | 12.3 -> 8.9 ms of work | 10.5 -> 10.5 ms |

The decoder now copies the 640x480 planes (about 5 ms a picture)
instead of converting, saturating and cutting a 1037x778 RGBA picture;
the pictures' rate in the layer is not in the frame log (the webcam
shows the video playing, its corners rounded, on both binaries). The other themes of
the campaign draw no video with those effects (their code path is the
same): carbon, carbon-2021 and art-book-next unchanged within noise
(list work p50 21.8 / 21.5, 21.7 / 23.7, 15.5 / 16.8 ms on main, 21.7 /
21.9, 25.0 / 24.7, 16.1 / 16.7 ms on the branch; carousels likewise;
main's second carbon-2021 run ended its list phase early). The video's
start costs about as much as before (the snapshot's fade and the key's
two passes, the key now drawn through the mask: 68-143 ms of the font
path's filtering for the 722,000 pixels, once or twice), after which
nothing is drawn.

**What stays slow**: one frame or two each time the screen changes
under the video's box, every layer of the stack under it drawn
(knulli's three color layers, `frameLeftRightShadow`, the frame
panels, the logo, the snapshot: 6 to 9 layers deep): 100 to 250 ms
(9.8 M pixels drawn for 1.6 M shown at the first step, 6.1 M for 1.4 M
when the list stops on a game, 6.3 M for 0.72 M at each of the two
first frames of the video's fade-in). The layer cache starts on the
second frame of an animation and copies from the third, so a change of
one or two frames gets nothing from it; saving on the first large
repaint, kept for the next one, would halve the pairs (the video's
fade-in, the snapshot then the artwork) at the cost of a 2.9 MB copy
when nothing follows. Not done: a choice of the cache's policy for
every theme, to weigh on its own.

## Step 1f: knulli's color layers (2026-12-05)

knulli held on the system view stayed at 20 frames a second (28 to 31
ms of work, `image` 28 to 30 ms over the two threads) with its `hide`
already in the layer. A probe of the real theme, then a `--debug` run
with the per-command dump on the board (m33), showed what `image` was:
the three translucent full-screen quads knulli draws over `hide`, each
system's, all of `white.png` (24x24 of `FFF1E8`): `colorTop` and
`colorBottom` (half the screen each, the main color from alpha 0 to
`0x13`), `colorMask` (the base color at `0x7F` fading across to the main
color, smooth), 960x540 pixels blended twice in each half-size frame
(12.8 and 13.2 ms for the two in a held frame of the dump). The
transparent full-screen rectangle of the carousel draws nothing; the
logo and its reflection are the rest. The `00000026` quad of the dump's
full-size frame is `frameLeftRightShadow.png` (640x360 with alpha, the
glow color at half its opacity) of the detailed game list: not in the
system view, and not of one texel value.

* **The stack**: a bottom image of one color takes the color layers
  drawn right after it into its picture (axis-aligned, inside it, its
  clip, source-over, untextured or of one texel value, one color or a
  gradient along an axis), made by the upload thread from their numbers
  as the renderer draws them: the frame's pixels before the layer's
  4:2:0. One picture for every system (made while the screen rests); the
  larger system's stack leaves the frame, the other's stays (the layer
  is one quad). A stack partly off the screen keeps the picture; copies
  overlapping leave the later one in the frame.
* **The seams**: under half-size frames the layer's clip goes out to
  whole half-size pixels (a column of nothing at the seam between the
  systems otherwise, for every picture).

**Expected gain** (insn guard, ARMv7 instructions of a half-size frame
of the model's slide; the board to measure): 7.84 M with both
systems' stacks in the frame, 5.35 M with the larger one in the
layer (-32 %: the model's two logos and their reflections are most of the rest). On the board most of `image` goes (the larger
system's three layers: three quarters of the screen on average, the
other system's strip drawn as before): about 18 of its 28 ms over the
two threads, work from about 28 to about 12 ms, under the 30 ms budget
of two refreshes with the 5.5 ms copy.

## Step 1e: the board's third run (2026-12-04)

stillbg3: carbon's pass 2 had its fiber in the layer (`image_linear` 23
against 36 ms, work 27.9 against 30.1 ms) but stayed at 20 frames a
second (a 50 ms interval: work and the 5.4 ms copy still over two
refreshes); pass 1 took it too late (an upload of 750 ms at the lowest
priority, after six frames of the motion). A tiled picture is now
uploaded at once and made while the screen rests, its rows converted
once per tile period (the upload: the writes alone). carbon-batocera's
draw loops ran 13 to 18 ms slower than the margin-fix base without the
layer ever used: to separate from the ten main commits between the two
builds.

## Step 1d: the board's second run (2026-12-04)

stillbg2 on the board: no gain; carbon-batocera slower (carousel work
71.5 to 79.3 ms, 76.0 to 86.7 with the border hidden), carbon unchanged
(30.7 to 30.4 / 31.0 ms). carbon-batocera uploaded a new system's
picture at nearly every step of its held carousel (two to four frames
each at 8 frames a second), 50 to 221 ms each on a third thread beside
the two drawing ones, for a frame shown or none; carbon's fiber was
refused because the Sinden border's margin scales the frame (0.97: not
one texel per pixel).

* **Only pictures that stay are uploaded**: once the layer wanted the
  same picture six frames in a row; none ahead; the upload thread at the
  lowest priority. carbon-batocera's held carousel then uploads nothing
  and draws as before; Hypermax's wallpaper and carbon's fiber are
  uploaded once.
* **Inside a margin, from the layout**: the frame recorded without the
  margin for the half-size frames gives the tiled fiber one texel per
  pixel; the layer's quad is placed where the frame shows it.
* With the border hidden the board took nothing either (the probe does):
  each motion now logs, at debug level, why its bottom image stays in
  the frame.

# 10. Step 2: a second picture layer (ABI 1.7)

The owner's decision of 2026-12-05, after step 1i: the menu core gets a
**second picture layer**, so that the FPGA itself composes two large
pictures under the UI (two systems' backgrounds cross-fading or sliding),
and the pictures are **uploaded ahead, while the screen rests**: a motion
then only changes the table (addresses, opacities, positions). What the
FPGA composes may differ from the software path by its filtering and
rounding only (the decision of 2026-11-27); still frames stay exact. The
owner's rule: nothing is tied to a theme, a file or a view; the pair is
chosen from what the frames draw, carbon-batocera is only the measured
case.

## Why one layer could not help

carbon-batocera's default system view hides `bg.png` and cross-fades each
system's own 1280x720 JPEG over the whole screen: the outgoing picture
stays put and fades out, the incoming one fades in over it and slides a
few pixels (Batocera's `fade & slide`). In a held carousel (a step every
200 ms) both pictures cost about 30 ms of the 71 to 77 ms of work of a
half-size frame (10 frames a second, step 1i). The one background layer
can hold one of them, and a picture took 94 to 197 ms to upload (47 to
100 ms of CPU): longer than it lasts on screen. Two layers, filled before
the motion, remove both pictures from every frame.

## Which drawing patterns qualify

Decided per frame from the display list, as the single layer is (section
6, step 1c), whatever the theme or view:

| Pattern | Qualifies | Example |
|---|---|---|
| **Cross-fade**: the frame's bottom picture `A` and, right after it, a second picture `B` drawn over it (any opacity, any position: fading in, sliding in), nothing else drawn before `B` where it draws | yes | Batocera's `fade` and `fade & slide` system carousels with per-system backgrounds (carbon-batocera); any view whose large picture is replaced by a cross-fade (a game list's background or fanart on a list step, when it fades) |
| **Slide**: two bottom pictures of different textures side by side (each where nothing was drawn before it), together at least half the screen | yes | Batocera's `slide` (its default `auto`) system carousels with per-system backgrounds; ES's carousel when each system's extras hold their own background |
| One bottom picture, moving or under a motion | the single layer, as before (section 6, steps 1b to 1f) | Hypermax's wallpaper, carbon's tiled fiber, knulli's colour stacks |
| A picture with alpha, a mirrored, tinted per vertex, effect-carrying (saturation, rounded corners) or turned quad; a tiled pair; a picture over anything but the other picture or the clear color | no: the frame keeps them | art-book-next's translucent system arts |
| A pair whose pictures are not in slots yet (the motion came before the screen rested, or more steps than were uploaded ahead) | no: the frame keeps them, nothing uploads during a motion | |
| A pair over 80 % of the second port (two 1080p XRGB8888 pictures at 1:1) | no | |

Each picture is a single axis-aligned quad of an opaque RGBA texture,
not mirrored, of one vertex color (the tint is baked into the uploaded
picture, the alpha is the layer's opacity), source-over: the conditions
of the single layer. A pair is taken only under the frames of a half-size
motion (the frame that ends the motion, full size, draws both pictures as
before), the view alone (no menu), no video, no camera page in the frame.

## The layer

* **One more RGB layer, the background's twin** ("layer 2"): the same
  formats (`FMT` 0 to 4), `BILINEAR`, `SWAP_RB`, opacity, destination
  rectangle, 16.16 steps and offsets, the same pixel formulas, composed
  right over the background: base, background, **layer 2**, video,
  sprites, UI (with `VIDEO_ABOVE_UI`: background, layer 2, sprites, UI,
  video). Two identical layers can exchange their pictures: at each step
  of a cross-fading carousel the incoming picture becomes the outgoing one
  and goes under the next; the table only swaps the two addresses.
* **Not the 1.6 layers.** The background and the video layer could hold
  two pictures without RTL, but they are of different formats (RGB and
  I420) and ordered: the picture going under at the next step would have
  to exist in both formats (5.1 MB a 1280x720 picture instead of 3.7) and
  the video layer would be lost to the views' videos. A second YUV layer
  would cost 15 DSP blocks the core does not have.
* **The descriptor** (ABI 1.7, a minor version, backward compatible): 64
  bytes at `DESC_ADDR + 0x200` (`0x21800200`, in the table's 4 KiB page,
  unused until now), laid out as an RGB layer; valid only with the
  header's flag bit 2 (`LAYER2`), which a writer of 1.6 or earlier writes
  as zero, so the core ignores whatever lies at `0x200` for them. The core
  reads it in the same vertical blank as the table: a second burst of 8
  beats after the table's 32, before its second read of `seq`, so the
  sequence lock covers it. A layer 2 outside the regions is left out
  (state bit 15). The status block reports `0x00010007`.
* **Its memory side**: a second `mst_bg_fetch` on the core's second port
  (`ram2`), behind the background's fetcher through an `mst_spr_arb` (the
  background first, layer 2 with what it leaves, one pace for both, the
  data routed by order), the sprites behind both as before: the port
  stays under its 853 MB/s cap whatever the table asks.
* **Its pixel side**: a second `mst_bg_layer` (with its `mst_sampler`)
  and one more `mst_blend` after the background's: the output latency
  goes from 36 to 41 clocks (the syncs with it).
* **Resources** (against the 1.6 build: 15,674 ALMs, 277 M10K, 93 DSP):
  the background's path again, about +56 M10K (333 of 553, 60 %), +16 DSP
  (12 for the sampler, 4 for the blend: 109 of 112, 97 %), about +1,500
  ALMs (about 41 %). **Timing**: 1.6 met the 148.5 MHz HDMI clock by
  +0.225 ns, its worst paths the compositor's own; the new blend and
  sampler copy paths that close, the risk is placement (16 more DSP
  blocks): fitter seeds if a build misses.

## Bandwidth

Per 1080p60 output line (14.81 us), each port capped at 12,630 bytes
(853 MB/s):

| Pictures (XRGB8888, bilinear) | `ram2` average a line | worst line | MB/s |
|---|---|---|---|
| two 1280x720 stretched to 1920x1080 (1.5x; carbon-batocera) | 6,827 B (54 %) | 10,240 B (81 %: both layers start a source line) | 442 |
| one 1280x720 (for comparison) | 3,413 B | 5,120 B | 221 |
| two 1920x1080 at 1:1 | 15,360 B (122 %) | | 996: refused |

`ram1` carries the half-size UI of the motion (1,920 B a line, 132 MB/s);
the sprites take what both ports leave. MiSTerStation shows a pair only
when its pictures need at most 80 % of the port on average (10,100 B a
line). The FPGA's reads cost the renderer about 3.3 % per 100 MB/s (step
0): +442 MB/s is about +15 % on what is left of the frame.

## Memory

| Where | What |
|---|---|
| `0x21800200` - `0x2180023F` | layer 2's descriptor |
| `0x24000000` - `0x27FFFFFF` | the camera pages (unchanged) |
| `0x28000000` - `0x2900FFFF` | the sprite blocks and sources (unchanged) |
| `0x2A000000` - `0x35FFFFFF` | **the pictures**: 24 slots of 8 MiB (192 of the cores' 448 MiB), XRGB8888, rows top first, `stride = width x 4`; a 1920x1080 picture fits a slot |

The pictures are written once the core's clear of its DDR3 ended (state
bit 11) and forgotten when that memory may have changed (the core loaded
again after a game) or the views are rebuilt (a theme change). They cost
no Linux RAM.

## The composition

The table shows `A` in the background layer and `B` in layer 2, each at
its rectangle, clip and opacity, over `bg_color` (the frame's clear
color), and the UI, drawn without them, premultiplied over both: the
frame's own equation (two source-over blends in order, or two disjoint
pictures), with the FPGA's bilinear sampling and 8-bit roundings. The
switch to or from a pair repaints the whole frame once (the UI's alpha
changes everywhere), as for one layer; while a pair is shown the
half-size rule counts the screen as moving.

## The pipeline's timing

At the HDMI clock: the background's blend at stages 15 to 20, layer 2's
at 20 to 25, then video or sprites, sprites or UI, UI or video, output at
stage 41. In the vertical blank (600 us at 1080p): the table's 32 beats,
layer 2's 8, the `seq` beat, the sprite block, the status block: a few
microseconds more than 1.6. Each layer fetches up to 3 output lines
ahead; layer 2's bursts wait at most for the background's in flight (3
of 64 beats, about 1.8 us).

## Uploading ahead, at rest

* **What the views name** (structure, not names): a view whose large
  pictures change with a step names, when it settles, the pictures its
  next steps would draw in that place, nearest first, both directions:
  Batocera's system view names, for the systems around the selected one,
  each system's lowest visible image extra drawn at half the screen or
  more (its file, tint and orientation). A game list could name its next
  games' images the same way (not done in this step: a gap).
* **What the frames confirm**: nothing is uploaded until the frame at
  rest draws, as its bottom image, one of the pictures named (a large
  still picture that a step replaces): a view whose named pictures the
  frames never draw at the bottom costs one comparison per rest. Then
  the named pictures are uploaded, up to 23 (11 each side and the one on
  screen) in 24 slots: the pair on screen is never overwritten.
* **When**: on a thread of its own (`picture-upload`, nice 19, gone when
  the list is done), one picture at a time, only pictures not in a slot
  yet (key: the file's path, its decoded size, tint and orientation).
  The next move of the cursor clears the list (a picture being written is
  dropped, its slot free); the next rest names them again and the thread
  goes on from what is missing: a held carousel finds the next systems'
  pictures ready. The thread waits while frames of a motion are drawn
  (400 ms without one before each picture and every 16 rows) and gives
  its list up after 5 s of a screen that never stills (see "Results").
* **How**: the file read and decoded as the texture loader does
  (`image_io`), opaque pictures only, tinted as the renderer modulates a
  texel, rows top first into the slot through a mapping of that slot
  alone (uncached `/dev/mem`, 98 MB/s): a 1280x720 picture is 3.69 MB,
  about 38 ms of writes plus the decode. The renderer's texture is
  matched by the same key: a texture made from a file's decode unchanged
  (no `OptimizeVRAM` reduction, no Batocera rescale) carries its path's
  hash.
* **Bounds**: RAM, one decoded picture and its file at a time (3.7 MB
  for 1280x720), freed after it; the DDR3, 192 MiB of device memory; the
  CPU, the decode and the writes of up to 23 pictures at nice 19, once
  per theme and core session.
* **Free when unused**: nothing is mapped, read, decoded or spawned
  before a frame at rest confirms a named picture on a 1.7 core with two
  UI pages; otherwise one check per rest and, per frame, a few
  comparisons on the command after the bottom image.

## With the 1.6 core

MiSTerStation reads the core's version from the status block: below 1.7
it writes neither the flag nor the descriptor at `0x200`, uploads no
picture ahead and takes no pair: the frames are today's (the single layer
for one picture, the software path for two).

## Expected gain

Step 1i's frames without either picture: work 71 to 42 ms; with the
FPGA's reads (+15 %), about 48 ms: four refreshes instead of five or six,
from 10 to about 15 frames a second on carbon-batocera's held carousel,
as long as the next pictures are in slots. The rest of that frame
(`backfade.png`, 11 ms, the sliding logos, the text) stays in software.

## Results (2026-12-05)

**The core** (the menu repository's design notes, section 16): the model,
its tests and the Verilator bench (every pixel against the model, a
cross-fade of two 1280x720 pictures under the 1:1 UI and the 720p video,
the pictures swapped with `VIDEO_ABOVE_UI`, layer 2 outside the regions
and without its flag; 443 MB/s on the second port, no underrun, also
under the DDR stress run). Built with fitter seed 3: 17,103 ALMs (41 %),
331 M10K (60 %), **110 of 112 DSP blocks**; timing met at every corner,
HDMI 148.5 MHz +0.239 ns, `clk_mem` +0.047 ns (seeds 1 and 2 missed
`clk_mem` by 0.40 and 0.33 ns on the port-1 acceptance paths into the
main fetcher, not layer 2's logic: the next core change should register
those counters first).

**What changed in the plan on the board**: the views draw no frame at
rest (an idle screen presents nothing), so the pictures are named when
the view shows and when a transition ends, the upload starts at the
first frame at rest drawn after that which draws one of them as its
bottom image, and the upload thread waits for 400 ms without a frame of
a motion before each picture and every 16 rows (it gives its list up
after 5 s of a screen that never stills, Hypermax's wallpaper). The
neighbours' pictures are found by the theme's size before their
textures load. carbon-batocera's 7 system pictures (1280x720 JPEGs) are
decoded and written in 3.4 s once, at the view's first rest.

**Board** (DE10-Nano, border shown, held carousel, fps | work p50 ms,
two passes; main6c is main 6cea75c5 on the 1.6 core, layer2 the branch
on the 1.7 core, layer2 on 1.6 the same binary on the 1.6 core):

| Theme | main6c | layer2 | layer2 on the 1.6 core |
|---|---|---|---|
| carbon-batocera | 10.6 \| 72.5, 10.8 \| 70.8 | **17.1 \| 31.9, 17.4 \| 32.4** | 11.0 \| 63.8, 11.8 \| 64.0 |
| carbon | 30.0 \| 21.4, 30.0 \| 22.4 | 30.0 \| 22.8, 30.0 \| 21.8 | 30.0 \| 20.7, 30.0 \| 21.3 |
| carbon-2021 | 28.1 \| 22.1, 30.0 \| 21.9 | 30.0 \| 23.1, 30.0 \| 21.6 | |
| knulli | 28.3 \| 22.0, 29.6 \| 21.3 | 25.5 \| 23.3 (a restart of the screen in that run), 31.6 \| 20.1 | |
| art-book-next | 15.0 \| 52.3, 15.0 \| 48.8 | 19.5 \| 37.2, 16.4 \| 35.3 (main's commits since 6cea75c5, step 1h) | |
| Hypermax-Plus-PixN | 12.4 \| 70.4, 12.6 \| 72.4 | 10.7 \| 81.9, 10.4 \| 81.8 | 13.6 \| 58.2 (one run) |

carbon-batocera's held carousel goes from about 11 to 17 frames a
second, its work from 71 to 32 ms (its whole carousel phase 65 / 52 ->
28 / 30 ms): the two pictures leave the frame from its half-size frames
on (`--debug`: "two pictures move to the FPGA's layers (1280x720 and
1280x720)"), more than the estimate (the FPGA's reads cost less than
feared, and with the pictures gone the frame is no longer dirty
everywhere). It still needs three refreshes (50 ms) for most frames.
No underrun in any run; VmHWM unchanged (carbon-batocera 103 MB). The
binary on the 1.6 core is main's (the frames of 1.6: no pair, no
upload). Hypermax was slower on the 1.7 core in that campaign (82
against 58 to 72 ms of work): its frames are motion frames that the
layer's conditions refuse (`capable` false), which did not hold the
upload thread back. With the final binary (the thread held by every
frame of a motion, and giving up after 5 s), interleaved with main6c:
Hypermax 12.3 | 58.6 and 12.0 | 74.0 against 12.5 | 68.8 on main6c
(within its noise), carbon-batocera 17.9 | 31.6 (its game list's work
37.6 ms, main6c's 39 to 41).

**Patterns on the board's themes**: carbon-batocera cross-fades
(`fade & slide`); Hypermax names its system wallpapers but they never
rest, so nothing is uploaded; art-book-next's arts have alpha (no pair);
knulli's backgrounds are colour stacks (the single layer); carbon and
carbon-2021 tile one fiber (the single layer). A game list whose
background or fanart cross-fades on a step qualifies in the renderer,
but no view names its next pictures yet: a gap.

[^study]: FPGA acceleration on the DE10-Nano
[^fpga-notes]: MiSTer FPGA compositor porting notes
[^backend-notes]: Native platform backend notes
[^decisions]: Owner's decisions
[^sweep]: Reference comparison and theme sweep
[^abi]: MiSTerStation menu core: compositor descriptor ABI
[^design]: MiSTerStation menu core: design
[^rtl]: MiSTerStation menu core: compositor RTL
[^fit]: MiSTerStation menu core: fitter report of the 2026-11-14 build
[^hypermax]: Hypermax-Plus-PixN, Animation-on.xml
[^carbon-batocera]: carbon-batocera, the "carbon controllers" subset
[^es-vc]: EmulationStation ViewController.cpp
[^es-window]: EmulationStation Window.cpp
[^es-list]: EmulationStation ComponentList.cpp
