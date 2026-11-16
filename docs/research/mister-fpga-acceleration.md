---
type: Research Report
title: "FPGA acceleration on the DE10-Nano"
description: "How MiSTerStation could replace the MiSTer menu core with its own core that composes layers at scanout and converts and scales video in the FPGA, what Main_MiSTer, the Template's sys framework and the MiSTer kernel allow, and the order of work."
tags: [research, mister, fpga, de10-nano, video, ffmpeg, scaler, roadmap]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-16T12:00:00Z }
sources:
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/7912f7693a2328ef5b53ac83be74d5c99b932a47", title: "Main_MiSTer at 7912f76 (user_io.cpp is_menu, fpga_io.cpp fpga_load_rbf, video.cpp video_fb_enable and FB_ADDR, shmem.cpp)" }
  - { id: template, resource: "https://github.com/MiSTer-devel/Template_MiSTer/tree/e901a9fa6548f4eb024619357b89d48be94fd9f8", title: "Template_MiSTer at e901a9f (sys/sys_top.v, sys/ascal.vhd, sys/sysmem.sv, sys/alsa.sv, sys/osd.v)" }
  - { id: menu, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/tree/fa83dc15b9545b58021f62738f0d69bba71ab187", title: "Menu_MiSTer at fa83dc1 (menu.sv: CONF_STR \"MENU\", background generator, console output)" }
  - { id: kernel-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb kernel framebuffer driver" }
  - { id: kernel-config, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/arch/arm/configs/MiSTer_defconfig", title: "MiSTer kernel defconfig" }
  - { id: video-notes, resource: /porting/core-video.md, title: "Video porting notes (FFmpeg player, DE10-Nano limits)" }
  - { id: mister-notes, resource: /MISTER.md, title: "MiSTerStation on MiSTer FPGA" }
  - { id: fpga-notes, resource: /porting/mister-fpga.md, title: "MiSTer FPGA compositor porting notes" }
---

# FPGA acceleration on the DE10-Nano

> Part of the [research notes](index.md). Status: study; the software
> renderer's NEON, two-core and memory-traffic work of §3.1 is implemented and measured;
> the prototype core (step 2) passed its board test; MiSTerStation's side
> (step 3: detection, UI layer, FFmpeg videos in the video layer) is
> implemented and passed its board test (2026-11-15). Decided by the owner on 2026-11-09: write the study and put
> it on the [roadmap](../roadmap.md).

The DE10-Nano has no GPU: MiSTerStation draws everything with the
software renderer on a dual Cortex-A9 at 800 MHz. Its FPGA, though, runs
the menu core whenever no game is running. This study looks at replacing
that core with one of MiSTerStation's own that takes work off the CPU:
composing layers at scanout, converting and scaling video. It records
what the existing software allows, what must be measured first, and the
order of work.

# 1. How the screen works today

* MiSTerStation runs next to `Main_MiSTer` while the **menu core**
  (`menu.rbf`) is loaded. It draws into `/dev/fb0`, the `MiSTer_fb`
  driver[^mister-notes].
* `/dev/fb0` is a window on reserved DDR: Main maps three buffers of
  1920x1080x4 bytes at `0x22000000` (`FB_ADDR`, "512 MB + 32 MB")
  through `/dev/mem`; buffer 0, at `+4096`, is the Linux
  framebuffer[^main].
* The scaler in the FPGA (`ascal`, in the Template's `sys` framework)
  reads it at scanout once Main sends `UIO_SET_FBUF` with the format,
  base address, size, stride and output window (`video_fb_enable`)[^main][^template].
  `ascal` reads 8 bpp (palette), 16, 24 or 32 bpp RGB, upscales with
  nearest, bilinear, sharp bilinear, bicubic or polyphase filters, and
  supports triple buffering for core video[^template]. It has no YUV input.
* The driver adds the mode switch (`fb_cmd`), `res_count`, and a real
  vsync interrupt behind `FBIO_WAITFORVSYNC`. It has no page flipping
  (`yres_virtual = yres`), and its mmap covers only the visible frame
  (`smem_len = line_length * yres`), mapped write-combined[^kernel-fb].
* MiSTerStation's fbdev backend already renders into cached RAM, copies
  only the dirty rectangles into the framebuffer, and can wait for vsync
  (`src/core/backend/fbdev.rs`).

So "mapping a RAM area" is what happens already; the framebuffer device
is a thin layer that also gives mode changes and the vsync interrupt.

# 2. Replacing the menu core

## What Main expects

* Main treats a core as the menu when the core's name in its `CONF_STR`
  is `MENU` (`is_menu()`: `strcasecmp(orig_name, "MENU")`), wherever the
  `.rbf` was loaded from[^main]. The menu core's `CONF_STR` starts with
  `"MENU;"`[^menu]. Everything Main does for the menu (F9 / F12, the
  framebuffer, `fb_terminal`, the input grab rules MiSTerStation relies
  on, `/tmp/CORENAME` reading `MENU`) follows from that name.
* Main loads `menu.rbf` by name from the storage root in several places:
  leaving a core, `reboot_req`, the OSD's core list[^main]. Each core load
  restarts Main (`app_restart`).
* The OSD is drawn by Main and shown by `sys/osd.v`, which every core
  built from Template_MiSTer contains. A new core keeps the whole OSD
  (menus, file browser, settings) without any work[^template].
* Audio from Linux (ALSA) goes through `sys/alsa.sv`, which reads a ring
  buffer in DDR on its own port and mixes it in `audio_out`: kept as
  well, so background music keeps working[^template].

## The core

A fork of Menu_MiSTer (GPL-2.0-or-later, like the Template), named `MENU`
in its `CONF_STR`, with MiSTerStation's compositor in place of the menu's
background generator. It would live in its own repository (GPL), outside
this MIT one.

Two ways to install it, to decide after tests:

| Way | For | Against |
|---|---|---|
| Installed as `menu.rbf` | Main loads it everywhere the menu is loaded; no reload | update_all / Downloader overwrite `menu.rbf`; MiSTerStation must reinstall it after their updates |
| Its own file, loaded with `load_core` when MiSTerStation sees `CORENAME` = `MENU` from the official core | Official updates untouched; the official menu stays the fallback | One extra core load (about a second) after each return to the menu |

Chosen: its own file (§6), `misterstation-menu.rbf` next to the
binary, loaded automatically whenever it is there (the owner's decision
of 2026-11-16; [compositor notes](../porting/mister-fpga.md), "Loading
the core"[^fpga-notes]).

## Keeping the input path

MiSTerStation reads evdev directly; it works only while Main has
ungrabbed the devices, which Main does when the framebuffer is shown
(`video_fb_enable` then `input_switch(0)`)[^mister-notes]. The new core
should therefore keep Main's framebuffer state: when Main enables the
framebuffer (`LFB_EN`), the core's `sys_top` keeps feeding `ascal` with
the core's composed video instead of switching `ascal` to framebuffer
mode, and the compositor reads the Linux framebuffer itself as the UI
layer. To verify in simulation and on the board: `sys_top.v` muxes
`ascal`'s source on `FB_EN`[^template], so this is a change to the core's
copy of `sys`.

# 3. Accelerators, ranked

## 3.1 NEON first (no FPGA)

* Already on: the armv7 Rust targets disable NEON in their spec, and
  `.cargo/config.toml` turns it back on with `target-cpu=cortex-a9`;
  FFmpeg is built with `-mcpu=cortex-a9+neon` and its NEON assembly[^video-notes].
* The MiSTer kernel has `CONFIG_PERF_EVENTS` and `CONFIG_HW_PERF_EVENTS`,
  so `perf` can profile on the board itself[^kernel-config]; the
  measurements below use the `perf-stats` build's own timers instead
  (`MISTERSTATION_PERF_TIMERS`: the frame, the clear, each pixel loop,
  the vsync wait and the copy to the framebuffer).

### Measured on the board (2026-11-14)

DE10-Nano under MiSTer Linux with the menu core, `/dev/fb0` at 32 bpp,
build `--no-default-features --features mister-linux-update,music`
(+ `perf-stats`), a synthetic home: carbon, five systems, 3,588 games
with box art, music on. Scenario: a carousel scroll (ten steps, then a
held key), the detailed game list (ten steps, then a held key at the
keyboard's 33 ms repeat), the main menu. "ms" is the time between
presented frames (vsync-aligned: 16.7, 33.3, 50, 66.7...), or the
main thread's CPU per frame where noted; before -> after the work of
[the renderer notes](../porting/backend-native.md) ("NEON kernels,
deferred clears, bands and the helper thread").

| | 640x360 | 960x540 | 1920x1080 |
|---|---|---|---|
| Carousel, ms per frame (fps) | 16.8 (42) -> 16.7 (59.5) | 50 (20) -> 16.7 (56) | 150 (6.5) -> 66.7 (14.6) |
| Carousel, main thread CPU per frame (ms) | 16.6 -> 6.4 | 37.6 -> 13.8 | 143.6 -> 51.4 |
| Carousel, CPU (process; core 0 / core 1) | 72 % -> 62 % (at 60 fps) | 78 % -> 128 % (at 56 fps); 54/30 -> 70/65 % | 98 % -> 136 %; 69/37 -> 74/70 % |
| Game list, held key, main thread CPU per frame (ms) | 4.8 -> 4.9 | 6.0 -> 4.4 | 11.1 -> 8.7 |
| Game list, held key, frame with timers (ms) | | | 29.9 -> 17.2 |
| Main menu opening, worst frame, CPU (ms) | 47.9 -> 32.0 | 80.2 -> 45.0 | 240.4 -> 101.9 |
| Loading splash, frame (ms) | 12.3 -> 14.4 (mostly the vsync wait) | | 34.6 -> 31.2 |
| Peak RSS (MB) | 22.9 -> 20.1-24.5 | 26.5 -> 25.5 | 37.0-38.4 -> 38.6-38.9 |

The game list's held key is paced by the key repeat (15-17 frames per
second at every resolution). The splash shows about five frames while
the views load (1.5 s at 1080p): loading, not drawing, sets its pace.
Peak RSS varies by 1-2 MB between runs of the same build; the helper
thread adds its stack and a few screen rows of texel columns.

Steps at 1920x1080, carousel, ms between frames: before 150; NEON
kernels and the nearest loops 117; deferred clears and the NEON copy
to the framebuffer 83; the prepare pass, bands and the helper thread
66.7 (14.6 frames per second). Where a 1080p carousel frame goes now
(wall clock 66 ms; the pixel loops summed over both threads): 52 ms of
nearest RGBA loops, 20 ms of `GL_LINEAR` logos, 6 ms of solid
rectangles, the wait for the vertical blank 11-12 ms and the copy to
the framebuffer 13 ms (the main thread alone).

What remains between this and a smooth 1080p (30 frames per second,
33 ms per frame): the copy (13 ms) and the vsync alignment alone take
most of a 33 ms frame, and the drawing (about 40 ms on two cores) would
have to drop to under 20. The memory bounds it (8 MB per full-screen
layer; 1.3 GB/s of store bandwidth, 760 MB/s into the framebuffer, a
second core adding little, see §3.5). Composition at scanout (§3.3)
removes exactly that: the full-screen background layers and the copy of
the frame. **So the FPGA layer plan is still needed for 1080p at 30
frames per second**; the NEON and two-core work makes 960x540 (scale 2)
smooth today (carousel at 56 frames per second, menu opening at most
45 ms), and 1080p usable at about 15 frames per second for full-screen
animations, with game lists and menus at the key repeat's pace. The
default became 960x540 (scale 2 on 1080p) on 2026-11-14, the owner's
decision, to go to 1920x1080 once the FPGA layers make it smooth; since
2026-11-15 it is 1920x1080 with MiSTerStation's menu core and stays
960x540 on the official one (the owner's decision after the board tests
of the compositor, §6).

### Memory traffic (2026-11-14, later)

The renderer is bound by memory, not by instructions: one pass over a
914x674 box of the 1080p frame (2.4 MB, a `memcpy` of its rows) takes
5.9 ms on the board, and a second thread barely helps (the two cores
share the bus). The second round removed passes rather than
instructions, each change bit for bit (details in
[the renderer notes](../porting/backend-native.md), "Memory traffic"):
video textures known opaque (no clear under them, rows copied instead of
blended), textures' alpha runs (transparent spans neither gathered nor
written, opaque ones copied), flat texels drawn as a solid color,
layers hidden under an opaque one skipped, and a cache of the still
layers under an animation. On the owner's NeoGeo cabinet home (Batocera
dialect, a video in a 914x674 box under a full-screen foreground with a
window) and on carbon, FFmpeg build with `perf-stats`, the same scenario
for both builds ("ms": median time between presented frames; CPU of the
process, both cores 200 %):

| 1920x1080 | Before | After |
|---|---|---|
| NeoGeo home, system video playing | 50 ms (19.8 fps), 147 % CPU | 39.8 ms (24.1 fps), 113 % |
| NeoGeo carousel, held key | 50 ms (17.5 fps), 151 % | 33.4 ms (26.7 fps), 135 % |
| NeoGeo carousel, steps | 50 ms, p90 142 ms | 33.4 ms, p90 115 ms |
| NeoGeo game list, video playing | 33.4 ms (28.9 fps), 149 % | 33.3 ms (29.6 fps), 94 % |
| NeoGeo main menu opening | main thread 28.3 ms per frame | 24.1 ms |
| carbon carousel, held key | 66.8 ms (13.3 fps) | 66.7 ms (14.0 fps) |
| carbon carousel, steps | 66.7 ms | 50.2 ms |

At 960x540 the NeoGeo home and carousel were already at the video's 30
frames per second pace; the game list with its video went from 70 to
57 % of CPU, the menu opening from 33 to 46 frames per second (main
thread 19.1 to 16.9 ms per frame). At 640x360 nothing changes beyond
noise (the menu opening: 13.2 to 6.5 ms of main thread per frame).

What remains at 1080p on the NeoGeo home: about 22 ms of image drawing
over both threads (the video's own pass over the box, under contention
with the decoder), the wait for the vertical blank (10 ms) and the copy
to the framebuffer (4.5 ms). On carbon's carousel, whose layers all move
with the systems, the tiled background and the stretched center fade
(43 ms of nearest loops), the logos (18 ms) and the copy (13 ms) remain:
the same 66.7 ms (four refresh periods) when a key is held. The copy to
the framebuffer cannot be made while the band is still in the cache:
it must start at the vertical blank to stay ahead of the beam (see the
renderer notes). So the FPGA still removes what software cannot: the
full-screen background layers and the copy of each frame (§3.3), and the
video's scaling (§3.2); the software now gets the cabinet home to the
pace of its video at 960x540 and to about 25 frames per second at 1080p.

## 3.2 Video in the FPGA: YUV to RGB and scaling, in its own layer

The best ratio of gain to work. On the A9, converting and scaling a
picture costs about 20 to 40 % of what a video costs, before blending it
under the UI[^video-notes].

* The CPU decodes (libavcodec, NEON) into ordinary cached memory, then
  copies the Y, U and V planes into a buffer of the core in DDR. The copy
  is small: 115 KB per picture at 320x240, 460 KB at 640x480 in YUV
  4:2:0, against 4 bytes per pixel for RGB.
* The core reads the planes, converts to RGB (a few DSP blocks), scales
  bilinearly to the video's window, and places it under or over the UI
  layer.
* Pictures are presented on vsync by updating a layer descriptor (§3.3),
  so changing the displayed buffer is atomic and tear-free.

## 3.3 Composition at scanout: two or three layers

* Layers: the video (YUV, scaled), the UI (ARGB, per-pixel alpha: the
  Linux framebuffer), optionally a static background. Each with an
  opacity register, so the fades and full-screen transitions cost
  nothing.
* Not one layer per element: ES draws hundreds of elements with
  rotations, clipping and z-order, and each layer costs a line buffer and
  a DDR stream. With the dirty-rectangle rendering already in place, the
  gain is in transitions, fades and video.
* Bandwidth: a 640x360 ARGB layer at 60 Hz reads 55 MB/s, but at 1080p it
  matters. The first prototype composed into the core's own 1080p video
  and let `ascal` scale it: `ascal` then stored and read back the composed
  frame (746 MB/s more, about 1.33 GB/s read by the FPGA against 498 MB/s
  with the official menu), and on the board its input double buffer
  overflowed at a 1080p input: moving horizontal lines, mostly on the
  right, and stuttering audio (2026-11-14). The second prototype composes
  **after** `ascal`, at the HDMI pixel clock, just before the OSD: `ascal`
  only carries the menu's small video, and the compositor reads its
  layers directly, 145 MB/s for a 960x540 UI with a 640x360 video, 581 MB/s
  for a 1080p ARGB UI with a full-screen 720p video. A background layer
  should stay small or RGB565 (a 960x540 ARGB one takes the line to 82%).
  Resources are not a concern: the core uses 25% of the ALMs, 31% of the
  M10K and 54% of the DSP blocks of the Cyclone V SE (41,910 ALMs, 112 DSP
  blocks, 5,570 Kbit of M10K).
* Control: a small descriptor table in DDR (per layer: base address,
  format, size, stride, position, scale, opacity), written by
  MiSTerStation, read by the core once per frame during vertical blank.
  No new HPS-to-FPGA bridge is needed, and every change applies to a
  whole frame.
* The layers are composed at the HDMI output, after `ascal` and before
  the OSD, in HDMI pixels: the UI layer follows Main's framebuffer window
  (`ascal`'s upscale of a 960x540 framebuffer is replaced by the
  compositor's), and Main's OSD stays on top.

## 3.4 Blitter with DMA: not planned

* Each command has a fixed cost (a register write through a bridge, plus
  cache maintenance), larger than the gain for small copies.
* Glyphs are rasterized once and cached; covers are resized once, at load
  time, in the background; NEON memory copies are already close to the
  memory bandwidth.
* The large alpha-blended copies that would gain are what the layers of
  §3.3 replace.

## 3.5 The hard part: sharing memory between the CPU and the FPGA

* The FPGA's DDR ports bypass the CPU caches. Memory mapped through
  `/dev/mem` (Main's `shmem_map`, `O_SYNC`) is uncached; the framebuffer
  mmap is write-combined[^main][^kernel-fb].
* Decoder buffers cannot live in uncached memory: decoding reads the
  reference pictures back, which would be very slow. Hence the copy of
  §3.2 from cached memory into the core's buffer.
* True zero copy (the decoder writing straight into memory the FPGA reads)
  needs coherent access: the FPGA reading through the ACP port (the
  `sys` framework uses only the `f2sdram` ports today[^template]), and a
  kernel driver to hand out physically contiguous buffers (the MiSTer
  kernel has `CONFIG_CMA` and modules, but no `DMA_CMA`, DMA-BUF heaps or
  UIO[^kernel-config]). A later step, only if the copy shows up in the
  measurements.
* Measured on the board (8 MB, 2026-11-14): into the write-combined
  framebuffer mapping, a NEON copy writes 760 MB/s from cached RAM
  (`copy_from_slice`: 500 MB/s), 956 MB/s from an L2-resident source,
  670 MB/s from two threads at once, and a NEON fill 1.6 GB/s; reading
  it back is 60 MB/s. Cached RAM: 1.35 GB/s of fill, 760 MB/s of read.
  Still to measure: the copy into `/dev/mem` (uncached) memory. If it
  is too slow, a write-combined mapping needs a small kernel change (for
  example a second `MiSTer_fb`-like region).

# 4. FFmpeg and theme videos

* **A ring of buffers with `get_buffer2`**: useful even before the FPGA,
  to reuse the decoder's buffers and present on vsync without allocating.
  libavcodec keeps reference pictures (reference-counted buffers), so the
  pool must cover the references, the pictures in flight in the decoding
  threads and the display queue: about 6 to 8 for MPEG-2, about 20 for
  H.264 with 2 threads. Line alignment and edge margins are imposed by
  libavcodec (`avcodec_align_dimensions2`). Zero copy into FPGA memory is
  §3.5's later step.
* **Downscaled MPEG-2 copies**: theme and scraped videos are left
  untouched (ES files stay compatible); converted copies go to a cache
  next to them, made on a PC by a script or on the board in the
  background while idle, at low priority (slow on the A9: several times
  the video's length). MPEG-2 at low resolution decodes 3 to 4 times
  cheaper than H.264; MP2 audio is cheaper than AAC.
* libavcodec's MPEG-2 decoder can also decode at half or a quarter of the
  resolution (`lowres`), a free downscale on the CPU side.
* With the FPGA scaler, the copies are encoded at 320x240 and the core
  scales them to the window.

# 5. Audio

MP3 and Ogg decoding costs a few percent of one A9 core. Background music
is already part of the MiSTer build (feature `music`), played through the
MiSTer kernel's ALSA driver and mixed by `sys/alsa.sv`; the new core keeps
it.

# 6. Plan

| Step | Work | Needs |
|---|---|---|
| 0 | Measurements on the DE10-Nano: per screen and per video, NEON code generation, the copy bandwidth of §3.5. Renderer part done (§3.1: NEON kernels and two cores, 1080p carousel 6.5 -> 14.6 frames per second); videos and the uncached copy remain | the board |
| 1 | No FPGA: the cache of downscaled MPEG-2 videos, `lowres` decoding, the `get_buffer2` pool | step 0's numbers |
| 2 | Prototype core: fork of Menu_MiSTer, video layer (YUV to RGB, bilinear scaling), UI layer from the Linux framebuffer, opacity, descriptor table; simulated with Verilator / GHDL, built with Quartus. Done: separate GPL repository (local, not published yet), descriptor ABI v1.0, Verilator testbench bit-exact against a C reference model under a randomized DDR model, timing met with Quartus 17.0.2. The first design (composition before `ascal`) failed on the board (2026-11-14); the second (composition after `ascal`, at the HDMI clock) passed the board test on 2026-11-15: no lines, the same UI at 1920x1080 and 960x540, checksum MATCH, no underrun, no audio drop | Quartus Prime Lite 17.0.2; `verilator`, `iverilog`, `ghdl` (installed) |
| 3 | MiSTerStation side: a `mister-fpga` display backend writing the descriptors and video planes, falling back to today's path on the official menu core. Done and tested on the board (2026-11-15: NeoGeo home at 1080p from 115 % to about 60 % of one core, video in the layer, detection and release around a game): the ABI ported and checked against the C model, detection (status magic and a moving frame counter, at each screen acquisition), the UI layer (`FOLLOW_LFB`, opaque), `ENABLE` cleared before a core and at exit, and the FFmpeg player's pictures copied as 4:2:0 planes into a ring of 8 buffers and shown by the video layer under a transparent key the software renderer leaves with premultiplied alpha (what is drawn over the video stays drawn); the software path stays for screen and picture effects, tints, rotations, a second video. Then (2026-11-16) the core's own loading: `misterstation-menu.rbf` next to the binary, `load_core` when a screen acquisition finds the official menu, Main's restart waited for on `CORENAME`, the screen taken again, a file that fails not loaded again until it changes; tested on the PC with fakes, board test pending. Not done: the background layer. See the [compositor notes](../porting/mister-fpga.md)[^fpga-notes] | step 2 on the board |
| 4 | Later, if the measurements ask for it: zero copy through ACP and a kernel driver | step 3's numbers |

Open questions, as answered by step 2 (2026-11-14, board test 2026-11-15):

* Install way of §2: the core as its own file, loaded by MiSTerStation
  when it sees the official menu (done 2026-11-16, automatic whenever
  the file is there). Updates keep the official `menu.rbf`,
  and analog or direct-video users keep a fallback (the core composes at
  the HDMI output only, its analog output shows the menu's noise); the
  cost is about a second of
  extra load after each return from a game.
* `sys_top` change of "Keeping the input path": 31 lines under
  `MISTER_COMPOSITOR`; `LFB_EN` no longer switches `ascal` to framebuffer
  mode (source, output window, filter), and the core gets `LFB_EN` and
  Main's window as ports. Main's state and `input_switch(0)` are
  untouched.
* Vsync interrupt: `MiSTer_fb` uses GIC 72, the HDMI output's vsync after
  `ascal`, which does not depend on the core's video (60 per second with
  the official menu, 60 per second with both prototype cores). It is not
  aligned with the core's frames, so tear-free updates go through the
  descriptor table's sequence counter.
* Copy into `/dev/mem`: about 98 MB/s of writes and 159 MB/s of reads,
  with or without `O_SYNC` (the region is outside Linux's RAM, so always
  strongly ordered). Enough for the descriptor table and video up to
  about 640x360; full-frame RGB layers (85 ms per 8 MB) and 720p video
  need a write-combined mapping, which means a kernel change.

[^main]: Main_MiSTer
[^template]: Template_MiSTer
[^menu]: Menu_MiSTer
[^kernel-fb]: MiSTer_fb kernel framebuffer driver
[^kernel-config]: MiSTer kernel defconfig
[^video-notes]: Video porting notes
[^mister-notes]: MiSTerStation on MiSTer FPGA
[^fpga-notes]: MiSTer FPGA compositor porting notes
