---
type: Porting Notes
title: "Software renderer: frames in motion"
description: "What the software renderer draws differently while the whole screen moves on MiSTerStation's menu core: half-size frames and when they start and end, the quality ladder, the loops and copies made for them, the pictures and pages taken out of the frame for the FPGA, and how far these frames are from ES's pixels."
tags: [renderer, software, motion, half-size, de10-nano, mister, performance]
status: stable
sources:
  - id: es-image-component
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageComponent.cpp
    title: EmulationStation ImageComponent.cpp
---

# Software renderer: frames in motion

At 1920x1080, a frame that repaints the whole screen (a carousel sliding, a
view transition, a fade) costs the DE10-Nano 4 to 10 million blended pixels
and an 8 MB copy: 7 to 15 frames a second with the
[software renderer](software-renderer.md) at its best. While such an
animation runs, MiSTerStation gives up exact pixels to stay smooth, and
only then. A still screen, a scrolling list and the first frame of any
change are ES's pixels.

This needs MiSTerStation's own menu core, which can show a frame of half
the size scaled by two. With the official menu core, in a window or on a
Raspberry Pi, nothing on this page runs. The core's side (pages, layers,
rasterizer, pacing) is in the [compositor notes](mister-fpga.md).

# When a motion starts and ends

`half::Motion` looks at how much of the screen each frame repaints:

| | Rule |
|---|---|
| Starts | at the second frame in a row that repaints half the screen or more |
| Ends when it stopped | after three frames in a row that repaint less than a quarter of it |
| Ends when it shrank | when none of the last eight frames reached half of it |
| Last frame | a whole 1080p repaint, exact |

* **A motion is always finished.** While it lasts, each frame asks the main
  loop for the next one, so the power saver cannot leave a half-size frame
  on the screen.
* **A held direction counts neither way between two steps**
  (`renderer::hold_motion`). ES repeats a step 500 ms after the press, then
  every 200 ms on the carousel, and the animation of a step often ends
  earlier. Without the rule the motion ended inside the hold, and the 1080p
  frame ending it plus the one starting the next step cost 180 to 870 ms
  each. carbon-batocera's held carousel gained 8 to 10 frames a second.
* **An animation that never stops** keeps the screen at half size. There is
  no time limit.
* **A frame that is read back** (the frozen screen behind a menu, a fade
  shader, a screenshot) is drawn again at full size first.
