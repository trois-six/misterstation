---
type: Porting Notes
title: "Software renderer (src/core/renderer/software.rs)"
description: "How the software renderer draws ES's pixels on a CPU without a GPU: the display list and what it repaints, the pixel loops and their NEON kernels, texture filtering, the bands on two cores and the caches, with each part's invariants, costs and what was tried instead."
tags: [renderer, software, neon, de10-nano, performance, filtering, cache]
status: stable
sources:
  - id: es-renderer-gl21
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GL21.cpp
    title: EmulationStation Renderer_GL21.cpp
  - id: es-image-component
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageComponent.cpp
    title: EmulationStation ImageComponent.cpp
---

# Software renderer

ES draws everything again at each frame, with a GPU. The DE10-Nano has no
GPU, so MiSTerStation's software renderer draws the same pixels on the CPU
and does as little as it can to get them. This page explains how. What
changes while the screen moves (half-size frames, pictures given to the
FPGA) is in [motion frames](software-renderer-motion.md), how the frame
reaches the screen in the [backend notes](backend-native.md), and what the
machine can do in [performance](../performance.md).

# The rules

* **A still frame is ES's, bit for bit.** Every faster path gives the
  pixels of the plain loop that computes each pixel as GL does. That loop
  stays in the code (`rect_general`, `triangle::general`) as the
  reference, and randomized tests compare each path with it.
* **Only a moving frame may differ**, within the limits listed in
  [motion frames](software-renderer-motion.md).
* **The bottleneck is memory.** The Cortex-A9 stores 1.3 GB/s in cached
  RAM, and both cores share that bus. A 1920x1080 frame is 8.3 MB, so
  each full pass over it costs 6 to 13 ms. Most of what follows avoids a
  pass, or keeps it in the caches.
* **Optimizations are chosen from what is drawn**, never from the name of
  a theme or a file: any theme with the same structure benefits.
* **Free when unused.** A cache allocates when its case happens and gives
  its memory back when it stops.

# Module map

