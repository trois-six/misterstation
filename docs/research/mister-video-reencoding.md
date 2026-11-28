---
type: Research Report
title: "Re-encoding videos on the MiSTer: a measurement study"
description: "Measurements on the DE10-Nano for the owner's opt-in, in-place re-encoding of the videos MiSTerStation plays: the target codec and container (MPEG-2, MPEG-4 Part 2, H.264), decode cost per format at 960x540, 720p and 640x480 with our decoder's settings, lowres, audio, encode speed on one core at low priority with sizes and PSNR/SSIM, the impact of a background encode on SD reads and on a UI-like loop, the I/O priorities of the MiSTer's kernel, the owner's library and its conversion time, and a design sketch with its costs."
tags: [research, mister, de10-nano, video, ffmpeg, mpeg2, mpeg4, h264, encoding, performance, sd-card, exfat]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-28T23:30:00Z }
sources:
  - { id: decisions, resource: decisions.md, title: "Owner's decisions: \"Video re-encoding on the MiSTer\" (2026-11-28, 1080p to 960x540, smaller sizes kept)" }
  - { id: fpga, resource: ../porting/mister-fpga.md, title: "MiSTerStation menu core notes: the video layer (8 x 512 KiB buffers, pictures up to about 349,000 pixels copied as they are)" }
  - { id: decoder, resource: ../../src/core/video/decoder.rs, title: "MiSTerStation core::video::decoder (2 libavcodec threads, loop filter skipped on ARM, SWS_FAST_BILINEAR)" }
  - { id: launcher, resource: ../../src/app/mister/launcher.rs, title: "MiSTerStation mister::launcher (the frontend sleeps on an inotify of /tmp/CORENAME while a core runs)" }
  - { id: build-ffmpeg, resource: ../../scripts/build-ffmpeg.sh, title: "MiSTerStation scripts/build-ffmpeg.sh (FFmpeg 9.0.2, decoders and demuxers only)" }
  - { id: ffmpeg, resource: "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz", title: "FFmpeg 9.0.2 (mpeg2video, mpeg4, aac and mp2 encoders; mov, matroska and avi muxers; max_lowres 3 of the MPEG-1/2 and MPEG-4 Part 2 decoders)" }
  - { id: x264, resource: "https://code.videolan.org/videolan/x264/-/tree/stable", title: "x264, stable branch (GPL; built for the measurement only)" }
  - { id: main-psx, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/support/psx/psx.cpp", title: "Main_MiSTer support/psx/psx.cpp (psx_read_cd: one synchronous 2352-byte read per sector, in Main's loop)" }
  - { id: main-affinity, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/main.cpp", title: "Main_MiSTer main.cpp (Main pins itself to CPU 1)" }
  - { id: exfat-rename, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/exfat/namei.c", title: "Linux 6.18 fs/exfat/namei.c (__exfat_rename: the source renamed, then the target's entries removed)" }
  - { id: vfat-rename, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/fat/namei_vfat.c", title: "Linux 6.18 fs/fat/namei_vfat.c (vfat_rename: the target's entry pointed at the source's clusters, then the source's entries removed)" }
  - { id: mq-deadline, resource: "https://github.com/torvalds/linux/blob/v6.18/block/mq-deadline.c", title: "Linux 6.18 block/mq-deadline.c (three I/O priority levels, prio_aging_expire)" }
  - { id: board, resource: "ssh mister", title: "The owner's DE10-Nano, 2026-11-28: kernel 6.18.38, /media/fat exFAT mounted sync,dirsync, mmcblk0 on mq-deadline, measurements of this study" }
---

# Re-encoding videos on the MiSTer: a measurement study

The owner decided an option, off by default, that re-encodes every video
MiSTerStation plays to a format the DE10-Nano decodes cheaply, in place,
in the background while the CPU is free[^decisions]. The target size was
changed during the study: 1080p videos go down to 960x540, smaller ones
keep their size, the aspect is kept and nothing is upscaled. This study
measures the formats, the encoding, its impact and the library before
any implementation.

## Summary

* **Format**: **MPEG-2 video** (FFmpeg's `mpeg2video`, constant q5, a
  key frame every 10 s, no B-frames) with the **audio copied**, in the
  file's own container (an MP4 may hold MPEG-2; section 3 for the other
  extensions). At about the same size and quality MPEG-4 Part 2 (q4)
  costs 8 to 22 % more to decode. H.264 with x264's fastest settings
  does not win (our player already skips its loop filter), and x264 is
  GPL.
* **Decode savings** (2 threads, loop filter skipped, Main on CPU 1),
  MPEG-2 q5: 640x480 0.345 to 0.170 core (-51 %), 618x480 -49 %, the
  library's busiest 640x480 -38 %, 720p kept at its size 1.01 to 0.38
  (-62 %), 1080p to 960x540 2.25 to 0.28 (-88 %). The original 1080p
  cannot play in real time on the board (0.54x); every MPEG candidate
  at 960x540 decodes at 3 to 4 times real time with our 2 threads.
  `lowres=1` takes another 23 to 39 % off where the box is at most half
  the video's size each way.
* **What still costs**: the conversion after the decoder. A 960x540
  picture does not fit the FPGA layer's 512 KiB buffers, and its
  libswscale downscale adds 0.52 core, more than the decode: the
  buffers should grow to 768 KiB (6 MiB of the 8.27 MiB region).
* **Encode speed** (one core, low priority, FFmpeg's encoders):
  640x480 0.53 to 0.56x real time (54 s for a 30 s video, 108 s
  for 60 s), 0.37x for the busiest video; 720p 0.23x; 1080p to 960x540
  0.11x (4.4 min for 30 s, 8.3 min for 60 s). Peak memory 15 MB at
  640x480, 40 MB from 1080p.
* **Library**: 157 videos, all in the NeoGeo theme (no game video in
  the 3 gamelists), all H.264 of at most 640x480, 87 min, 243.5 MB, so
  none is downscaled. Conversion: about 2.7 h of CPU 0, 16 min of
  verification and 6 min of paced writing, about 3 h in all; size
  243.5 MB to 801 MB (MPEG-2 q5; 976 MB at q4).
* **Impact on games**: Main runs on CPU 1 only; an encode pinned to
  CPU 0 with `SCHED_IDLE` and `ionice -c3` leaves a UI-like loop and a
  CD-paced SD reader as they are alone (reads p99.9 0.82 ms against
  0.74). `nice 19` alone is not enough (the loop's p95 work time
  doubles; the real UI lost 21 to 34 % of its frames). The danger is
  writing: a large write delays SD reads by up to 48 ms whatever its
  priority; in 64 KiB pieces 20 ms apart no read waited more than
  6.5 ms. The MiSTer's kernel honours I/O priorities on the SD card
  (mq-deadline's priority classes; no BFQ, no cgroups). Even at
  `SCHED_IDLE` the real UI lost frames in some motion phases (memory
  and cache shared): the worker runs only while the UI is not used.
* **Design**: a worker process (MiSTerStation run again), pinned to CPU
  0, `SCHED_IDLE`, idle I/O class, resumed while a core runs (the
  launcher's inotify of `/tmp/CORENAME`) or a dark screensaver shows,
  stopped with `SIGSTOP`; the new file built in RAM, verified by a full
  decode, written next to the original in paced writes, read back, then
  unlink and rename (exFAT and FAT32 rename over a file in two steps);
  "done" read from the file's own codec; nothing at all while the option
  is off.

## Method

* **Board**: the owner's DE10-Nano, kernel 6.18.38, Main_MiSTer on the
  MiSTerStation menu core, no MiSTerStation running; the board checked
  free of other measurements first (no `misterstation`, `frun.sh` or
  `drive.sh`). Main pins itself to CPU 1[^main-affinity] (its helper
  thread, on CPU 0, only takes screenshots) and its loop kept that core
  at 100 % (51 % user, 49 % system over 5 s) with no MiSTerStation
  running; a game core runs the same loop (not measured with a core).
  CPU 0 was idle. Every measurement below runs with Main there.
* **Tools**: a static armv7 `ffmpeg` / `ffprobe` 9.0.2 built for the
  study with the configure flags of `scripts/build-ffmpeg.sh`[^build-ffmpeg]
  plus the programs, libavfilter (scale, format), the mpeg4,
  mpeg2video, aac, mp2 and libx264 encoders, the mp4/mov, matroska and
  avi muxers, and x264 (stable, NEON) linked statically[^x264]; three
  small C probes (`framebench`, `sdread`, `pacedwrite`). Nothing of the
  shipped build changed. Everything ran on copies under
  `/media/fat/misterstation-agent/video-study/`; the owner's videos were
  only read.
* **Decode cost**: the CLI decodes as fast as it can with our player's
  settings (2 libavcodec threads, `skip_loop_filter=all`)[^decoder],
  video only, to a null output; the cost is the process's CPU time
  (user + system) per second of video, in cores (1.0 = one Cortex-A9
  busy). The CLI's own demuxing and frame passing are included, the
  player's conversion is not (measured apart).
* **Encode**: `taskset -c 0 nice -n 19 ionice -c3`, one thread for the
  decoder, the filters and the encoder; speed is seconds of video per
  second of wall clock (x real time), written to the SD card.
* **Quality**: PSNR (luma) and SSIM of each output against its source
  decoded and scaled to the output's size with lanczos (for sources kept
  at their size: the source itself), on the PC. FFmpeg's encoders give
  the board and the PC nearly the same bitstreams (sizes within 4 %).
* **Sources** (30 s and 60 s clips cut by stream copy, looped when
  shorter):

| Clip | What | Size | Video | Audio |
|---|---|---|---|---|
| `480a` | NeoGeo theme, Atlus system video (typical) | 640x480, 30 fps | H.264 Main, 280 kb/s | AAC LC 44.1 kHz stereo, 65 kb/s |
| `480b` | NeoGeo theme, Sonic (the library's highest bitrate) | 640x480, 30 fps | H.264 Main, 878 kb/s | AAC, 65 kb/s |
| `618` | NeoGeo theme, auto-allgames (the system view video of the earlier board tests) | 618x480, 24 fps | H.264 Main, 640 kb/s | AAC, 65 kb/s |
| `720` | Hypermax-Plus-PixN `texture.mp4` (the sweep home's theme) | 1280x720, 30 fps | H.264 High, 1.21 Mb/s | AAC, 128 kb/s |
| `1080` | Hypermax-Plus-PixN `pixn.mp4` (the sweep home's theme) | 1920x1080, 30 fps | H.264 High, 2.44 Mb/s | AAC, 5 kb/s (silence) |

Candidates (all with `-g 300`: one key frame every 10 s; FFmpeg's
default GOP of 12 frames made the MPEG files about 40 % larger):

| Name | Settings |
|---|---|
| `m2q4`, `m2q5`, `m2q6` | `-c:v mpeg2video -q:v 4` (5, 6) `-bf 0` |
| `m4q4`, `m4q6`, `m4q8` | `-c:v mpeg4 -q:v 4` (6, 8) `-bf 0` |
| `m4q5b` | `-c:v mpeg4 -q:v 5 -bf 2` (B-frames) |
| `m4q6v` | `-c:v mpeg4 -q:v 6 -bf 0 -flags +mv4+aic -mbd rd -trellis 1` |
| `x264uf`, `x264sf`, `x264vf` | `-c:v libx264 -preset ultrafast` (superfast, veryfast) `-tune fastdecode -crf 23` |

## 1. The owner's library

Read-only survey of the board[^board]: the home
`/media/fat/misterstation/.emulationstation`, its `es_systems.cfg` (94
systems), every `gamelist.xml` found (in the home's `gamelists/` and in
each system's `<path>`: 3 lists) with their `<video>` entries resolved
against the system's path, and every video file under the home's
themes. No USB drive or network share was mounted.

| What | Count | Size | Duration |
|---|---|---|---|
| Game videos (`<video>` in a gamelist) | 0 | 0 | 0 |
| Theme videos (all in the NeoGeo theme; carbon has none) | 157 | 243.5 MB | 5,218 s (87 min) |

* **Codec**: all H.264 (154 Main, 3 High), all `.mp4`, a bitrate (audio
  included) of 381 kb/s on average, up to 951 kb/s.
* **Resolution**: none above 640x480. 132 are 640x480 at 30 fps, the
  others between 558x480 and 640x444 (624x480, 618x480 at 24 fps...),
  one 320x240; 30, 25, 24 and 15 fps.
* **Durations**: 7 to 69 s, median 35 s.
* **Audio**: AAC LC 44.1 kHz stereo at about 65 kb/s, except one video
  without sound.
* **Probe cost**: `ffprobe` on each file took 91 ms (median), 16 s for
  the 157, mostly the start of an 8 MB static process; an in-process
  look at an MP4's header is a few reads.

On this board the whole library is in the "smaller ones keep their
size" case: nothing is downscaled, every file is only re-encoded. For
the 1080p and 720p cases the study used the sweep home's
Hypermax-Plus-PixN videos (a test copy on the board, also only read),
the only ones of that size among its 304 videos (300 are 640x480 H.264).

## 2. Decode cost per format

CPU per second of video, in cores (1.0 = one Cortex-A9), with our
player's settings (2 threads, loop filter skipped)[^decoder], video
only, Main busy on CPU 1. The 1080p source is re-encoded to 960x540,
the others keep their size.

| Source | H.264 original | MPEG-2 q4 | MPEG-2 q5 | MPEG-2 q6 | MPEG-4 q4 | MPEG-4 q6 | x264 ultrafast | x264 superfast | x264 veryfast |
|---|---|---|---|---|---|---|---|---|---|
| `480a` 640x480 | 0.345 | 0.177 | **0.170** | 0.164 | 0.195 | 0.186 | 0.305 | 0.334 | 0.324 |
| `480b` 640x480 (busy) | 0.489 | 0.335 | **0.303** | - | 0.328 | 0.297 | 0.446 | 0.459 | - |
| `618` 618x480, 24 fps | 0.368 | 0.203 | **0.186** | - | 0.220 | 0.202 | 0.285 | 0.330 | - |
| `720` kept at 1280x720 | 1.009 | 0.406 | **0.382** | 0.369 | 0.488 | 0.543 | 0.734 | 0.962 | 0.891 |
| `1080` to 960x540 | 2.253 | 0.305 | **0.279** | 0.266 | 0.349 | 0.340 | 0.523 | 0.668 | 0.612 |

Also on `480a`: MPEG-4 q8 0.181, MPEG-4 with B-frames (q5) 0.203,
MPEG-4 with `mbd rd` and trellis (q6) 0.185; the `618` original with
its loop filter (the desktop's setting) 0.528. Repeated runs differ by
up to about 5 % (the 960x540 MPEG-4 q4: 0.349, then 0.339).

* **Savings with MPEG-2 q5**: 640x480 -51 % (0.345 to 0.170), 618x480
  -49 %, the busiest 640x480 -38 %, 720p kept at its size -62 % (1.01
  to 0.38), 1080p to 960x540 -88 % (2.25 to 0.28). q4 costs 4 to 10 %
  more than q5, q6 4 to 5 % less.
* **MPEG-4 Part 2** at about the same size and quality (MPEG-4 q4
  against MPEG-2 q5, section 4) costs 8 to 22 % more to decode (0.195
  against 0.170, 0.328 / 0.303, 0.220 / 0.186, 0.488 / 0.382,
  0.349 / 0.279); at the same q its files are 15 to 25 % smaller.
* **H.264 does not win**: our player already skips H.264's loop
  filter, and `-tune fastdecode` (no CABAC, no deblocking, no weighted
  prediction) only removes the CABAC: 0.30 to 0.33 at 640x480 against
  the original's 0.345, and 1.7 to 2.4 times MPEG-2's cost at 960x540
  and 720p. x264 is also GPL (MiSTerStation is MIT).
* **The bits cost too**: the busiest source's MPEG-2 q5 file is 6 times
  the original (5.5 Mb/s) and decoding that many bits eats part of the
  gain (-38 % against -51 %); a bitrate cap for such sources is a
  refinement to measure in the implementation.

### Real time with our 2-thread decoder

The same decodes in x real time (as fast as the CLI goes, Main using
CPU 1):

| Source | H.264 original | MPEG-2 q5 | MPEG-2 q4 | MPEG-4 q4 | x264 superfast |
|---|---|---|---|---|---|
| `480a`, `480b` (640x480) | 3.2, 2.3 | 6.5, 3.5 | 6.2, 3.2 | 5.5, 3.3 | 3.3, 2.4 |
| `720` kept | **1.13** | 2.8 | 2.6 | 2.3 | 1.2 |
| `1080` / 960x540 | **0.54** | 3.8 | 3.5 | 3.1 | 1.7 |

The original 1080p video cannot play in real time on the board (0.54x
before any conversion or drawing); 720p H.264 is at the limit. At
960x540 the 2-thread decoder sustains every MPEG candidate three times
over, and x264's outputs 1.7 times.

### The conversion after the decoder

The decode is only part of a playing video's cost[^fpga]. The player's
next step, measured with libswscale (`SWS_FAST_BILINEAR`, through
libavfilter) after the same decodes:

| Picture | Decode | + RGBA at the same size (software path) | + `yuv420p` to 784x440 (FPGA layer, picture too large for a buffer) |
|---|---|---|---|
| 960x540 MPEG-2 q4 | 0.305 | 0.698 (+0.39) | 0.823 (+0.52) |
| 960x540 MPEG-4 q4 | 0.339 | 0.747 (+0.41) | 0.863 (+0.52) |
| 960x540 x264 superfast | 0.668 | 1.068 | 1.181 |
| 640x480 H.264 original | 0.345 | 0.601 (+0.26) | copied as it is |
| 1280x720 H.264 original | 1.009 | 1.73 | 1.69 |
| 1920x1080 H.264 original | 2.253 | 3.80 | 3.50 |

The FPGA video layer copies a `yuv420p` picture as it is up to about
349,000 pixels (a 512 KiB buffer)[^fpga]: 640x480 fits, **960x540
(518,400 pixels, 777,600 bytes) does not**, nor does 1280x720. Such a
picture goes through libswscale first, which costs more than the MPEG-2
decode itself. For the 960x540 saving to show in the FPGA layer, its
buffers must take 960x540 (768 KiB each: 8 of them are 6 MiB of the
8.27 MiB free region, against 4 MiB today); 720p kept at its size would
need 1.35 MiB buffers (6 of them fill the region), or lowres (below).

### lowres

`lowres` is a libavcodec option of the MPEG-1/2 and MPEG-4 Part 2
decoders (`max_lowres` 3 in FFmpeg 9.0.2)[^ffmpeg]: it decodes at 1/2,
1/4 or 1/8 of the size with a reduced inverse DCT and motion
compensation; H.264 has none. With `lowres=1`:

| Source | MPEG-2 q5 | MPEG-2 q4 | MPEG-2 q6 | MPEG-4 q4 | MPEG-4 q6 |
|---|---|---|---|---|---|
| `480a` | 0.170 to 0.112 (-34 %) | 0.177 to 0.121 | 0.164 to 0.109 | 0.195 to 0.137 | 0.186 to 0.128 |
| `480b` | 0.303 to 0.230 (-24 %) | 0.335 to 0.257 | - | 0.328 to 0.252 | 0.297 to 0.226 |
| `618` | 0.186 to 0.132 (-29 %) | 0.203 to 0.143 | - | 0.220 to 0.162 | 0.202 to 0.145 |
| `720` | 0.382 to 0.234 (-39 %) | 0.406 to 0.250 | 0.369 to 0.220 | 0.488 to 0.319 | 0.543 to 0.361 |
| `1080` to 960x540 | 0.279 to 0.185 (-34 %) | 0.305 to 0.203 | 0.266 to 0.171 | 0.339 to 0.246 | 0.340 to 0.237 |

The picture then has half the width and height, and every later step
(the conversion, the FPGA copy) a quarter of the pixels. It loses
nothing visible when the video is drawn at most at half its size each
way (a 960x540 video in a box of at most 480x270, a 640x480 one in at
most 320x240: the small video boxes of game lists); drawn larger, the
picture is softer. How it would apply:

* the box's drawn size is known when the video component is placed,
  before the player opens the decoder; the decoder thread opens the
  codec with `lowres` = the largest n (at most `max_lowres`) with
  `coded size / 2^n >= drawn size` both ways, for MPEG-1/2 and MPEG-4
  Part 2 streams only;
* a box that grows past that (an animation, a storyboard) gets a
  full-size decoder at the next restart of the loop, as a resize does
  today;
* in the FPGA layer lowres also makes a 960x540 or 720p picture fit
  today's 512 KiB buffers (480x270, 640x360), the FPGA scaling it up:
  softer than the half-size rule allows, so an option rather than a
  default.

## 3. Container and file extension

Each file keeps its name, so the codec must fit the container its
extension names. With FFmpeg 9.0.2's muxers, the source's AAC copied:

| Extension | MPEG-2 video | MPEG-4 Part 2 | Notes |
|---|---|---|---|
| `.mp4`, `.mov` | yes (`mp4v` in `.mp4`, `m2v1` in `.mov`) | yes (`mp4v`) | the mov muxer; `+faststart` puts the index first |
| `.m4v` | no (the ipod muxer refuses it) | yes | |
| `.mkv` | yes | yes | matroska |
| `.avi` | yes (`mpg2`) | yes (`FMP4`) | AAC in AVI plays with FFmpeg but is not standard: MP2 audio there |
| `.mpg`, `.mpeg` | yes, with MP2 audio (MPEG-PS refuses AAC) | not a standard pairing | MPEG-2 + MP2, the native pair |
| `.webm` | no | no | WebM takes VP8/VP9/AV1 only; a Matroska file under the `.webm` name probes as `matroska,webm` and plays (FFmpeg and libVLC probe the content) |
| `.flv`, `.ogv` | no | no | the same choice: Matroska content under the old name, or the file skipped |

The owner's 157 files are all `.mp4`; `.webm`, `.flv` and `.ogv` need
the owner's choice (section 10).

## 4. Sizes and quality

PSNR (luma, dB) / SSIM against the source scaled to the output's size
(lanczos), and the output's size as a multiple of the source's (30 s
clips):

| Source | MPEG-2 q4 | MPEG-2 q5 | MPEG-2 q6 | MPEG-4 q4 | MPEG-4 q6 | x264 ultrafast | x264 superfast | x264 veryfast |
|---|---|---|---|---|---|---|---|---|
| `480a` | 41.3 / 0.984 / 4.9x | 39.9 / 0.980 / 4.0x | 38.8 / 0.976 / 3.4x | 40.7 / 0.983 / 4.0x | 38.1 / 0.973 / 2.8x | 41.8 / 0.985 / 5.0x | 40.5 / 0.984 / 2.7x | 40.0 / 0.983 / 1.9x |
| `480b` | 40.0 / 0.980 / 7.5x | 38.4 / 0.975 / 6.1x | 37.1 / 0.969 / 5.1x | 38.7 / 0.979 / 6.3x | 36.0 / 0.966 / 4.2x | 36.6 / 0.964 / 5.1x | 35.4 / 0.969 / 2.6x | 36.3 / 0.973 / 2.3x |
| `618` | 43.0 / 0.985 / 3.7x | 41.5 / 0.981 / 3.1x | 40.4 / 0.977 / 2.7x | 41.8 / 0.984 / 3.1x | 39.2 / 0.974 / 2.2x | 41.4 / 0.981 / 3.1x | 40.9 / 0.985 / 2.0x | 40.5 / 0.985 / 1.6x |
| `720` | 47.1 / 0.989 / 1.8x | 46.0 / 0.987 / 1.5x | 45.0 / 0.985 / 1.3x | 46.3 / 0.989 / 1.5x | 44.0 / 0.984 / 1.3x | 48.4 / 0.992 / 2.3x | 48.2 / 0.994 / 2.0x | 46.2 / 0.991 / 1.2x |
| `1080` to 960x540 | 44.1 / 0.982 / 1.05x | 42.9 / 0.978 / 0.84x | 41.9 / 0.974 / 0.70x | 43.1 / 0.981 / 0.83x | 40.9 / 0.972 / 0.59x | 44.3 / 0.983 / 1.2x | 43.4 / 0.985 / 0.90x | 42.1 / 0.981 / 0.54x |

* The sources are already lossy and small (381 kb/s on average in the
  library): an MPEG of the 1990s needs 3 to 7 times their size at
  640x480 for 38 to 43 dB; from 1080p to 960x540 the files stay about
  the size of the original.
* MPEG-2 q5 and MPEG-4 q4 are close at the same size (MPEG-2 q5 0.2 to
  0.8 dB lower, 2 to 5 % smaller). MPEG-4's `mbd rd` + trellis saves 8 %
  at q6 for 2.3 times the encode time; B-frames save 10 %, cost 40 %
  more encode time and decode no cheaper.
* Transcoding from an H.264 source decoded without its loop filter (it
  would be faster) loses 4.6 dB at 960x540 and 8 dB at 640x480 (MPEG-4
  q4): the transcode decodes its source with the loop filter.

## 5. Audio

The library's audio is AAC LC 44.1 kHz stereo at 65 kb/s. On the board,
60 s:

| | Decode (cores, CLI included) | Encode on one core | Size |
|---|---|---|---|
| AAC original (copied) | 0.037 (with resampling to 44.1 kHz S16: 0.037) | none | 0.49 MB |
| AAC 128 kb/s re-encoded | 0.038 | 18.9 s (0.32 of the clip's length) | 0.98 MB |
| AAC 96 kb/s | 0.036 | 21.6 s | 0.74 MB |
| MP2 192 kb/s | 0.040 | 3.5 s (`mp2fixed`: the same) | 1.45 MB |
| MP2 128 kb/s | 0.040 | 3.4 s | 0.97 MB |

AAC and MP2 cost the same to decode (about 4 % of a core), so
re-encoding the sound saves nothing at playback and costs encode time
and a generation of quality: **the audio stream is copied**, and
re-encoded (to MP2, 6 times faster to encode than AAC) only when the
container cannot take it (AAC into `.mpg` or `.avi`, Opus or Vorbis into
`.mp4`).

## 6. Encoding on the board

One core (CPU 0), `nice 19`, `ionice -c3`, one thread everywhere, the
output on the SD card; x real time (30 s clips):

| Source | MPEG-2 q4 | MPEG-2 q5 | MPEG-2 q6 | MPEG-4 q4 | MPEG-4 q6 | x264 ultrafast | x264 superfast | x264 veryfast |
|---|---|---|---|---|---|---|---|---|
| `480a` 640x480 | 0.56 (53.6 s) | 0.57 | 0.58 | 0.55 | 0.57 | 0.69 | 0.49 | 0.37 |
| `480b` 640x480 | 0.37 (81.8 s) | 0.39 | - | 0.38 | 0.41 | 0.47 | 0.33 | - |
| `618` | 0.53 (56.4 s) | 0.56 | - | 0.54 | 0.56 | 0.64 | 0.38 | - |
| `720` kept | 0.23 (131.7 s) | 0.24 | 0.24 | 0.22 | 0.21 | 0.23 | 0.13 | 0.10 |
| `1080` to 960x540 | 0.11 (263.2 s) | 0.12 (245.6 s) | 0.12 | 0.12 | 0.12 | 0.12 | 0.10 | 0.08 |

Also on `480a`: MPEG-4 q8 0.58, MPEG-4 with B-frames 0.41, MPEG-4 with
`mbd rd` + trellis 0.24.

60 s clips (`SCHED_IDLE` instead of `nice 19`, the same on an otherwise
idle CPU 0), with the encoder's peak memory:

| Source (60 s) | MPEG-2 q4 | MPEG-4 q4 | x264 superfast |
|---|---|---|---|
| `480a` 640x480 | 107.9 s (0.56x), peak 14.9 MB, output 13.2 MB (4.9x) | 108.8 s (0.55x), 15.0 MB, 10.9 MB (4.0x) | 120.2 s (0.50x), 30.0 MB, 7.3 MB (2.7x) |
| `720` kept | 265.1 s (0.23x), 30.0 MB, 18.0 MB (1.8x) | 273.3 s (0.22x), 29.6 MB, 14.8 MB (1.5x) | - |
| `1080` to 960x540 | 500.6 s (0.12x), 39.9 MB, 19.3 MB (1.05x) | 500.5 s (0.12x), 39.8 MB, 15.3 MB (0.83x) | - |

The 60 s times are twice the 30 s ones: the cost is linear in the
length. The peak memory is the CLI's whole resident set (libavfilter,
its frame queues and the CLI's threads included); the worker's own
would be lower.

Where the time goes: the H.264 source is decoded with its loop filter on
one thread (`480a`: 12.5 s of the 54 s, `720`: 41 s of 132 s, `1080`:
94 s of 263 s); the rest is the scaling (1080p) and FFmpeg's MPEG
encoder, which has little ARM assembly. x264 ultrafast encodes fastest
at 640x480, but its output decodes at H.264's cost.

## 7. Impact of a background encode

### CPU and the UI

Main runs on CPU 1 only (see Method), so an encode pinned to CPU 0
competes with no CPU time of Main's while a game runs; what both share
is the memory (the L2 cache, the DDR3, which the FPGA core's scaler
also uses) and the SD card. For the UI, a UI-like loop
(`framebench`: wakes every 16.7 ms on an absolute deadline and copies
two 960x540x4 buffers, about 5.7 ms of work) ran 20 s alone and with a
1080p encode:

| Encoder | Frames over 16.7 ms | Wake-up lateness p95 / p99 / max | Work p50 / p95 / p99 |
|---|---|---|---|
| none | 0 of 1199 | 0.12 / 0.13 / 1.9 ms | 5.7 / 5.8 / 6.9 ms |
| CPU 0, `nice 19`, `ionice -c3` | 1 | 1.4 / 2.0 / 7.2 ms | 5.7 / 10.0 / 10.3 ms |
| CPU 0, `nice 19`, no ionice | 1 | 1.4 / 1.8 / 3.0 ms | 9.2 / 10.4 / 11.3 ms |
| CPU 0, **`SCHED_IDLE`**, `ionice -c3` | 0 | 0.13 / 0.16 / 1.4 ms | 5.7 / 6.0 / 7.6 ms |

With `nice 19` the loop's work time doubles at p95: the scheduler wakes
it on CPU 1, where it shares the core with Main (both nice 0). With
`SCHED_IDLE` the kernel counts CPU 0 as idle when it places a waking
task, which then preempts the encoder at once: the loop runs as fast as
alone. **The encoder is pinned to CPU 0 with `SCHED_IDLE`**, not just
niced.

The real UI, with the perf-stats build and the sweep's 1080p run script
(software renderer on the menu core, the sweep home; one run each),
alone and with a 1080p encode on CPU 0 (frames per second of each
phase, render time p50):

| Theme, phase | Alone | `SCHED_IDLE` encode | `nice 19` encode |
|---|---|---|---|
| Hypermax-Plus-PixN, still system view (its 1080p H.264 video playing) | 11.9 fps, 70 ms; the process 1.49 cores | 12.3 fps, 68 ms; 1.46 cores | **9.4 fps, 97 ms; 1.09 cores** |
| Hypermax-Plus-PixN, carousel | 11.6 fps, 69 ms | 11.5 fps, 71 ms | **7.7 fps, 114 ms** |
| Hypermax-Plus-PixN, entering a game list | 5.1 fps, 170 ms | 3.5 fps, 279 ms | 4.4 fps, 197 ms |
| Hypermax-Plus-PixN, list scrolling | 6.5 fps, 159 ms | 6.4 fps, 164 ms | 5.9 fps, 164 ms |
| carbon, still system view (no video) | no frame drawn, 0.02 core | the same | the same |
| carbon, carousel | 18.7 fps, 31 ms | 13.9 fps, 37 ms | 19.5 fps, 35 ms |
| carbon, list scrolling | 10.6 fps, 21 ms | 10.1 fps, 25 ms | 10.0 fps, 28 ms |

* With the original 1080p video playing, Hypermax's still view already
  takes both cores (1.49 cores for the process, CPU 0 98 % busy): a
  `nice 19` encoder takes 0.4 core from it (-21 % frames), a
  `SCHED_IDLE` one nothing.
* In motion either encoder costs some frames now and then (up to -31 %
  in one phase, within the runs' noise in others): what the CPU
  priority cannot protect is the memory bandwidth and the shared 512 KB
  L2 cache that the software renderer and the encoder both use. Hence
  the design stops the worker while the UI is in use, rather than
  relying on its priority.
* While MiSTerStation shows its UI, Main used only 20 to 50 % of CPU 1
  (100 % with no MiSTerStation running, on the menu core); with a game
  core Main's loop runs as on the menu (not measured with a core).

### SD reads of a running core

Main reads a PSX CD image one 2352-byte sector at a time, synchronously
in its loop, as the core asks[^main-psx] (Saturn alike). `sdread` read a
300 MB game file on the SD card in two ways: as fast as possible with
`O_DIRECT` (128 KiB reads), and paced like a 2x CD-ROM (150 sectors of
2352 bytes a second, buffered, the file's pages evicted first so that
readahead works as for Main):

| What else runs | O_DIRECT | CD-paced reads p50 / p99 / p99.9 / max | Reads later than a sector (6.7 ms) |
|---|---|---|---|
| nothing | 20.1 MB/s | 0.01 / 0.61 / 0.74 / 1.3 ms | 0 of 3001 |
| 1080p encode, `nice 19`, `ionice -c3` | 19.2 MB/s | 0.03 / 0.73 / 2.2 / 2.5 ms | 0 |
| 1080p encode, `SCHED_IDLE`, `ionice -c3` | 19.0 MB/s | 0.03 / 0.74 / 0.82 / 1.4 ms | 0 |
| 1080p encode, `nice 19`, no ionice | 18.9 MB/s | 0.03 / 2.0 / 2.7 / 3.0 ms | 0 |
| 20 MB files written (`dd bs=1M conv=fsync`) | - | 0.01 / 0.64 / 39 / 48 ms | 40 |
| the same with `ionice -c3`, `nice 19` | - | 0.01 / 0.65 / 37 / 46 ms | 48 |
| 10 MB copied in 64 KiB writes 20 ms apart (2.3 MB/s) | - | 0.01 / 0.63 / 1.4 / 6.5 ms | 0 |
| 10 MB copied in 256 KiB writes 50 ms apart (3.6 MB/s) | - | 0.01 / 0.61 / 4.9 / 12.5 ms | 1 |

* **The encode's reads are harmless**: it reads its source at the
  source's bitrate (35 to 300 KB/s); with `ionice -c3` the paced reads
  stay within 0.1 ms of the idle case.
* **Writes are the danger**: while a large write is in the card, reads
  wait up to 48 ms, and `ionice` does not help (the write is already in
  the card). A synchronous sector read 40 ms late stalls Main's loop:
  CD audio or an FMV could stutter. The finished file is therefore
  written in **small paced writes** (64 KiB, 20 ms apart: 10 MB in
  4.4 s, no read later than 6.5 ms), never with `cp` or a rename from
  another file system. The encode itself writes 0.1 to 0.3 MB/s in
  32 KiB pieces (included in the encode rows), but FFmpeg's
  `+faststart` rewrites the whole file at the end: the worker encodes
  into RAM (section 9).
* `/media/fat` is mounted `sync,dirsync`[^board]: each write is
  synchronous, so the pacing really spaces the card's writes.

### I/O priorities on the MiSTer's kernel

* The SD card (`mmcblk0`) uses **mq-deadline** (`kyber` is the other
  choice; BFQ is not built). Since Linux 5.14 mq-deadline keeps one
  queue per I/O priority class (real time, best effort, idle) and
  serves the idle class only when nothing else waits, an idle request
  waiting at most `prio_aging_expire` (10 s on the board)[^mq-deadline].
  It works for reads (p99.9 2.7 ms without `ionice -c3`, 0.8 ms with
  it).
* `ionice`, `chrt` and `taskset` (util-linux) are on the image and
  `ioprio_set(2)` works; there is no cgroup I/O controller
  (`CONFIG_BLK_CGROUP` unset) and no `SCHED_AUTOGROUP`.
* USB drives (`sd*`) get the same schedulers (none was plugged to
  check).
* Priorities do not order the card's own work: a write in flight still
  delays reads (above).

## 8. Totals for the owner's library

The 157 videos (5,218 s, 243.5 MB) keep their size. Sizes from the PC
(the same encoders, within 4 % of the board), times from the board's
speeds (0.53 to 0.56x for typical videos, 0.37x for the busiest; the
verification decode 0.18 to 0.34 s per second of video):

| Setting | Output | Change | Encoding on CPU 0 | Verification | Total |
|---|---|---|---|---|---|
| MPEG-2 q4 | 976 MB | +733 MB (4.0x) | about 2.7 h | about 16 min | about 3 h, with 7 min of paced writing and the read-back |
| MPEG-2 q5 | 801 MB | +557 MB (3.3x) | about 2.7 h | about 16 min | about 3 h |
| MPEG-2 q6 | 694 MB | +450 MB (2.8x) | about 2.7 h | about 15 min | about 3 h |
| MPEG-4 q4 | 826 MB | +582 MB (3.4x) | about 2.7 h | about 17 min | about 3 h |
| MPEG-4 q6 | 595 MB | +352 MB (2.4x) | about 2.7 h | about 17 min | about 3 h |

The encode time is estimated per file from its bitrate between the
measured 0.56x (354 kb/s) and 0.37x (951 kb/s): 9,800 s in all; the
quantizer changes it by a few per cent only (section 6).

The space change is small against the card (219 GB free). In idle
time that is a few game sessions.

A 1080p library costs about 9 s of encoding per second of video
(0.11x): a 30 s 1080p theme video about 4.4 min, a hundred of them about
7.3 hours; 720p about 4.3 s per second of video.

## 9. Design sketch

### Format

* **Video**: MPEG-2 (`mpeg2video`) at a constant quantizer (q5: MPEG-4
  q4's size and quality), one key frame every 10 s (`gop_size` 300 at
  30 fps: a theme's loop restarts at 0 and seeks nowhere else), no
  B-frames, `yuv420p`; a 1080p source halved each way with bicubic
  scaling, every other size kept (what to do above 1080p or between
  720p and 1080p: section 10).
* **Audio**: copied; MP2 192 kb/s where the container refuses the
  source's codec.
* **Container**: the one the extension names (section 3).
* **Build**: the shipped armv7 FFmpeg has no encoder and no muxer at
  all (`--disable-everything`, then decoders, demuxers and parsers
  only[^build-ffmpeg]; its `libavcodec.a` defines no `ff_*_encoder`).
  It gains `--enable-encoder=mpeg2video,mp2` (or
  `mpeg4`) and `--enable-muxer=mp4,mov,matroska,avi,mpeg`, nothing
  else: libswscale is there already, libavfilter is not needed (the
  worker scales with libswscale). In the study's build the MPEG-4
  encoder's objects are about 215 KB of code (the MPEG-2 encoder adds
  35 KB to the shared MPEG encoder), the mov muxer 165 KB, matroska
  40 KB, avi 15 KB: about 0.4 MB more in the binary, pages read from
  the card only when the option runs.

### The worker

* A **separate process**: MiSTerStation runs itself again
  (`/proc/self/exe` with a worker argument), so a codec's crash or
  out-of-memory on a broken file never takes the frontend down, and all
  its memory goes back to the system when it ends. It pins itself to
  CPU 0 (`sched_setaffinity`), sets `SCHED_IDLE` and the idle I/O class
  (`ioprio_set`), and takes one path at a time from its standard input,
  reporting each result on its standard output. `SCHED_IDLE` and
  `ioprio_set` need one small wrapper (a `libc::syscall` where rustix
  has no API) on the unsafe allow list, or the `chrt` / `ionice` /
  `taskset` binaries of MiSTer Linux at the spawn.
* Per file: open the source; skip it if it is done (below); decode (one
  thread, loop filter on), scale (1080p), encode and mux into a file in
  `/tmp` (tmpfs, RAM: 245 MB; the output of a 60 s video is 5 to 50 MB,
  a cap skips and logs a file whose output would pass it), `+faststart`
  done there; verify; copy; replace.

### When it runs: idle detection

* **A core running**: in MiSTer mode the frontend sleeps in the
  launcher's wait, on an inotify of `/tmp/CORENAME`, from the launch
  until `CORENAME` reads `MENU` again[^launcher]. The worker is resumed
  right after `load_core` and stopped as soon as the inotify event says
  `MENU`, before the frontend takes the framebuffer back: the same
  descriptor and wake-up as today, no polling.
* **The screensaver**: resumed when a screensaver starts that draws
  nothing or almost nothing (`dim`, `black`), stopped at the first
  input. The video screensaver plays videos and the slideshow loads
  images: not idle time.
* **ES-replacement mode**: the same while `<command>` runs (the frontend
  blocks in `runSystemCommand`).
* Never while the UI is in use, never at startup.

### Pausing and resuming

* `SIGSTOP` / `SIGCONT` to the worker: immediate, nothing lost; a
  stopped worker keeps its memory (decoder, encoder, scaler and the
  output so far in `/tmp`: 15 to 40 MB plus the output). Or the worker reads a pipe
  between frames and drops the current file on "pause" (no memory kept;
  up to 4.4 min of 1080p work redone). Section 10.
* The copy to the card (a few seconds) is not stopped in the middle: a
  stop waits for the end of the copy and the rename.
* Quitting, shutdown, reboot: `SIGKILL`; the RAM file goes with the
  worker, a temporary file on the card is handled by the next run
  (below).

### The atomic replace on exFAT and FAT32

`rename(2)` over an existing file is not one write on these file
systems:

* **exFAT** (the owner's card): `__exfat_rename` first renames the
  source's directory entries (in place when the new name needs no more
  entries, as here: the temporary name is the longer), then removes the
  target's entries[^exfat-rename]. A power loss between the two leaves
  two entries with the same name, each with its own clusters.
* **FAT32** (some USB drives): `vfat_rename` points the target's entry
  at the source's clusters, then removes the source's
  entries[^vfat-rename]. A power loss between the two leaves two
  entries sharing one cluster chain: deleting the leftover temporary
  file would free the target's clusters.

So the replace goes in steps that each leave a known state, the
temporary file next to the target (same directory), named
`<name>.mstmp` (longer than `<name>`):

1. write `<name>.mstmp` in paced writes and `fsync` it (the `sync`
   mount already makes the writes synchronous; USB drives are not
   mounted `sync`);
2. read it back with `O_DIRECT` and compare its hash with the RAM
   copy's (the card's data, not the page cache);
3. `unlink(<name>)`, `rename(<name>.mstmp, <name>)`, `fsync` of the
   directory (`dirsync` already orders the two on `/media/fat`).

Recovery, at the start of each run of the worker only (free when off),
for each `<name>.mstmp` next to a file it handles:

* `<name>` missing: the power went between the unlink and the rename;
  the temporary file was verified before the unlink: rename it;
* `<name>` present and not done: the temporary file is incomplete or
  unverified: delete it;
* `<name>` present and done (FAT32 only, the rename cut between its two
  writes): the temporary file may share the target's clusters, so it is
  not deleted: compared with `FIBMAP` (same first block: an alias, left
  for `fsck.vfat` and logged).

Between the unlink and the rename a power loss shows a missing video
until the next run; the window is two synchronous directory writes, a
few milliseconds.

### Marking a file as done without an index

A file is done when its first video stream is in the target codec and
its size follows the rule. The check reads the container's header only
(`avformat_open_input`, no `find_stream_info`): for an MP4 written with
`+faststart` the index is at the start, a few KB; an original whose
index is at the end costs one more seek. A video already cheap at its
size (an MPEG-2 or MPEG-4 Part 2 snap) counts as done: nothing to gain.
The `encoder` tag (`MiSTerStation`) can carry a rule version if the
settings change later. Within a session the worker keeps the paths it
checked in memory (a few KB); each pass re-checks the others.

The work list is what MiSTerStation plays: the `<video>` of every
loaded game (from the game data in memory, no extra read of the
gamelists) and the active theme's videos (the paths its views name and
the video files under its folder); the screensaver plays game videos,
already in the list.

### Verification of each file

Before the copy the worker decodes the whole new file from RAM (video
and audio, `AV_EF_EXPLODE`: a damaged packet is an error) and checks: no
decode error; the frame count within 1 % and the duration within 0.2 s
of the source's; the size the rule asks for; an audio stream when the
source had one, of the same duration within 0.2 s. Cost: one decode on
CPU 0, 0.18 to 0.34 s per second of video at 640x480 (about 6 s for a
30 s video). A file that fails stays as it is, is logged and is not
tried again in the session.

### The setting

In SYSTEM SETTINGS > STORAGE (the MiSTer system menus, MiSTer mode
only), off by default, `<bool name="OptimizeVideos" value="false" />`
in `es_settings.cfg`:

| Text | English | French |
|---|---|---|
| Switch | `OPTIMIZE VIDEOS FOR THIS SYSTEM` | `OPTIMISER LES VIDÉOS POUR CE SYSTÈME` |
| Help | `Re-encodes the game and theme videos in place, in a format this system plays with less CPU, while a game runs or the screensaver is on. The original files are replaced and not kept.` | `Réencode les vidéos des jeux et des thèmes à leur place, dans un format que ce système lit avec moins de processeur, pendant qu'un jeu tourne ou que l'écran de veille est actif. Les fichiers d'origine sont remplacés et ne sont pas conservés.` |
| Confirmation when turned on | `THE ORIGINAL VIDEOS WILL BE REPLACED. CONTINUE?` (the catalog's YES / NO) | `LES VIDÉOS D'ORIGINE SERONT REMPLACÉES. CONTINUER ?` |
| Status row (screen open) | `VIDEOS OPTIMIZED: 37 / 157` | `VIDÉOS OPTIMISÉES : 37 / 157` |

The status comes from the worker's last report (no scan to show it).
Turning the switch off stops the worker at once (`SIGKILL`: nothing is
half replaced on the card, see above).

### Free when off

Off (the default): no worker, no scan, no file check, no extra code page
touched, no thread, no timer; one bool read when a game starts and when
the screensaver starts. On, while the UI is in use: nothing either. The
worker exists only during a game or a dark screensaver, and ends when
everything is done; it starts again only when there may be new work (a
game list loaded or a theme changed since its last pass).

### Costs (from the measurements)

| What | Cost |
|---|---|
| Off | one bool read per game launch and per screensaver start |
| A 640x480 video, 30 s | about 55 s of CPU 0 at `SCHED_IDLE` (82 s when busy), 15 MB of memory, 5 to 25 MB in `/tmp`, one sequential read of the source, about 6 s of verification, the output written at 2.3 MB/s in 64 KiB pieces and read back once |
| A 1080p video to 960x540, 30 s | about 4.4 min of CPU 0, the rest alike |
| A running game | Main's CPU 1 untouched; SD reads within 0.1 ms of idle at p99.9 during the encode, at most 6.5 ms during the paced copy; the shared DDR3 and L2 cache not measured with a core (board test 2) |
| The UI after a game | the worker stopped before the frontend takes the framebuffer back |
| Playback afterwards | 45 to 86 % less decode CPU (section 2); the conversion unchanged until the FPGA buffers take 960x540 |
| Air-gapped | nothing fetched: the encoders are in the binary |

## 10. Decisions left for the owner

1. **Codec**: MPEG-2 (cheapest to decode; an MP4 holding MPEG-2 is
   valid but less common outside FFmpeg and VLC) or MPEG-4 Part 2 (8 to
   22 % dearer to decode at the same size, the classic MP4 pairing,
   `.m4v` allowed). Recommended: MPEG-2.
2. **Quantizer**: q5 (recommended: 38 to 46 dB, the library 3.3 times
   its size, 801 MB), q4 (40 to 47 dB, 4.0 times, 976 MB, 4 to 10 %
   dearer to decode) or q6 (37 to 45 dB, 2.8 times, 694 MB, 4 to 5 %
   cheaper).
3. **Sizes between 720p and 1080p, and above 1080p**: halve only 1080p
   (the decision's words) or halve anything over 1280x720 (a 1600x900
   video would otherwise stay at 1.40 Mpixel); and a 4K video: halve
   twice (960x540) or once.
4. **720p kept at its size** costs 0.41 core to decode in MPEG-2 and
   does not fit the FPGA layer's buffers: keep (the decision), or let
   lowres decode it at 640x360 when the box is small.
5. **The FPGA layer's buffers**: grow them to 768 KiB (8 x 768 KiB =
   6 MiB of the 8.27 MiB free region) so a 960x540 picture is copied as
   it is (otherwise libswscale adds 0.52 core per 960x540 video, more
   than the decode).
6. **`.webm`, `.flv`, `.ogv`**: Matroska content under the old name
   (plays with FFmpeg and libVLC, mislabelled for other tools) or skip
   these files.
7. **Pausing**: `SIGSTOP` (resumes mid-file, keeps 15 to 40 MB plus the
   output so far while the UI runs) or drop the file in progress (no
   memory kept, the work redone: up to 8 min for a 60 s 1080p video).
8. **lowres for small boxes**: on by default for MPEG-1/2 and MPEG-4
   Part 2 when the box is at most half the coded size each way (no
   visible loss, 23 to 38 % less decode), or not at all.
9. **FAT32 drives**: handle the cross-linked leftover with `FIBMAP` as
   above, or re-encode only on exFAT volumes.

## 11. Board tests for the implementation

1. Off: `strace -f -c` of a launch and of a screensaver start: one
   setting read, no new open, stat, thread or process.
2. On, the NeoGeo theme: a PSX game (CHD, CD audio) for 30 min while
   the worker runs; no CD audio dropout, Main's loop latency (sector
   reads under 7 ms), the worker stopped within one inotify wake-up of
   `MENU`. The same with cores heavy on the DDR3 (N64, ao486, Saturn):
   no glitch from the encoder's memory traffic, Main's CPU 1 load the
   same with and without the worker.
3. Power cut during each step of the replace (a relay on the supply,
   or `echo b > /proc/sysrq-trigger` at each step), then a boot: no
   lost video, the recovery rules applied, `fsck.exfat` clean.
4. A file that does not decode (truncated, unsupported codec): left as
   is, logged, not retried.
5. The NeoGeo system view before and after: the video thread's CPU
   (`/proc/<pid>/task/*/stat`), underruns, the frame log.
6. A 1080p theme video in the FPGA layer after the buffers grow:
   copied without libswscale.

[^decisions]: Owner's decisions
[^fpga]: MiSTerStation menu core notes, the video layer
[^decoder]: MiSTerStation core::video::decoder
[^launcher]: MiSTerStation mister::launcher
[^build-ffmpeg]: MiSTerStation scripts/build-ffmpeg.sh
[^ffmpeg]: FFmpeg 9.0.2
[^x264]: x264
[^main-psx]: Main_MiSTer support/psx/psx.cpp
[^main-affinity]: Main_MiSTer main.cpp
[^exfat-rename]: Linux 6.18 fs/exfat/namei.c
[^vfat-rename]: Linux 6.18 fs/fat/namei_vfat.c
[^mq-deadline]: Linux 6.18 block/mq-deadline.c
[^board]: The owner's DE10-Nano, measurements of 2026-11-28
