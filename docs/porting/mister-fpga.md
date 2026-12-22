---
type: Porting Notes
title: "MiSTer FPGA compositor (src/app/mister/compositor)"
description: How MiSTerStation loads and drives its own menu core's compositor on the DE10-Nano (the automatic load, descriptor ABI port, detection, UI layer and its two pages flipped by the core, the half-size motion frames, the camera pages in the background layer, bilinear XRGB8888 from ABI 1.5, the FFmpeg video in the FPGA's video layer under a transparent key), what stays on the software path, the visible differences, the sprite layer of ABI 1.6 (the carousel's logos shown by the FPGA over a camera page, a translucent band under them drawn into their sources), the costs, what the board tests and the theme sweep with the core found, and from ABI 1.7 two large pictures (a cross-fade or a slide) in the background layer and layer 2, uploaded ahead while the screen rests; the rasterizer's textures written through a write-combined window of MiSTer_fb, and its frames drawn in part.
tags: [porting, mister, fpga, compositor, video, ffmpeg, de10-nano, renderer, page-flip, sprites, layer2]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T19:20:00Z }
sources:
  - { id: abi, resource: "https://github.com/trois-six/misterstation-menu/blob/fdfaa4f/docs/compositor-abi.md", title: "MiSTerStation menu core: compositor descriptor ABI 1.6 (private repository, not published yet)" }
  - { id: model, resource: "https://github.com/trois-six/misterstation-menu/blob/fdfaa4f/model/mst_ref.c", title: "MiSTerStation menu core: C reference model (mst_ref.c, mst_abi.h)" }
  - { id: design, resource: "https://github.com/trois-six/misterstation-menu/blob/fdfaa4f/docs/design.md", title: "MiSTerStation menu core: design, board test of 2026-11-15, what step 3 needs, stages B (ABI 1.5) and C (ABI 1.6)" }
  - { id: study, resource: ../research/mister-fpga-acceleration.md, title: "FPGA acceleration on the DE10-Nano" }
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/7912f7693a2328ef5b53ac83be74d5c99b932a47", title: "Main_MiSTer at 7912f76 (input.cpp load_core and the FIFO, fpga_io.cpp fpga_load_rbf and app_restart, main.cpp, user_io.cpp user_io_init and CORENAME, video.cpp video_init)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/7912f7693a2328ef5b53ac83be74d5c99b932a47/video.cpp", title: "Main_MiSTer video.cpp (video_cmd fb_cmd1 window, video_fb_enable)" }
  - { id: sweep, resource: ../es-reference.md, title: "Reference comparison, theme sweep (MiSTer pass, FPGA core pass)" }
  - { id: swscale, resource: "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz", title: "FFmpeg 9.0.2 libswscale (default YUV to RGB matrix)" }
  - { id: arm-mmu, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/tree/MiSTer-v6.18/arch/arm/mm", title: "MiSTer's Linux 6.18: arch/arm/mm/mmu.c (phys_mem_access_prot), cache-l2x0.c (l2c210_sync), asm/barrier.h (wmb with an outer cache)" }
  - { id: mister-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb.c, the MiSTer framebuffer driver (mode parameter, mmap of smem_len)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/7912f7693a2328ef5b53ac83be74d5c99b932a47/menu.cpp", title: "Main_MiSTer menu.cpp (F1, F9, F12, the Scripts menu's VT switch)" }
  - { id: sdl-evdev-kbd, resource: "https://github.com/libsdl-org/SDL/blob/release-2.26.4/src/core/linux/SDL_evdev_kbd.c", title: "SDL 2.26.4 SDL_evdev_kbd.c (the console keyboard's mute and emergency cleanup; vendored by sdl2-sys 0.38.0)" }
---

# MiSTer FPGA compositor

Step 3 of the [FPGA acceleration study](../research/mister-fpga-acceleration.md)[^study]:
MiSTerStation's side of its own menu core, which composes up to three
layers (background, YUV video, UI) after the scaler, at the HDMI output,
driven by a 256-byte descriptor table in DDR[^abi][^design]. This is not
an ES file: ES has no FPGA. The code lives in `src/app/mister/compositor/`
plus small hooks in the framebuffer owner, the fbdev backend, the
renderer and the FFmpeg player.

When the core is not there (the official `menu.rbf`, or not a MiSTer at
all) nothing of this runs: no mapping, no allocation, no thread, the same
pixels as before (see [Free when unused](#free-when-unused)).

## Module map

| File | Role |
|---|---|
| `compositor/abi.rs` | Port of `model/mst_abi.h` (addresses, offsets, bits, limits) and of the formulas of `model/mst_ref.c` MiSTerStation needs: descriptor packing (`mst_desc_pack` / `unpack`, `BILINEAR` from ABI 1.5), `mst_scale_centered` / `mst_scale_nearest`, the three colour matrices, and the per-pixel formulas (blend, bilinear, YUV to RGB, source indices, the RGB layers' pixels nearest and bilinear, the background layer's frames) the tests use[^model] |
| `compositor/mod.rs` | Detection, the descriptor writer (sequence lock), the UI layer and its two pages (`page_mode`, `use_pages`, `page_applied`, `show_page`), the release, the crash path and the stale table |
| `menu_core.rs` | The core's automatic load: its file, the decision after each probe, `load_core` and the wait for Main's restart, the failed-file record, the reload when a new version of the file was installed over the running core (`/tmp/misterstation-menu-core` records the size and time of the file that runs) |
| `framebuffer.rs` | `FbOwner::acquire`: shows the framebuffer, probes, and takes the screen again after a load (or after Main rewrote the mode) |
| `fb_pages.rs` | The two-page mode and the console it depends on: `Hold` (the console in `KD_GRAPHICS` and the doubled mode, given back in the safe order), the shared record of the doubled mode, the display declining page 1, the panic hook, the kill marker, the display's hands off the console |
| `compositor/video.rs` | The video layer: the ring of buffers, Main's window, the mapping of the video's quad to output pixels, what the player and the decoder call, the end-of-frame table |
| `compositor/background.rs` | The bottom image of a moving background in the video layer (prototype P of the [background layer study](../research/mister-fpga-background-layer.md)): the picture's upload thread, its two buffers in `BUF0`, the table |
| `compositor/page.rs` | The page of a camera group in the background layer (stage A of the [layered composition study](../research/mister-fpga-layered-composition.md), and stage B's bilinear page): the slots (`BUF0`, shared with prototype P's pictures, or four in the cores' DDR3), the pages' format (RGB565, or XRGB8888 from ABI 1.5), the upload thread, the background layer of the table |
| `compositor/picture.rs` | Two pictures in the background layer and layer 2 (ABI 1.7): the pictures named by a view, confirmed by a frame at rest, uploaded ahead into 24 slots of the cores' DDR3 by a thread of their own, the pair's placement and table |
| `compositor/sprite.rs` | The sprite layer of ABI 1.6 (stage C): the version and the clear, the blocks used in turn and the sources' arena in the cores' DDR3, the table's `spr_list` and `spr_ctrl`, what the core says of the sprites |
| `core/renderer/sprites.rs`, `core/renderer/software/sprite.rs` (`sprite/quantize.rs`) | The sprite candidates the views mark (the carousel's logos); the sources (drawn once, palettized or ARGB4444), their placement on the output, the frames that leave them out |
| `core/renderer/pages.rs`, `core/renderer/software/page.rs` | The camera groups recorded in page space; the page made and the frames drawn over it (the [backend notes](backend-native.md), "Frames over the page of their camera group") |
| `compositor/fast.rs` | The rasterizer's memory mapped write-combined through `MiSTer_fb` (see "Fast uploads"): the plan (the PL310 found, `/dev/fb0`'s `smem_start`), the wide stride, the window kept for the process, the PL310's cache sync before each doorbell |
| `compositor/raster.rs` | The rasterizer of ABI 1.8-draft (phase P1 of the [rasterizer study](../research/mister-fpga-rasterizer.md)): the probe, the textures in the cores' DDR3, the command lists and the control block, the wait for the status |
| `core/renderer/raster.rs`, `core/renderer/software/raster.rs` | The quads of a rasterized frame; the translation of a motion frame's halved list into them (the clip, the level, the steppers as the pixel loops set them up; one-axis gradients as color strips; repeated textures laid out), and what stays the CPU's |
| `core/sys/mmap.rs` | `DeviceMap::read_u32_volatile` / `write_u32_volatile` / `copy_from`: the `/dev/mem` accesses; `store_barrier` (`dsb st`) before a doorbell (the only `unsafe`, in an already allowed file) |
| `core/renderer/mod.rs` | `draw_video_key`, `DisplayList::video_key`, `scissor`, `has_screen_effects`; `swap_buffers` calls `compositor::frame_end` |
| `core/renderer/software.rs` | the key's second pass and the alpha it leaves in the frame's top byte |
| `core/renderer/software/background.rs` | which bottom image the layer shows, frame by frame; the frame drawn without it, its alpha kept |
| `core/backend/fbdev.rs` | `Blitter::passes_alpha`; tells the compositor where the screen is in the framebuffer; `PageFlip`: which page each frame goes to and what it copies there |
| `core/video/decoder.rs`, `ffmpeg_sys.rs`, `ffmpeg_shim.c` | the 4:2:0 planes copied into the compositor's buffers |
| `core/video/ffmpeg.rs`, `core/components/video_component.rs` | the player's choice between the layer and the texture; `draw_picture_key` |

## ABI port and its checks

`abi.rs` follows the C header and model field by field. Its tests compare
against outputs of the C model itself, recorded as a fixture
(`tests/fixtures/mister/compositor_model.txt`, printed by
`compositor_model_gen.c` built against the menu core's `model/mst_ref.c`
at commit `7db1285`, ABI 1.7): 17 scale pairs (centred and nearest), 400
blends (straight and premultiplied), 200 bilinear samples, 450 YUV
conversions over the three matrices, 52 source-index cases, three whole
packed descriptors word for word, and (from ABI 1.5) ten whole 12x8
frames of the background layer composed by the model's
`mst_ref_config` and `mst_ref_compose`, nearest and bilinear, with their
tables and source (see "Bilinear camera pages"), and (from ABI 1.6)
twelve whole 32x12 frames of the four layers with their state word, the
packed sprites and the DDR they read: every sprite format nearest and
bilinear, scaled, clipped, the span walker's eight spans, both layer
orders, the rules (state bits 13 and 14), a table without sprites (see
"The sprite layer"), and (from ABI 1.7) five frames of layer 2 with
their state word and its packed descriptor: a cross-fade over the
background, under a video and the UI, swapped and cut at an edge with
`VIDEO_ABOVE_UI`, ignored without its flag, left out outside the
regions (state bit 15). The descriptors'
version word is recorded as MiSTerStation writes it (1.0: the core
accepts any 1.x). `scripts/check-compositor-fixture.sh
../misterstation-menu` regenerates it against the menu repository and
fails on any difference but that word. MiSTerStation does not read the
status block's checksum, whose definition is changing.

The descriptor is written as 32-bit words through the uncached `/dev/mem`
mapping under the ABI's sequence lock: `seq - 1` (odd), a barrier
(`fence(SeqCst)`, `dmb ish` on the Cortex-A9, as the menu core's own
`mstctl` uses), the other 63 words, a barrier, `seq` (even), a barrier.
The first table after detection takes the next even sequence after the
one found in DDR; every later one adds 2. A table is written only when
it differs from the last one written.

## Detection

`compositor::probe` runs in each `FbOwner::acquire` (startup, F9 after
the user went to Main's menu, the return from a game) once the
framebuffer is shown and before its size is set: the default size
depends on the core (1920x1080 with this core, 960x540 on the official
menu, `Resolution::ByCore`). The framebuffer owner only gets there with
`/tmp/CORENAME` = `MENU`, and only on a MiSTer (`is_mister`).
`compositor::on_screen_acquired` then takes the probe with the
framebuffer's size (step 4). Together they:

1. opens `/dev/mem` and maps the descriptor's 4 KiB page;
2. reads the status block (nine words): no `MSTS` magic or another major
   version: the official menu, unmapped at once;
3. reads the frame counter again every 20 ms, at most five times: it must
   move. The board test showed that the official menu, loaded after the
   compositor core, leaves the status block in DDR with the magic and a
   frozen counter[^design];
4. then writes the UI table (below) and keeps the compositor for the UI
   thread.

`compositor::release` clears `ENABLE` through the sequence lock and drops
the compositor: before a core is loaded (`release_for_core`), when Main's
menu loaded a core (`FbEvent::CoreRunning`), when Main hides the
framebuffer (F12, `FbEvent::Hidden`), before a command that is not a core
runs with two UI pages, and at exit (`shutdown`, before F12). The decoder threads may still hold the mapping until their
sessions end; they write nothing once it is released.

## Loading the core

The owner's decision of 2026-11-16: MiSTerStation loads its menu core by
itself whenever the core's file is there, whatever the resolution, with
no setting. This is the install way the study chose (§2): the core has
its own file, the official `menu.rbf` is never replaced or written, so
the updaters keep it and it stays the fallback[^study]. The code is
`src/app/mister/menu_core.rs`.

**The file**: `misterstation-menu.rbf` in the binary's folder, that is
`/media/fat/misterstation/misterstation-menu.rbf` on an installation
made by `install.sh`. The binary's folder is MiSTerStation's install
directory, where `resources/` is found too (ES looks for its resources
next to the binary), so the core sits with the build it belongs to, a
test build started with `MS_BIN` uses the core next to it, and the
user puts it where the rest of MiSTerStation already is. Nothing is
configured; without the file nothing changes.

**When**: in `FbOwner::acquire`, after `compositor::probe` (startup, the
return from a game, F9 from Main's menu), only on a MiSTer, on the menu
core (`CORENAME` = `MENU`), when the probe found no running compositor:

1. one `stat` of the file: absent (or not a file), the official menu as
   today;
2. not loaded when its last load failed and the file is the same (see
   below), nor while a system update waits for the restart (Main would
   cold-reset the board, as for a game);
3. an inotify watch on `/tmp` (as the launcher's), `load_core <file>`
   on `/dev/MiSTer_cmd`, then the wait for Main to restart: the next
   `CORENAME` write. While Main has not read the command the wait goes
   on (the launcher's rule, at most 300 s); once read, 10 s;
4. the screen is taken again from the start: the new Main starts with
   the framebuffer hidden, so MiSTerStation waits for Main to open its
   keyboard, sends F9, lets the console mode land, and probes again. The
   framebuffer's size is set after that probe, so the 1920x1080 default
   of the core applies at once.

What Main does on a menu-core load (Main_MiSTer `7912f76`)[^main]:

* `input.cpp:6579-6582`: `load_core` of an `.rbf` calls
  `fpga_load_rbf(path)`;
* `fpga_io.cpp:428`: `OsdDisable()`; `:443`: an absolute path is used as
  is (only the name `menu.rbf` is looked up in the storage folder);
  `:445-453`: a file it cannot open shows "Not Found" on the OSD and
  returns **without restarting**; `:474-498`: core reset, bridges off,
  `socfpga_load`, bridges back on only when the configuration worked;
  `:506`: `app_restart`, **also after a failed configuration**;
* `fpga_io.cpp:620-647` `app_restart`: core reset, `input_switch(0)`,
  `input_uinp_destroy()`, the offload thread stopped, then fork, `setsid`,
  `execl` of a new Main with the core's path;
* `main.cpp:65`: the new Main quits ("FPGA is uninitialized or
  incompatible core loaded") when the FPGA is not ready, which is what
  a bitstream that failed to configure leaves;
* `user_io.cpp:1478` `user_io_init`: reads the core's name (`MENU` from
  our core's `CONF_STR`, so `is_menu()`, `user_io.cpp:220`, is true and
  Main treats it as the menu: `fb_terminal`, F9, the menu background);
  `:1592` `video_init`, which ends with `video_fb_enable(0)`
  (`video.cpp:4256`): **the framebuffer is hidden again**;
  `:1833` and `:1840`: `SetUARTMode` twice, each writing `/tmp/CORENAME`
  (`user_io.cpp:1263`);
* `input.cpp:5451-5454`: the command FIFO is recreated by the new Main's
  first input poll, after `CORENAME`.

**Bounded, no retry loop**: a load whose core the next probe does not
find marks the file as failed, identified by its device, inode, size and
modification time; it is not loaded again until one of them changes (the
user copies a new file), and MiSTerStation goes on with the menu core
that runs, exactly as without the file. This covers Main not restarting
("Not Found", an older Main), a core of another ABI major version (its
status block is not ours: the software path on that core, as the
detection does), and a core whose status block never moves. A file that
starts another core than a menu core (`CORENAME` not `MENU`) is marked
too and the official menu is loaded back at once (`load_core menu.rbf`,
once the new Main reads its FIFO). An error before the command is
written (Main not reading its FIFO) marks nothing: the next acquisition
tries again. So there is at most one load per acquisition and one failed
load per version of the file. The record lives in the process: a new
MiSTerStation tries a failed file once more.

The owner's decisions of 2026-11-16 on these points: no check of the
file before loading it (a bitstream that fails to configure leaves Main
quit, and only a reboot recovers: that risk is accepted), and no record
of a failed load across MiSTerStation restarts. `install.sh` installs
`misterstation-menu.rbf` when the release directory holds it.

**Leaving**: nothing unloads the core. `ENABLE` is cleared before a game
and at exit (`release`), so after `misterstation.sh --stop` the core
shows Main's framebuffer and menu exactly as the official menu. A game
loads as before; returning from it, Main loads the official `menu.rbf`
(`fpga_load_rbf("menu.rbf")`), whose stale status block the probe does
not take, and the core is loaded again.

## UI layer

The table enables the UI layer with `FOLLOW_LFB`, `dst_size` 0 (Main's
window, the core's default nearest placement), opacity 255, `FMT`
`XRGB8888` (opaque), `lfb_guard` = our framebuffer's size, background and
video off, background colour black. That is what the official menu shows,
pixel for pixel: the board test showed the core passing the framebuffer
through identically at 1920x1080 and 960x540[^design]. MiSTerStation keeps
rendering into `/dev/fb0` exactly as before.

While a video shows in the video layer, `FMT` becomes `PARGB8888`
(premultiplied): every pixel outside the video's key has alpha 255
(the software renderer writes `0xFF` in the top byte), which that format
shows unchanged.

## Two UI pages (P1080-1)

With one page, every frame was copied into the framebuffer the core
scans out, after a wait for the vertical blank (racing the beam): at
1920x1080 the wait and the copy took 13 ms each of a carousel frame, on
the main thread. With the menu core, the UI now has two pages, and the
core flips between them at its frame start through the table.

**The second page.** `MiSTer_fb`'s `mode` parameter sets `smem_len =
stride * height` with no limit, and its `mmap` maps `smem_start ..
+smem_len` write-combined[^mister-fb]. After `fb_cmd1` set Main's mode
(`8888 1 1920 1080 7680`), the framebuffer owner writes the same mode
with twice the rows (`8888 1 1920 2160 7680`): a 16.6 MB mapping whose
page 0 is Main's framebuffer (`0x22001000`) and page 1 follows it
(`0x227EA000`, inside the regions of ABI 1.2[^abi]). Main's registers
(`UIO_SET_FBUF`, the table's `LFB_GUARD`) still say 1920x1080; the fbdev
backend draws at that visible size (`compositor::page_mode`), not at the
driver's `yres`.

**The UI layer** reads the page last drawn from an explicit base, without
`FOLLOW_LFB`: Main's window as `video_cmd`'s `fb_cmd1` computes it (the
largest integer scale, centred[^main-video]), `step = (src << 16) / dst`
and `offs = step / 2` (the core's default nearest placement, the model's
`lfb_window`[^model]), `XRGB8888` without the red/blue swap (Main's `8888
1`), the premultiplied format while a video shows through, as before.
That is what `FOLLOW_LFB` with `dst_size` 0 shows; the tests compare the
layer with the model's `scale_nearest` for Main's windows.

**A frame** (`fbdev::PageFlip`): drawn as before into the renderer's
cached frame; then copied into the page the core does not show, with the
rectangles this frame and the previous one changed (that page last got
the frame before; a page never written since the mapping, or two frames
behind, gets the whole frame); the table moves the UI there at the end of
the frame (`frame_end`, one sequence with the video layer's changes). The
copy waits only while the core still reads that page: when the status
block's applied sequence has not reached the table that moved the UI off
it (`page_applied`), i.e. only when the previous frame was published less
than a refresh ago; the wait is an `FBIO_WAITFORVSYNC`, then up to ten
reads of the status block 100 µs apart (the core writes it a few
microseconds after the blank). Such a present counts as synced (the
main loop's pacing): the flip happens at a blank and the next frame
waits for it. The pixels in the page the core shows are those the single
framebuffer held (a test replays random frames with every rotation and
screen offset and compares the page shown with one page after each
frame).

**Main showing its OSD** (the status block's state bit 1, from the same
read): frames go to page 0 at once, without waiting. Page 1 overlaps
Main's buffers 1 and 2 (it starts 4 KiB after buffer 1, its last 4 KiB is
buffer 2's first), where Main draws its menu background after F12 or F1
while the OSD is open: a frame copied there before the owner's poll
notices F12 would scribble on it.

**A core that applies no table** within three blanks while Main shows the
framebuffer (a rejected table): frames go to page 0, Main's own
framebuffer, which the core shows without a table, with the old
vertical-blank wait, until the core applies a table again.

**The kernel's rules** (board test of 2026-11-20). The driver maps only
its 8 MiB device region for itself (fbcon, the `memset` of a mode
write), so fbcon drawing a VT in `KD_TEXT` at 2160 rows writes past that
mapping: writing the doubled mode while the active VT was in `KD_TEXT`
oopsed the kernel inside the mode write, holding the module parameter
lock (every later read of a parameter hung until a reboot). Hence
`fb_pages::Hold`, which owns both the console and the mode, with one
process-wide record of the doubled mode shared by the owner, the display
backend and the panic hook:

1. The doubled mode is written only while the console is held, the VT
   reads back `KD_GRAPHICS` (set again if an event script switched it to
   text) and, checked after that, is the active VT (once in graphics mode
   in front, the kernel ignores VT switches, so none can land between the
   check and the write); then read back; a refused or not applied write
   leaves Main's mode, one page. The console guard's descriptor can be
   hung up: init respawns tty1's `agetty` (the keys typed in the UI also
   reach its login prompt, below), which calls `vhangup()`, after which
   every ioctl on a descriptor opened before fails with `EIO` while the
   VT keeps its mode. The guard then opens `/dev/tty<vt>` again and
   retries once, in the graphics check and when it gives the console
   back; the errno is logged when the check still fails.
2. Main's mode is written back before the console returns to `KD_TEXT`
   (`Hold::release`: a core launch, Main's F12, a core loaded from Main's
   menu, exit; `Hold`'s `Drop`; before the screen is taken again while
   ours, `SIGUSR1`), **only if the driver still has ours doubled** (a
   mode Main set since, a core's console or F9's, is kept), and the mode
   is then read back: while it does not fit the console's 8 MiB mapping
   (`fb_pages::fits_console`), the console stays in `KD_GRAPHICS` (also
   in `Drop`, where the guard is forgotten) and the record stays for a
   later release.
3. With a screen owner (set where the display platform gets one,
   `PlatformState::new`), the display backend takes a console guard of
   its own only while the owner holds none (a first acquisition that
   failed: fbcon would draw over the UI), and that guard gives the
   console back only while the owner still holds none
   (`fbdev::takes_console`, `gives_console_back`). Its guard restored,
   when the display closed, the mode it saw when it opened: after a first
   acquisition that failed (the display opened with the VT in `KD_TEXT`)
   and a later one doubling the mode while the display stayed open, that
   was `KD_TEXT` at 2160 rows; with `SIGUSR1` from Main's Scripts it put
   `KD_GRAPHICS` on tty2. A console taken while one is held and two pages
   are on keeps the first in graphics mode. While Main's mode could not
   be written back, the display lays out at Main's size.
4. The doubled mode only where the display uses it: `VSync` on (the
   flips are blank-synced; `FbConfig::two_pages`), an output the core
   measured, Main's `8888 1` layout, not direct video (an INI that
   cannot be read counts as direct video). When the display still cannot
   use page 1 (its 16.6 MB mapping fails), it declines it
   (`fb_pages::decline_pages`): Main's mode back at once, before page 0
   is drawn.
5. A mode write clears 8,384,512 bytes (all of page 0 and the top 11.7
   rows of page 1), and Main's F9 writes its own mode: every acquisition
   maps again and the backend clears both pages and copies the whole
   frame into each. A mode written by someone else while the screen
   stayed ours (F12 then F9 within one poll; a late `fb_cmd1`) moves
   `res_count` past the value noted after our own last write: the owner's
   poll then takes the screen again.
6. A launch that is not a core keeps the screen and the console in
   graphics mode, but the command may switch the console to text: the
   launch platform tells the owner (`ScreenOwner::before_command`), which
   turns the two pages off in the compositor (the UI follows Main's
   framebuffer) and writes Main's mode back; the screen shows Main's
   framebuffer, cleared, while the command runs, instead of the last
   frame. After it (`after_command`) the doubled mode is written again,
   without a new acquisition (nothing blocks), only if the held VT is
   still the active one (fbcon redraws the *active* VT on a mode change,
   whatever the mode of ours: a command that gave its VT back to text and
   switched VTs would otherwise oops), is (again) in `KD_GRAPHICS`,
   nobody wrote the driver's mode meanwhile (`res_count`) and the driver
   still has Main's mode as left; otherwise one page, and the next poll
   takes the screen again. The held VT is checked to be the active one
   before every doubled-mode write. The game's `game-start` and `game-end` event scripts
   run inside that window.
7. The table is cleared whenever the screen is released (Main's F12
   included: the core ignores the table while the framebuffer is hidden,
   but Main's F9 would show the stale page at once), in the panic hook,
   and before taking the screen without a compositor installed
   (`clear_stale_table`: a table left enabled, with the core's status
   block in DDR; a reloaded core obeys the table it finds, which
   outlives the process). The panic hook (`fb_pages::install_crash_cleanup`)
   first disables the table (without the compositor's lock) and writes
   Main's mode back (without logging: the logger's lock may be the one
   held), then runs the logger. The release profile aborts: the console
   stays in `KD_GRAPHICS`, which Main's F9 does not change, so the console
   stays hidden until the next MiSTerStation run or a reboot.
8. A run killed with two pages (`SIGKILL` runs nothing) leaves
   `/tmp/misterstation.fb_pages` with Main's mode: the next start writes
   it back if the driver still has it doubled (fewer rows: safe in any
   console mode).

**Main's VT switches while 2160 rows are on** (its Scripts and document
viewer call `video_chvt(2)` before any mode write) are not a hazard: the
kernel ignores every VT switch while the foreground VT is in
`KD_GRAPHICS` in `VT_AUTO` mode, which tty1 is whenever the mode is
doubled (and stays after a kill). `VT_PROCESS` must not be used: with a
dead owner the kernel resets the VT to `KD_TEXT` and finishes the switch.

**F1** with MiSTerStation shown does nothing (it reaches Main only while
the OSD has focus); with the OSD open, and **F12** with a menu background
set, Main draws into its buffer 1 or 2, over page 1, while MiSTerStation
is hidden; showing it again goes through F9, a mode write and a new
acquisition, which repaint both pages[^main-menu].

**Fallbacks** (one page, as before, logged): the official menu (no
compositor: nothing of this runs), Main's direct video (its window is
offset by the direct-video borders, which the explicit layer does not
model; read from Main's INI once per acquisition with the core), a
layout other than Main's `8888 1`, `VSync` off, a doubled mode the
driver refuses, a 16.6 MB mapping that fails, an output the core has not
measured. Builds without the MiSTer system layer (no INI reader) keep one
page. There is no setting to turn the two pages off: features are on by
default (CLAUDE.md), and every condition above falls back to one page by
itself, logged.

An output size that changes while the screen stays ours (an HDMI mode
change keeping the framebuffer's size) is seen in the status block read
of each frame and moves Main's window in the next table. Interlaced
outputs are not verified: Main's window follows its video timings, the
explicit layer the output the core measures.

**Measured** (DE10-Nano, 1920x1080 on 1080p60, the sweep's fixture home,
the `profiling` + `perf-stats` builds of `1249955c` and of this change;
carousel: Right held 2.5 s, frames presenting over 800,000 pixels; list:
Down held 2.5 s; ms, median / worst):

| Screen | One page: interval, frame, vsync wait, copy | Two pages: interval, frame, wait, copy |
|---|---|---|
| carbon-2021 carousel | 66.7 (14.7 fps), 66.0 / 114.5, 13.4, 13.3 | 51.8 (18.2 fps), 50.4 / 86.5, 0.0, 13.1 |
| carbon carousel | 66.7 (14.8 fps), 66.2 / 98.9, 15.2, 12.8 | 52.4 (18.1 fps), 51.5 / 93.4, 0.0, 13.0 |
| art-book-next carousel | 150.5 (6.1 fps), 149.1 / 216.1, 9.5, 12.8 | 142.3 (6.6 fps), 139.7 / 207.2, 0.0, 12.8 |
| carbon-2021 list | frame 18.0 / 62.3, wait 2.7 (25.6 % of frame time) | 13.3 / 64.4, 0.0 (2.2 %) |
| carbon list | frame 16.4 / 87.3, wait 8.4 (40.5 %) | 10.5 / 59.6, 0.0 (2.9 %) |
| art-book-next list | frame 15.9 / 120.7, wait 10.2 (48.4 %) | 7.3 / 146.4, 0.0 (10.2 %) |

The lists' frame intervals follow the key repeat (50-80 ms) in both
builds. Underruns: 0 in every run. `fbx verify` (the reference model over
a 2-page snapshot): MATCH with the UI on page 0 and on page 1. Same
pixels: the core's checksum of the composed frame on the screens reached
by single key presses from a fresh home (system view, two Rights, a Left,
the game list, the main menu, the menu closed, back; carbon-2021 and
art-book-next) equals the one-page build's on every still screen, except
art-book-next's main menu, whose captures differ only in the build's
version string at its foot (3,598 pixels inside 414x19); screens with
an animation running (carbon-2021's game list) differ between any two
runs.

### Even frame pacing (P1080-5)

With page flips, a frame is shown from the first output frame after its
table is written. Frames that take between one and two refreshes were
then shown alternately for one and two refreshes (a 20 ms frame: 17, 17,
17, 17, 33 ms, about 50 fps on average), while ES's animations, which
are time-based, moved by the same 20 ms each frame: the motion judders.
The fbdev backend (`fbdev/pacing.rs`) now holds each flip's table until
the output frame `n` refreshes after the one the previous flip was shown
from, read on the core's frame counter (the status block, same read as
the page status), so the frame shows steadily for `n` refreshes (a
20 ms frame: 30 fps):

* `n` comes from the recent frame times: from the last table written to
  the next frame ready to be published, the wait for the core to leave
  the page taken out (it is not the frame's own time). The rule (since
  2026-11-21, see "Hysteresis redesign" below, and 2026-12-11, "Held
  carousel steps"), over the last sixteen frames:
  * **up** to what the fifth slowest frame needs (about a third of the
    frames), or to what the last four frames in a row all need (a
    sustained change; three until 2026-12-11): one to three slow frames,
    even four in sixteen, are late, not a new pace;
  * **down** as soon as the last six frames in a row fit in fewer
    refreshes with a 10 % margin (straight to what they need, down to one:
    no hold, 60 fps; the older frames then forgotten), or when all but two
    frames of a full window fit (a heavy tail does not hold the pace);
  * **a try of `n - 1`** (a paced frame covers more change, so it takes
    longer than it would at `n - 1`): after 30 frames at `n`, when the
    fifth slowest frame is within 15 % of `n - 1` refreshes, or when the
    frames needing more than `n - 1` refreshes are too few for the
    refreshes they span to raise the pace at `n - 1` (bursts of slow
    frames, as many a second at any pace: fewer than five per sixteen
    frames at `n - 1`; then after 7 frames, once the window is full,
    until such a try fails), `n - 1` is
    tried, judged on its own frames (the same third of them, at least
    four, while fewer than sixteen); a try that goes back up within 16
    frames makes the next one wait four times longer (120, then 480
    frames);
* At most four refreshes: slower frames, and the first frame after the
  program was idle (nothing to pace against), go out at once, as
  before, and do not count; a frame eight refreshes or more after the
  last one (the program was idle, or loaded a new screen) also starts
  afresh (no hold, the window emptied), so a menu opened after the
  carousel does not inherit its pace. A frame on page 0 (Main hiding the framebuffer, the core
  applying no table) resets the pacing.
* The refresh period is measured from the frame counter's progress
  (every 120 output frames; 24 to 120 Hz; 60 Hz until measured), so a
  50 Hz output paces at its own period.
* **ES's time.** The main loop runs a frame as soon as the previous one
  is published (the present is synced); held to the same grid, it runs
  every `n` refreshes too, so the time ES's `update` sees advance between
  two frames (its ticks) equals the time they are shown apart. A test
  replays 20 ms frames against a simulated core and checks both the
  intervals between the frames shown and between the updates.
* **Frames that change nothing end on a refresh** (2026-12-12,
  `Surface::wait_refresh`, `renderer::wait_refresh`). A frame the main
  loop draws that changes nothing (an animation between two of its
  steps: an infinite storyboard steps every second refresh, a 30 fps
  video on the CPU's path between two pictures) waits for the next
  vertical blank, as ES's swap with `VSync` does, and the next frame
  starts on one; the next frame's own time, for its pacing, starts at
  the end of that wait (`Pacer::refreshed`: the frames that changed
  nothing before it are not its work; a first build that only took the
  waits out counted their few milliseconds each, and art-book-next's
  game list steps, five such frames apart, raised its pace to three
  refreshes; a frame more than four refreshes after the last one, as a
  list's step after a pause, is not paced, as before). Before, such a
  frame was
  followed by the loop's wait of a frame period from its own start
  (which began a step's work later): an animation stepping every 33 ms
  missed its refresh about every other step, and the pacer, counting
  that wait as work, held Alekfull-ARTFLIX's still view on three
  refreshes (21 frames a second; 28 with this and the layer cache's
  small areas, on the grid of two refreshes). The frames elided as
  static (nothing
  drawn) keep the loop's wait, which an input ends early. Only with two
  pages while the core applies the tables (and `FBIO_WAITFORVSYNC`
  works); `perf-stats` builds: `MISTERSTATION_PERF_OFF=refresh` turns it
  off. See the [motion frame study's tenth
  round](../research/main-thread-motion-frame.md).
* The hold is a few `FBIO_WAITFORVSYNC` waits (at most four, none while
  Main hides the framebuffer); it adds no latency beyond aligning the
  frame on its slot of the grid. Nothing changes without two pages
  (the official menu, the Pi, desktop): the backend only resets the
  pacing state.
* **Board check** (2026-11-20, functional only; carbon-2021's carousel
  at 1920x1080, Right held 2.5 s, the refreshes between two changes of
  the status block's applied sequence, read every 0.5 ms): without the
  pacing (`e91aa96`) 3, 4 and 5 refreshes mixed (`{3: 41, 4: 49, 5:
  4}` over two runs, about 3.6 on average: 50 ms frames landing on
  either side of a slot); with it (`163c878`) 4 every time once paced
  (`{4: 83, 5: 1}`, the 5 the first flip). Steady motion costs those
  frames about a tenth of their rate (16.6 to 15 frames a second on
  average). `verify` MATCH after, one page and `KD_TEXT` at exit, no
  oops.
* **The owner's decision** (2026-11-20): keep the steady pacing, at the
  cost of that tenth of the average rate for frames near a slot's end.
* **Final board campaign** (rule of 2026-11-20: up as soon as two of the
  last eight frames need more, down only after eight frames in a row fit
  one refresh less with a 10 % margin): it locked low. After one slow
  frame, menu animations ran at 15-20 fps with 2-5 ms of work a frame;
  on Alekfull-ARTFLIX (a perpetually animated system view) the carousel
  fell from 38.2 fps (unpaced, uneven) to 24.8 and the still animated
  view from 41.1 to 26.7, a paced frame covering more change and never
  getting back under the 15 ms needed for 60 fps; carbon-2021's
  half-size carousel frames (40 ms median, a quarter above 45 ms) landed
  on four refreshes (15 fps) instead of three (20 fps), since coming
  down needed eight frames in a row under 45 ms.

#### Hysteresis redesign (2026-11-21)

Steady pacing kept, without the lock: `n` follows a robust share of the
recent frames instead of two outliers in eight, comes down after a few
frames, starts afresh after an idle program, and tries one refresh less
when the frames are close to it (the rule above). Everything else is
unchanged: the hold on the core's frame counter, ES's time equal to the
time the frames are shown apart (the main loop still runs once the
previous frame is published), nothing off the two-page path, no CPU
spent waiting (the hold is the same `FBIO_WAITFORVSYNC` waits).

Simulated against the previous rule (`fbdev/pacing/tests.rs`: the same
simulated core as the 20 ms test, the previous rule kept there as
`Legacy`, the same reproducible traces through both; steadiness: the
share of frames shown as long as the one before):

| Trace | Previous rule | New rule |
|---|---|---|
| carbon-2021 carousel: 40 ms median, a quarter above 45 ms, an eighth above 50 ms | 16.5 fps, 0.965 | 19.2 fps, 0.970 (three refreshes, late frames on four) |
| menu animation, 2-5 ms, after the carousel and a 90 ms frame | 27.0 fps (held for 3-4, then fewer, 8 frames each) | 59.9 fps, 1.000 |
| menu animation, 2-5 ms, after a 50 ms load and a 40 ms first frame | 27.0 fps | 59.9 fps, 1.000 |
| Artflix-like perpetual animation: 12-17 ms, 3 ms more per extra refresh covered | 30.2 fps (locked on two) | 59.1 fps, 0.999 |
| the same after a 24-30 ms opening burst | 30.0 fps (locked on two) | 59.1 fps, 0.999 |
| list at 4-8 ms, one frame in ten at 30 ms | 45.5 fps, 0.950 | 58.6 fps, 0.977 |
| half the frames at 18-22 ms, half at 8-12 ms (steadiness kept) | 30.2 fps, 0.994 | 31.4 fps, 0.978 (two refreshes, three tries of one) |
| 20 ms frames; 15 and 18 ms in turn | two refreshes, steady | two refreshes, steady (15/18: three tries of a few frames in 1,000 frames, after 30, 120 and 480 frames at two) |

* **Costs.** Per paced frame a copy and sort of sixteen durations instead
  of eight counts (well under a microsecond on the Cortex-A9, estimated,
  to be measured); the state grows from about 110 to about 350 bytes. No
  allocation, no thread, no timer; nothing when the UI has one page.
* **What a try costs.** Frames that need `n` whatever `n` (no inflation)
  show a few frames at `n - 1` (late ones among them) at each try: three
  tries in the first 700 frames of such a scene, then one every 480
  frames (16 s at 30 fps). The tries reset after an idle program.
* **To check on the board** (the integrator): the same campaign as
  above (carbon-2021's carousel held 2.5 s, the refreshes between two
  changes of the applied sequence; Alekfull-ARTFLIX's carousel and still
  view; a menu opened right after the carousel; a list held), expecting
  carbon on three refreshes (about 20 fps, fours only for late frames),
  ARTFLIX on two refreshes (30 fps, even, instead of 24.8 and 26.7; its
  unpaced 38-41 fps say most of its frames take more than one refresh),
  or on one if its frames fit there once tried, the menu
  at 60 fps from its first frames, the list at 60 fps; whether the tries
  of one refresh less are visible on a scene that stays at two or three
  refreshes (a short speed-up every 16 s); and the per-frame cost of the
  rule (`perf-stats`).

#### Held carousel steps (2026-12-11)

In a held carousel on the core's rasterizer (carbon-batocera) each step
(every 200 ms) begins with two or three frames of 20 to 28 ms, the
others taking 13 to 15.5 ms (the core's draw). Three of them in a row
raised the pace to two refreshes, and it stayed there: at two
refreshes the frames measure 15 to 24 ms (above the 15.0 ms margin of
the way down), six frames in a row (200 ms) always hold the next step,
and sixteen frames span twice the time, holding more step frames than
the other way down allows. Now ([research](../research/main-thread-motion-frame.md),
"Eighth round"):

* a sustained change needs **four** slow frames in a row: a step's
  burst is late, not a new pace;
* the **try of `n - 1`** also comes when the window's frames needing
  more than `n - 1` refreshes are too few for the refreshes they span
  to raise the pace at `n - 1`: fewer than five per sixteen frames
  there, counting the window's `len * n` refreshes against
  `16 * (n - 1)`. A burst per step is as many frames a second at any
  pace; half the frames slow at random look the same per refresh, so
  this is a try (judged on its own frames, backed off when it fails),
  not a way down: a down run of three frames at two refreshes (the
  same 100 ms as six at one) brought such a mix down in the simulation.
  It comes four times sooner than the others (after 7 frames at `n`,
  once the window is full: the board's carousel came back to one
  refresh only after 30 frames, a second), until one such try fails;
  then on the others' schedule (30, 120, 480 frames), a success
  starting it again.

Simulated (the same simulated core; the previous rule run on the same
traces from e68ffb94's sources):

| Trace | Previous rule | Four-frame run alone | Both (kept) |
|---|---|---|---|
| carbon-batocera-like carousel, steps of two or three slow frames | 32.9 fps | 34.8 | 42.8 (two thirds of the intervals on one refresh) |
| the same, steps of two slow frames | 54.8 | 54.8 | 55.5 |
| carbon-2021 carousel (40 ms median) | 19.2 | | 19.3, three refreshes |
| half the frames slow at random (18-22 / 8-12 ms) | 31.4 fps, 0.978 steady | | 31.4, 0.980 |
| the other traces (menu, list, perpetual animation, 20 ms, 15/18 ms) | | | unchanged |

**Alekfull-ARTFLIX on three refreshes is not the pacer's doing**: its
screen changes every 44 ms or so (its game video's pictures reach the
UI about 22 times a second; the rasterizer draws none of these frames),
2.6 refreshes, which the pacer shows on three with a catch-up on two; a
build taking the main loop's waits out of the frames' time ran on one
refresh with the same frames a second, less evenly, and was not kept.

**Board** (2026-12-11, the menu core `ng-fix1`, the control main
`e68ffb94` and the branch interleaved; the [research
round](../research/main-thread-motion-frame.md) has the table):
carbon-batocera's held carousel 44.2 -> 51.6 fps over its last 1.3 s
(four pairs), 40.6 -> 46.1 over the whole hold, a third fewer frames
held on two refreshes; Alekfull-ARTFLIX unchanged (its pictures' cadence);
carbon-2021 and carbon at 60 fps, art-book-next on two refreshes, in
both; 0 to 3 underrun lines a run in both, no oops. A first build
trying `n - 1` only after 30 frames was within the control's spread.

## Half-size motion frames (P1080-6)

**Owner's decision (P1080-6), accepted as a deviation from ES's pixels
while the screen moves.** At 1920x1080, a frame repainting the whole
screen (carousel slides, view transitions, fades) costs the DE10-Nano 4
to 10 million pixel-layers and an 8 MB copy. While such an animation
runs, the software renderer draws the same display list at 960x540 and
the core shows it scaled 2x, exactly as it shows the official menu's
960x540 framebuffer: the UI layer's nearest scaler at `step` 0x8000.
Every still frame, a list scrolling and the first frame of any change
stay 1080p and unchanged; the first frame after the motion stops is a
whole 1080p repaint, which always comes (the motion keeps the main loop
awake, whatever the power saver's mode). A full-screen animation that
never stops stays at 960x540 for as long as it runs (the owner's
decision, 2026-11-20). The rule, the halved replay (positions and clips
on the 1080p frame's sample points, textures sampled from the mip
levels already built, none built) and
the captures (always 1080p) are in the
[backend notes](backend-native.md) ("Half-size motion frames").

**Where the frame goes** (`fbdev/half_pages.rs`, `FbSurface::present_half`).
No third page: the half-size frame goes into the page the core does not
show, as a full-size frame does (`PageFlip::next`, the same wait for the
core to leave it), in the page's top-left corner with the framebuffer's
stride (7,680 bytes), and the table at the end of the frame shows that
page as a framebuffer of half the size in the same window
(`compositor::show_half_page`, `half_page_layer`: `src` 960x540,
`step = (src << 16) / dst` and `offs = step / 2`, 0x8000 and 0x4000 on a
1080p output; the regions rule of ABI 1.2 holds: the half frame lies
inside the page). The full-size frames' page state learns that the page
no longer holds a full-size frame, so the next full-size frame into
either page copies the whole frame; a second page state of the half-size
frames gives each half-size frame the rectangles its page missed (this
frame's and the previous one's; the whole frame after a full-size one).
A test replays runs of both sizes, with the core stalling now and then,
and checks that the page shown always holds the last frame at its size.

**The Sinden border around the half-size frame.** The core's
background color shows around a UI window that does not cover the
output (ABI: `bg_color`, "under every layer"). For a light gun's border
(one colored frame around the screen, see the [backend
notes](backend-native.md)) the half-size frame's table shrinks the UI
window to the screen inside the border (`dst_pos` = the border's corner,
`dst_size` = the output less the border), `src` is half of that
(`src_w = (fb_w - left - right) / 2`), the step stays 0x8000, and
`bg_color` is the border's color: the border at the full size, from the
core, for no pixel drawn or copied. `compositor::half_border` allows it
only when the window covers the whole output (otherwise the letterbox
bars would take the color); a full-size page puts the whole window and the
black background back in the same table. Checked on the board (a half-size
carousel frame held on screen, `mstctl verify`): the table shows `dst_pos`
39, 39, `dst_size` 1842x1002, `bg_color` 0xFFFFFF, and the model of the
tool matches the core's checksum of the composed frame (when the frame
is on page 0, the only page the tool reads).

**The UI shrunk inside the border (Batocera's screen margin).** Inside
a Sinden border the UI is laid out on the whole screen and shown scaled
into the border's inside (see the [backend notes](backend-native.md),
"Half-size frames inside a margin, from the layout screen"). The
renderer then draws the half-size frame of the whole layout screen
(960x540 at 1080p, the list of the same frame without a border) and
`present_half`'s `HalfPlace` carries the margin's inside as a
`window`: `show_half_page` gives it to the table, and
`window_page_layer` reads the frame (half the framebuffer along the axes
halved) from the page's base and shows it in that window with the
nearest step of its size, `step = (src << 16) / dst`, `offs = step / 2`:
960x540 into the 1868x1028 inside of the medium border (26 pixels) at
`step_x` 0x8390, `step_y` 0x8679. The window's pixel `x` reads the
frame's pixel `floor((x + 0.5) * 960 / 1868)`, the layout's pixels about
`(x + 0.5) / dx` from the inside's edge: where the full-size frame (the
layout scaled by `dx` into the inside, in software) shows them, so a
still frame and a motion frame show the UI at the same place, within a
half-size pixel as without a border. `bg_color` is the border's color
around the window, as for the border alone. The axis rung's frames
(960x1080, 1920x540) are scaled the same way along the axis not halved
(1080 rows into 1028: nearest, a row in about 20 not shown while the
screen moves). The ABI is unchanged (the steps are free); tests
`a_half_size_layout_is_scaled_into_the_margin_s_window` and
`a_half_size_layout_inside_a_margin_flips_through_the_table`. The other
layers placed from the frame stay where the UI shows them: the video
layer and the background layer take the quad of the frame's list, in the
screen's pixels inside the margin, for still and motion frames alike (the
layout loses the bottom image with the frame); camera pages and sprites
are not used inside a margin (a gap). To check on the board: a carousel
slide with the border shown, `mstctl verify` on the table (`dst_pos` 26,
26, `dst_size` 1868x1028, `src` 960x540, the steps above).

**Only where it fits.** Two UI pages in use (the menu core, not the
official menu nor a window), the core applying the tables, Main showing
the framebuffer (`HalfPages::eligible`: the last page flip found the
core stalled, or Main's OSD up, and frames go to page 0: no half-size
frame is drawn until a 1080p frame finds them back, so none is drawn
only to be declined), the screen being the whole framebuffer (no
`ScreenOffset`, no `ScreenRotate`, even size), no screen effect. Tests
drive `HalfPages::present` and `eligible` directly against a core that
scans one page, with blanks, Main's OSD and stalls between frames: the
page written is never the one read, the table is told that page, and it
holds the frame at its size at its own base.

**Accepted, one refresh at most (the review's F5).** (a) A launch that
is not a core while the last half-size frame is on page 0: between the
one-page table and Main's mode write (which clears page 0), a frame
start may show page 0 at 1080p, the half-size picture in its top-left
quarter, where it showed an older whole frame before. Avoiding it means
writing Main's mode before the table in `pause_pages`, an ordering of
the two pages' rule 6, left to P1080-1. (b) A core applying a half-size
table on page 0 more than three blanks late, after the stalled path
wrote a 1080p frame there, shows its top-left quarter 2x for one frame:
P1080-1's late-apply case with a change of scale.

**Costs.** Unused: per frame one call answering from two `Option`s and
the compositor's lock (`pages_in_use`). In use: no FPGA change and no
reserved memory (the frame lies in the page); RAM: the renderer's 2 MB
half-size buffer and the halved list, reused from frame to frame and
freed four rendered frames after the motion; no mip level built (the
textures' memory, `MaxVRAM`, does not grow with a motion: half-size
frames sample the levels already built, the base level with the
bilinear filter when none is); per motion frame a quarter of the pixels
to draw and to copy (2 MB instead of 8 MB), the table as for any frame;
the core's scanout of the UI drops from 498 to 132 MB/s while the
motion lasts. To measure on the board (functional check only, per the
owner's rule).

**Frames halved along one axis (Q1, the owner's decision of
2026-11-29).** The renderer's quality ladder (see the [backend
notes](backend-native.md), "The quality ladder while the screen moves")
draws a motion frame at 960x540 only when the cheaper rungs miss two
refreshes; one rung above it is a frame halved along the motion's axis
only: 960x1080 for a horizontal motion, 1920x540 for a vertical one.
`present_half` names the axes (`Halved`), `show_half_page` passes them
to the table, and `half_page_layer` reads `src` halved along them only
in the same window: 960x1080 at `step_x` 0x8000 (`offs_x` 0x4000) and
`step_y` 0x10000 (`offs_y` 0x8000) on a 1080p output, which today's core
supports (the layer's steps are separate), and half of the inside of a
Sinden border along that axis only. `HalfPages` copies any frame up to
the framebuffer's size into the page's corner (its blitter is now the
framebuffer's size) and starts its page state afresh when the frame's
size changes. Costs: 4 MB per frame drawn and copied instead of 2 (8 MB
native), the UI's scanout 249 MB/s; no FPGA change, no reserved memory.
To check on the board: a horizontal carousel at Q1 shows each pixel two
output pixels wide, the text at its full height (`mstctl verify` on the
table: `src` 960x1080, `step_x` 0x8000, `step_y` 0x10000).

## Video layer

### The key

The renderer cannot simply leave a transparent rectangle: what is drawn
over the video (a bezel, a frame, text, subtitles, a menu) must stay, with
its translucency, and what is drawn under a translucent video (Batocera's
snapshot fading out) must show through. The player draws the video's
quad as a **key** (`renderer::draw_video_key`): untextured, black, with the
picture's vertex alpha; the list remembers the quad and its vertex color
(`DisplayList::video_key`). After the frame's repaint, the software
renderer draws the dirty part of the key's bounds a second time with the
quad in its vertex color (white faded by ES's fade from black) and sets,
in each pixel's top byte, `255 - (white - black)` (the largest channel
difference), keeping the black pass's color.

The second pass draws every command at its screen coordinates, clipped
to the repainted part of the key, into a buffer of that part's size
whose rows are indexed by the screen column (each row overlapping the
previous one's unused columns): the frame's own arithmetic, so outside
the key's quad it gives the frame's pixels bit for bit. An earlier version drew
the area at its origin, the vertices moved by the area's offset; in
`f32` that move is not exact for fractional coordinates, and a scaled
image whose edge lies outside the area could sample a neighbouring
texel column in one pass: the video showed through an opaque image in
single-pixel columns (`a_video_key_under_scaled_images_keeps_them_opaque`
checks 301 such quads). Rasterizations outside the frame's prepare pass
(this one, offscreen ones) never build a texture's alpha runs: a texture
updated every frame under the key allocates nothing.

Why this is exact: with ES's `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` blending
every channel of the final pixel is affine in the video's value `v`:
`P(v) = B + v * k`, `B` the black pass, `k` what one unit of video
contributes through the fade, the video's own alpha and every layer over
it. The white pass measures `255 * k`. The core composes the UI layer
(premultiplied, opacity 255) over the video as `UI + video * (256 -
a9) / 256`: with `UI = B` and `alpha = 255 - 255 * k` that is `P(v)`. A
test (`a_premultiplied_hole_composes_what_the_software_draws`) checks
20,000 random stacks (under color, fade, video alpha, up to three layers
over it) against the software arithmetic: at most 3 levels apart
(rounding of the two blends). Fades and the component's opacity are
therefore carried by the UI's alpha; the video layer's own opacity stays
255.

The key costs nothing per video picture: its quad does not change from
picture to picture, so the display-list diff leaves the area alone; it
is repainted (two passes over its dirty part) only when something over
or under it changes, when it moves, or while it fades.

### Buffers and pictures

The video buffers are a ring of 8 x 512 KiB in the free region after
Main's framebuffers (`0x237BB000`, 4 MiB of the 8.27 MiB), mapped at the
first video. A picture is planar 4:2:0, rows aligned to 16 bytes (the
copies into the uncached mapping stay aligned), Y then U then V.

* The decoder thread copies the decoded frame's planes as they are
  (`yuv420p`, `yuvj420p`) when they fit a buffer: up to about 349,000
  pixels, 640x480 included. Larger pictures, and other pixel formats, go
  through libswscale to `yuv420p` first, the largest even size of the same
  aspect that fits, into a cached scratch buffer, then one copy per plane.
* A picture no size of its aspect fits (2 pixels wide, still over the
  core's 4095 lines: over about 2,000 times taller than wide) is copied
  at its drawn size once the video was placed, and stays on the software
  path before (`fit_picture` returns `None`). A buffer never takes a
  layout larger than itself (`Slot::write_plane` refuses it): such a
  picture used to overwrite the next buffers, or abort the frontend past
  the ring's end.
* Each picture waits for a free buffer at most 200 ms (the core frees one
  per frame), then is converted to RGBA for the texture as before.
* The copies into the ring (`DeviceMap::copy_from`) store 64 bytes at a
  time with the renderer's NEON copy kernel (`copy_to_device`), each
  store at the 16-byte alignment of the destination row; the C
  library's `memcpy` used before aligned its loads instead, so with
  FFmpeg's planes 8 bytes off a 16-byte boundary every 16-byte store
  straddled two blocks of the uncached memory (2026-11-16 performance
  review, PERF-3; the bus gain is to measure on the board).
* The UI thread shows the due picture (same pacing as before) by
  updating the layer's bases and size; the picture it replaces retires
  with the next table and is reused once the status block's applied
  sequence reached that table. Once the key is drawn and nothing else
  on the screen changes, the player does this from its update
  (`VideoPlayer::needs_frame`): the picture goes to the core placed
  where the last rendered frame drew the video
  (`Compositor::publish_unrendered`, which writes nothing once the
  compositor was released), and no frame is asked for, so
  frame elision skips the frames that would only record and compare an
  unchanged display list (PERF-7). A fade, subtitles, the end of the
  media, a picture back on the software path, or the last frame not
  having placed the video ask for frames as before. Pictures skipped by the pacing, dropped at
  a loop or left in the queue of a stopped session free their buffer at
  once (never published).
* **Pictures shown by the decoder thread** (2026-12-12): once a picture
  was published so, the player turns the session's direct presentation
  on (`Session::set_direct`): the decoder thread itself shows each next
  picture at its time (`FramePacer::due_direct`, 8 ms before it, half a
  refresh: the core applies a table at its next frame start), with
  `Compositor::present`, which writes the last written table again with
  only the video layer's buffer changed (the page shown and the other
  layers as published, the video where that table showed it; refused
  for another owner, before a table showed the video, or once
  released). Between two pictures it sleeps until the next one's time
  (a timed wait on the session's condition variable, woken by any
  command). The UI's frames no longer set the picture rate: they took
  the due picture once per loop, and a loop held on several refreshes
  by slow frames elsewhere on the screen (the pacer, P1080-5) dropped
  the others as superseded. On the DE10-Nano, Alekfull-ARTFLIX's system
  view (its animated indicators redrawn every frame, the loop on three
  or four refreshes) showed 15 of its video's 30 pictures a second; see
  [the research notes](../research/main-thread-motion-frame.md), "Ninth
  round". The UI keeps the first picture of a playback (it starts the
  clock), every picture while the player is not steady (a fade,
  subtitles, a pause, the end of the media), and any picture converted
  to RGBA; a picture the decoder thread could not show (the last table
  does not show the video) goes back to the queue and the UI's frames
  take over until the next frame places the video. Free when unused:
  nothing runs without a video on the layer, and the thread wakes once
  per picture, as it did when the UI took one.
* One player at a time holds the layer (`claim_video`); another video
  playing meanwhile (theme extras, a second component) stays on the
  texture.

### Placement

The layer's destination is the quad's screen rectangle moved by
`ScreenOffsetX/Y` and mapped through Main's window: Main's `fb_cmd1`
scales the framebuffer by the largest integer factor fitting both ways
and centres it[^main-video], which `Window::new` reproduces from the
output size the status block reports. The rectangle is clipped to the
scissor, Main's window and the output (left and top through the source
offsets, as the ABI asks). The source is sampled at pixel centres
(`mst_scale_centered` for a whole picture), the texture coordinates
giving the crop (`minSize`); chroma steps are half the luma's, left-sited
horizontally (MPEG-2 / H.264) and centred vertically, centred both ways
for full-range (JPEG) pictures. The colour matrix is BT.601, limited
range, or full range for `yuvj420p`: what libswscale uses by default for
the software path's conversion[^swscale], whatever the stream's
colorimetry.

### Pictures shrunk more than 2x

The core's line fetcher keeps four source lines per layer and works at
most three output lines ahead: beyond a 2x vertical downscale it falls
behind, and the lines it misses show black (the status block's
`underruns`; the core's "Known limits"[^design]). The theme sweep's FPGA
pass met it with 640x480 game videos drawn small (pixel-metadata 232,
cyber 216, eudora 200 output lines: 16 to 80 black lines per frame,
visible as horizontal stripes on the TV). So the player records, each
time it places the video, the whole picture's size on the output (its
quad through Main's window, uncropped, rounded down), and the decoder
copies a picture more than twice that height at that size instead
(`layer_picture_size`, libswscale, as the software path converts to its
drawn size; never larger than the picture, and still within a buffer):
the layer's step stays at or below 2. Pictures the core can shrink
itself are copied as they are. The size is kept per player when it gives
the layer up, so that its next video (the next game of a list) is
copied at the right size from its first picture; only a player's very
first pictures, before it was ever placed, are copied as they are (a few
frames of black lines on such a video's first start).

### Saturation and rounded corners

Batocera themes give their videos a `saturation` and `roundCorners`
(knulli's game list: `saturation="0.75"`, `roundCorners="0.018"`,
`color="efefef"`). Until 2026-12-05 they kept the video on the software
path, and knulli's game list played its 640x480 videos at about 3
pictures a second: each picture converted to RGBA at its drawn size
(1037x778 inside the Sinden border), saturated and cut by the decoder
thread, then drawn scaled into a 995x721 box (one linear quad, 722,000
pixels, about 69 ms of the two drawing threads) and copied to the page
(about 20 ms), the CPU's two cores busy the whole time. The layer now
takes them:

* **Saturation.** Batocera's mix (`mix(gray, rgb, s)` with `gray =
  dot(rgb, (0.34, 0.55, 0.11))`) is linear in the color, so it folds into
  the layer's colour matrix (`Csc::saturated`): the BT.601 matrix
  followed by the mix, rounded to Q13, `s` taken in the 8-bit fixed point
  the software path applies (`Placement::saturation`). The core clamps
  once, at the end; the software path clamps the converted color, then
  the mixed one: inside the RGB cube the two agree to rounding (two
  levels, `a_saturated_matrix_mixes_the_color_like_the_software_path`),
  and they differ only for the colours a video's YUV gives outside it. An
  over-saturation beyond the matrix's Q13 range (about 1.8) stays on the
  software path.
* **Rounded corners.** The key is drawn through a mask: an alpha
  texture of the size the picture would be converted to, 255 but in the
  corners, where it holds the coverage the decoder would give the
  picture's alpha (`PictureEffects::corner_mask`, the same code as
  `PictureEffects::apply`), sampled as the picture would be (its
  `linearSmooth`). The black and white passes of the key then see the
  picture's own alpha, so the UI keeps the layers under the video in the
  corners and lets the video through inside them, exactly as the
  software path blends the picture (`the_corner_mask_is_the_alpha_the_corners_leave`).
  The mask is made when the video takes the layer with corners, or when
  its size or corners change (one byte a texel: 0.8 MB for knulli's
  1037x778, beside the 3.2 MB RGBA texture the player keeps for the
  software path), and dropped with the layer.
* The vertex color (knulli's `efefef`) is grey: the key's alpha carries
  it, as before.

On the board (m36, two passes, the [background layer study](../research/mister-fpga-background-layer.md)
"Step 1g"), knulli's game list draws 4 or 5 frames when a video starts,
then none while it plays, where it drew a 65 ms frame every 300 ms.

### When the software path stays

The player takes the layer only when all of these hold, frame by frame;
otherwise the picture is converted to RGBA and drawn as before:

* the compositor was detected and the framebuffer keeps the renderer's
  top byte (32 bpp `XRGB8888`, `Blitter::passes_alpha`), `ScreenRotate`
  is 0, the core reported its output size;
* no screen effect (a batocera `screenshader`) in this frame or the last
  one: they rewrite the pixels on their way to the framebuffer;
* no picture effect but Batocera's `saturation` (up to about 1.8, the
  colour matrix's range) and `roundCorners` (see [Saturation and rounded
  corners](#saturation-and-rounded-corners)): a `tint` (`grayscale`,
  `negative` shader) or `pixelate` changes the picture's pixels in ways
  the layer cannot;
* one grey vertex color on the four vertices (ES's fade from black is
  grey; a coloured Batocera `color` tints each channel differently, which
  one alpha cannot carry);
* the quad axis-aligned on the screen and not mirrored (no rotation);
* no other player holds the layer.

## A moving background in the video layer (prototype P)

The owner's decisions of 2026-11-27 ([decisions](../research/decisions.md),
"FPGA background layer"; the [study](../research/mister-fpga-background-layer.md),
steps 0 and 1): while the bottom full-screen image of a frame moves
(Hypermax-Plus-PixN's wallpaper, scaling 1.0 to 1.2 and back forever),
the core's existing video layer shows it and the software renderer draws
the frame without it, its alpha kept (the renderer's side: the [backend
notes](backend-native.md), "Frames drawn over the FPGA's background
layer"). No RTL: the layer already scales bilinearly, places and fades
(its opacity register, used for the first time here). The RTL steps of
the study (a bilinear background RGB layer, ABI 1.3) are what would free
the video layer for videos again.

* **When** (`background_possible`, per frame): two UI pages (the menu
  core, the layouts they allow), no video player holding the layer (a
  view playing a video keeps its background in the frame), a
  framebuffer keeping the renderer's alpha, no rotation, no screen
  effect; the renderer's own rules (the image moving, the view alone, no
  destination-reading blend) in the backend notes.
* **The picture** (`show_background`): the first time a moving image is
  asked for (its texture's id, version and size), its texels are copied
  on the UI thread (the texture is not shared between threads: 8.3 MB of
  RAM for 1920x1080, for the upload's time) and a thread of its own
  (`bg-upload`, gone with the upload) converts them two rows at a time to
  planar 4:2:0, full-range BT.601 (JFIF, the `yuvj420p` layout the layer
  already shows: `CSC_BT601_FULL`, chroma centred, the 2x2 average), and
  writes them through the uncached `/dev/mem` mapping (aligned whole
  rows, `DeviceMap::copy_from`) into one of two buffers of 4 MB in the
  free region before Main's framebuffers (`BUF0`, `0x21801000`; the video
  ring is in `BUF1`). The buffer written is one the last table does not
  show, once the core applied that table; nothing is shown from it before
  the upload ends (the frames meanwhile draw the image themselves). A
  picture the layer cannot take (wider than 2,032 or taller than 4,095
  texels, larger than a buffer) is not tried again while the image
  stays the same. The mapping (8 MB of device memory, no RAM) is made at
  the first upload.
* **The table**: the frame's quad (its screen rectangle, texture
  coordinates and clip, inside a light gun's border when there is one)
  goes through the video's own placement (`video_layer`: Main's window,
  the screen offset, the output, the offsets of a quad starting off
  screen), the layer's opacity is the quad's alpha, and the UI is
  `PARGB8888`. It is written at the end of the frame with the page flip:
  the UI and the background change on the same output frame. A frame that
  does not give the quad turns the layer off (the frame draws the image
  again, whole).
* **Frames where only the background moves** (the wallpaper alone in
  motion under a still view) repaint and copy nothing: the table moves
  it.
* **A still background under the frames of a motion** (2026-12-04):
  carbon-batocera's system view keeps a still `bg.png` under its
  carousel (`extra="static"`, tinted by `${backgroundColor}`, at
  `<scale>1.10</scale>` from the screen's corner); every half-size frame
  of a slide repainted it under the logos (about 2.2 texels per pixel,
  `GL_LINEAR`, over the whole frame: most of its `image_linear` time).
  The renderer now also gives the layer a still bottom image while the
  half-size motion lasts (the rule in the backend notes), and a
  **tinted** one: the picture's key holds the tint (`0xRRGGBB`), and the
  upload thread modulates the copied texels by it first (`tint`, the
  renderer's `mul255` per channel; nothing for white), before the 4:2:0
  conversion. A tint change is another picture (uploaded into the other
  buffer while the frames draw the image). A quad **larger than the
  screen or cropped** (`<scale>`, texture coordinates covering part of
  the texture) needs nothing new: `video_layer` already shows the part
  inside the clip, the output's first pixel's offsets moved to the texel
  the frame samples there, the steps the quad's scale
  (`a_scaled_cropped_picture_shows_the_part_the_frame_shows`). The video
  layer scales bilinearly on every core that has it (above); the camera
  pages' `BILINEAR` (ABI 1.5) and its nearest sampling before 1.5 are the
  background layer's, which this prototype does not use.
* **The board's first run took nothing** (2026-12-04, carbon-batocera
  held on the system view): with its default subsets the theme hides
  `bg.png` and draws each system's own 1280x720 picture sliding with
  it, and the renderer only looked at the first command (the backend
  notes, "Why the board took nothing at first"). The renderer now shows
  the larger system's picture. The second run (stillbg2) made
  carbon-batocera slower: each step of its held carousel uploaded a new
  picture (50 to 221 ms each) for a frame or none. `show_background`
  now takes `may_upload`: the renderer asks for an upload only once the
  layer wanted the picture six frames in a row, and the upload thread
  runs at nice 19 (`setpriority` of the thread). A picture already
  there is shown whatever the frame asked. A tiled picture (carbon's
  fiber) is uploaded at once and also made while the screen rests
  (`prepare_background`: made, not shown); its upload converts one
  period of the tile's rows and copies the others (the writes only,
  about 35 ms for 1952x1112, against 750 ms on the board's third run).
  The conversion computes each pixel's luma alone (`luma`: the chroma
  is the 2x2 average's), the same values as before.
* **A held cross-fade is not taken** (2026-12-05, the [background layer
  study](../research/mister-fpga-background-layer.md), "Step 1i"):
  carbon-batocera's default system view cross-fades two systems'
  pictures in every frame of a held carousel, a new one every 200 ms.
  Uploading the incoming picture ahead, so that the layer shows it once
  it is the outgoing one, was tried on the board: an upload took 94 to
  197 ms (47 to 100 ms of CPU) at the frames' priority, 125 to 240 ms at
  nice 19, so each picture came late, the layer flapped on and off at
  every step, and the carousel ran no faster (held 9 to 10 frames a
  second either way). Not merged.
* **Tiled backgrounds** (carbon's `carbon_fiber.png`, 32x32 repeated
  over the screen, drawn one texel per pixel): the quad carries a
  `Tile` (the picture's size, one tile wider and taller than what the
  background covers, and the texel column and row of its first pixel);
  the upload thread makes the rows of the tile repeated (`Source::row`)
  instead of reading a texture's rows, tinted first, and the layer
  shows the picture 1:1, placed on the tiles. Its key holds the size and
  the phase: the systems sliding keep one picture (1920 is 60 tiles).
  1952x1112 in 4:2:0 is 3.26 MB, within a buffer.
* **Color stacks** (2026-12-05, knulli's background: a quad of one
  color and three translucent gradients over it, each system's): the
  quad carries a `ColorStack` (the bottom image's color and its color
  layers, from the backend notes' "Color layers"); the key holds it, and
  the upload thread makes each row from it (`ColorStack::row`, the
  renderer's own pixels) instead of reading a texture: nothing is copied
  on the UI thread. 1868x1028 inside the Sinden border, 2.9 MB in 4:2:0;
  made while the screen rests, one picture for every system. Under the
  half-size frames of a motion the renderer gives the layer a clip out
  to whole half-size pixels, so that the pixel the half-size frame
  leaves transparent at a seam between two systems shows the layer over
  both its output pixels.

## Camera pages in the background layer (stage A)

The owner's decisions of 2026-11-28 ([decisions](../research/decisions.md),
"FPGA layered composition"; the [layered composition
study](../research/mister-fpga-layered-composition.md), section 9, stage
A): while a view's content moves with a camera, the core's **background
layer** (`0x060`, used for the first time) shows it as a page, moved by
whole pixels, and the software renderer draws only what lies above it,
premultiplied (the prototype's path). Still frames keep the software's
exact pixels. No RTL beyond ABI 1.4's wider region (decision 9, below):
a core of ABI 1.3 keeps one page in `BUF0`.

* **Camera groups** (`core/renderer/pages.rs`). The views say where
  their camera is: the system view around the lowest band of its extras
  while they slide (`SystemView::extras_page`: ES's `render_extras` and
  Batocera's, the `slide` style only, the systems `floor(camOffset)` and
  the next, side by side for a horizontal carousel, stacked for a
  vertical one); the view controller around the views while its `slide`
  transition plays (`ViewController::views_page`: the system view over a
  game list, stacked, or two game lists side by side; a move of exactly
  one screen, straight). The renderer records each command of the group
  in the frame as before and in page space too, rounded where a still
  screen rounds it; the page holds the group's first commands that do
  not change, the rest of it is drawn over the page (the backend notes).
* **When** (`page_possible`, per frame): two UI pages, the screen the
  whole framebuffer, no video playing (a page, the 1080p UI and a video
  read about 14,400 bytes a line, over the core's 12,630), a framebuffer
  keeping the renderer's alpha, no rotation, no screen effect; the
  renderer's own rules (the view alone, no video key, no blend reading
  the destination over the page) in the backend notes.
* **The page** (`upload_page`): the renderer's RGB565 pixels, 3840x1080
  or 1920x2160 at 1080p (8,294,400 bytes), written by a thread of its own
  (`page-upload`, gone with the upload) through the uncached `/dev/mem`
  mapping, 16 rows at a time (aligned whole rows, `DeviceMap::copy_from`):
  about 85 ms at 98 MB/s, uploads through `/dev/mem` first as the owner
  decided. A page drawn ahead at rest (below) is written instead by the
  renderer's thread, a few rows in each frame that presents nothing
  (`write_page_rows`), and shows once its last rows are written.
* **The slots** (the owner's decision 9 of 2026-11-29). On a core of ABI
  1.4 whose clear of the cores' DDR3 ended (status bit 11), four slots
  of 8 MiB from `0x24000000` (`page_slots`): the cores' DDR3
  (`0x24000000` to `0x3FFFFFFF`) is free while the menu core runs (Main
  maps it for a running core only: `ss_base`, `fpga_mem`, the network
  mailboxes) and cleared at the core's load; ABI 1.4 lets layers lie
  there. The 32 MiB are mapped at the first page there (device memory, no
  RAM). A new page takes an empty slot, else the one used least recently
  that neither the last table (until the core applied the next) nor this
  frame shows (`free_slot`); `page_held` tells the renderer which pages
  are still there (a core loaded since: none). Before 1.4, or while the
  1.4 core still clears its DDR3, one slot: the whole of `BUF0`
  (`0x21801000`, 8,384,512 bytes), shared with prototype P's two
  pictures (a page written there forgets them, a picture forgets the
  page, and a picture is not written while a page is written or shown);
  the switch to the cores' DDR3 happens once the clear ended and no page
  is written or shown in `BUF0`.
* **Pages drawn ahead** (decision 9). While the screen is at rest, the
  system view records the group of the page of its next move
  (`PageSpec::ahead`): the move to the next system first, then to the
  previous one when the surface holds two pages or more, none once both
  are held (`renderer::page_ready`). Batocera's view, which draws only
  the selected system at rest, draws the system the move brings for the
  page only (`renderer::set_page_only`); the explicit page clips of the
  views reach the page's end, so that the page of a still screen is the
  page of the moving one. The renderer draws the page in the frames that
  present nothing (backend notes, "Pages drawn ahead"); the move then
  shows it from its first frame.
* **The layer** (`show_camera_page`, `page::table`): `RGB565`, opacity
  255, nearest, `base` the screen's corner in the page (`y * stride + x *
  2`: whole pixels), the page's stride (7,680 or 3,840 bytes), the
  framebuffer's size as its source, in Main's window with the UI's own
  steps and offsets (`page_layer`: the same pixels at the same place);
  the UI `PARGB8888`. Written in the frame's table with the page flip:
  the page and the UI change on the same output frame. A frame that does
  not give it turns the layer off.
* **Bandwidth**: the 1080p UI (7,680 bytes a line) and the RGB565 page
  (3,840): 11,520 bytes a line, 747 MB/s, which step 0 measured without
  underrun ([background layer study](../research/mister-fpga-background-layer.md),
  "Results").

## Bilinear camera pages (ABI 1.5, stage B)

The menu core's stage B, first part (its design notes, section 14,
"What MiSTerStation's side must do")[^design]: from ABI 1.5 the
background layer reads through a second DDR port (`ram2`, shared with
ALSA's reads, which go first) and is sampled bilinearly when its `ctrl`
has `BILINEAR` (bit 9)[^abi]. A table of 1.4 is shown by 1.5 as before.
MiSTerStation's side:

* **The core's version** (status `0x104`, read when the pages' store is
  decided, `page.rs` `store`): on a core of `0x00010005` or later whose
  clear of the cores' DDR3 ended, the slots there take XRGB8888 pages
  (`page_format`: `PageFormat::Xrgb8888`). Before 1.5, and on a 1.5 core
  while its clear runs (one slot in `BUF0`, whose 8 MiB an XRGB8888 page
  does not fit), stage A's RGB565 page, nearest, unchanged: the table
  never carries bit 9 there. The version and the store do not change
  while a core runs (a core loaded since is a new compositor), so the
  format of the pages is decided once; the renderer asks it for each
  page it makes (`Surface::page_format`), and a page or rows of the other
  format are refused (`fits`, `write_page_rows`: the page is dropped and
  made again).
* **Memory, and the slots.** A page holds two screens (the motion's
  extent): 3840x1080 or 1920x2160 at 1080p, 16,588,800 bytes in
  XRGB8888 against 8,294,400 in RGB565 (per screen, 8.3 MB against
  4.1 MB). The slots grow from 8 to 16 MiB (`DDR3_SLOT_XRGB`); four of
  them take 64 MiB, `0x24000000` to `0x27FFFFFF`, of the 448 MiB of the
  cores' DDR3 (`0x24000000` - `0x3FFFFFFF`): they fit, and the count
  stays four, as the owner's decision 9 set it (the pages of both moves
  at rest, and two more for a view whose content changed). Fewer slots
  would save nothing: that DDR3 is free while the menu core runs and
  cleared at its load, and the mapping is device memory (64 MiB of
  address space instead of 32, no RAM). The costs that do double are
  the RAM of a page made during a motion (held whole until uploaded:
  16.6 MB instead of 8.3 MB, freed after its upload) and the upload
  through `/dev/mem` (about 170 ms instead of 85 at 98 MB/s); the
  renderer's cost model counts the upload at 10 ns a byte (40 ns a pixel
  instead of 20), so a page is made for a motion only when it still pays,
  and a page drawn ahead writes fewer rows a step (its 4 ms hold the
  write). A page drawn ahead keeps one step's rows only, with no RGB565
  copy. The sprite blocks of 1.6 (below) would take the DDR3 after the
  slots.
* **The bilinear neighbours** (`table`). The source is the screen's
  window from `base` moved by the camera's whole pixels, the fraction in
  `offs_x` / `offs_y` (16.16, `step` `0x10000`, so offset 0 is the
  UI's pixel centres: the UI's nearest offset `0x8000` and the bilinear
  0 pick the same pixel), one column and one row more than the screen
  where the page has them: 1921x1080 for a horizontal move, 1920x1081 for
  a vertical one (1921x1081 at most). The page itself needs no extra
  column or row: the fraction lies along the camera's axis only, and a
  position with a fraction is below the page's last whole one, so the
  neighbour is in the page whenever it is weighed; at the page's far end
  (a whole position) the window is the screen's size. `FMT` 0 (the page
  drawn over black, opaque), opacity 255, the UI `PARGB8888` as before.
* **Sub-pixel camera.** `Surface::show_page` (and
  `compositor::show_camera_page`) take the screen's corner in 16.16:
  `PageLayout::offset_fx` for an XRGB8888 page (the camera rounded to
  1/65536 of a pixel, clamped to the page; the core uses 8 bits of it),
  `PageLayout::offset` shifted for an RGB565 one (whole pixels, as
  before). A position past the page's last whole one is refused.
* **Only at 1:1.** Bilinear needs a window of the framebuffer's size
  (`step` `0x10000` both ways: the 1080p UI on a 1080p output, where
  pages are wanted). In a scaled window (a framebuffer smaller than the
  output) a bilinear page would be smoother than the nearest UI over
  it even at rest; the XRGB8888 page is then nearest, at the nearest
  whole pixel, with the UI's offsets (no dither still).
* **Exactness.** At whole camera positions the page is the two still
  screens exactly (no dither: the frame's own pixels,
  `the_1_5_page_holds_the_two_still_screens_exactly`), and the bilinear
  layer is then the nearest one, bit for bit (the ABI's rule, checked by
  the fixture's `bl_whole` and `nr_whole` frames): a frame over the page
  differs from the software frame only by the core's blend of the UI
  over it, at most 3 levels
  (`frames_over_a_1_5_page_compose_to_the_software_frames`). Between
  whole positions, each pixel of a frame over the page is exactly the
  core's bilinear sample of the frames drawn whole at the camera's whole
  pixel and the next one
  (`frames_over_a_1_5_page_interpolate_the_frames_drawn_whole`): ES's
  frames move each element by whole pixels (they round every
  translation), the page glides between them. That is the filtering
  difference the owner accepted for what the FPGA composes (CLAUDE.md,
  2026-11-27). What is drawn over the page (the group's commands that
  change, the UI) keeps ES's rounded positions, up to half a pixel from
  the page under it while the camera moves. The motion's last frame is
  the software's, exact, as before.
* **Bandwidth.** The page reads 7,684 bytes a line from `ram2` (1,921
  pixels), the 1080p UI 7,680 from `ram1`; a bilinear page at 1:1 reads
  one new source line per output line, as a nearest one[^design]. The
  rule against a video while a page shows is kept (see "Gaps").
* **The model and the fixture.** `abi.rs` writes `BILINEAR`
  (`RgbLayer::bilinear`, `CTRL_BILINEAR`) and holds the bilinear sample
  (`bilinear`, `bilinear_index`, built with `perf-stats` too, for the
  PC's simulated layer); `abi/model.rs` ports the RGB layers' pixels,
  nearest and bilinear (`rgb_texel`, `rgb_pixel`), the region rule
  (`layer_bounded`) and the frames of the background layer
  (`compose_background`). The fixture (`compositor_model_gen.c`, checked
  against the menu repository by `scripts/check-compositor-fixture.sh`)
  holds whole 12x8 frames composed by the C model's `mst_ref_config` and
  `mst_ref_compose` from a background layer in every format, nearest and
  bilinear, at fractions, at whole positions, zoomed, clamped left of
  and above the source, with straight and premultiplied alpha
  (`background_frames_match_the_model_nearest_and_bilinear`).

## Two pictures in two layers (ABI 1.7, step 2)

Step 2 of the [background layer study](../research/mister-fpga-background-layer.md)
(the owner's decision of 2026-12-05): from ABI 1.7 the menu core has a
second picture layer, layer 2, the background layer's twin composed
right over it, described at `0x21800200` and used only with the header's
flag bit 2 (`LAYER2`)[^abi]. MiSTerStation shows in the two layers the
two large pictures of a motion: a **cross-fade** (the outgoing picture
fading out, the incoming one drawn over it, fading or sliding in) or a
**slide** (two pictures side by side), from what the frame draws,
whatever the theme or view (the [backend notes](backend-native.md),
"Frames drawn over the FPGA's background layer"). carbon-batocera's
system carousel was the measured case.

* **Only from ABI 1.7, once the core's clear of its DDR3 ended**
  (`picture::pictures_possible`: status `0x104` at `0x00010007` or later,
  state bit 11), with the video layer's conditions (two UI pages, no
  video, a framebuffer keeping the alpha, no rotation, no screen
  effect). Before, the flag and the descriptor at `0x200` are never
  written: the table of ABI 1.6, which an older core shows as before.
* **The pictures, uploaded ahead** (`compositor/picture.rs`): 24 slots
  of 8 MiB from `0x2A000000` in the cores' DDR3 (after the camera pages
  and the sprites), XRGB8888, rows top first, tinted as the renderer
  modulates a texel, `stride = width x 4` rounded to 8 bytes. A picture
  is named by its file (`renderer::picture_source`, the path's FNV-1a),
  its decoded size, its row order and its tint; the renderer's texture
  made from that file's decode unchanged (no `OptimizeVRAM` reduction,
  no Batocera rescale, not an SVG) carries the same name
  (`Texture::source`, set by `TextureData::upload_and_bind`, cleared by
  any update of the texels).
* **Which**: the view names, when it settles, the pictures its next
  steps would draw where its large picture is, nearest first
  (`picture::name_pictures`): Batocera's system view names each system's
  lowest visible non-static image extra drawn over half the screen or
  more, for the selected system and up to 11 on each side
  (`SystemView::name_next_pictures`, where it preloads its neighbours'
  extras). Nothing is uploaded until a frame at rest draws one of them as
  its bottom image (`picture::picture_at_rest`, given by the renderer at
  every frame at rest): the frames confirm the pattern.
* **When**: a thread of its own (`picture-upload`, nice 19, gone when its
  list is done) reads and decodes each file as the texture loader does
  (`image_io::load_from_memory_rgba32`), keeps opaque pictures only, and
  writes each into its slot through a mapping of that slot alone, one at
  a time. A slot is an empty one, else the one used least recently that
  holds no named picture and that no table the core may read shows. The
  next move of the cursor names an empty list: the upload being written
  is dropped (its slot freed), the next rest goes on with what is
  missing. Nothing is uploaded during a motion.
* **Shown** (`picture::show_pair`): both pictures in slots, the pair under
  10,100 bytes a 1080p line of the core's second port on average (two
  1080p pictures at 1:1 stay in the frame). The table at the end of the
  frame places them as the video layer would (the quad through the screen
  offset and Main's window, sampled at the pixel centres, clipped), the
  lower picture in the background layer and the upper one in layer 2,
  bilinear, each with its opacity, the UI premultiplied, in the same
  table as the frame's page.

## The sprite layer (ABI 1.6, stage C)

> **The menu core's 2.0 has no sprite layer** (the rasterizer's phase P4,
> the owner's decision of 2026-12-07): its status says major version 2
> (`abi::MAJOR_NO_SPRITES`), every feature of 1.x but the sprites is
> there (`abi::has_minor`), and `abi::has_sprites` is false: no element
> is promoted, the frames over a camera page draw the logos in software
> as with a 1.5 core. The table keeps major version 1 (a 2.0 core ignores
> its sprite words). The 1.6 to 1.8 cores keep the sprite layer as below.
> Those frames (over a camera page, at the full size) never went to the
> rasterizer, which draws half-size motion frames; on the board's sweep
> home no frame was drawn over a camera page in 21 runs of 8 themes,
> fade or slide transitions (the [rasterizer study's section
> 11](../research/mister-fpga-rasterizer.md)).

The menu core's stage C (its design notes, section 15, "What
MiSTerStation must do")[^design]: from ABI 1.6 a sprite layer lies
between the video and the UI (with `VIDEO_ABOVE_UI`: between the
background and the UI), up to 64 sprites a frame and 8 a line, each a
picture in DDR (a **source**) shown at its own position, scale and
opacity, bilinear, at fractions of a pixel[^abi]. The table points to a
**sprite block** (`spr_list`, `spr_ctrl`, words `0x018` and `0x01C`,
reserved and zero before): 64 descriptors laid out as an RGB layer, the
palette in `ctrl` bits 11:10, then up to four palettes of 256 entries.
MiSTerStation's side, the first element promoted being the carousel's
logos while the system view's extras slide over a camera page:

* **The ABI and the model** (`abi.rs`, `abi/model.rs`): the block's
  fields, the sprite descriptor (`Sprite::pack`, `mst_sprite_pack`), the
  eight formats (ARGB4444 and the palettized ones added to the RGB
  layers' five), the row rule (`Sprite::row_fits`: a row plus its first
  word's offset at most 1,024 bytes), state bits 13 and 14, and for the
  tests the core's frame of the four layers (`config`, `compose`: the
  sprites' texels in every format, nearest and bilinear, the span walker
  `sprite_line`, both layer orders). The fixture holds twelve 32x12
  frames of the 1.6 model with their state word (see "ABI port and its
  checks"), and the 1.5 tables drawn by the 1.6 model as before.
* **When** (`sprite_window`): a core of `0x00010006` or later (status
  `0x104`, read once) whose clear of the cores' DDR3 ended (state bit
  11, read until it is), and the camera pages' conditions (two UI pages,
  the framebuffer keeping the renderer's alpha, no rotation, no video).
  Before, or on the official menu, the table's words stay zero: the
  table of ABI 1.5, which a 1.6 core shows exactly as before
  (`a_1_5_table_on_a_1_6_core_draws_as_before`). The renderer promotes
  an element only in a frame drawn over a camera page (stage A and B's
  frames, which keep each pixel's alpha, the UI premultiplied): what lies
  under the logos is then in the page's layer.
* **The memory** (`compositor/sprite.rs`): from `0x28000000`, right
  after the pages' four 16 MiB slots of ABI 1.5, four sprite blocks of 8
  KiB, then an arena of 16 MiB for the sources, mapped at the first
  source (17 MiB of device memory, no RAM). A frame's sprites go to a
  block no table the core may still read points to (not the last one
  written, and the core applied the table after the last one that did,
  as the video's buffers retire); a frame showing the same sprites as the
  last table keeps its block (nothing written, no table). Sources are
  written once, on the renderer's thread (`DeviceMap::copy_from`, 64-byte
  aligned); their memory comes back when the renderer lets them go, or,
  the arena full, least recently used first, once no table the core may
  read shows them. Up to four palettes a frame are copied into the
  block with it.
* **The sources** (`software/sprite.rs`, `sprite/quantize.rs`): a
  candidate's source commands (the logo drawn at scale 1, opacity 255,
  its corner 4 pixels in) are drawn once over transparent black keeping
  each pixel's alpha (`rasterize_keep`), cut to their opaque part with one
  transparent pixel kept around it, and turned into the core's format:
  an exact palette when they hold at most 255 colours besides
  transparent black, else a median cut to 255 premultiplied entries or
  ARGB4444, whichever has the smaller squared error against the pixels
  as the core decodes them; ARGB4444's transparent pixels take an opaque
  neighbour's colour (the core interpolates the straight colour). Rows
  are packed with a stride rounded up to 8 bytes. A source is made once
  its commands held for two frames, one a frame, at most a quarter of a
  1080p screen; it is kept while the candidate's commands are the same
  (an image loading changes them: another source), up to 32 of them, and
  let go (its textures with it) four frames after the last candidate.
* **Each frame** (`SoftwareBackend::sprite_frame`): the candidates in
  the frame's order; one is shown when its source is held, nothing left
  in the frame under it intersects it but flat layers covering its place
  (below; commands that draw nothing, such as a carousel band of alpha 0,
  do not count), no sprite already taken overlaps it,
  and the frame stays within 8 sprites a line, 4 palettes and 64
  sprites. Its output pixels are those whose centre lies in the source,
  each sampled bilinearly at its centre (`place`: 16.16 positions and
  steps, the clip and the screen by `dst_*` and `offs_*`, the UI's window
  and whole scale applied); a source wider than a row (1,016 palettized
  pixels, 504 in ARGB4444) is several pieces side by side, each with its
  next piece's first column for the bilinear seam. The sprites go to the
  table by increasing `dst_x` (they never overlap: each span starts at
  its `dst_x`), and the candidates' commands leave the frame (the list
  is copied without them, `band::cut_frame`, the list as recorded kept
  for a capture); anything refused stays in the frame, drawn as before.
  The frames that end a motion (no page under them) draw the logos in
  software, exactly; a capture draws the list as recorded, whole.
* **A translucent band under the logos** (`software/sprite/band.rs`;
  ES's default carousel colour `FFFFFFD8`, carbon's band). The sprite
  layer lies under the UI, so a logo shown by it would lie under the band
  left in the frame. When every command of the frame under a candidate's
  **place** (its source's rectangle rounded out to whole framebuffer
  pixels, in its clip) is a **flat layer** (an untextured axis-aligned
  quad of one colour blended source-over, at most four of them: the band,
  a fade over it) covering all of the place, the source is those layers
  drawn over transparent black over the whole source, then the element
  with the colours of its commands in the frame (its opacity), as ES
  draws them; the sprite is shown at opacity 255 over the whole place
  (`place` with the place as its output rectangle: the core samples the
  source's edge pixels past its edges, the layers' colour), and the frame
  draws each layer as one command per piece of its clip rectangle around
  the places (`band::pieces`: the same pixels where it stays, transparent
  black in the places). Premultiplied "over" is associative: the page,
  the sprite, then the UI give the layers over the page and the logo over
  them, as ES draws them, up to the core's filtering and rounding. Such a
  source is palettized with the layers' colour as its entry 0, exact
  (`quantize_over`; never ARGB4444, which would round it): around the
  logo the band shows the same pixels in the place and outside it
  (`a_logo_over_a_translucent_band_goes_to_the_sprite_layer` composes
  the frames with the model's sprite pixels: every pixel but the logo's
  own is the software frame's to the core's rounding). The opacity is
  drawn into the source, so a source is made once the layers and the
  opacity held for two frames: the two logos nearest the carousel's
  centre, whose opacity changes at each frame of a scroll (ES's `0x80` to
  `0xFF`), stay in the frame; the others (at `0x80` and their smallest
  scale while they are a system or more from the centre) go to the sprite
  layer. A logo over anything else (a gradient, a picture, a band that
  does not cover its place) stays in the frame unless nothing lies under
  its own pixels, as before.
* **Sources made ahead at rest** (`SoftwareBackend::sprite_ahead`,
  after `page_ahead` in the frames that present nothing): while the
  view at rest draws the page of its next move ahead (its group of
  `PageSpec::ahead`), once that page is drawn, the sources of the frame's
  candidates (the carousel's logos on the screen and those drawn next to
  it, the layers under them taken from the commands after the page's
  group, a logo out of the screen taking the layers where its clip
  begins) are made, one a frame, asking for the next frame
  (`want_frame`) while one is left; then nothing until a frame presents
  something (bounded: as many sources as candidates, once). The motion's
  first frame over the page then shows the logos at once
  (`the_sources_of_a_screen_at_rest_are_made_ahead`).
* **What the core says**: state bits 13 and 14 (a block or a sprite
  left out: a bug here) are logged once a compositor; the underrun lines
  of each run of frames with sprites are logged when it ends.
* **Visible differences**: during the motion only, the logos at
  fractions of a pixel (bilinear, where ES rounds each frame's
  translation) and scaled from the largest one (bilinear instead of the
  software's mip levels), their colours through a palette or ARGB4444;
  the filtering and rounding the owner accepted for what the FPGA
  composes (CLAUDE.md, 2026-11-27).

## The rasterizer's motion frames (ABI 1.8-draft, P1)

Phase P1 of the [rasterizer study](../research/mister-fpga-rasterizer.md):
on a menu core with the rasterizer of its branch `raster-p0` (the core's
`docs/rasterizer.md`), the frames of a motion are drawn by the core.

* **When**: a frame the motion's rule draws at half the size
  (`software::half`, P1080-6), when the surface's rasterizer answers
  (`Surface::raster_frames`: the two UI pages, `compositor::raster_ready`).
  The quality ladder's rungs are then not used: every frame of the motion
  is the rasterizer's, at 960x540 both ways, bilinear where the loops are;
  a frame it refuses goes down the ladder as before.
* **Detection** (`raster_ready`, once per compositor): the rasterizer's
  status at `0x21800180` says ABI 1.8 or later, the core's clear of its
  DDR3 is over, and a probe frame (a 2x1 area of the rasterizer's own
  memory, no quad) comes back done within 20 ms. The 1.6 core, the
  official menu and a status left in DDR by an earlier core never answer:
  the frames stay the CPU's, as before.
* **Translation** (`software::raster::translate`): the halved list's
  commands in order, each axis-aligned quad set up by the pixel loops'
  own `with_quad` (the clip, the level sampled, nearest or `GL_LINEAR`),
  its 16.16 steppers from the loops' (`u_start`, `u_step`, `v`; the
  `GL_LINEAR` taps' 24.8 values shifted), its texture level resident in
  the core's memory. As the loops draw them: the triangles of no area
  that link a strip's quads (ES's glyphs) are skipped; untextured
  gradients along one axis are textures of their rows' or columns'
  colors (`lerp_col` as the loops compute it), textured vertical ones a
  flat band per run of rows of one color; repeated textures are laid out
  over the periods the quad steps over; a texture wider than the core's
  2,047-texel rows (a 2,048-wide font atlas) is described from the
  columns its quad steps over. Refused, the whole frame then the CPU's:
  lines, turned quads (but those of the P3 core, below), gradients along
  both axes or textured horizontal ones, blend factors other than
  source-over and copy, a video key, more than 256 quads, a texture not
  resident.
* **Textures** (`raster_texture`): in the cores' DDR3 from `0x36000000` (after the picture layers'
  slots),
  `MaxVRAM` at most (128 MiB), the least recently used let go; uploaded
  through the write-combined window (below, "Fast uploads"; `/dev/mem`
  without it) when a frame first needs them, at most 16 MB a frame
  past its first texture (the frame is then the CPU's; the next frames
  upload the rest). Alpha atlases become white texels of their alpha.
  No texture is written while the core draws a frame (P5: the uncached
  writes beside its reads made the scanout miss lines), and none the
  frame in flight or the one before it read is let go. A file's texels
  kept whole are found by their decode (`RasterKey::source`, the
  texture's `decode` for its own texels, not a mip level:
  `renderer::decode_name` of the path and of the file's status as it was
  read, its inode, size, modification and change times, from the open
  file's `fstat`, no stat by path) whatever texture holds them: a
  texture made again after `MaxVRAM` let the first go is not written
  again, and a file written again (a scraper's new image at the same
  size) is another decode, never the old picture or a place half written
  from it (within FAT's 2 s time resolution for the same inode).
* **Uploads ahead** (`upload_ahead`, `write_ahead_jobs`): the texture
  loader's decode of a file kept whole, of 1 MiB or more
  (`AHEAD_MIN_BYTES`: the pictures of the systems a carousel preloads
  around the selected one, Batocera's `preloadExtraNeighbours`), is
  written into the core's memory by the loader's own thread once it has
  nothing to decode (no thread of its own: the writes, which keep a core
  busy, take the time a decode would, never a third core's worth beside
  the frames and the decodes; at most 8 decodes waiting, held weakly, a
  decode handed over again not queued twice, the decode itself held only
  while a chunk of it is read;
  when the rasterizer first answers, the decodes held as texels then,
  decoded before that first motion, are handed over too, the most
  recently used first, and the loader woken:
  `TextureDataManager::upload_held_ahead`),
  32 KiB at a time, each while the core draws no frame and no frame
  waits for the state (the compositor's state held meanwhile: no frame
  starts during a chunk, and the rasterizer's calls of a frame wait for
  one chunk at most, the compositor's other calls a chunk at a time; the
  loader looks again every millisecond, and gives a decode up after 3 s
  of the core drawing without a pause). A decode to make stops it: the
  decode being written is taken up again where it stopped, next time. A
  place not all written is not drawn, and not let go while it is being
  written; a frame that needs the texture first writes the rest itself
  (the same texels, from its texture), and a decode made into a texture
  or released meanwhile is left there for the frame that draws it (let
  go as any texture otherwise). Nothing before a rasterizer answered
  (one atomic load per decode). On the board
  (carbon-batocera's held carousel, 2026-12-10, three interleaved pairs):
  the frames that write a picture 3.7 -> 2.0 a hold, the worst
  rasterized frame 161-583 -> 172-198 ms, the
  [motion frame study's fifth round](../research/main-thread-motion-frame.md).
* **Drawing** (`raster_start`, `raster_finish`, P5): the quads into one
  of two command lists, the control block with a new sequence, into the
  page the core does not show (`HalfPages::page_for_drawn`); the frame
  returns at once, and the core draws frame N while the main thread
  builds frame N + 1 (its list, translation and uploads). When the next
  frame is presented, the fbdev surface waits for the status (sleeping
  0.1 ms at a time, 250 ms at most) and
  shows the page as a copied half-size frame is (`finish_raster`,
  `HalfPages::shown_drawn`, paced as before); a frame of the CPU's that
  comes next (the motion's end, a refused frame) leaves it in its page.
  A frame the core refuses, or its watchdog stops (status state bit 1:
  no progress for 126 ms, the menu core from 2026-12-10), is then not
  shown (the screen keeps the one before; the next frames go on). A
  frame the core does not report within 250 ms puts the motion frames
  back on the CPU until the core answers a probe again: asked 1 s later,
  then at doubling intervals up to 60 s (`RasterState::lost`; before,
  for the rest of the session: one such frame left NeoGeo's held
  carousel at 18 fps instead of 56, the
  [study's section 12](../research/mister-fpga-rasterizer.md), "NeoGeo's
  bimodal runs"). A frame shows about as soon as before
  (the next one's translation takes about as long as the core's drawing
  did), at up to twice the rate: the
  [study's section 12](../research/mister-fpga-rasterizer.md).
* **A frame that changes nothing** (2026-12-10: a pause of the motion,
  an animation skipping a frame, a held direction between two steps):
  nothing is translated or drawn; the core's last frame is shown if it
  is not yet (`Surface::raster_shown`: the fbdev surface's
  `finish_raster`), as the CPU's half-size frames show nothing new, and
  the frame after the pause is not paced against it (`Pacer::reset`: the
  pause would count as its work and raise the pace). Before, the core
  drew every such frame again (NeoGeo's game list presented 60 unchanged
  frames a second through a held key's first repeat once the motion went
  on through it). Test `a_pause_of_the_motion_draws_nothing`;
  measurements in the [motion frame study](../research/main-thread-motion-frame.md),
  "Sixth round".
* **Rate cap** (P2, `raster::pace`): a frame drawn while the UI layer
  shows a full-size page (a motion's first frame, under the still frame
  before it: a 1080p page reads 498 MB/s) sets the control block's cap
  (`flags` bits 15:8, `FULL_PAGE_PACE` = 12: at most 356 MB/s a port);
  under a half-size page none (`HALF_PAGE_PACE` 0: caps of 8 and 12
  there did not remove art-book-next's few lines and slowed it). Measured
  on the board, 12 is the smallest cap with no underrun with the ARM's
  `memcpy` saturating the DDR3; over 16 runs the motions' first frames
  no longer underrun, art-book-next's frames under the half-size page
  still did once (the
  [study's section 10](../research/mister-fpga-rasterizer.md)). Only the
  frames drawn under a full-size page are slower; no pixel changes.
* **Pixels**: the core's arithmetic is the software's; its coordinates
  are 16.16 steppers: motion frames only, within the owner's decision of
  2026-11-27 on what the FPGA composes.
* **Turned triangles** (P3, a core of major version 2 from minor 1:
  `raster_turned`): a strip's triangle that is not part of an
  axis-aligned quad is translated when the software draws it with its
  affine stepping (`triangle::raster_rows`: a textured triangle of one
  flat color, row bounds, not repeated, within the coordinates' limits):
  for each row of its box, the pixels its inside tests take (the row's
  `RowBounds` span, the reference's `f32` test of the pixels near an
  edge; one span, else the frame is the CPU's; the pixels the bounds
  give as inside for sure are not tested again, P5) and the 32.32 coordinates
  at the first (`Affine::start` at the span's start, stepped to it), with
  the steps: the core's AFFINE op, the same pixels bit for bit
  (`the_rasterizers_rows_of_turned_triangles_are_the_drawn_pixels`
  replays them with an independent transcription of the core's
  arithmetic against `draw`, 4,000 random turned images). The rows go
  to a table of the list's (32 bytes a row, 8,192 rows a frame at most,
  from the arena's `0x10000`; the textures from `0x90000`). Textures up to
  4,095 texels wide (the core's texel cache). On the board (2026-12-08,
  the 2.1 core) Hypermax-Plus-PixN's carousel frames all go to the core,
  but not faster than the CPU's: the translation (~21 ms of rows) and
  the uploads of the pictures coming into view (~24 ms in half the
  frames) come before the core's ~43 ms, one after the other (the
  [rasterizer study's section 11](../research/mister-fpga-rasterizer.md)).
* **Free when unused**: without the core, `raster_frames` reads a
  thread-local `None` per motion frame; nothing is mapped or probed
  before the first motion frame on a core that has it.
* `perf-stats` builds: `MISTERSTATION_PERF_RASTER=off` keeps the frames on
  the CPU (the board's A/B runs with one binary);
  `MISTERSTATION_PERF_RASTER_PACE=full[,half]` sets other rate caps (0:
  none), and the scanout's underrun lines are logged with the frames the
  core draws (`log_underruns`, `note_underruns`). With a 2.2 core, each
  of the core's underrun events (a run of late lines: its frame, line
  and length, the layers it showed and the late ones, the line fetched
  and the fetch state, both ports' longest wait for data, the half page,
  the rasterizer drawing) is logged once read (`log_events`: one more
  word read when the underrun count moved, the events' words when their
  count did), at a time estimated from the frame clock the status reads
  give (`frame_clock`: the earliest read of each frame, 1080p60's
  lines), with the CPU's writes into the FPGA's DDR around it: the
  textures, the pages and their rows drawn ahead, the pictures, the
  video frames, the backgrounds, the frames copied to the framebuffer
  (`perf_stats::DdrWrite`, a ring of the last 256 spans).
* **Measured** (2026-12-07, the merged core, 8 themes, the
  [study's section 9](../research/mister-fpga-rasterizer.md)): the
  carousel from 30 to 60 fps on carbon and carbon-2021, 15.6 to 29.2 on
  art-book-next, 15.2 to 17.7 on carbon-batocera, the CPU at a third to
  a half; the other themes' motions mostly refused (turned quads,
  gradients across a texture, the video key, more than 256 quads) and
  unchanged; the other screens unchanged; underruns: a few lines in 3
  of 16 runs (a motion's first frame drawn under the 1080p page); with
  P2's cap, 1 of 16 (art-book-next, under the half-size page).

### Frames drawn in part (2026-12-13)

A half-size frame of the rasterizer that changes a part of the screen
has the core draw that part alone, as the copied half-size frames copy
their changes (the eleventh round of
[the main thread's motion frame](../research/main-thread-motion-frame.md)).

* **The part**: the frame's changes since the rasterizer's last frame
  (`half`'s `raster_frame`: the frame's dirty rectangles at half the size,
  their bounds), and what the page it goes into missed: the previous
  frame's changes, when the page holds the frame before it
  (`HalfPages::drawn_area`, a third `PageFlip` of the drawn frames
  beside the two of the copied ones), widened to even columns (the
  core's area: an even left edge and width). The first frame of a
  motion, a forced repaint, and any frame after one the core did not
  draw, after a frame of the CPU's into a page (either size,
  `HalfPages::drawn_lost`) or of another size or place, are whole. A
  bottom image moving in the FPGA's layer (Hypermax-Plus-PixN's
  wallpaper) changes no pixel of the frames drawn without it.
* **The translation** (`raster::translate_area`): the commands clipped
  to the part as the pixel loops clip a dirty rectangle, those outside it
  left out (no row computed, no texture made resident); the control
  block's `area` (its word at `+0x14`, until now 0) and `area_size`.
* **The page**: the frame goes only into the page planned for it
  (`HalfPages::drawn_planned`); another page (the core stalled, Main's
  OSD), and the frame is the CPU's, as a frame the core refuses.
* **Pixels**: inside the part, those of the whole frame (the core's
  arithmetic per pixel does not depend on the area); a turned triangle
  crossing the part's left edge starts its rows there, as the CPU's
  dirty rectangles do: its 32.32 coordinates computed at that pixel
  instead of stepped to it, a difference of a few 2^-32 of a texel (a
  rounding the owner's decision of 2026-11-27 allows the FPGA, and the
  CPU's partial repaints already make).
* **Measured**: see the research's eleventh round.
* `perf-stats` builds: the `perf-video` lines sum the areas and the
  changes.

## Fast uploads (the rasterizer's memory write-combined)

`/dev/mem` maps the FPGA's half of the DDR (`0x20000000` up, above the
kernel's `mem=511M`) strongly ordered: on ARM, `phys_mem_access_prot`
gives `pgprot_noncached` to any page that is not the kernel's RAM, with
or without `O_SYNC`[^arm-mmu], and every store then waits for the
memory's answer. On the DE10-Nano an 8 MB NEON copy takes 91 ms there
(92 MB/s; `memcpy` 83 MB/s): a 1280x720 picture 40 ms, a 1080p one
90 ms, written in the frame that first draws it. The stock MiSTer
kernel (6.18, no UIO, no dma-buf heaps, `CONFIG_STRICT_DEVMEM` off) has
one write-combined mapping of that memory: `MiSTer_fb`'s `mmap`
(`fb_io_mmap`, `pgprot_framebuffer`: write-combined on ARM) of
`smem_start .. +smem_len`, where the driver sets `smem_len = stride *
height` from its `mode` parameter with no limit[^mister-fb].

**The window** (`compositor::fast`, from `FbOwner::acquire`): once a
process, at a screen acquisition on a menu core whose rasterizer status
says ABI 1.8 or later, where the motion frames can use the rasterizer
(the two pages' conditions: an output the core measured, `VSync` on,
Main's `8888 1` layout, not direct video) and with the console held,
between taking the console and the two pages:

1. the plan: the device tree names a PL310 at `0xFFFEF000` (one small
   read of `/proc/device-tree`), its registers' page mapped from
   `/dev/mem`, `/dev/fb0`'s `smem_start` read (`FBIOGET_FSCREENINFO`)
   and the window's start page-aligned after it;
2. `fb_pages::Hold::with_mode`: under the two pages' rules (the console
   held, in `KD_GRAPHICS`, the active VT; the record and the kill marker
   written first, the marker now naming Main's mode and ours), Main's
   mode is written with its own size and a stride wide enough to reach
   the window's end (`8888 1 1920 1080 411712` for Main's 1080p and an
   8 MB window at `0x3C000000`; MiSTerStation's whole arena, `0x36000000
   .. 0x3E090000`, takes a stride of 435,520 bytes). The rows stay
   Main's, so fbcon resizes no VT (a hidden VT in `KD_TEXT` is resized
   only when the mode's rows or columns change);
3. the window (`0x36000000`, 128.6 MiB: the lists, the row tables and
   `TEX_MAX` of textures, whatever `MaxVRAM` says) is mapped from
   `/dev/fb0` at its offset;
4. Main's mode is written back at once and read back (the mapping
   outlives the mode: the driver never takes a mapping back); the
   driver's `res_count` noted after it, as for the two pages.

Each mode write takes about 6 ms (the driver clears its 8 MiB: what
every acquisition's mode write does). The window is kept for the life
of the process (a thread-local of the UI thread, like the compositor)
and taken by every compositor created after it (`Mem::raster`: the
window when it holds the arena, `/dev/mem` otherwise). It maps no RAM
(FPGA memory outside Linux); its page tables are those the `/dev/mem`
mapping of the same arena took at the first motion frame (about 256 KB
of the kernel's), now taken at the first acquisition with the core.

**Ordering.** Write-combined stores may wait in the A9's buffers and in
the L2 cache controller's store buffer (the PL310, r3p3 here, which a
`dsb` does not drain). Before each doorbell (the rasterizer's control
block in `kick`, the descriptor table in `write_locked`, which then also
covers the UI pages written through the framebuffer's own write-combined
mapping), the writer does what the kernel's `wmb()` does before a device
reads memory written through a bufferable mapping
(`CONFIG_ARM_DMA_MEM_BUFFERABLE`: `dsb st`, then `outer_sync()`)[^arm-mmu]:
`store_barrier` (`dsb st`, `core::sys::mmap`), then the PL310's
`CACHE_SYNC` written 0 through its `/dev/mem` page and its bit read until
clear (`OuterSync::sync`; the kernel's `l2c210_sync` writes the same
register without a lock from any CPU). A `dsb` waits for its own
processor's stores only, so the texture loader's thread, which writes
textures ahead on the other processor, does the same after each chunk
(`write_chunk`), before it lets the compositor's state go. Cost: 0.1 us
idle, 15 us after an 8 MB copy.

**Fallbacks** (`/dev/mem`, as before). Nothing is tried, and nothing
read, at an acquisition without the two pages' conditions, without the
console held (`console_graphics` off, its guard refused) or on a core
without the rasterizer: a later acquisition may try. Once tried, a
failure is not tried again in the process: no PL310 named by the device
tree (or a cache ID other than an L2C-310's), `/dev/fb0` or its fixed
information unavailable, the console not in graphics mode or not in
front when the mode is to be written, a mode the driver refuses or does
not apply, a mapping it refuses. A wide mode that cannot be written
back stays recorded apart from the two pages (`fb_pages::mode_kept`):
the console stays in graphics mode, the two pages are refused until
Main's mode is back (each acquisition and each command run tries to
write it back first). On an L2C-310 r3p0 the sync writes the unmapped
register `0x740`, as the kernel's workaround for its erratum 753970
does. `perf-stats` builds: `MISTERSTATION_PERF_FAST=off` keeps
`/dev/mem` (the same binary measured both ways).

**Measured** on the DE10-Nano (2026-12-10, the board's 6.18.38 kernel,
`target/agent-fu` micro-benchmarks, not tracked):

| 8 MB copy into `0x3C000000` | best | rate |
|---|---|---|
| `/dev/mem`, NEON stores (`copy_to_device`'s loop) | 91.5 ms | 92 MB/s |
| `/dev/mem`, `memcpy` | 101.7 ms | 83 MB/s |
| window, NEON stores | 13.1 ms | 642 MB/s |
| window, `memcpy` | 19.3 ms | 435 MB/s |
| window, NEON stores, `dsb st` and cache sync | 13.1 ms | 639 MB/s |

Every word written through the window read back the same through
`/dev/mem`. The ordering stress (`rastress`): a texture written through
the window, the rasterizer kicked at once to copy it 1:1 into a target,
the target compared with the texels and with the same frame drawn again
2 ms later: 2,000 frames of a 16x1 texture (the last texels written the
first read) and 500 of 256x64 with each barrier (the full sync, `dsb`
alone, `dmb ish` alone, none), then 20,000 frames of 16x1 with the full
sync and with none and 2,000 of 1024x256 (1 MB) with the full sync:
every frame equal to its texels, none stale. The hardware drained the
buffers before the core read them in every case; the sync is kept as the design's guarantee (the kernel's
rule), at its cost of a fraction of a microsecond.

On the themes (2026-12-11, two interleaved rounds against main
`377ebf9c`, the menu core `ng-fix1`; the [main thread's motion
frame](../research/main-thread-motion-frame.md), "Seventh round"):
carbon-batocera's held carousel 37.7 -> 50.0 fps (a step's 1280x720
picture 124 to 159 ms of `upload` -> 11 to 36), Hypermax-Plus-PixN with
its converted video (a texture written every frame) 13.9 -> 18.3 fps
held and 15.4 -> 17.9 idle (the run's uploads 70.6 -> 32.0 s),
art-book-next and knulli within their spread (their uploads a third to a
fifth); no underrun line in any run, `VmHWM` unchanged, no oops, Main's
mode back after every run.

## Free when unused

* ES-replacement mode: `is_mister` is false, nothing is detected; per
  frame `frame_end` reads one thread-local `None`.
* Official menu: at each screen acquisition one `open`, one 4 KiB mapping
  and nine word reads (plus up to five 20 ms waits with a stale status
  block), then everything is closed; then one `stat` of the core's file
  (absent: nothing more). The player asks
  `video_compositor()` (a thread-local `None`), the renderer never sees
  a key: the same code path and the same pixels as before.
* Fast uploads: only with a core that has the rasterizer, with the two
  pages' conditions and the console held, once a process; otherwise at
  most two word reads of the rasterizer's status (in the descriptor's
  page, already mapped) per acquisition with the core.
* Two UI pages, only with the core detected. Otherwise: per screen
  acquisition on the menu core one more `/dev/mem` mapping and a few
  word reads (`clear_stale_table`; nothing written unless a table was
  left enabled), one `stat` of the kill marker at start-up, and per frame
  the fbdev backend reads one `Option`; the official menu's frames take
  the one-page path unchanged.
* Half-size motion frames (P1080-6): only with two UI pages; otherwise
  the renderer asks the surface once per frame (false) and allocates
  nothing.
* A moving background (prototype P): per frame on the menu core, one
  `Option` read and the compositor's lock (`background_possible`) before
  anything else, only when two pages are in use; nothing mapped,
  allocated or started before an image moved twice; then the upload's
  thread and its texel copy for the upload's time, two 4 MB buffers of
  device memory (no RAM) kept mapped while the compositor is.
* Camera pages (stage A): per frame on the menu core, the surface's
  `page_layer` (the same `Option` and lock as `background_possible`);
  the views open no group when it says no. Nothing mapped, allocated or
  started before a page is made; then the upload's thread and the
  renderer's RGB565 page (8.3 MB of RAM at 1080p; the XRGB8888 page of
  ABI 1.5: 16.6 MB) for the upload's time;
  `BUF0` (8 MB of device memory, no RAM) or the four slots in the cores'
  DDR3 (32 MiB of device memory, 64 MiB from ABI 1.5) kept mapped while
  the compositor is.
  Per rendered frame with a page layer: `page_slots` and one `page_held`
  per page the renderer holds (the compositor's lock each). A page drawn
  ahead takes RAM for one step's rows only (about 4 ms of drawing: 50
  rows of 3,840 pixels, 1.1 MB), freed when it is whole; once the pages
  of both moves are held, a still screen opens no group and asks for no
  frame.
* The sprite layer (ABI 1.6): per frame the backend asks the surface
  for its window (on the menu core: the compositor's lock and a cached
  answer; nothing on the official menu or in ES-replacement mode), and
  the views mark no candidate when it says no. Nothing mapped, allocated
  or read before the first source; then 17 MiB of device memory (no
  RAM) mapped while the compositor is, a palette (1 KiB) and the
  commands of each source kept (32 at most, let go four frames after the
  last candidate), and while a source is made its picture (4 bytes a
  pixel, at most 2 MB) and its colours. Per frame with sprites: one
  status read, the block's descriptors and palettes (at most 8 KiB
  through `/dev/mem`), the frame's list copied without the sprites'
  commands (the layers under them in pieces; the recorded list kept for
  a capture, its allocation reused by the next frame), no allocation once
  warm (`page_frames_allocate_nothing` with a sprite). The sources made
  ahead at rest: only while the view draws a page ahead, after that page,
  one a frame for each candidate once, then one test a frame
  (`ahead_done`) until the screen changes: no thread, no timer.
* Two pictures (ABI 1.7): per frame at rest on the menu core, the
  bottom image given to the compositor (its lock, a comparison; nothing
  more while no view named pictures); per frame under a half-size
  motion, the look for a second picture (the command after the bottom
  image, or one pass over the commands' covers) and, when there is one,
  the compositor's lock and two slot lookups. A view names its pictures
  when it shows and when a transition ends (a walk over the extras of up
  to 23 systems, only on a core of ABI 1.7). Nothing mapped, read or
  started before a frame at rest draws a named picture; then the upload
  thread for the list's time (nice 19), one picture's file and decoded
  RGBA at a time (3.7 MB for 1280x720), a mapping of one 8 MiB slot at a
  time, the 192 MiB of slots in the cores' DDR3 (device memory, no RAM).
* Nothing allocated per frame: the ring is device memory (no RAM), the
  key's second pass reuses its buffer (the largest repainted part of the
  key, 4 bytes per pixel, plus one pixel per column left of it,
  allocated at the first key repaint, freed after 4 rendered frames
  without a key: up to 8 MB at 1920x1080 kept for good before, PERF-5)
  and builds no alpha runs, the
  scaled-picture scratch (at most 512 KiB plus libswscale's tail) only
  exists for pictures that do not fit a buffer.

## Costs (estimates, to measure on the DE10-Nano)

| What | Cost |
|---|---|
| Detection, official menu | under 0.1 ms; 100 ms with a stale status block (once per acquisition) |
| Automatic load (estimated, to measure) | after each return from a game and at startup: one core load, about a second per the study (reading the bitstream from the SD card, configuring the FPGA, Main's restart), plus a second F9 and console-mode wait (about 0.5 s), plus the probe's 100 ms on the official menu's stale block; no memory kept, no thread, one inotify descriptor during the wait |
| Core detected, no video | a 4 KiB mapping; per frame a mutex lock and a 256-byte comparison; no write |
| Two UI pages (measured) | per acquisition: one more mode write (`res_count` + 1), Main's MiSTer.ini read for `direct_video`, a marker file in `/tmp`, both pages cleared (two 8.3 MB write-combined fills, about 11 ms) and the whole frame copied into each once; after a command that is not a core: one mode write each way (no new acquisition); per poll (once a second) one `res_count` read; per presented frame: one status read (uncached), the table (one per frame instead of none), the copy of this frame's and the last frame's rectangles instead of this frame's (a carousel frame copies the whole screen either way: 13 ms); 8 MB more of the reserved FPGA memory, no RAM; no thread, no timer. Saves the vertical-blank wait of every frame: 13-15 ms per 1080p carousel frame, 3-10 ms per list frame |
| A table | 64 uncached word writes, about 3 us |
| Sprites (ABI 1.6, estimated, to measure) | a source: drawn over transparent black and quantized once (a 480x270 logo: about 0.5 MB of pixels, a few milliseconds on the A9, to measure), written through `/dev/mem` (130 KB palettized: about 1.3 ms at 98 MB/s), one a frame; per frame with sprites: one status read, at most 8 KiB of block written (about 80 us), the candidates' source commands recorded a second time (a few commands a logo), the checks (a few hundred rectangle tests; over a band, the commands before each candidate walked once more and the band cut into a few pieces a logo, est. under 0.1 ms); a source over a band: the band's quad drawn under the logo once more (its size, about 0.2 ms for a 480x270 logo, est.), always palettized; the sources made ahead at rest: the same cost per logo once, in idle frames after the page drawn ahead; saved per frame: the logos' drawing and copy in the frames over a page (at 1080p each logo about 480x270 pixels drawn bilinearly, to measure); the core reads the sprites with what its two ports leave (its design: 29 MB/s for a carousel of five logos) |
| Bands copied into the hidden page, streamed whole-screen frames (S1, estimated) | per drawn frame one status read more (`PageFlip::ready`, uncached) before the drawing; the copy shared by the two threads and read from the L2 cache (a 1080p frame's 13 ms serial copy: 4.3 to 8.6 ms less on the frame, to measure with probe M2); a whole-screen frame after another one written to the page only (2 x 192 KB of band buffers, no write of the 8.3 MB frame), its last translucent full-width layer applied while copying; no thread, no reserved memory |
| Half-size motion frames (P1080-6, estimated) | per frame in motion a quarter of the pixels drawn and copied (a carousel frame's 13 ms copy becomes about 3 ms), the list copied with halved coordinates into a reused arena; 2 MB of RAM (the half-size buffer) plus the halved list while the motion lasts and four frames after, no mip level built (no texture memory); one whole 1080p repaint when it stops; no reserved memory, no FPGA change |
| Quality ladder while the screen moves (Q1, Q2, estimated) | the motion frames at the best rung that fits two refreshes (native, nearest texels for the moving quads, half along the motion axis, 960x540); at 960x1080 half the pixels drawn and copied, 4 MB of RAM instead of 2 while the motion lasts; one flag per command at Q1 and Q2; the frame times from the pacing; no FPGA change |
| Plane copy per picture (decoder thread, `/dev/mem` 98 MB/s measured with `memcpy`) | 320x240: 115 KB, about 1.2 ms; 640x480: 460 KB, about 4.7 ms (before the aligned NEON stores: to measure again) |
| Frames while a video plays in the layer | none rendered while nothing else changes (one every 250 ms, frame elision's safety): each skipped loop saves recording and comparing the display list (about 0.1-0.3 ms for a video view's list, est.) |
| Saved per picture | the RGBA conversion (libswscale, about 2-3 ms per 320x240 picture on the A9, more when scaling), the texture upload, and the redraw of the video's box (at 1080p on the NeoGeo home about 22 ms of the 40 ms frame went to image drawing, mostly the video's 914x674 box) |
| Key repaint | two passes over the repainted part of the key, only when it changes (fade-in: about 0.5 s) |
| Rounded corners' mask (measured, knulli) | an alpha texture of the picture's converted size made once per video size (0.8 MB, about a millisecond, est.); each key repaint draws it filtered over the box (68 to 143 ms of the two threads for knulli's 722,000 pixels, on the one or two repaints of the video's start); saves knulli's 65 ms of work and 18 ms of copy per picture shown, and the decoder's RGBA conversion, saturation and corners (process 126 % -> 72 % of a core while it plays) |
| Two pictures (ABI 1.7, measured in the core's bench) | a pair of 1280x720 XRGB8888 pictures stretched to 1080p: 443 MB/s through the core's second port (6.8 KB a line on average); the renderer pays about 3.3 % per 100 MB/s of the FPGA's reads (the background study's step 0); per picture uploaded ahead: its file read and decoded (the texture loader's decoder) and 3.7 MB written through `/dev/mem` at rest, nice 19 |
| FPGA DDR traffic | 960x540 UI x2 + 640x360 video window: about 145 MB/s at 1080p60 (the design's measurement)[^design] |

## Visible differences from the software path

Behind the detection only (never in ES-replacement mode nor on the
official menu); known deviations:

* **Scaling**: the FPGA scales the picture bilinearly from its own size
  to the output pixels; the software path scaled it with libswscale
  (`SWS_FAST_BILINEAR` on ARM) to the drawn size in framebuffer pixels,
  then the scaler magnified the framebuffer with nearest. Videos look
  smoother, and a video drawn larger than the framebuffer's pixels gets
  the output's resolution (at 960x540 on 1080p: twice as fine).
* **Large pictures** (over about 349,000 pixels, 720p and up) are
  downscaled to fit a buffer, then upscaled by the FPGA: softer than the
  software path's conversion straight to the drawn size when the video
  is drawn larger than the buffer's picture.
* **Pictures shrunk more than 2x** (a 640x480 video drawn under 240
  output lines): libswscale scales them to the drawn size, as on the
  software path, and the FPGA places them at about 1x (see
  [Pictures shrunk more than 2x](#pictures-shrunk-more-than-2x)).
* **Rounding**: under translucent layers drawn over the video, the
  colors may differ by up to 3 levels (two blends instead of one).
* **Moving videos** (a carousel slide, an animated element): the
  framebuffer copy and the table may reach the core on different frames,
  so during the move the picture and its hole can be one frame apart.
* **Captured frames**: the frame the software renderer reads back (a
  batocera theme's `fadeShader`, the frozen screen behind a menu) holds
  the key's premultiplied black where the video is: the picture only
  exists in the FPGA, so that frozen screen shows the video's area dark.
* **Switching paths** (a screen effect appears, the video rotates, the
  layer is taken by another player): the texture holds an older picture
  until the next RGBA picture arrives (at most the decoder's queue, about
  100 ms); in the other direction the texture shows until the first
  picture reaches the layer.
* **Frames in motion** (owner's decision P1080-6): while a full-screen
  animation runs, the frames are a 960x540 rendering of ES's frame shown
  2x2 (softer text and edges, positions identical, images minified
  without new mip levels); a full-screen animation that never stops (an
  animated background) stays so for as long as it runs (the owner's
  decision of 2026-11-20, no time limit); an animation of a quarter to a
  half of the screen after a slide returns to 1080p within eight frames;
  still frames are ES's pixels at 1080p.
* **Camera pages** (stage A, the owner's decisions of 2026-11-28, only
  while a camera moves the carousel's extras or the views of a slide):
  the page in RGB565 with an ordered 4x4 dither (red and blue to 8
  levels, green to 4, noise rather than bands, moving with the picture),
  the camera in whole pixels (each element at most a pixel from where
  ES's frame puts it: ES rounds each element's translation on its own),
  nearest, up to 3 levels under translucent layers (two blends instead of
  one). The motion's last frame is the software's, exact. On a core of
  ABI 1.5 (1:1 window): no dither, and the page glides at fractions of a
  pixel, bilinear (between two whole positions a sharp edge spreads over
  two pixels, at a half pixel both at half), where ES's frames step by
  whole pixels; what is drawn over it keeps ES's positions.
* **A moving background** (prototype P, the owner's decision of
  2026-11-27, only while the bottom image moves): the core's bilinear
  scaling and rounding instead of the renderer's filtering, its chroma at
  half the resolution (4:2:0: coloured edges drawn into the wallpaper
  bleed by a pixel), the full-range BT.601 round trip (a level or two),
  and up to 3 levels under translucent layers (two blends instead of
  one); the image is at the output's full resolution under half-size
  motion frames. Still frames keep the image in the frame, ES's pixels.
  Captures draw it back in software.
* **Colorimetry**: BT.601 for every limited-range picture, like
  libswscale's default today; chroma siting chosen as above where
  libswscale interpolates its own way.
* **Batocera's `saturation`** on a video in the layer: mixed in the
  colour matrix (up to two levels of rounding apart inside the RGB cube;
  a colour a video's YUV gives outside the cube is clamped once, after
  the mix, instead of before and after it). Its `roundCorners`: the
  corners' alpha is the software path's, the video under it the core's
  bilinear picture.

## ES bugs fixed, quirks

None: this has no ES counterpart (the two UI pages included: the fixes of their review, `fb_pages`, are MiSTerStation's own).

## Board test

What the integrator's webcam test checks on the DE10-Nano (1920x1080
HDMI), with the menu core's `mstctl` (`tools/`) for reading the status:

1. **Official menu**: MiSTerStation starts as before; the log has
   `MiSTer compositor: no status block` (debug) or `status block left by
   an earlier core`; `mstctl status` shows the descriptor untouched (no
   new `seq`). The picture is unchanged.
2. **Menu core**: copy it to `/media/fat/_Test/misterstation-menu.rbf`,
   `misterstation.sh --stop`, `load_core` it, start MiSTerStation (F9
   path): the log says `menu core detected (output 1920x1080, framebuffer
   960x540)`; `mstctl status` gives state `0x07` (table in use, framebuffer
   shown, `LFB_EN`), `seq` even, underruns 0; the home looks exactly as on
   the official menu (static regions of the webcam picture unchanged).
3. **Video**: a theme with a video (the NeoGeo cabinet home, carbon's
   video view): the video plays, at the same place and size, smoother
   (bilinear), with the bezel and texts over it as before; ES's fade from
   black at the start; `mstctl status`: `seq` moving at the video's frame
   rate, underruns 0; the CPU (`top`) of the decoder and main threads
   lower than on the official menu with the same video. A video in a
   translucent window or under a menu (Batocera pause) still shows
   through as before.
4. **Fallbacks**: a theme with a `screenshader` or a rounded-corner video:
   identical to the official menu (software path).
5. **Leaving**: launch a game: the core loads, back to the menu core the
   table is enabled again; `misterstation.sh --stop`: `mstctl status`
   shows `ENABLE` cleared (state bit 6, `0x40`), F12 shows the OSD over
   the noise.
6. Clean up as in the core's board test (`mstctl clear`, official
   `menu.rbf`).

### Bilinear camera pages, ABI 1.5 (to run)

With the core of stage C (ABI 1.6, which includes 1.5) copied to
`/media/fat/misterstation/misterstation-menu.rbf`, and MiSTerStation
built from this change, the 1080p sweep home (carbon), the webcam:

1. **The core**: `mstctl status` prints version `0x00010006`, the frame
   counter running, the clears done (`clear: ddr3 done`), 0 underruns.
2. **The store**: MiSTerStation's log has `camera pages in the cores'
   DDR3 (4 of them, XRGB8888, bilinear)` at the first page (`RGB565,
   nearest` with a 1.4 core: the fallback to check with stage A's
   bitstream afterwards).
3. **A carousel slide** (Right once, carbon): the log gives `page N
   (3840x1080 Xrgb8888, ...) drawn ahead` or `drawn in`, then `uploaded
   in` about 170 ms (or the rows drawn ahead, `drawn ahead in K frames`:
   record K and its milliseconds), `page N shown under the frames`.
   During the slide, `devmem 0x21800060` (the background's `ctrl`) reads
   `0x00FF0201` (`EN`, `FMT` 0, `BILINEAR`, opacity 255), `devmem
   0x2180006C` (`src`) `0x04380781` (1921x1080), and `devmem 0x21800080`
   (`offs_x`) a fraction below `0x10000` that changes from frame to
   frame. The webcam: the extras glide without one-pixel steps, no
   dither noise, no tear; the motion's last frame does not jump.
4. **Underruns**: `mstctl status` before and after ten slides, a held
   key (2.4 s) and the slide into a game list (a 1920x2160 page, `src`
   `0x04390780`): 0 more underrun lines.
5. **Audio on the shared port**: the 440 Hz tone test of 2026-11-15 for
   60 s while the carousel is driven (a slide a second): no drop.
6. **The fallback**: with stage A's 1.4 bitstream, the same slide shows
   the RGB565 page, `ctrl` `0x00FF0031`, as on 2026-11-29.
7. Clean up: `misterstation.sh --stop`, `mstctl wipe`, `mstctl clear`,
   MiSTerStation restarted as found (the pages lie in the cores' DDR3:
   the next load of the core clears them).

### The sprite layer, ABI 1.6 (to run)

With the core of stage C (`menu.rbf` MD5
`8df1a9e9a9c45326ca04af5fe930fe71`, the core's design notes, section 15)
copied to `/media/fat/misterstation/misterstation-menu.rbf`, MiSTerStation
built from this change, the 1080p sweep home (carbon, then a theme
whose carousel has no band, `<color>00000000</color>`), the webcam:

1. **The core**: `mstctl status` prints version `0x00010006`, the
   clears done, "sprites: block ok, none left out", 0 underruns.
2. **At rest nothing changes**: `devmem 0x21800018` and `0x2180001C`
   read 0 (the 1.5 table); the home is the official menu's picture.
3. **A carousel slide** (Right once, the theme without a band): the log
   gives `sprite source N (WxH PPal8|Argb4444, B bytes) made in U us`
   (record U for each logo: the quantizer's cost on the A9), then
   `K elements shown as sprites under the frame`, then `F frames with
   sprites, then the whole frame` and `sprites shown in F frames, L
   underrun lines meanwhile` (L must be 0). During the slide `devmem
   0x21800018` reads `0x28000000` + a multiple of `0x2000`, `0x2180001C`
   the count (bits 6:0) and palettes (bits 10:8). The webcam: the logos
   glide and grow without one-pixel steps or flicker, no hole where a
   logo was; the slide's last frame does not jump (the logos drawn in
   software again).
4. **Carbon** (a translucent band under the logos): the log gives
   `sprite source N (WxH PPal8, B bytes, over the layers under it) made
   in U us` for the logos a system or more from the centre, and `K
   elements shown as sprites` with K the logos at `0x80` (the two nearest
   the centre, fading, stay in the frame). The webcam: around each
   moving logo no rectangle of another shade of the band (the band in
   the sprite is the band of the frame), no seam at the place's edges;
   the fading logos drawn as before. Repeat with ES's default carousel
   (a theme without `<color>` on its carousel: `FFFFFFD8`).
5. **Sources ahead**: at rest on carbon (slide transition), after the
   log's `page N ... drawn ahead`, the `sprite source` lines come at rest
   (one a frame, then none: `ahead_done`, no line while the screen
   stays still for a minute); then Right: `shown as sprites` from the
   slide's first frame, no `sprite source` line during the slide but for
   the logos entering the screen. `top` at rest after the sources: no
   CPU more than without the sprite layer (the 1.5 bitstream).
6. **Frame times**: `perf_stats` or the pacing's log over ten slides,
   with and without the sprite layer (the 1.5 bitstream): the frames
   over the page should draw less (the logos' pixels); record both.
7. **Underruns and audio**: `mstctl status` before and after ten slides
   and a held key: 0 more underrun lines; the 440 Hz tone test for 60 s
   while the carousel is driven: no drop.
8. **The fallbacks**: with the 1.5 bitstream, the same slides show no
   sprite (`0x21800018` 0) and look as on stage B.
9. Clean up: `misterstation.sh --stop`, `mstctl wipe`, `mstctl clear`,
   MiSTerStation restarted as found.

### Automatic load (to run)

With the core copied to `/media/fat/misterstation/misterstation-menu.rbf`
and the official `menu.rbf` running:

1. **Startup**: `misterstation.sh` from the Scripts menu (and `--boot`):
   the log has `loading the menu core`, `menu core running` and `menu
   core detected (output 1920x1080, framebuffer 1920x1080)`; the screen
   shows MiSTerStation once, after the reload (Main's menu background is
   seen for about a second in between); `mstctl status` state `0x07`.
2. **Return from a game**: launch a game, come back (OSD core load of
   the menu, or cold reset): `released`, then the same three lines; the
   video layer works again.
3. **Exit**: `misterstation.sh --stop`: state with `ENABLE` cleared, F12
   shows the OSD, the core stays loaded and works as the menu (F9 shows
   the console); a game launched from Main's own menu returns to the
   official menu.
4. **A corrupt file** (a truncated copy, then a text file renamed
   `.rbf`): what Main does (a failed configuration makes it quit,
   `main.cpp:65`, to be confirmed), the log's warning, no second
   attempt after the next game while the file is unchanged; a file not
   readable by Main (permissions): "Not Found" on the OSD, the warning,
   MiSTerStation on the official menu.
5. **Time added**: from the `CORENAME` write of the official menu to
   MiSTerStation's first frame, with and without the file (the log's
   timestamps, the webcam).
6. Clean up: the file removed, the official `menu.rbf` loaded.

### Results (2026-11-15)

Run with MiSTerStation `0.1.0-fdcada3` (FFmpeg build) and the menu core of
ABI 1.1, owner's NeoGeo cabinet theme at 1920x1080, watched by a webcam:

| Step | Result |
|---|---|
| 1. Official menu | `status block left by an earlier core (frame counter stopped)`; picture unchanged; CPU on the home 115 % of one core, as the previous build |
| 2. Menu core | `menu core detected (output 1920x1080, framebuffer 1920x1080)`; state `0x07`, underruns 0; the home's static regions unchanged in the webcam picture |
| 3. Video | the system view's video (618x480, theme rectangle 912x672 at 958,188) and the game list's video (384x288) play in the video layer at the theme's place under the panel's frame; `seq` advancing at the video's frame rate, underruns 0 over 17,000 frames; **CPU on the home 115 % -> 59 - 61 % of one core**, 67 % on the Game Boy game list |
| 4. Fallbacks | not run here (no theme with a screen shader installed); see the theme sweep below |
| 5. Leaving | launching a Game Boy game logs `released` and loads the core; `load_core` of the menu core back logs `menu core detected` again, the video plays again; `misterstation.sh --stop`: state `0xC0` (`ENABLE` cleared), the OSD over the noise |
| 6. Clean up | descriptor and free regions wiped, official `menu.rbf` loaded, test files removed |

Audio: the theme music recorded by a microphone shows only the music's
own breaks (the same 35.3 s spacing as over the official menu), no
stutter.

Found on the way: the launcher's `--stop` did not find a binary started
under another file name (`MS_BIN` of a test build: `/proc/PID/comm` is
not `misterstation`), so a second instance was started over the first;
the launcher now records the binary's path with the pid and checks
`/proc/PID/exe`.

### Theme sweep with the core (2026-11-15)

The theme sweep's MiSTer pass run twice with the same build (FFmpeg,
`perf-stats`) and a home whose games all have a 640x480 H.264 video,
first on the official menu, then with the menu core: 23 themes, 70 runs,
139 captures at 1280x720 on 1080p, plus six heavy themes at 1920x1080
(method and tables: [reference comparison](../es-reference.md), "FPGA
core pass"[^sweep]).

| Check | Result |
|---|---|
| Detection | `menu core detected (output 1920x1080, framebuffer 1280x720)` in every run, state `07` at every capture, `released` at every stop |
| UI layer | every capture without a video identical to the official menu's, pixel for pixel (except text moving by itself and a clock text) |
| Video layer | on for 22 screens of 15 themes (video views, Batocera detailed views, ckau-book's system video, Alekfull-ARTFLIX's game list and the menus over it): no pixel differs outside the layer's rectangle, which is exactly the box the official pass's video covers; webcam: each video at its place under what the theme draws over it |
| Fallbacks | `roundCorners` (Alekfull-ARTFLIX's system view, canvas), `saturation` + `roundCorners` (knulli), `rotation` + `roundCorners` (Hypermax-Plus-PixN's backgrounds): layer off in every descriptor, same pixels and CPU as the official menu; no sweep screen plays a video under a screen shader |
| Tables | one per video picture (30 per second), none while no video plays |
| Underruns | 0, except where the layer shrank the picture more than 2x vertically: **fixed** (below) |
| CPU, video screens | 54 - 167 % of one core -> 49 - 56 % (the decoding alone): Alekfull-ARTFLIX 167 -> 53, epicnoir 132 -> 53, tft 116 -> 50, minimal 117 -> 53, carbon-2021 77 -> 52 |
| CPU, other screens | unchanged |

Found: **black lines** on four themes, the core's fetcher falling behind
on a vertical downscale beyond 2x (pixel-metadata, cyber, eudora,
minimal's detailed view: 16 to 131 lines per frame, black across the
whole width), fixed by copying such pictures at their drawn size, see
[Pictures shrunk more than 2x](#pictures-shrunk-more-than-2x).

### Two UI pages (2026-11-20)

The owner's DE10-Nano at 1920x1080 (`video_mode=8`), the menu core of ABI
1.2, the `profiling` + `perf-stats` build, the sweep's fixture home with
carbon-2021, keys from a uinput keyboard, nobody watching the TV: the
evidence is the driver's parameters, the VT's `KDGETMODE`, the table and
the status block (`fbx`, which checks the core's checksum against the
reference model over a 2-page snapshot). Frame times: see
[Two UI pages](#two-ui-pages-p1080-1).

| Step | Result |
|---|---|
| Start | mode `8888 1 1920 2160 7680`, tty1 `KD_GRAPHICS`, the marker written; UI on page 1 (`0x227EA000`, explicit, 1:1); `verify` MATCH; idle: no table written in 2 s |
| F1 (OSD closed) | nothing changes; no `MENU.CFG` written |
| F12 | `screen hidden`, table off (`ENABLE` clear), mode back to 1080 rows, then tty1 `KD_TEXT`, marker removed |
| F12 again (OSD closes) | unchanged |
| F12, F9 | taken again: 2160 rows, `KD_GRAPHICS`, UI on page 0, `verify` MATCH, the composed checksum the same as before F12 |
| A core loaded from outside (NES), then the official `menu.rbf` | table off and 1080 rows when the core is seen; back on the official menu, MiSTerStation loads its core again and takes the screen: 2160 rows, `verify` MATCH (a new core instance, frame counter from 0) |
| A command launch (the fixture's `true %ROM%`, release build) | `released`, one page while it runs, then two pages again; on a still screen after it `verify` MATCH |
| `misterstation.sh --stop` | table off, 1080 rows, `KD_TEXT`, no marker |
| `SIGKILL` with two pages | 2160 rows, `KD_GRAPHICS`, table enabled (as the rules expect); the next start: `an earlier run left two framebuffer pages`, `cleared a table left enabled by an earlier run`, two pages again, `verify` MATCH |
| Kernel | no oops, no warning in `dmesg` |

Not tested on the board: F1 with the OSD open (it writes the owner's
`MENU.CFG`), Main's Scripts menu, a crash (the panic hook: unit-tested
pieces only), direct video.

### Two UI pages after the review fixes (2026-11-20)

The release build of the fixes (`aa443fd`), same board, home and theme,
functional checks only:

| Step | Result |
|---|---|
| Start | 2160 rows, `KD_GRAPHICS`, explicit UI, `verify` MATCH, no table written while idle |
| F12 | table off, 1080 rows, `KD_TEXT`; no "applies no table" stall any more (frames go to page 0 as soon as the status block says Main hides the framebuffer) |
| F12, F12, F9 | two pages again, MATCH, the same composed checksum |
| F12 then F9 within one poll (the hidden screen never seen) | `the framebuffer mode was rewritten, taking the screen again`, MATCH |
| `SIGUSR1` while ours | taken again, `KD_GRAPHICS`, MATCH |
| A command launch | one page while it runs, two pages after it without a new acquisition, MATCH on the system view |
| A core loaded from outside (NES), the official menu back | Main's mode left as Main wrote it (no write of ours), `KD_TEXT`; back: the menu core loaded again, two pages, MATCH |
| `--stop`; `SIGKILL` then a new start | one page and `KD_TEXT`; the kill recovered (`an earlier run left two framebuffer pages`, the stale table cleared), MATCH |
| Kernel | no oops |

Not provoked on the board: a first acquisition that fails (the display
leaving the console alone is checked by a unit test), a menu background
(setting one writes the owner's `MENU.CFG`).

After the re-review fixes (`e91aa96`): six command launches in two
sessions; five came back to two pages (tty1 `KD_GRAPHICS` and active
throughout, watched every 5 ms; MATCH on a still screen); once, the
first launch of a session, the resume declined ("the console is not in
graphics mode") and the UI stayed on one page until the next
acquisition, the safe outcome; not reproduced since. No oops. The
likely cause, found later: tty1's `agetty` was respawned during that
session (its process started then), which hangs up the guard's
descriptor (`EIO`); the guard now reopens it.

tty1's mode after a stop (2026-11-20, under the board lock; the
fixture's game list entered and left three times, then
`misterstation.sh --stop`; tty1 read with `KDGETMODE` after the stop):

| Build | Natural flow (no getty respawn seen) | tty1's agetty killed before the stop (init respawns it: `vhangup`) |
|---|---|---|
| main's (`0.1.0-verify`, the backend's own console guard as well) | `KD_TEXT` 4 / 4 | `KD_GRAPHICS` 3 / 3 |
| two pages before the reopen (`aa443fd`) | `KD_TEXT` 3 / 3 | `KD_GRAPHICS` 3 / 3 |
| with the reopen (`74106be`) | `KD_TEXT` 3 / 3 | `KD_TEXT` 3 / 3, "the console's descriptor was hung up, opened again" each time |

A hangup kills main's backend guard too (its `/dev/tty0` descriptor
opened the same VT), so main left tty1 in graphics mode after a getty
respawn as well; the two-page builds do not do worse, and the reopen
gives tty1 back to text in every run. The mode was 1080 rows in every
case.

### The console keyboard while the UI is shown

MiSTer's init runs `agetty --nohostname -L tty1 linux` (respawned) on
tty1, the VT MiSTerStation draws over, and tty1's keyboard is in
`K_UNICODE` (board, 2026-11-20, read-only). MiSTerStation reads the
keyboards through evdev without grabbing them and does not mute the
console keyboard, so every key pressed in the UI is also typed into
that login prompt (`root` with MiSTer's well-known password logs in);
a login that times out or fails makes init respawn the getty, which
hangs up the console guard's descriptor (above).

SDL, on the console, switches the keyboard to `K_UNICODE` to read the
keymap, then mutes it (`KDSKBMODE K_OFF`) until it quits.
`evdev_kbd.rs` chose not to change the mode: it reads the keymap's
tables lazily, at the first key that needs one, and the kernel reports
the Unicode entries of a keymap as holes (`K_HOLE`) when the mode is
not `K_UNICODE`, so a muted console would type nothing for non-ASCII
keys of a non-US layout.

Muting tty1 (per-VT mode: Main's Scripts on tty2 are untouched) would
not affect Main_MiSTer, which reads evdev directly, nor `gpm` or SysRq.
The risks: a run that ends without restoring it (`SIGKILL`; a panic is
covered by the hook) leaves tty1's keyboard dead, so the console Main
shows with F9 takes no keys until the next MiSTerStation run or a
reboot; and the keymap reads must then switch to `K_UNICODE` around
each table read (SDL's way) or read all tables before muting.

Done (the owner's decision of 2026-11-21, reversing the
`evdev_kbd.rs` choice; SDL is the model for the console keyboard,
`core::backend::console_kbd`): the reason is the login prompt the UI's
keys typed into as root, and the getty respawns its failed or timed-out
logins caused, which hang up the console guard's descriptor.

* SDL's order and cleanup[^sdl-evdev-kbd]: the VT's keyboard mode saved
  (`KDGKBMODE`), then `KDSKBMODE K_OFF`, the saved mode recorded first
  (process-wide, read lock-free) so that SDL's emergency cleanup on its
  fatal signals (`SIGHUP`, `SIGQUIT`, `SIGILL`, `SIGABRT`, `SIGFPE`,
  `SIGSEGV`, `SIGPIPE`, `SIGBUS`, `SIGSYS`; see
  `docs/porting/backend-native.md`) gives it back, and the saved mode
  back when the hold ends. The keymap is read by `evdev_kbd` in
  `K_UNICODE` (SDL's order: save, Unicode, read, mute); on MiSTer
  MiSTerStation has no controlling terminal (`setsid`), so it keeps the
  US tables, as before.
* On top of SDL, MiSTer's: the mute lives as long as the owner's
  `KD_GRAPHICS` hold of tty1 (taken with it, given back with it: F12, a
  core loaded, the exit, `SIGUSR1`'s new acquisition), and around a
  command run while the UI waits (the command may read the console),
  muted again after it if the console is still held; a console the hold
  keeps in graphics mode (Main's mode cannot be written back) still has
  its keyboard back, before any other is muted; the panic hook gives it
  back without logging, after the compositor's table and Main's mode;
  `/tmp/misterstation.kbd_mode` (the VT and its saved mode) serves the
  next start after a `SIGKILL`, which gives the mode back if the
  keyboard is still off; the guard's `EIO` reopen covers the keyboard
  calls too, and the emergency cleanup opens the VT again.
* Cost: two `ioctl`s per acquisition and per release (four around a
  command), one small file written and removed in `/tmp` (tmpfs), the
  signal handlers installed once at the first mute; nothing while the
  UI runs. Main_MiSTer reads evdev directly and is unaffected, and so
  are Main's Scripts on tty2 (the mode is per VT). The risk left: a
  `SIGKILL` leaves tty1's keyboard off until the next MiSTerStation
  start (or a reboot): the console Main shows with F9 takes no keys
  meanwhile.

### Half-size motion frames (2026-11-20)

Functional check only (the owner's rule: no fps campaign), the build of
P1080-6 on the two pages' review fixes, the sweep's fixture home,
carbon-2021, 1920x1080 on a 1080p output:

* Still frames: the core's checksums of the composed frame equal the
  two-page build's on the same screens (start, a Right, a second Right, a
  Left: `c6776f4c`, `ec4472a6`, `49f14a59`, `ec4472a6`); `fbx verify`
  MATCH.
* During a slide (Right tapped, Right held 2.5 s), the table's UI layer
  sampled from the shell alternates between `src 960x540 step 0x8000
  offs 0x4000` and the 1080p layer, same base, stride and window; after
  each slide it is back to `src 1920x1080` and the screen is still. The
  debug log counts 14 to 129 half-size frames per motion.
* A list scrolling (Down held 2 s): every sample 1080p.
* Underruns 0; no oops; the driver's mode, the table and the console
  mode back to what they were after the stop.

After the review fixes (same script): the same checksums on the same
still screens, `fbx verify` MATCH, the UI layer at 960x540 only during
slides, every sample 1080p while a list scrolls, underruns 0, no oops.
Motions are shorter (8 to 43 half-size frames per slide instead of 14 to
129): the end of a slide, below half the screen, is drawn at 1080p.

## Gaps and follow-ups

* Fast uploads cover the rasterizer's memory only. The other regions the
  CPU writes (the pictures' slots at `0x2A000000`, the camera pages at
  `0x24000000`, the sprites at `0x28000000`, the video ring at
  `0x237BB000`) are reachable by the same window (all after
  `smem_start`) and still go through `/dev/mem`; `BUF0` (the background
  pictures, before `smem_start`) cannot. Each would cost its page tables
  from the first acquisition; the pictures and the pages are written at
  rest on threads of their own, so the gain is not in the motion frames.

* Two UI pages: copying each band right after it is drawn, on both
  threads (P1080-1's second half), is done when the core already left
  the hidden page before the frame (S1, see the [backend
  notes](backend-native.md), "Bands copied to the hidden page as they
  are drawn"); a frame published less than a refresh after the previous
  one still copies after the drawing, on the main thread. Its gain is to
  measure on the board (probe M2). On F12 Main draws its menu background (into its buffer 1, under page
  1) before it hides the framebuffer: until the status block says it is
  hidden (and one frame of status lag), a frame or two of ours can still
  be copied over the picture, until Main draws it again (cosmetic; a
  possible mitigation: going to page 0 on seeing F12 on our own
  keyboard). Frames of 20-30 ms are paced (see
  "Even frame pacing"). Event scripts outside a launch (`scripting::fire_event`) and
  API-system commands run while two pages are on: a child program that
  sets `KD_TEXT` itself (an SDL or fbdev program) would make fbcon draw
  past the driver's mapping; the game's own `game-start` / `game-end`
  scripts run inside the one-page window of a launch. Pre-existing, not
  from the pages: while MiSTerStation holds tty1 in `KD_GRAPHICS` (and
  after a kill), Main's `VT_WAITACTIVE(2)` for its Scripts menu waits for
  a switch the kernel ignores (unconfirmed on the board). Interlaced
  outputs are not verified with two pages. The console keyboard is not
  muted while the UI is shown (see below). The menu core's `mstctl
  verify` snapshots only page 0 (`fbx verify` does both).

* The background layer (`0x060`) shows only the camera pages of stage
  A; a moving background still goes through the video layer (prototype
  P), so a view with a video keeps its background in the frame; the
  bilinear background layer and the master fade of the
  [study](../research/mister-fpga-background-layer.md) (ABI 1.3, RTL)
  are its next steps. A still background stays in the frame (the owner's
  decision).
* Camera pages (stage A), not done yet: fades (the frozen view as a
  page, ES's fade rectangle and what is over it in the UI), the launch
  zoom (B's bilinear page is there from ABI 1.5: a zoom is a `step`
  other than `0x10000`), the carousel's `fade` style, the
  neighbours' pages made ahead of a held key (one buffer: a held key's
  next page waits for the camera to leave the current one), a
  write-combined upload (a decision after the `/dev/mem` measurement).
* Bilinear pages (ABI 1.5), not done: a page under a playing video.
  From 1.5 the page reads through the second port, so the 1080p UI, a
  720p video and a page fit (8,960 bytes a line on `ram1`, 7,688 on
  `ram2`, the design's table)[^design], but `page_possible` still
  refuses a page while the video layer is in use (it shares the rule of
  the bottom image's pictures, which use the video layer) and the
  renderer leaves out a group with a video key. Relaxing both on 1.5 is
  a follow-up. The board has not run the 1.5 pages yet (below).
* **The sprite layer of ABI 1.6** (see "The sprite layer"): the
  carousel's logos over a camera page, over a translucent band, and
  their sources made ahead at rest are done, not tested on the board
  (below). Not done yet:
  * the two logos nearest a carousel's centre over a **translucent band**
    while it scrolls: their opacity changes at each frame, and an
    opacity cannot be drawn into a source that holds (the sprite's own
    opacity would fade the band in it too; two sprites cannot be
    stacked, a span cuts the one before it). They stay in the frame. A
    band at its edges inside a logo's place (a band not covering the
    place) keeps the logo in the frame too;
  * frames **without a page** (ES's default `fade` transition, `instant`,
    the software path's frames): the frame is opaque and the sprite
    layer lies under it, so a sprite shows only through a hole, and must
    then hold all that lies under the element in ES's composition. In
    those frames that is the view's extras (a picture) under the band:
    no source holds it as the logo moves over it. Only flat layers down
    to an opaque one (an opaque band) would do, and drawing such frames
    keeping their alpha repaints the whole screen when the sprites start
    and stop (two 1080p repaints a scroll, more than the logos cost), and
    the half-size frames (most motions without a page) cannot show
    sprites at the UI's scale. Not done: a page of the extras at rest
    under the carousel's scroll (the camera still) is the way, the
    pages' stage A extended to motions without a camera;
  * Batocera's **storyboards** (translate, scale, opacity) and **panel
    fades**, the info bar: the same candidates (`renderer::begin_sprite`)
    in their components, the rules unchanged;
  * the carousel's **wheels** (a rotation: stage D's affine sprites) and
    logos under a parent transform that scales;
  * the PC's simulated layer (`perf-stats`) does not draw sprites: the
    census counts the logos as drawn;
  * the **board's numbers**: the sources' time on the A9, the frames'
    time with and without the logos, the underruns with sprites and a
    video.
* The video layer's opacity register is used only for a moving
  background's own alpha (prototype P); a video's fades go through the
  UI's alpha, which also covers the fade from black the register cannot
  express.
* Direct video (`direct_video=1`): Main offsets its window by the
  direct-video borders; the compositor composes at the HDMI output only,
  and the placement does not model those offsets. Untested.
* The automatic load is not tested on the board yet (see the
  [follow-ups](follow-ups.md)); a bitstream that fails to configure
  leaves Main quitting (`main.cpp:65`), which MiSTerStation cannot undo.
* The VLC player (not built for MiSTer) does not use the layer.

[^abi]: MiSTerStation menu core: compositor descriptor ABI 1.6
[^model]: MiSTerStation menu core: C reference model
[^design]: MiSTerStation menu core: design
[^study]: FPGA acceleration on the DE10-Nano
[^main]: Main_MiSTer at 7912f76
[^main-video]: Main_MiSTer video.cpp
[^swscale]: FFmpeg 9.0.2 libswscale
[^sweep]: Reference comparison, theme sweep
[^arm-mmu]: Linux 6.18 (MiSTer's kernel), `arch/arm/mm/mmu.c` `phys_mem_access_prot`, `arch/arm/include/asm/barrier.h` (`wmb()` with an outer cache), `arch/arm/mm/cache-l2x0.c` (`l2c210_sync`)
[^mister-fb]: MiSTer_fb.c, the MiSTer framebuffer driver
[^main-menu]: Main_MiSTer menu.cpp
[^sdl-evdev-kbd]: SDL 2.26.4 SDL_evdev_kbd.c
