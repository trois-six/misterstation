---
type: Porting Notes
title: "MiSTer FPGA compositor (src/app/mister/compositor)"
description: How MiSTerStation loads and drives its own menu core's compositor on the DE10-Nano (the automatic load, descriptor ABI port, detection, UI layer, the FFmpeg video in the FPGA's video layer under a transparent key), what stays on the software path, the visible differences, the costs, and what the board test and the theme sweep with the core found.
tags: [porting, mister, fpga, compositor, video, ffmpeg, de10-nano, renderer]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-18T13:17:00Z }
sources:
  - { id: abi, resource: "https://github.com/trois-six/misterstation-menu/blob/cb71861/docs/compositor-abi.md", title: "MiSTerStation menu core: compositor descriptor ABI 1.0 (private repository, not published yet)" }
  - { id: model, resource: "https://github.com/trois-six/misterstation-menu/blob/cb71861/model/mst_ref.c", title: "MiSTerStation menu core: C reference model (mst_ref.c, mst_abi.h)" }
  - { id: design, resource: "https://github.com/trois-six/misterstation-menu/blob/cb71861/docs/design.md", title: "MiSTerStation menu core: design, board test of 2026-11-15, what step 3 needs" }
  - { id: study, resource: ../research/mister-fpga-acceleration.md, title: "FPGA acceleration on the DE10-Nano" }
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/7912f7693a2328ef5b53ac83be74d5c99b932a47", title: "Main_MiSTer at 7912f76 (input.cpp load_core and the FIFO, fpga_io.cpp fpga_load_rbf and app_restart, main.cpp, user_io.cpp user_io_init and CORENAME, video.cpp video_init)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/7912f7693a2328ef5b53ac83be74d5c99b932a47/video.cpp", title: "Main_MiSTer video.cpp (video_cmd fb_cmd1 window, video_fb_enable)" }
  - { id: sweep, resource: ../es-reference.md, title: "Reference comparison, theme sweep (MiSTer pass, FPGA core pass)" }
  - { id: swscale, resource: "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz", title: "FFmpeg 9.0.2 libswscale (default YUV to RGB matrix)" }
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
| `compositor/abi.rs` | Port of `model/mst_abi.h` (addresses, offsets, bits, limits) and of the formulas of `model/mst_ref.c` MiSTerStation needs: descriptor packing (`mst_desc_pack` / `unpack`), `mst_scale_centered` / `mst_scale_nearest`, the three colour matrices, and the per-pixel formulas (blend, bilinear, YUV to RGB, source indices) the tests use[^model] |
| `compositor/mod.rs` | Detection, the descriptor writer (sequence lock), the UI layer, the release |
| `menu_core.rs` | The core's automatic load: its file, the decision after each probe, `load_core` and the wait for Main's restart, the failed-file record |
| `framebuffer.rs` | `FbOwner::acquire`: shows the framebuffer, probes, and takes the screen again after a load |
| `compositor/video.rs` | The video layer: the ring of buffers, Main's window, the mapping of the video's quad to output pixels, what the player and the decoder call, the end-of-frame table |
| `core/sys/mmap.rs` | `DeviceMap::read_u32_volatile` / `write_u32_volatile` / `copy_from`: the `/dev/mem` accesses (the only `unsafe`, in an already allowed file) |
| `core/renderer/mod.rs` | `draw_video_key`, `DisplayList::video_key`, `scissor`, `has_screen_effects`; `swap_buffers` calls `compositor::frame_end` |
| `core/renderer/software.rs` | the key's second pass and the alpha it leaves in the frame's top byte |
| `core/backend/fbdev.rs` | `Blitter::passes_alpha`; tells the compositor where the screen is in the framebuffer |
| `core/video/decoder.rs`, `ffmpeg_sys.rs`, `ffmpeg_shim.c` | the 4:2:0 planes copied into the compositor's buffers |
| `core/video/ffmpeg.rs`, `core/components/video_component.rs` | the player's choice between the layer and the texture; `draw_picture_key` |

## ABI port and its checks

