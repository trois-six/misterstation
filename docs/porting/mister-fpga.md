---
type: Porting Notes
title: "MiSTer FPGA compositor (src/app/mister/compositor)"
description: How MiSTerStation loads and drives its own menu core on the DE10-Nano (detection, the descriptor table, two UI pages flipped by the core, frame pacing, half-size motion frames drawn by the core's rasterizer, videos, moving backgrounds, camera pages and pairs of pictures in the core's layers, fast uploads), why it is built this way, what was tried and rejected, what stays on the software path, the visible differences and the measured costs.
tags: [porting, mister, fpga, compositor, rasterizer, video, ffmpeg, de10-nano, renderer, page-flip]
status: draft
sources:
  - { id: abi, resource: "https://github.com/trois-six/misterstation-menu/blob/main/docs/compositor-abi.md", title: "MiSTerStation menu core: compositor descriptor ABI" }
  - { id: model, resource: "https://github.com/trois-six/misterstation-menu/blob/main/model/mst_ref.c", title: "MiSTerStation menu core: C reference model (mst_ref.c, mst_abi.h)" }
  - { id: design, resource: "https://github.com/trois-six/misterstation-menu/blob/main/docs/design.md", title: "MiSTerStation menu core: design" }
  - { id: rasterizer, resource: "https://github.com/trois-six/misterstation-menu/blob/main/docs/rasterizer.md", title: "MiSTerStation menu core: the rasterizer" }
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/7912f7693a2328ef5b53ac83be74d5c99b932a47", title: "Main_MiSTer at 7912f76 (input.cpp load_core and the FIFO, fpga_io.cpp fpga_load_rbf and app_restart, main.cpp, user_io.cpp user_io_init and CORENAME, video.cpp video_init)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/7912f7693a2328ef5b53ac83be74d5c99b932a47/video.cpp", title: "Main_MiSTer video.cpp (video_cmd fb_cmd1 window, video_fb_enable)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/7912f7693a2328ef5b53ac83be74d5c99b932a47/menu.cpp", title: "Main_MiSTer menu.cpp (F1, F9, F12, the Scripts menu's VT switch)" }
  - { id: swscale, resource: "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz", title: "FFmpeg 9.0.2 libswscale (default YUV to RGB matrix)" }
  - { id: arm-mmu, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/tree/MiSTer-v6.18/arch/arm/mm", title: "MiSTer's Linux 6.18: arch/arm/mm/mmu.c (phys_mem_access_prot), cache-l2x0.c (l2c210_sync), asm/barrier.h (wmb with an outer cache)" }
  - { id: mister-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb.c, the MiSTer framebuffer driver (mode parameter, mmap of smem_len)" }
  - { id: sdl-evdev-kbd, resource: "https://github.com/libsdl-org/SDL/blob/release-2.26.4/src/core/linux/SDL_evdev_kbd.c", title: "SDL 2.26.4 SDL_evdev_kbd.c (the console keyboard's mute and emergency cleanup; vendored by sdl2-sys 0.38.0)" }
  - { id: menu-clear, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/blob/fa83dc15b9545b58021f62738f0d69bba71ab187/menu.sv", title: "Menu_MiSTer menu.sv (the memory clear, paused while the framebuffer is shown)" }
---

# MiSTer FPGA compositor

MiSTerStation has its own menu core, a fork of MiSTer's `menu.rbf`. It
does two things the DE10-Nano's CPU is too slow for at 1920x1080:

* a **compositor** puts up to four layers together at the HDMI output,
  from the bottom: a background picture, **layer 2** (its twin), a YUV
  video, and the UI;
* a **rasterizer** draws lists of textured quads and turned triangles
  into a UI page.

Both are driven through memory: a 256-byte descriptor table for the
layers, a control block and command lists for the rasterizer[^abi][^rasterizer].
This page is MiSTerStation's side. How the core works is in its own
design notes[^design]. ES has no FPGA: nothing here is a port of an ES
file.

Without the core (the official `menu.rbf`, or not a MiSTer) nothing of
this runs: no mapping, no allocation, no thread, the software renderer's
own pixels (see [Free when unused](#free-when-unused)).

# Overview

## Why a core, and why this one

* **The software renderer is bound by memory, not by arithmetic.** The
  CPU stores 1.3 GB/s in cached RAM and 760 MB/s into the framebuffer's
  write-combined mapping; reading that mapping back gives 60 MB/s. A
  1080p frame is 8.3 MB, and a carousel sliding over full-screen pictures
  draws several layers of it: with NEON kernels and both CPU cores that
  gave about 15 frames a second.
* **Compose at the output, after MiSTer's scaler.** Each layer is read
  once per output frame and nothing is written back. Composing before
  the scaler was tried in the core and failed: `ascal` could not store a
  1080p60 stream in time, which gave moving lines and stuttering
  audio[^design].
* **A blitter or DMA engine was rejected.** It reads each layer, reads
  the destination and writes it back: a five-layer 1080p frame costs
  about 48 MB, 1.4 GB/s at 30 frames a second beside the scanout, more
  than the DDR3 gives the FPGA (about 1.3 GB/s with the CPU running).
  Its commands would also cost the CPU more than the small copies (glyphs,
  covers) they save.
* **The rasterizer escapes that limit by blending on chip.** It draws the
  frame in bands kept in the FPGA's own RAM and writes each band once,
  whatever the overdraw. A published FPGA GPU (a Voodoo clone) was looked
  at as a model and set aside: it blends in memory, and fills an FPGA of
  this size by itself.
* **Zero copy was rejected.** Letting the FPGA read the CPU's cached
  buffers needs a kernel driver for contiguous memory, and MiSTer's stock
  kernel must stay usable. The copies are not the bottleneck any more.
* **The core has its own file.** The updaters overwrite `menu.rbf`; a
  separate file stays, and the official menu remains the fallback. The
  price is one more core load, about a second, each time MiSTerStation
  takes the screen on the official menu.
* **The SDRAM add-on is not used.** Not every MiSTer has one.
* **HDMI only.** The analog output for a CRT stays with the official menu
  core (see the [CRT notes](mister-crt.md)).

## Which path draws what

| On the screen | Path |
|---|---|
| A still screen, a scrolling list, the first frame of a change | the software renderer, at 1080p, into the page the core does not show |
| A full-screen motion (carousel slide, transition, fade) | half-size frames (960x540 shown 2x), drawn by the rasterizer, or by the CPU when the rasterizer refuses the frame |
| A video (FFmpeg) | the video layer, under a transparent hole in the UI |
| A bottom image that moves, or lies still under a motion | the video layer, when no video uses it |
| Two large pictures cross-fading or sliding | the background layer and layer 2 |
| A camera moving over a view's extras, or between two views | a page two screens wide or tall in the background layer |
| The border of a Sinden light gun around a motion frame | the core's background color |

What the FPGA composes may differ from the software renderer by its
filtering and rounding, never by its content; still frames keep ES's
pixels (see [Visible differences](#visible-differences-from-the-software-path)).

## Module map

| File | Role |
|---|---|
| `compositor/abi.rs` | Port of the core's `model/mst_abi.h` (addresses, offsets, bits, limits) and of the formulas of `model/mst_ref.c` MiSTerStation needs: descriptor packing, the scale helpers, the color matrices |
| `compositor/abi/model.rs` | The core's per-pixel formulas (blend, bilinear, YUV to RGB, the RGB layers), for the tests and the PC's simulated layer |
| `compositor/mod.rs` | Detection, the descriptor writer (sequence lock), the UI layer and its two pages, the release, the crash path and the stale table |
| `compositor/video.rs` | The video layer: the ring of buffers, Main's window, the video's quad mapped to output pixels, the end-of-frame table |
| `compositor/background.rs` | The bottom image of a frame in the video layer: its upload thread, its two buffers |
| `compositor/page.rs` | The page of a camera group in the background layer: the slots, the page's format, the upload |
| `compositor/picture.rs` | Two pictures in the background layer and layer 2: named by a view, uploaded ahead at rest, placed as a pair |
| `compositor/raster.rs` | The rasterizer: the probe, the textures in the cores' DDR3, the command lists, the control block, the wait for the status |
| `compositor/fast.rs` | The rasterizer's memory mapped write-combined through `MiSTer_fb` ([Fast uploads](#fast-uploads-the-rasterizers-memory-write-combined)) |
| `menu_core.rs` | The core's automatic load |
| `framebuffer.rs` | `FbOwner::acquire`: shows the framebuffer, probes, takes the screen again after a load |
| `fb_pages.rs` | The two-page mode and the console it depends on; the crash cleanup |
| `core/backend/fbdev.rs`, `fbdev/half_pages.rs`, `fbdev/pacing.rs` | Which page each frame goes to and what is copied there; the half-size frames; the frame pacing |
| `core/renderer/pages.rs`, `core/renderer/software/page.rs` | The camera groups, the page made and the frames drawn over it |
| `core/renderer/raster.rs`, `core/renderer/software/raster.rs` | The rasterizer's quads; the translation of a motion frame's list into them |
| `core/renderer/software/background.rs` | Which bottom image, or which pair, the layers show, frame by frame |
| `core/renderer/software/half.rs`, `software/ladder.rs` | The half-size motion frames and the CPU's quality ladder |
| `core/sys/mmap.rs` | `DeviceMap`: the volatile accesses, the copies and the barrier (the only `unsafe`) |
| `core/video/decoder.rs`, `core/video/ffmpeg.rs`, `core/components/video_component.rs` | The 4:2:0 planes copied into the core's buffers; the player's choice between the layer and a texture |

The renderer's side of the motion frames, the pages and the backgrounds
is described in the [motion notes](software-renderer-motion.md).

## Memory map

The FPGA owns the upper half of the DDR3, outside Linux's RAM
(`mem=511M`): nothing below costs Linux memory.

| Address | Size | Use |
|---|---|---|
| `0x21800000` | 4 KiB | the descriptor table (`+0x000`), the compositor's status (`+0x100`), the rasterizer's status (`+0x180`), layer 2's descriptor (`+0x200`), the rasterizer's control block (`+0x400`) |
| `0x21801000` | 8 MiB - 4 KiB | `BUF0`: the two buffers of a bottom image, or one camera page while the core clears its DDR3 |
| `0x22001000` | 8.3 MB | UI page 0, Main's framebuffer |
| `0x227EA000` | 8.3 MB | UI page 1 (over Main's own buffers 1 and 2) |
| `0x237BB000` | 4 MiB | the video ring, 8 x 512 KiB |
| `0x24000000` | 64 MiB | camera pages, 4 x 16 MiB |
| `0x28000000` | 32 MiB | free |
| `0x2A000000` | 192 MiB | pictures uploaded ahead, 24 x 8 MiB |
| `0x36000000` | 128.6 MiB | the rasterizer: two command lists, two row tables (`+0x10000`), the textures (`+0x90000`, up to 128 MiB) |

Everything from `0x24000000` is the cores' DDR3. It is free while the menu
core runs, since Main maps it for a running core only. The menu core
clears it with zeros when it is loaded, in about half a second;
MiSTerStation writes there only once the status block says the clear is
over (state bit 11), and forgets what it stored when the core is loaded
again.

The clear is for the games. Some cores misbehave on what another core left
in memory, and the official menu cleans it in the background: one write
every 32 clocks, so 21.5 s before the first byte of DDR3 and 172 s for a
round, and only while Main's framebuffer is hidden[^menu-clear]. Under
MiSTerStation, which shows that framebuffer all the time, it would never
finish. Our core clears at full speed instead, once, at its load.

# Talking to the core

## The ABI and its checks

The table, the compositor's status and the rasterizer's status carry one
version, 1.0 (`0x00010000`). MiSTerStation takes a core of major version
1, whatever its minor; any other major is refused as an unknown core
is, at the first read, and the official menu's path is used
(`abi::supported`).

The table is written as 32-bit words through the uncached `/dev/mem`
mapping under the ABI's sequence lock: `seq - 1` (odd), a barrier, the
other words (layer 2's descriptor included when it is used), a barrier,
`seq` (even), a barrier. The first table after detection takes the next
even sequence after the one found in memory. A table is written only when
it differs from the last one. The core applies it at its next frame
start, and its status block tells which sequence it shows: a buffer an
older table named is free once that sequence has passed.

`abi.rs` and `abi/model.rs` are checked against the C model itself[^model].
`tests/fixtures/mister/compositor_model.txt` holds the model's outputs,
printed by `compositor_model_gen.c`: scale pairs, blends, bilinear
samples, YUV conversions, source indices, whole packed descriptors, and
whole small frames composed with the background layer and layer 2, with
their state word (nearest and bilinear, at fractions, clamped, zoomed, cut
at an edge, left out when outside the core's regions).
`scripts/check-compositor-fixture.sh ../misterstation-menu` regenerates
the file from the menu core's repository and fails on any difference.

## Detection

`compositor::probe` runs each time MiSTerStation takes the screen
(startup, F9 from Main's menu, the return from a game), on a MiSTer whose
`/tmp/CORENAME` is `MENU`, before the framebuffer's size is chosen: the
default size depends on the core (1920x1080 with this one, 960x540 on the
official menu).

1. Map the descriptor's 4 KiB page of `/dev/mem`.
2. Read the status block. No `MSTS` magic, or another major version: not
   our core, unmapped at once.
3. Read the frame counter every 2 ms until it moves, for 100 ms at most.
   The magic alone proves nothing: the official menu, loaded after our
   core, leaves the status block in memory with a stopped counter.
4. `on_screen_acquired` writes the UI's table and keeps the compositor
   for the UI thread.

`compositor::release` clears `ENABLE` and drops the compositor: before a
core is loaded, when Main's menu loaded one, when Main hides the
framebuffer (F12), before a command that is not a core, and at exit. The
core then shows Main's framebuffer, as the official menu does. Decoder
threads may hold the mapping until their sessions end; they write nothing
once it is released.

## Loading the core

MiSTerStation loads its core by itself whenever its file is there, with no
setting (`menu_core.rs`).

**The file** is `misterstation-menu.rbf` in the binary's folder, so
`/media/fat/misterstation/misterstation-menu.rbf` on an installation. The
core sits with the build it belongs to: a test build started with
`MS_BIN` uses the core next to it. Without the file nothing changes.

**When** the probe found no running core of ours, on the menu core:

1. one `stat` of the file; absent, the official menu is used;
2. nothing is loaded when this file already failed (below), nor while a
   system update waits for the restart (Main would cold-reset the board);
3. an inotify watch on `/tmp`, `load_core <file>` on `/dev/MiSTer_cmd`,
   then the wait for the restarted Main's next `CORENAME` write: 300 s at
   most until Main reads the command, 10 s once it has;
4. the screen is taken again from the start, since the new Main starts
   with the framebuffer hidden, and the core is probed again.

A record of the file that runs (`/tmp/misterstation-menu-core`: its size
and time) lets an updated file be loaded over the older core.

**What Main does** with a menu core (Main_MiSTer `7912f76`)[^main]:

* `load_core` of an `.rbf` calls `fpga_load_rbf`. A file it cannot open
  shows "Not Found" on the OSD and does **not** restart Main; otherwise
  `app_restart` follows, even after a failed configuration.
* The new Main quits when the FPGA is not ready, which is what a
  bitstream that failed to configure leaves.
* Our core names itself `MENU`, so Main treats it as the menu
  (`fb_terminal`, F9, the menu background). `video_init` hides the
  framebuffer again, and `/tmp/CORENAME` is written twice. The command
  FIFO is created again after it.

**No retry loop.** A load whose core the next probe does not find marks
the file as failed (its device, inode, size and time), and it is not
loaded again until it changes. That covers Main not restarting, a core of
another ABI, and a frame counter that never moves. A file that starts
something else than a menu core is marked too, and the official menu is
loaded back. The record lives in the process: a new MiSTerStation tries a
failed file once more. An error before the command is written marks
nothing.

**Not protected**: the file is not checked before it is loaded. A
bitstream that cannot configure the FPGA leaves Main stopped, and only a
reboot recovers, as when Main loads such a file itself.

**Leaving**: nothing unloads the core. After `misterstation.sh --stop` it
works as the official menu. A game returns to the official `menu.rbf`,
and the core is loaded again.

# The UI layer

## One page: Main's framebuffer

The table enables the UI layer with `FOLLOW_LFB`: Main's framebuffer in
Main's window, nearest, opaque, over black. That is the official menu's
picture, pixel for pixel. When a layer lies under the UI, the UI's format
becomes `PARGB8888` (premultiplied): the software renderer writes `0xFF`
in the top byte of every pixel but those of a hole.

## Two UI pages

With one page, each frame waits for the vertical blank and is copied into
the framebuffer being scanned out: 13 ms of wait and 13 ms of copy for a
1080p carousel frame, on the main thread. With two pages the core flips
between them at its frame start, and the wait goes.

**The second page.** `MiSTer_fb`'s `mode` parameter sets `smem_len =
stride * height` with no limit, and its `mmap` maps all of it
write-combined[^mister-fb]. After Main set its mode (`8888 1 1920 1080
7680`), MiSTerStation writes the same mode with twice the rows. Page 0
stays Main's framebuffer, page 1 follows it. Main still believes in
1920x1080, and the backend draws at that size (`compositor::page_mode`),
not at the driver's `yres`.

**The layer** reads the page last drawn from an explicit base, in the
window Main's `fb_cmd1` computes (the largest integer scale,
centred[^main-video]), with the core's default nearest placement. The
tests compare it with the model's.

**A frame** (`fbdev::PageFlip`) is drawn into the renderer's cached frame,
then copied into the page the core does not show: the rectangles this
frame and the previous one changed, or the whole frame when that page is
older. The table moves the UI there at the end of the frame, in the same
sequence as every other layer's change. The copy waits only when the core
still reads that page, which means the previous frame was published less
than a refresh ago.

**When Main shows its OSD** frames go to page 0 at once: page 1 overlaps
the buffers where Main draws its menu background after F12 or
F1[^main-menu]. **When
the core applies no table** within three blanks, frames also go to page 0,
with the vertical-blank wait, until it applies one again.

**Fallbacks to one page**, each logged: direct video (Main offsets its
window by borders the layer does not model), a framebuffer layout other
than Main's `8888 1`, `VSync` off, a mode the driver refuses, a mapping
that fails, an output the core has not measured. There is no setting.

Measured at 1080p60 (ms; the frame, the wait and the copy, medians):

| Screen | One page: frame, wait, copy | Two pages: frame, wait, copy |
|---|---|---|
| carbon-2021 carousel | 66.0, 13.4, 13.3 | 50.4, 0.0, 13.1 |
| carbon carousel | 66.2, 15.2, 12.8 | 51.5, 0.0, 13.0 |
| art-book-next carousel | 149.1, 9.5, 12.8 | 139.7, 0.0, 12.8 |
| carbon-2021 list | 18.0, 2.7 | 13.3, 0.0 |
| carbon list | 16.4, 8.4 | 10.5, 0.0 |
| art-book-next list | 15.9, 10.2 | 7.3, 0.0 |

(Full-size software frames, without the half-size frames and the
rasterizer below.)

### The rules of the doubled mode

The driver maps only 8 MiB for itself. The console (fbcon) drawing a VT
in text mode at 2160 rows writes past that mapping and **crashes the
kernel** inside the mode write, holding the module's parameter lock until
a reboot. `fb_pages::Hold` therefore owns the console and the mode
together:

1. **The doubled mode is written only while our VT is held, in
   `KD_GRAPHICS`, and active**, checked in that order: in graphics mode in
   front, the kernel ignores VT switches, so none can come between the
   check and the write. The mode is read back; one that did not apply
   leaves Main's. The console's descriptor can be hung up when init
   respawns tty1's `agetty` (`vhangup()`, then `EIO` on every ioctl): the
   guard opens the VT again and retries once.
2. **Main's mode is written back before the console returns to text**,
   only if the driver still has ours. While the mode does not fit the
   console's 8 MiB, the console stays in graphics mode.
3. **One owner.** The display backend takes a console guard of its own
   only while the screen's owner holds none, and gives the console back
   only then.
4. **Only where it is used**: two pages wanted (`VSync` on), an output
   the core measured, no direct video.
5. **A mode write clears 8 MiB** (page 0 and the top of page 1), and
   Main's F9 writes its own mode. Every acquisition maps again, clears
   both pages and copies the whole frame into each. A mode written by
   someone else meanwhile moves the driver's `res_count`: the owner's
   poll sees it and takes the screen again.
6. **A command that is not a core** may put the console in text mode. The
   two pages are turned off before it (Main's mode back, the UI following
   Main's framebuffer) and on again after it, if the VT is still ours,
   active and in graphics mode and nobody wrote the mode. The game's
   `game-start` and `game-end` scripts run inside that window.
7. **The table is cleared whenever the screen is released**, in the panic
   hook, and before the screen is taken without a compositor: a reloaded
   core obeys the table it finds in memory, which outlives the process.
   The panic hook does it without the compositor's lock and without
   logging.
8. **A killed run** leaves `/tmp/misterstation.fb_pages` with Main's mode:
   the next start writes it back if the driver still has it doubled.

`VT_PROCESS` must not be used: when the owner dies, the kernel puts the
VT back in text mode and finishes the switch, at 2160 rows.

## The console keyboard

MiSTer's init runs `agetty` on tty1, the VT MiSTerStation draws over.
Unmuted, every key pressed in the UI is also typed into that login prompt,
as root, and the failed logins respawn the getty, which hangs up the
console's descriptor.

The keyboard is therefore muted while the console is held, in SDL's way
(`core::backend::console_kbd`)[^sdl-evdev-kbd]: the VT's keyboard mode
saved, `KDSKBMODE K_OFF`, the saved mode given back with the console,
around a command that may read it, in the panic hook and on fatal
signals. After a `SIGKILL`, the next start gives it back from
`/tmp/misterstation.kbd_mode`; until then the console Main shows with F9
takes no key. The mode is per VT, so Main's Scripts on tty2 are not
affected, and Main reads evdev directly.

# Motion

## Even frame pacing

A frame is shown from the first output frame after its table is written.
Frames of 20 ms, between one and two refreshes, would show alternately for
one and two, while ES's time-based animations move by the same step each
time: the motion judders. `fbdev/pacing.rs` holds each flip's table until
`n` refreshes after the previous one, counted on the core's frame counter,
so that each frame shows for the same time (a 20 ms frame: steady 30
frames a second).

`n` follows the frames' own times (the waits taken out), over the last
sixteen frames:

* **up** to what the fifth slowest frame needs, or to what the last four
  frames in a row all need. One to three slow frames are late, not a new
  pace;
* **down** when the last six frames in a row fit in fewer refreshes with
  a 10 % margin, or all but two of a full window do;
* **a try of `n - 1`** after 30 frames, when the fifth slowest frame is
  within 15 % of it; after 7 frames when the slow ones are bursts too few
  to raise the pace at `n - 1`. A try that fails makes the next one wait
  four times longer, up to 480 frames.

At most four refreshes: slower frames go out at once. A frame eight
refreshes or more after the last one starts afresh, so a menu opened after
a carousel does not inherit its pace. The refresh period is measured (24
to 120 Hz). The main loop runs once the previous frame is published, so
the time ES's `update` sees between two frames is the time they are shown
apart.

**Frames that change nothing** wait for the next blank
(`Surface::wait_refresh`), as ES's swap with `VSync` does. Without that,
an animation stepping every second refresh missed its slot about every
other step, and Alekfull-ARTFLIX's still view ran at 21 frames a second
instead of 28.

Why the rule is a share of a window and tries, not outliers: going up on
two slow frames in eight and down only after eight good ones in a row
locked low. After one slow frame, menus of 2 to 5 ms a frame ran at 15 to
20 frames a second. Simulated on the same frame times:

| Trace | Outliers in eight | The rule |
|---|---|---|
| carousel, 40 ms median, a quarter above 45 ms | 16.5 fps | 19.3 fps |
| menu animation, 2-5 ms, after a 90 ms frame | 27.0 fps | 59.9 fps |
| perpetual animation, 12-17 ms | 30.2 fps | 59.1 fps |
| list at 4-8 ms, one frame in ten at 30 ms | 45.5 fps | 58.6 fps |

Going up on three slow frames in a row instead of four held a carousel
whose every step starts with two or three slow frames at two refreshes:
four, with the early try, took carbon-batocera's held carousel from 44.2
to 51.6 frames a second. Taking the main loop's waits out of the frames'
time was tried and not kept: the same rate, less evenly.

Steady pacing costs frames that end near a slot's edge about a tenth of
their average rate. Without two pages there is no hold.

## Half-size motion frames

While a full-screen animation runs at 1080p, the same display list is
drawn at 960x540 and the core shows it scaled 2x, as it shows the
official menu's 960x540 framebuffer. A full-screen frame costs the CPU 4
to 10 million pixel-layers and an 8 MB copy; at half the size, a quarter
of both, and the scanout of the UI falls from 498 to 132 MB/s. Still
frames, a scrolling list and the first frame of any change stay at 1080p,
and the frame after the motion is a whole 1080p repaint. An animation that
never stops stays at 960x540. The rule and the drawing are in the
[motion notes](software-renderer-motion.md).

**Where the frame goes** (`fbdev/half_pages.rs`): the top-left corner of
the page the core does not show, with the framebuffer's stride. The table
shows it as a framebuffer of half the size in the same window (`step`
`0x8000`, `offs` `0x4000`). There is no third page. Two page states, one
per size, tell what each page misses.

**Halved along one axis.** When the CPU draws, its quality ladder may
halve a frame along the motion's axis only (960x1080 or 1920x540): the
layer's two steps are separate, so the table shows it as it is.

**A Sinden border** around the screen costs nothing in motion: the UI
window shrinks to the inside of the border and the core's background
color draws the border at full size. This needs a window covering the
whole output.

**Batocera's screen margin** (the UI scaled into the border's inside):
the frame is the whole layout screen at half size, and the table scales
it into the window (960x540 into 1868x1028 with the medium border:
`step_x` `0x8390`, `step_y` `0x8679`). The UI is then where the still
frame shows it, within a half-size pixel.

**Only where it fits**: two pages in use, the core applying tables, Main
showing the framebuffer, the screen being the whole framebuffer (no
offset, no rotation, even sizes), no screen effect.

Two cases may show one wrong refresh, accepted: a command launched while
the last half-size frame is on page 0 (its picture in the top-left
quarter), and a core applying a table more than three blanks late.

## The rasterizer's frames

When the core's rasterizer answers, the CPU translates a half-size
frame's display list and the core draws it (`compositor/raster.rs`,
`software/raster.rs`). The ladder is then not used. A frame the
translation refuses is the CPU's: the rasterizer is another way to draw
the same frame, never a different picture.

### Detection

`raster_ready` asks once per compositor, at the first motion frame: the
rasterizer's status carries our ABI, the DDR3 clear is over, and an empty
frame comes back done within 20 ms.

### Translation

* Each axis-aligned quad is set up by the pixel loops' own code
  (`with_quad`: the clip, the mip level, nearest or `GL_LINEAR`) and
  becomes 16.16 steppers.
* **Turned triangles** become a table of rows: for each row, the pixels
  the software's inside tests take and the 32.32 texel coordinates at the
  first. The core then draws the same pixels, bit for bit (a test replays
  4,000 random turned images).
* Gradients along one axis become textures of their colors; a textured
  vertical gradient a flat band per run of one color; a repeated texture
  is laid out over the periods it covers; a texture wider than the core's
  2,047-texel rows is described from the columns used.
* **Refused**: lines, gradients along both axes or textured horizontal
  ones, untextured or gradient triangles, blends other than source-over
  and copy, a video key, more than 256 quads or 8,192 turned rows, and a
  frame whose textures need more than 16 MB of uploads (the next frames
  upload the rest).

The core's arithmetic is the software renderer's integer arithmetic. Only
its texel coordinates are steppers instead of `f32` values, at most 1/256
of a texel apart: that is why it draws motion frames only.

### Textures

They live in the cores' DDR3 from `0x36090000`, `MaxVRAM` at most, the
least recently used let go. A file's texels are named by its decode (the
path, and the inode, size and times read when it was opened), so a texture
made again is not written again, and a file replaced by a scraper is
another texture.

**No texture is written while the core draws a frame.** Uncached writes
beside the core's reads made the scanout miss 30 to 50 lines a run. The
translation therefore looks up all textures first and uploads the missing
ones last.

**Uploads ahead.** The pictures of a carousel's next systems (files of 1
MiB of texels or more, kept whole) are written by the texture loader's own
thread when it has nothing to decode, 32 KiB at a time, only while the
core draws no frame and no frame waits. A frame that needs a picture
half written writes the rest itself. carbon-batocera's worst rasterized
frame went from 161-583 to 172-198 ms.

### Drawing

`raster_start` writes one of two command lists and the control block, and
returns. **The core draws frame N while the main thread builds frame
N + 1**; when that one is presented, the backend waits for N's status and
shows it (`raster_finish`). A motion frame then costs the longer of the
two, not their sum: carbon-2021 went from 41 to 58 frames a second,
art-book-next from 19.5 to 31.6. A motion's first frame is finished at
once, since it is drawn under a full-size page.

* **A frame the core does not report within 250 ms** gives the motion
  back to the CPU until the core answers a probe again, asked 1 s later,
  then at doubling intervals up to 60 s. A frame the core refuses, or its
  watchdog stops, is not shown. These are safety nets: a core that hangs
  is a bug of the core.
* **A frame that changes nothing** is neither translated nor drawn, and
  the pacing starts afresh after it.
* **Rate cap** (`raster::pace`): while a full-size page is scanned out
  (498 MB/s), the rasterizer is capped at 356 MB/s a port
  (`FULL_PAGE_PACE` = 12). It is the smallest cap that lost no line with
  the CPU's `memcpy` saturating the memory: without a cap 811 lines
  were late in 6 s, at 533 MB/s 48. Under a half-size page there is no cap: caps there slowed
  the frames and removed no late line. What keeps the scanout on time
  there is in the core, which gives the rasterizer no command while the
  scanout is short of lines[^rasterizer].

### Frames drawn in part

A frame that changes a part of the screen has the core draw that part: the
bounds of the frame's changes and of what its page missed, widened to even
columns. Commands outside it are left out, with their uploads and rows.
The first frame of a motion, and any frame after one the core did not
draw, is whole. With the video's conversion in two passes and its pictures
handed over instead of copied, Hypermax-Plus-PixN's still view went from
about 19.6 to 25 frames a second; its core frame from 38.6 to 29 ms.

### What it gives

The held carousel at 1080p, in frames a second:

| Theme | CPU, half size | Rasterizer |
|---|---|---|
| carbon | 30 | 57 to 60 |
| carbon-2021 | 30 | 60 |
| art-book-next | 16 | 32 to 33 |
| carbon-batocera | 15 | 45 to 54 |
| Hypermax-Plus-PixN | 13 | 20 to 24 |
| knulli, Alekfull-ARTFLIX | 30, 24 | 30 to 33, 29 to 30 (mostly the CPU's frames: gradients, video keys) |

(The first column measured when the rasterizer was first tried, the second
with the present renderer, pacing and uploads: the gain is not the
rasterizer's alone.)

### Tried and not kept

* **Full-size motion frames by the rasterizer.** Minified pictures are
  bound by the memory: at 1080p the heaviest themes would need more than
  1.1 GB/s beside a 498 MB/s scanout.
* **Half-size copies of large pictures for the core**, built during a
  motion: 50 to 80 ms of the main thread for a 1080p copy, more than the
  reads they save (carbon-batocera: 12 to 18 frames a second with them,
  17 to 23 without).
* **Pacing the uploads** (16 KiB every 300 us) or delaying the core's
  start after a flip: they removed the gain, or not the late lines.
* **An upload thread of its own**: a third busy thread on two cores, and
  it took the compositor's lock again before the main thread could.

`perf-stats` builds: `MISTERSTATION_PERF_RASTER=off` keeps the frames on
the CPU, `MISTERSTATION_PERF_RASTER_PACE=full[,half]` sets the caps. They
also log the core's underrun events (the late lines, their layers, the
ports' longest waits) with the CPU's writes around them.

## Fast uploads (the rasterizer's memory write-combined)

`/dev/mem` maps the FPGA's memory strongly ordered: on ARM any page that
is not the kernel's RAM is uncached, with or without `O_SYNC`[^arm-mmu],
and each store waits for the memory. A 1080p picture takes 90 ms. The
stock kernel has one write-combined mapping of that memory,
`MiSTer_fb`'s `mmap`, over whatever length its mode declares[^mister-fb].

**The window** (`compositor::fast`), once a process, at the first
acquisition with the core and the two pages' conditions:

1. read the PL310 cache controller's address from the device tree and map
   its registers; read `/dev/fb0`'s start;
2. write Main's mode with its own size and a stride wide enough to reach
   the rasterizer's memory (435,520 bytes a row), under the doubled mode's
   rules. The rows stay Main's, so no VT is resized;
3. map the rasterizer's memory from `/dev/fb0`;
4. write Main's mode back. The mapping outlives it.

**Ordering.** Write-combined stores may wait in the CPU's buffers and in
the PL310's, which a `dsb` does not drain. Before each doorbell (the
table, the control block) the writer does what the kernel's `wmb()` does:
`dsb st`, then the PL310's cache sync, polled until done. The loader's
thread does the same after each chunk, since a `dsb` covers its own CPU
only. Cost: 0.1 us idle, 15 us after an 8 MB copy. In 25,000 frames drawn
right after their texture was written no stale texel was seen even without
a barrier: the sync is kept as the guarantee, not for a failure observed.

| 8 MB copy | Time | Rate |
|---|---|---|
| `/dev/mem`, NEON stores | 91.5 ms | 92 MB/s |
| `/dev/mem`, `memcpy` | 101.7 ms | 83 MB/s |
| window, NEON stores and the cache sync | 13.1 ms | 639 MB/s |
| window, `memcpy` | 19.3 ms | 435 MB/s |

carbon-batocera's held carousel went from 37.7 to 50.0 frames a second (a
1280x720 picture from 124-159 to 11-36 ms), Hypermax-Plus-PixN's from 13.9
to 18.3.

**Fallback**: `/dev/mem`, whenever a step fails; a failure is not tried
again in the process. `perf-stats` builds: `MISTERSTATION_PERF_FAST=off`.

# Videos

## The key

What is drawn over a video (a bezel, text, a menu) must stay, with its
translucency, and what is under a translucent video must show through. A
transparent rectangle cannot do that. The player draws the video's quad
as a **key** (`renderer::draw_video_key`), and the renderer finds the UI's
alpha there with two passes:

* the frame itself has the quad **black**: `B`;
* the key's repainted part is drawn a second time with the quad **white**;
  the alpha written is `255 - (white - black)`.

With ES's blending each channel is affine in the video's value `v`:
`P(v) = B + v * k`, and the difference of the passes is `255 * k`. The
core's premultiplied `UI + video * (1 - alpha)` is then `P(v)`. A test
checks 20,000 random stacks against the software arithmetic: at most 3
levels apart. Fades and the video's own opacity are therefore in the UI's
alpha; the layer's opacity stays 255.

The second pass draws at the frame's own coordinates, clipped. Moving the
vertices to the area's origin instead is not exact in `f32`: an opaque
image could sample a neighboring texel, and the video showed through in
single columns.

The key costs nothing per picture: its quad does not change, so it is
repainted only when something over or under it changes, when it moves or
fades.

## Buffers and pictures

The ring holds 8 pictures of 512 KiB, planar 4:2:0, mapped at the first
video.

* The decoder thread copies the planes as they are when they fit (about
  349,000 pixels, 640x480 included). Larger pictures and other formats go
  through libswscale first, at the largest size of the same aspect that
  fits. The copies are NEON stores aligned on the destination: unaligned
  ones straddled the uncached memory's blocks.
* A picture waits 200 ms at most for a free buffer, then takes the
  software path.
* **Presentation.** The UI shows a playback's first picture. Once the key
  is drawn and nothing else changes, the decoder thread itself shows each
  next picture at its time, by writing the last table again with only the
  video's buffer changed (`Compositor::present`). The UI asks for no frame
  meanwhile. Before that, the UI's loop took the pictures: a view redrawn
  every frame showed 15 of its video's 30 pictures a second.
* The UI takes the pictures back while the player is not steady: a fade,
  subtitles, a pause, the end of the media.
* One player at a time holds the layer; another video playing meanwhile
  stays on its texture.

## Placement

The layer's destination is the quad's rectangle, moved by
`ScreenOffsetX/Y`, mapped through Main's window and clipped to the
scissor, the window and the output. The picture is sampled at the pixel
centres. Chroma is sited as in MPEG-2 and H.264 (left, vertically
centred), or centred for full-range pictures. The matrix is BT.601,
limited or full range, whatever the stream says: libswscale's default, so
the software path's colors[^swscale].

**Pictures shrunk more than 2x vertically** are copied at their drawn
size, scaled by libswscale as on the software path. The core's bilinear
sampling skips source lines beyond 2x[^design], and its line fetcher has
fallen behind on such videos (16 to 80 black lines a frame). The size is
kept for the player's next video; only its very first pictures are copied
as they are.

## Saturation and rounded corners

Batocera's themes ask for both; on the software path knulli's 640x480
videos ran at about 3 pictures a second.

* **`saturation`** is linear in the color, so it folds into the layer's
  color matrix, up to about 1.8 (the matrix's range).
* **`roundCorners`**: the key is drawn through a mask, an alpha texture
  holding the coverage the decoder would give the picture's alpha. The UI
  then covers the corners exactly as the software path does.

With both in the layer, knulli's game list draws 4 or 5 frames when a
video starts and none while it plays, and the process takes 72 % of a CPU
core instead of 126 %.

## When the software path stays

The player uses the layer only when all of these hold, frame by frame;
otherwise the picture is converted to RGBA and drawn:

* the core detected, a 32-bit framebuffer keeping the top byte, no screen
  rotation, an output the core measured;
* no screen effect (Batocera's `screenshader`) in this frame or the last
  one: it rewrites the pixels on their way to the framebuffer;
* no `tint` nor `pixelate`, a saturation within range;
* a grey vertex color (a colored one tints each channel differently, one
  alpha cannot carry it);
* a quad neither turned nor mirrored;
* no other player holding the layer.

The VLC player, not built for MiSTer, never uses it.

# Pictures under the UI

The renderer finds these in the display list, whatever the theme or the
view. Its rules are in the
[motion notes](software-renderer-motion.md#pictures-taken-out-of-the-frame). All of them
need two UI pages, no video playing, a framebuffer keeping the alpha, no
rotation and no screen effect. The frame's list then loses the pictures,
the UI is premultiplied over them, and the table changes the layers with
the page flip, on the same output frame.

## A bottom image in the video layer

While a frame's bottom full-screen image moves (Hypermax-Plus-PixN's
wallpaper), or lies still under a half-size motion, the video layer shows
it: it scales bilinearly, places and fades.

* **The picture** is converted once to 4:2:0, full-range BT.601, tinted
  first, by a thread that lives for the upload, into the one of two 4 MB
  buffers of `BUF0` the core does not read. Until it is ready the frames
  draw the image. Pictures wider than 2,032 or taller than 4,095 texels
  stay in the frame.
* **Only pictures that stay** are uploaded: the layer must have wanted the
  same one six frames in a row. Uploading each system's picture of a held
  carousel at once was tried: 50 to 221 ms each, for a frame or none.
* **Tiled backgrounds** (carbon's 32x32 fiber) and **stacks of flat
  colors and gradients** (knulli's) are made from the tile or from their
  numbers, while the screen rests, and shown 1:1.
* **Frames where only the background moves** repaint nothing: the table
  moves it.

I420 was measured cheaper for the CPU than an RGB picture: each 100 MB/s
the FPGA reads slows the renderer by about 3.7 %, and a 1080p layer reads
187 MB/s in I420, 249 in RGB565, 498 in XRGB8888.

## Two pictures: the background layer and layer 2

Two large pictures of a half-size motion, a **cross-fade** (the outgoing
one fading, the incoming one over it, fading or sliding in) or a **slide**
(side by side), go to the background layer and layer 2, each with its
place and opacity, bilinear.

* **Uploaded ahead.** A picture took 94 to 197 ms to upload and a held
  carousel changes it every 200 ms: with one layer, uploading the incoming
  picture during the motion came too late, and the layer flapped on and
  off. So the view names the pictures its next steps would draw (the
  selected system's and up to 11 on each side), and a thread at the
  lowest priority decodes and writes them while the screen rests, into 24
  slots of 8 MiB.
* **Confirmed by the frames**: nothing is uploaded until a frame at rest
  draws one of them as its bottom image.
* **Never during a motion**: the thread waits for 400 ms without a motion
  frame, and gives up after 5 s of a screen that never rests.
* **Within the port's budget**: a pair that needs more than 10,100 bytes a
  1080p line on average stays in the frame. Two 1280x720 pictures
  stretched to 1080p take 6,827 (443 MB/s); two 1080p ones do not fit.
* A picture with alpha, mirrored, turned, with an effect or a gradient
  tint stays in the frame.

It took carbon-batocera's held carousel, drawn by the CPU, from 11 to 17
frames a second. A second YUV layer was rejected: a picture becoming the
lower one at the next step would have to exist in both formats, and the
videos would lose their layer.

## Camera pages in the background layer

While a view's content moves with a camera, the core's background layer
shows it as a page two screens wide or tall, and the software renderer
draws only what lies over it. The motion moves an address: a slide costs
one layer, not two.

* **Camera groups** (`core/renderer/pages.rs`). The system view marks the
  lowest band of its extras while they slide, the view controller the
  views while its `slide` transition plays. The commands are recorded in
  page space too, and the page holds the group's first commands that do
  not change.
* **The page** is XRGB8888, 3840x1080 or 1920x2160 (16.6 MB), in one of
  four slots: the pages of the moves either way and two more. A new page
  takes an empty slot, else the least recently used one no table may
  still read. While the core still clears its DDR3, the only page is
  RGB565 with an ordered dither, in `BUF0`, and moves by whole pixels.
* **Uploads**: a page made during a motion is written by its own thread
  through `/dev/mem` (about 170 ms); it is made only when it still pays.
  **Pages drawn ahead**: while the screen rests, the renderer draws the
  page of the next move, then of the previous one, a few rows (4 ms) in
  each frame that presents nothing, so the move shows it from its first
  frame.
* **Sub-pixel camera.** In a window at 1:1 the page is bilinear: `base`
  moves by whole pixels, the fraction goes into the layer's offsets, and
  the source is one column or row larger than the screen for the
  neighbor. At whole positions that is the nearest picture bit for bit,
  and a frame differs from the software's by the blend's rounding only (3
  levels). Between them the page glides where ES's elements step by whole
  pixels. In a scaled window the page stays nearest, like the UI over it.

The page reads 499 MB/s on the core's second port and the 1080p UI 498
MB/s on the first. On one port together they lost every line, which is why
the picture layers have their own.

## No sprite layer

A layer of small scaled pictures over the page (a carousel's logos, with
the translucent band under them drawn into their sources) was built and
removed. It served only frames drawn over a camera page. An element had to
lie on flat color or on the page, could not overlap another, and could not
turn. The rasterizer draws the same elements in any order and at any
angle, and the FPGA blocks it freed went to the turned triangles. The
table's words are reserved and written 0. An affine sprite engine (turned
sprites) and a tiled UI layer were studied and dropped for the same
reason.

# Free when unused

| Case | What runs |
|---|---|
| Not a MiSTer | nothing is detected; `frame_end` reads one thread-local `None` a frame |
| Official menu | per acquisition: one 4 KiB mapping, a few word reads, up to 100 ms of 2 ms waits with a stale status block, one `stat` of the core's file, the table left by an earlier run cleared if enabled. Per frame, an `Option` |
| Our core, nothing moving | per frame, the compositor's lock and a comparison of the table; no write |
| Half-size frames | allocated at the first motion, freed four rendered frames after it |
| The rasterizer | probed at the first motion frame; no RAM (device memory); the quads' vector kept |
| The fast window | page tables of the mapping (about 256 KB of the kernel's), once |
| A bottom image, a pair, a page | nothing mapped, allocated or started before the renderer finds one; threads live for their uploads |
| A video | the ring is device memory; the key's second pass keeps its buffer until four rendered frames without a key; the decoder's thread wakes once a picture |

No thread and no timer lives while the screen is idle, and nothing is
allocated per frame.

# Costs

| What | Cost on the DE10-Nano |
|---|---|
| Detection | under 0.1 ms; 100 ms with a stale status block |
| Automatic load | about a second and a half per acquisition on the official menu (estimated): the bitstream read, the FPGA configured, Main restarted, a second F9 |
| A mode write | about 6 ms (the driver clears its 8 MiB) |
| Both pages cleared at an acquisition | about 11 ms |
| A table | 64 uncached word writes, about 3 us |
| A 1080p frame copied to its page | 13 ms on one thread; shared by the two render threads as the bands are drawn when the page is already free |
| A video picture's planes | 640x480: 460 KB, about 4.7 ms on the decoder's thread |
| The rounded corners' mask | one byte a texel, once per video size; 68 to 143 ms per key repaint over 722,000 pixels, once or twice at a video's start |
| A motion's halved list and buffer (CPU) | 2 MB of RAM while it lasts, 4 MB halved along one axis |
| A page made during a motion | 16.6 MB of RAM until it is uploaded |
| A picture uploaded ahead | its file decoded, then 3.7 MB through `/dev/mem` for 1280x720, at rest |

**The FPGA's reads slow the CPU.** Measured with the renderer on both CPU
cores:

| FPGA reads (MB/s) | 0 | 124 | 311 | 373 | 498 | 622 | 685 | 747 |
|---|---|---|---|---|---|---|---|---|
| Renderer slower by | 0 | 4.3 % | 11 % | 13 % | 14 % | 21 % | 23 % | 27.5 % |

Each of the core's two ports carries 853 MB/s at most, 12.6 KB a 1080p
line: a full-width XRGB8888 layer takes 7.7 KB of it.

# Visible differences from the software path

Only with the core detected:

* **Motion frames** are ES's frame at 960x540 shown 2x: softer text and
  edges, the same positions. Still frames are ES's pixels.
* **Videos** are scaled bilinearly to the output's resolution, smoother
  than libswscale's scaling followed by the nearest scaler. Videos over
  about 349,000 pixels are first reduced to fit a buffer, so they are
  softer when drawn large.
* **Rounding**: up to 3 levels under translucent layers (two blends
  instead of one).
* **A bottom image in the video layer** has half the chroma resolution
  (colored edges bleed by a pixel) and the round trip through BT.601 (a
  level or two).
* **A camera page** glides at fractions of a pixel, so a sharp edge
  spreads over two pixels between whole positions. What is drawn over it
  keeps ES's rounded positions, up to half a pixel from it. The motion's
  last frame is exact.
* **A frozen screen** behind a menu, or a `fadeShader`, reads the
  renderer's frame back: a video's area is dark there, since the picture
  exists only in the FPGA. A bottom image, a pair or a page is drawn back
  in software for captures.
* **Moving videos**: the picture and its hole can be one frame apart.
* **Switching paths** (an effect appears, a video turns) shows an older
  picture for about 100 ms at most.
* **Saturation** is clamped once, after the mix, instead of before and
  after it: only colors outside the RGB cube differ.

# ES bugs fixed, quirks

None: this has no ES counterpart.

# Limits

* **Hypermax-Plus-PixN stays at half size** all the time: its turned
  video and its animations change every frame, and the video layer cannot
  turn a picture. Its frame is bound by the core (29 ms, most of it 1080p
  pictures read at two texels a pixel).
* **Batocera's screen effects** (`screenshader`, menu blur) need the
  composed frame in RAM and stay the CPU's.
* **A page under a playing video**: the bandwidth allows it, but the pages
  share the bottom image's rule, which leaves the video layer alone.
* **Camera pages are not used** for fades, the launch zoom, the carousel's
  `fade` style, nor inside a screen margin.
* **Only the rasterizer's memory is write-combined.** The pictures, the
  pages and the video ring go through `/dev/mem`; they are written at rest
  or on threads of their own. `BUF0` lies before the framebuffer and
  cannot be reached that way.
* **Pairs of pictures** are named by Batocera's system view only: a game
  list whose background cross-fades keeps it in the frame.
* **A program started outside a launch** (an event script) that puts the
  console in text mode itself while two pages are on would make the
  console draw past the driver's mapping.
* **F12**: Main draws its menu background before it hides the framebuffer,
  so a frame or two of ours can land on it until Main draws it again.
* **Direct video and interlaced outputs** are not verified; direct video
  keeps one page.
* The core meets its timing up to 148.5 MHz (1080p60); its own limits are
  in its design notes[^design].

[^abi]: MiSTerStation menu core: compositor descriptor ABI
[^model]: MiSTerStation menu core: C reference model
[^design]: MiSTerStation menu core: design
[^rasterizer]: MiSTerStation menu core: the rasterizer
[^main]: Main_MiSTer at 7912f76
[^main-video]: Main_MiSTer video.cpp
[^main-menu]: Main_MiSTer menu.cpp
[^swscale]: FFmpeg 9.0.2 libswscale
[^arm-mmu]: MiSTer's Linux 6.18, `arch/arm/mm`
[^mister-fb]: MiSTer_fb.c, the MiSTer framebuffer driver
[^sdl-evdev-kbd]: SDL 2.26.4 SDL_evdev_kbd.c
[^menu-clear]: Menu_MiSTer menu.sv