* **Screen effects** (Batocera's `screenshader`) work on 1080p rows: those
  frames stay at full size.

# The half-size frame

The display list is the same, with its vertices and clips halved, drawn
over 960x540 by the same loops, bands and helper thread. Half-size pixel
(`x`, `y`) samples the corner shared by the four 1080p pixels it covers, so
everything stays where the full-size frame has it. After the first frame
only the halved dirty rectangles are repainted. The buffer (2 MB) is freed
four frames after the last motion.

When the core's rasterizer answers, it draws this list and the CPU only
translates it (see
[the rasterizer's frames](mister-fpga.md#the-rasterizers-frames)). The rest
of this section is for the frames the CPU draws: a core without the
rasterizer, or a frame it refuses.

## The quality ladder

960x540 is not always needed. `ladder.rs` steps down only as far as a frame
must to fit two refreshes, 30 frames a second at 60 Hz:

| Rung | What it draws | Cost estimate |
|---|---|---|
| Native | the frame of a still screen | 100 |
| Nearest | what moves takes the nearest texel instead of `GL_LINEAR` | 70 |
| Axis | the same at half resolution along the motion only (960x1080 or 1920x540) | 40 |
| Half | 960x540 | 25 |
| HalfNearest | 960x540, what moves on the nearest texel | 20 |

The ladder works on measured frame times. A frame's time minus 3.5 ms of
fixed work, scaled by the costs above, estimates the other rungs.

* **Down** after two frames over the budget, straight to the best rung that
  fits.
* **Up** one rung after eight frames that would fit there. A failed try
  makes the next one wait four times longer, 128 frames at most.
* A motion starts on the rung the last one ended on.

HalfNearest exists for carbon inside a light gun's border: 26.5 ms a frame
at Half, just over the slot, 21 ms with it.

## Loops for pictures read at two texels a pixel

A picture drawn at its own size in 1080p is read at two texels a pixel by a
half-size frame. That is the worst case of the `GL_LINEAR` loop, 40 to
100 ns a pixel, and pictures read at 1.8 texels a pixel or more take 61 %
of the carousels' drawing time over 25 themes.

* **Box filter** (`box_filter.rs`). The sample point is the corner of four
  texels: the result is their average. Two texel rows read in order replace
  the gather. It takes pictures upside down too, because ES draws every
  image that way[^es-image-component]; carbon's held carousel went from 20
  to 30 frames a second. A 2x1 form serves the Axis rung.
* **Kept averages** (`box_cache.rs`). For a still picture under something
  that moves, the averages are kept from the second frame on: a quarter of
  the reads. 6.2 MB and 16 pictures at most. On Hypermax-Plus-PixN, 26.6 M
  instructions a frame became 21.3 M.
* **Half-size copies** (`motion_mips.rs`). A picture read at 1.8 texels a
  pixel or more along both axes is sampled from a copy of half its size,
  one read a pixel instead of four. The copies are made only once a motion
  has lasted 0.6 s, so only for a held key: for one tap they cost more
  than they save (+12 % on art-book-next). 8.3 MB at most, counted in
  `MaxVRAM`, freed when the motion ends. On held carousels, work per frame
  went from 39.9 to 34.5 ms on art-book-next and from 36.5 to 29.4 on
  NeoGeo.

Below 1.8 a copy would lose more than a tenth of the picture's resolution,
which sets the threshold.

## Inside a light gun's border

Batocera shrinks the UI into the border. Halving a UI already scaled by
0.97 by 0.95 leaves no picture at exactly two texels a pixel, and every fast
loop above stops working: carbon fell from 19.2 to 14.6 frames a second.

So while a border is shown, each command is recorded a second time as it
would be without a margin (`renderer::margin::Layout`), the half-size frame
is drawn from that list, and the core scales it into the border's inside.
A motion then costs what it costs without a border. Crosshairs drawn over
the border are cut at its inside edge while the screen moves.

# Pictures taken out of the frame

The FPGA can show pictures under the UI. The renderer finds them in the
display list and draws the frame without them.

## Drawing the frame without its bottom image

With ES's source-over blending, each pixel is `B + W * k`: `W` is the
bottom image, `B` everything over it, and `k` what those layers let
through. Drawn over transparent black, the frame's colors are `B`, and its
alpha byte, kept with the usual "over" rule, is `1 - k`. The core composes
the rest. One pass is enough.

The loops that keep the alpha are separate copies (a const generic), so the
other frames run the same code as without the feature. Deciding at run time
instead cost those frames up to 1.8 % more instructions.

## Which picture

`background.rs` looks at the lowest commands of each frame, those that no
earlier command drew under. A candidate is an upright, opaque RGBA picture
of one color, blended source-over. Copies side by side (each system's own
in a sliding carousel) form one group, and the group covering the most of
the screen, at least half of it, goes to the layer. Two cases are made from
their description instead of texels:

* **a tiled picture** at one texel a pixel (carbon's fiber): the tile
  repeated;
* **a one-color bottom with up to four color layers or gradients over it**
  (knulli): one picture for every system.

It goes to the layer while it moves, from its second moving frame until
three frames without a move, or for the length of a half-size motion. It
returns to the frame one frame before the motion can end, so that the last
frame is exact. Each switch repaints the whole screen, since every pixel's
alpha changes; a picture is not taken twice in one motion.

**Two pictures** cross-fading or sliding over each other use the two
picture layers in the same way (`upper_of`), when both were uploaded ahead.

Everything stays in the frame when a command blends with another rule
(ES's menu selector reads what is under it), when a video plays in the
layer, under a screen effect, and while a menu or a screensaver is over the
view.

## Camera pages

Most slides in ES are a camera moving over content that does not change. A
view that says so (`renderer::begin_page_group`) has the group's commands
recorded twice: in the frame as ES draws them, and in the *page*, where the
camera is at rest and every element is rounded where ES rounds it on a
still screen. The commands that stay the same from frame to frame are drawn
once into the page, which the core moves, and the frame keeps only what
lies above: about a tenth of the pixels, so it is drawn at full size.

The next move's page is drawn ahead while the screen rests, 4 ms at a time.
A page not ready, or whose content changed (a picture fading in, a text
scrolling), leaves its commands in the frame, as if there were no page.

A page is not used inside a screen margin.

# How far from ES's pixels

Only while the screen moves:

| Frame | Difference |
|---|---|
| Half size | text and edges softer, same positions |
| Nearest rungs | what moves is sampled without filtering |
| Axis rung inside a border | one layout row in about twenty is not shown |
| Box filter | up to three levels a channel from the bilinear sample |
| Half-size copies | a picture read between 1.8 and 2 texels a pixel is magnified by up to 11 % from its copy |
| Layers and pages | the core's filter and rounding ([list](mister-fpga.md#visible-differences-from-the-software-path)) |

# Tried and not kept

| Idea | Why not |
|---|---|
| Hand-written NEON for the minified and box loops | not faster than what the compiler makes on the board (Hypermax-Plus-PixN: 130 ms a frame without, 145 to 150 with) |
| Pictures snapped to the texel grid | not needed: ES rounds its positions, and Batocera's pictures are scaled anyway |
| Half-size copies from a motion's second frame | a tap cost 12 to 13 % more |
| Uploading each system's picture of a held carousel when it appears | 50 to 221 ms each, shown for a frame or none |
| Slowing ambient animations | it would change the theme's rendering; the themes that have them offer an "animation off" |

# What costs the most today

Hypermax-Plus-PixN's system view has 38 animations that repeat forever: it
repaints at every frame, always at half size, about 20 to 25 frames a
second. Its own "Animation off" option stops that.

# What the tests check

* A half-size frame against the list halved by hand, and its positions
  against the full-size frame.
* The frame ending a motion, and every capture, against the exact frame.
* The box filter, the copies, the kept averages and the layout screen
  against the plain loops, within the limits above.
* The frame without its bottom image, composed as the core composes it,
  against the software frame.

[^es-image-component]: EmulationStation ImageComponent.cpp