`abi.rs` follows the C header and model field by field. Its tests compare
against outputs of the C model itself, recorded as a fixture
(`tests/fixtures/mister/compositor_model.txt`, printed by
`compositor_model_gen.c` built against the menu core's `model/mst_ref.c`
at commit `cb71861`): 17 scale pairs (centred and nearest), 400 blends
(straight and premultiplied), 200 bilinear samples, 450 YUV conversions
over the three matrices, 52 source-index cases, and three whole packed
descriptors word for word. The fixture is regenerated by building the
generator against a newer model; MiSTerStation does not read the status
block's checksum, whose definition is changing.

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
menu loaded a core (`FbEvent::CoreRunning`), and at exit (`shutdown`,
before F12). The decoder threads may still hold the mapping until their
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

### When the software path stays

The player takes the layer only when all of these hold, frame by frame;
otherwise the picture is converted to RGBA and drawn as before:

* the compositor was detected and the framebuffer keeps the renderer's
  top byte (32 bpp `XRGB8888`, `Blitter::passes_alpha`), `ScreenRotate`
  is 0, the core reported its output size;
* no screen effect (a batocera `screenshader`) in this frame or the last
  one: they rewrite the pixels on their way to the framebuffer;
* no picture effect (Batocera's `saturation`, `roundCorners`, `tint`,
  `pixelate`): they change the picture's pixels;
* one grey vertex color on the four vertices (ES's fade from black is
  grey; a coloured Batocera `color` tints each channel differently, which
  one alpha cannot carry);
* the quad axis-aligned on the screen and not mirrored (no rotation);
* no other player holds the layer.

## Free when unused

* ES-replacement mode: `is_mister` is false, nothing is detected; per
  frame `frame_end` reads one thread-local `None`.
* Official menu: at each screen acquisition one `open`, one 4 KiB mapping
  and nine word reads (plus up to five 20 ms waits with a stale status
  block), then everything is closed; then one `stat` of the core's file
  (absent: nothing more). The player asks
  `video_compositor()` (a thread-local `None`), the renderer never sees
  a key: the same code path and the same pixels as before.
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
| A table | 64 uncached word writes, about 3 us |
| Plane copy per picture (decoder thread, `/dev/mem` 98 MB/s measured with `memcpy`) | 320x240: 115 KB, about 1.2 ms; 640x480: 460 KB, about 4.7 ms (before the aligned NEON stores: to measure again) |
| Frames while a video plays in the layer | none rendered while nothing else changes (one every 250 ms, frame elision's safety): each skipped loop saves recording and comparing the display list (about 0.1-0.3 ms for a video view's list, est.) |
| Saved per picture | the RGBA conversion (libswscale, about 2-3 ms per 320x240 picture on the A9, more when scaling), the texture upload, and the redraw of the video's box (at 1080p on the NeoGeo home about 22 ms of the 40 ms frame went to image drawing, mostly the video's 914x674 box) |
| Key repaint | two passes over the repainted part of the key, only when it changes (fade-in: about 0.5 s) |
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
* **Colorimetry**: BT.601 for every limited-range picture, like
  libswscale's default today; chroma siting chosen as above where
  libswscale interpolates its own way.

## ES bugs fixed, quirks

None: this has no ES counterpart.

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

## Gaps and follow-ups

* The background layer (a theme's still background converted once to
  RGB565 in the free region, scaled by the core) is not used yet.
* The video layer's opacity register is not used: fades go through the
  UI's alpha, which also covers the fade from black the register cannot
  express.
* Direct video (`direct_video=1`): Main offsets its window by the
  direct-video borders; the compositor composes at the HDMI output only,
  and the placement does not model those offsets. Untested.
* The automatic load is not tested on the board yet (see the
  [follow-ups](follow-ups.md)); a bitstream that fails to configure
  leaves Main quitting (`main.cpp:65`), which MiSTerStation cannot undo.
* The VLC player (not built for MiSTer) does not use the layer.

[^abi]: MiSTerStation menu core: compositor descriptor ABI 1.0
[^model]: MiSTerStation menu core: C reference model
[^design]: MiSTerStation menu core: design
[^study]: FPGA acceleration on the DE10-Nano
[^main]: Main_MiSTer at 7912f76
[^main-video]: Main_MiSTer video.cpp
[^swscale]: FFmpeg 9.0.2 libswscale
[^sweep]: Reference comparison, theme sweep
