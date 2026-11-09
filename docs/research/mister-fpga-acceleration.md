---
type: Research Report
title: "FPGA acceleration on the DE10-Nano"
description: "How MiSTerStation could replace the MiSTer menu core with its own core that composes layers at scanout and converts and scales video in the FPGA, what Main_MiSTer, the Template's sys framework and the MiSTer kernel allow, and the order of work."
tags: [research, mister, fpga, de10-nano, video, ffmpeg, scaler, roadmap]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T11:00:00Z }
sources:
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/7912f7693a2328ef5b53ac83be74d5c99b932a47", title: "Main_MiSTer at 7912f76 (user_io.cpp is_menu, fpga_io.cpp fpga_load_rbf, video.cpp video_fb_enable and FB_ADDR, shmem.cpp)" }
  - { id: template, resource: "https://github.com/MiSTer-devel/Template_MiSTer/tree/e901a9fa6548f4eb024619357b89d48be94fd9f8", title: "Template_MiSTer at e901a9f (sys/sys_top.v, sys/ascal.vhd, sys/sysmem.sv, sys/alsa.sv, sys/osd.v)" }
  - { id: menu, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/tree/fa83dc15b9545b58021f62738f0d69bba71ab187", title: "Menu_MiSTer at fa83dc1 (menu.sv: CONF_STR \"MENU\", background generator, console output)" }
  - { id: kernel-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb kernel framebuffer driver" }
  - { id: kernel-config, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/arch/arm/configs/MiSTer_defconfig", title: "MiSTer kernel defconfig" }
  - { id: video-notes, resource: /porting/core-video.md, title: "Video porting notes (FFmpeg player, DE10-Nano limits)" }
  - { id: mister-notes, resource: /MISTER.md, title: "MiSTerStation on MiSTer FPGA" }
---

# FPGA acceleration on the DE10-Nano

> Part of the [research notes](/research/index.md). Status: study, nothing
> implemented. Decided by the owner on 2026-11-09: write the study and put
> it on the [roadmap](/roadmap.md).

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
* To check: that the renderer's hot loops actually vectorize (the
  [review's runtime profiling](/research/performance-baseline.md) inspects
  the generated armv7 code), and what the A9 really spends per screen.
* The MiSTer kernel has `CONFIG_PERF_EVENTS` and `CONFIG_HW_PERF_EVENTS`,
  so `perf` can profile on the board itself[^kernel-config]. **No FPGA
  work starts before these measurements.**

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
* Bandwidth is not a concern: a 640x360 ARGB layer at 60 Hz reads 55 MB/s;
  the core's 64-bit Avalon port to DDR (`ram1` in `sysmem`) gives far more.
  Resources are not either: the menu core is small on a Cyclone V SE with
  41,910 ALMs, 112 DSP blocks and 5,570 Kbit of M10K.
* Control: a small descriptor table in DDR (per layer: base address,
  format, size, stride, position, scale, opacity), written by
  MiSTerStation, read by the core once per frame during vertical blank.
  No new HPS-to-FPGA bridge is needed, and every change applies to a
  whole frame.
* The composed picture goes out as the core's video at its native
  resolution, and `ascal` keeps doing the final upscale to the HDMI mode.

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
* To measure on the board: the write bandwidth of the NEON copy into
  `/dev/mem` (uncached) memory, against a write-combined mapping. If the
  uncached copy is too slow, a write-combined mapping needs a small kernel
  change (for example a second `MiSTer_fb`-like region).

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
| 0 | Measurements on the DE10-Nano: `perf` per screen and per video, NEON code generation, the copy bandwidth of §3.5 | the board (microSD on order) |
| 1 | No FPGA: the cache of downscaled MPEG-2 videos, `lowres` decoding, the `get_buffer2` pool | step 0's numbers |
| 2 | Prototype core: fork of Menu_MiSTer, video layer (YUV to RGB, bilinear scaling), UI layer from the Linux framebuffer, opacity, descriptor table; simulated with Verilator / GHDL, built with Quartus | Quartus Prime Lite 17.0 (MiSTer's version) installed by the owner; Debian packages `verilator`, `iverilog`, `ghdl` |
| 3 | MiSTerStation side: a `mister-fpga` display backend writing the descriptors and video planes, falling back to today's path on the official menu core | step 2 on the board |
| 4 | Later, if the measurements ask for it: zero copy through ACP and a kernel driver | step 3's numbers |

Open questions, to settle in step 0 or 2: the install way of §2, the
`sys_top` change of "Keeping the input path", whether the vsync interrupt
of `MiSTer_fb` keeps firing with the core's own video, and the copy
bandwidth.

[^main]: Main_MiSTer
[^template]: Template_MiSTer
[^menu]: Menu_MiSTer
[^kernel-fb]: MiSTer_fb kernel framebuffer driver
[^kernel-config]: MiSTer kernel defconfig
[^video-notes]: Video porting notes
[^mister-notes]: MiSTerStation on MiSTer FPGA