| File | Role |
|---|---|
| `renderer/mod.rs` | ES's immediate-mode API, recorded into a display list |
| `renderer/margin.rs` | The screen margin (the UI inside a light gun's border) |
| `software.rs` | The dirty rectangles, the replay, the pixel loops, the bands and the helper thread |
| `software/simd.rs` | The NEON kernels and their scalar twins |
| `software/linear.rs` | The `GL_LINEAR` loop with NEON |
| `software/triangle.rs`, `triangle/affine.rs` | Turned quads and triangles |
| `software/gradient.rs`, `software/flat.rs` | Gradients over a picture; stacks of one-color layers |
| `software/appended.rs` | Drawing only what a new menu adds |
| `software/layer_cache.rs` | The layers kept under something that moves |
| `software/source_cache.rs` | The pixels kept for turned images |
| `software/stream.rs` | The bands copied to the display's page as they are drawn |
| `software/blocks.rs` | The large buffers |
| `software/half.rs`, `ladder.rs`, `motion_mips.rs`, `box_filter.rs`, `box_cache.rs`, `background.rs`, `page.rs`, `raster.rs` | [Motion frames](software-renderer-motion.md) |

# What is repainted

## The display list

`renderer::record` transforms each draw call's vertices straight into the
frame's `DisplayList`: one arena of vertices, and one command
(`ListCmd`) per call with its texture, blend, clip rectangle and bounds.
The renderer owns two lists, the frame being recorded and the previous
one, and swaps them at every `swap_buffers`. Once the arenas cover a
screen, recording, comparing and drawing a frame allocates nothing. The
busiest screen measured (the metadata editor with its on-screen keyboard:
8,300 vertices, 164 commands) needs about 700 KB for both lists. A list
that grew above 16 Ki vertices or 1 Ki commands shrinks again when the
frames need less than a quarter of it, so that one very long text does
not pin its memory.

A command with an infinite or NaN vertex is dropped, as GL's clipping
drops it. Themes do that: a carousel with `maxLogoCount` 0 makes ES divide
its logo spacing by zero.

## Dirty rectangles

Two commands are equal when their primitive, blend, clip, texture (object
and version) and vertices are the same bit for bit. `diff_rects` skips the
common start and end of the two lists and compares the rest pair by pair.
Each pair that differs adds the bounds of both commands to at most eight
rectangles that never overlap. Each rectangle is cleared and the list
replayed over it. A pixel that no changed command covers is drawn by the
same commands in the same order in both frames, so it is left alone.

Several rectangles matter because ES changes distant things at once. A
menu's arrows fade in over 15 frames after it opens, and so does an icon
of the help bar[^es-image-component]. One box around them is half the
screen, 1.2 to 1.6 million pixels a frame; the rectangles themselves are a
few thousand.

A partial repaint must give the pixels of a full one, so a quad always
steps its texels from its own first column, never from the edge of the
rectangle being repainted.

## What is not drawn

* **Hidden commands.** The commands before the last one that covers the
  whole screen with opaque pixels are dropped (`Backend::hidden_head`),
  and in each repainted piece those before the last opaque one over that
  piece. knulli draws a game's details *under* an opaque background; they
  change with every game, and without this rule they would also hide the
  still layers from the layer cache (28.1 M ARMv7 instructions a row
  change, 22.6 M with it).
* **The clear.** A pixel is cleared only before the first command that may
  read it, or at the end when none drew it. Under an opaque background
  nothing is cleared: 59 to 65 % of a 1080p carousel frame would be, 1 %
  is.
* **What a menu covers.** When commands are added to a list (a menu, a
  popup or the on-screen keyboard opening), the frame already holds what
  is under them. The new commands are drawn over it, and only the places
  where an old command of the changed part drew are replayed
  (`appended.rs`). Opening ES's main menu over carbon's game list: 57.6 M
  instructions, 24.4 M this way.

# The pixel loops

Every pixel goes through `rect` (axis-aligned quads) or `triangle` (the
others). `rect_spans` takes the quads that make nearly every frame, and
decides once per quad what the reference loop decides for each pixel:

| Quad | How it is drawn |
|---|---|
| One color, source-over | transparent: nothing; opaque: a fill; otherwise the `over_const` kernel |
| One color, other blend factors, 1,024 pixels or more (ES's menu selector) | a table of 256 values per channel |
| A texture with a single color where it is sampled (up to 4,096 texels looked at, tiled or not) | as one color: themes stretch 1x1 and 16x16 pictures over the screen |
| RGBA picture, nearest texel | the texel columns computed once per quad, then runs copied when opaque, blended by `over` otherwise |
| RGBA picture, `GL_LINEAR` | `linear.rs` (below) |
| Glyphs | the color with the texel's alpha, pixel by pixel: their runs are too short for the chunked loops |
| Glyphs, `GL_LINEAR` (Batocera's rendering) | the two texel rows filtered along the row and kept, then one pass between them |
| Gradient from top to bottom | bands of one-color rows |
| Gradient from left to right | the row of colors computed once; over a picture, one tint per column |
| Anything else (four different corners, rare blend factors on a picture) | `rect_general` |

Pixels are blended two channels per multiplication (`mul255x2`) and eight
pixels at a time where the compiler or a kernel can use NEON. A tiled
column is wrapped once per quad: the Cortex-A9 has no integer division.

**Alpha runs.** From the second frame that draws the same unchanged RGBA
texture, its transparent, opaque and mixed runs of eight texels are
recorded for each row. Transparent parts are then skipped and opaque ones
copied. A texture updated at every frame (a video) never pays for that
scan. The runs take at most a sixteenth of the texels' memory and count
in `MaxVRAM`. Testing the alphas inside the NEON blend was tried instead
and costs more than it saves on translucent rows.

**Opaque videos.** An update that rewrites all of a texture's texels tells
whether it is opaque, so a video's box is neither cleared nor blended.

Together on NeoGeo's home at 1080p (a video under a large transparent
foreground), the box went from 31.7 to 12.6 ms on one core.

## NEON kernels

`simd.rs` holds the loops worth writing by hand for the Cortex-A9: `over`,
`over_const`, `tint`, `copy_pixels` and the two `GL_LINEAR` kernels.
Rust's 32-bit ARM NEON intrinsics are unstable, so they are `asm!` blocks,
compiled with `cfg(neon_asm)`, which `.cargo/config.toml` sets for the
armv7 targets next to `target-cpu=cortex-a9`. That CPU name alone turns
NEON on for the compiler too; `target-feature=+neon` changes no code and
is an unstable name. Every kernel has a scalar twin that other targets
run, and tests compare the two bit for bit on ARM.

Costs on the DE10-Nano, per pixel:

| Kernel | Time |
|---|---|
| `over`, pixels in the L1 cache | 7.8 ns |
| `over`, rows of a band, with preload (without) | 8.4 ns (12.6) |
| `over_const`, with preload (without) | 5.6 ns (10.4) |
| Nearest texel of a picture, whole loop | 10 to 14 ns |
| `GL_LINEAR`, whole loop | 16 to 40 ns |

## Texture filtering

ES creates its pictures with `GL_LINEAR` for minification and `GL_NEAREST`
for magnification, without mipmaps[^es-renderer-gl21]. GL picks the filter
from the footprint, the texels per pixel of the larger axis:

| Footprint | ES (GL) | Software renderer |
|---|---|---|
| up to 1 | nearest | nearest |
| above 1, below 2 | `GL_LINEAR` | the same, with the arithmetic of Mesa's llvmpipe for 8-bit textures: 8-bit weights, along the row then between the rows |
| 2 and above | `GL_LINEAR` on the full picture | the nearest texel of a box-filtered level of half, a quarter... of the size: smoother than GL, and what `OptimizeVRAM` relies on |

With Batocera's rendering, pictures drawn `smooth` use `GL_LINEAR` below
two texels per pixel, magnified ones too, and glyphs always; see the
[theme rendering notes](batocera-theme-rendering.md).

## `GL_LINEAR` with NEON

Below two texels per pixel, eight columns never need more than 16
consecutive texels. For each group of eight columns, `linear.rs` keeps the
first of its 16 texels, the place of both taps in them and the weights. A
kernel loads the 16 texels split by channel, picks the taps with a table
lookup and filters them. A second one interpolates between two filtered
rows, tints and blends in a single pass. The columns' set-up is kept for
the last eight quads, because each band draws the same quads again. A
texel row filtered for one pixel row serves the next one.

| Texels per pixel | Portable loop | With NEON |
|---|---|---|
| 1.0 (sub-pixel position) | 57.1 ns | 24.9 ns |
| 1/1.5 (magnified) | 48.6 ns | 21.4 ns |
| 1/6 (magnified) | 35.4 ns | 15.9 ns |
| 1.2 | 65.1 ns | 28.8 ns |
| 1.67 | 82.9 ns | 37.6 ns |

(DE10-Nano, one core.) At two texels per pixel the groups overflow their
16 texels and the loop falls back to one column at a time, 40 to 100 ns.
Only half-size motion frames draw pictures that way, and they have their
own loops.

## Turned images

`triangle::general` tests every pixel of the bounding box and interpolates
everything in `f32`, as GL's rules say. `draw` gives the same coverage from
row spans whose error is bounded, and the reference's own inside test
decides the pixels near an edge.

A textured triangle of one color (any turned picture or text) steps its
texel coordinates along the row in 32.32 fixed point (`affine.rs`).
Hypermax-Plus-PixN's view takes 46 M instructions a frame with it, 105 M
without. This is the one exception to "bit for bit": the reference's own
rounding differs from exact coordinates by one 256th of a texel on a few
pixels in a hundred, three levels of a channel at most. Neither is GL's
exact result.

## Stacked one-color layers

Themes stack full-screen layers of one color per row. knulli's system view
has four: an opaque fill, a gradient mask, a translucent and a transparent
one. A run of two to eight of them over 8 K pixels or more is drawn a row
at a time, all layers over a row before the next one, so that the row stays
in the L1 cache (`flat.rs`). Over an opaque layer the run is a fill of the
final color.

# Two cores and the caches

## Bands

A repaint of 32 K pixels or more is cut into bands of 48 K pixels (25 rows
at 1920). Every command is drawn over a band before the next band, so the
band stays in the L2 cache from one layer to the next. The main thread and
one helper thread take bands in turn. The helper starts with the first
such repaint and sleeps between frames.

The band's size is a balance between the cache and the quads' set-up, paid
again in each band. CPU time of a 1080p carousel frame: 60 ms with 12 K
pixels, 55 with 24 K, 52 with 48 K, 51 with bands of 520 rows.

The two threads only read the textures while they draw. The mip levels a
frame needs are built before, in the *prepare* pass; that is what makes the
sharing sound (see "Unsafe policy" in the
[architecture](../ARCHITECTURE.md#unsafe-policy)).

What the kernels, the clears and the bands give on carbon's carousel, time
between two full-size frames:

| | 960x540 | 1920x1080 |
|---|---|---|
| Portable loops, one core | 50 ms | 150 ms |
| NEON kernels | | 117 ms |
| + no useless clear, NEON copy to the framebuffer | | 83 ms |
| + bands on two cores | 16.7 ms | 66.7 ms |

## Bands copied as they are drawn

With MiSTer's two UI pages, the page being written is not the one shown.
Each thread therefore copies its band into the page right after drawing
it, while the band is still in the L2 cache (956 MB/s, against 760 MB/s
from RAM), instead of one thread copying the whole frame at the end
(13 ms at 1080p).

When the whole screen changes several frames in a row, the threads do not
write the frame in RAM at all: each draws into a 192 KB buffer of its own
and copies it out. If the last layer is one translucent color over the
whole width (ES's fades), it is applied to each row during that copy. The
first smaller change afterwards repaints the screen whole.

A page not free yet, a frame with a video key and screen effects keep the
copy at the end.

## Layer cache

While a list scrolls or a menu opens over a still picture, the layers under
it are the same at each frame. The cache keeps what the first commands of
the list draw, in one frame-sized buffer and up to eight rectangles, and
copies it.

* **Why the pixels are the same.** A pixel after the first `n` commands
  depends only on them. The cache lives as long as each frame's list
  starts with the same `n` commands as the one before; a shorter common
  start drops it.
* **When it starts.** At the second frame in a row that repaints an area
  whose still layers cost enough: 40 K pixels of one plain layer, or a
  smaller area under more or filtered layers. A cursor over a background is
  just drawn.
* **When it gives up.** After 128 K pixels copied, copying is timed against
  drawing. One plain layer is cheaper to draw (7.4 ns a pixel) than to copy
  back from RAM (21 ns).
* **When it is freed.** Four frames without a use *and* two seconds. The
  two seconds cover ES's slow scroll steps: making the buffer again at each
  step cost 40 to 65 ms.

## Kept pixels of turned images

A turned picture costs about 90 instructions a pixel, an upright one 12 to
16. When the same turned image is drawn over something that moves, its
filtered and tinted pixels are kept from the second frame on and only
blended (`source_cache.rs`): 2 MB and 256 triangles at most, freed after
four frames without a use. On Hypermax-Plus-PixN's half-size frame, 37.6 M
instructions became 26.6 M.

## Large buffers

The ARMv7 build uses zig's C library. Its `calloc` maps a large block and
then writes all of it: 2,025 page faults and 40 to 65 ms for the 8.3 MB of
a 1080p buffer, on the main thread. Large buffers are therefore anonymous
mappings of their own (`blocks.rs`), kept in a pool of at most four blocks
and 16.6 MB for ten seconds. The helper thread makes their pages present
between two frames, before they are needed. The pool counts in `MaxVRAM`
and is emptied when a game starts.

# The screen margin

Batocera shrinks the whole UI inside a Sinden light gun's border (see the
[Batocera input notes](batocera-input.md#the-ui-inside-the-border)). The
margin's scale and offset are folded into the matrix with which vertices
are recorded (`renderer/margin.rs`), so every backend receives a list
already in screen pixels. Without a margin the lists are the same bit for
bit. With one, every picture is scaled (0.959 by 0.928 for the default
border at 1080p), so nothing is a plain copy any more, and hidden commands
are not found: no command covers the whole screen.

# The video key

With MiSTerStation's menu core, a video plays in a layer of the FPGA under
the UI and its quad is drawn as a *key* (`renderer::draw_video_key`). What
the UI lets through is found by drawing the key's area twice, over black
and over white: the difference gives each pixel's transparency, written in
its top byte. Without a key that byte is always `0xFF`. The rest is in the
[compositor notes](mister-fpga.md#the-key).

# Tried and not kept

| Idea | Why not |
|---|---|
| Smaller bands (12 K pixels) | 8 ms more per carousel frame, spent in the quads' set-up |
| Safe Rust variants of the `GL_LINEAR` loop (chunked, packed, planar) | none faster than the portable loop: gathering texels costs 30 ns a column in Rust, 11 with the NEON table lookup |
| Four texel reads per pixel for `GL_LINEAR` | 6 to 7 % slower than filtering rows and keeping them |
| Chunked blending of glyphs | slower: their runs are shorter than a chunk |
| Bounds checks in the texel gather | 13 % more instructions on the game grid; the columns are checked once per quad instead (`CheckedCols`) |
| A cache of the filtered pixels of upright `GL_LINEAR` pictures | nothing would use it: a still screen draws nothing, the layer cache holds what lies under an animation, and the large pictures of the heavy carousels slide by fractions of a pixel, so a kept copy never matches |

# What the tests check

* The specialized loops against the reference on thousands of random quads
  (edges, clips, flips, tints, tiling, every blend), and the turned images
  the same way.
* Partial repaints, dirty rectangles, bands of any height on one and two
  threads, the layer cache and appended commands: each frame of long random
  sequences against the whole list drawn over black.
* The benches (`cargo test --release bench_ -- --ignored --nocapture`)
  print a hash of each frame, the same before and after a change. The
  `insn` guard counts their ARMv7 instructions
  (`tools/guard/baselines/insn.json`).

[^es-renderer-gl21]: EmulationStation Renderer_GL21.cpp
[^es-image-component]: EmulationStation ImageComponent.cpp
