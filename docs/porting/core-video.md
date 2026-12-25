---
type: Porting Notes
title: Video (VideoComponent, VLC, omxplayer and FFmpeg players)
description: "How MiSTerStation plays videos: ES's component with its libVLC and omxplayer players, and the FFmpeg player used on the MiSTer and the Raspberry Pi."
tags: [porting, es-core, video, vlc, omxplayer, ffmpeg, mister]
status: draft
sources:
  - { id: es-video, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/VideoComponent.cpp, title: VideoComponent.cpp }
  - { id: es-video-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/VideoComponent.h, title: VideoComponent.h }
  - { id: es-vlc, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/VideoVlcComponent.cpp, title: VideoVlcComponent.cpp }
  - { id: es-vlc-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/VideoVlcComponent.h, title: VideoVlcComponent.h }
  - { id: es-omx, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/VideoPlayerComponent.cpp, title: VideoPlayerComponent.cpp }
  - { id: es-video-view, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/VideoGameListView.cpp, title: VideoGameListView.cpp }
  - { id: es-grid-view, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/GridGameListView.cpp, title: GridGameListView.cpp }
  - { id: es-screensaver, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemScreenSaver.cpp, title: SystemScreenSaver.cpp }
  - { id: es-theme, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/ThemeData.cpp, title: ThemeData.cpp }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp, title: Settings.cpp }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: ffmpeg, resource: https://ffmpeg.org/releases/ffmpeg-9.0.3.tar.xz, title: FFmpeg 9.0.3 }
  - { id: vlc-subtitles, resource: https://code.videolan.org/videolan/vlc/-/blob/3.0.x/src/input/subtitles.c, title: "libVLC 3.0 subtitles_Detect (src/input/subtitles.c)" }
  - { id: vlc-input, resource: https://code.videolan.org/videolan/vlc/-/blob/3.0.x/src/input/input.c, title: "libVLC 3.0 LoadSlaves (src/input/input.c)" }
  - { id: vlc-subsdec, resource: https://code.videolan.org/videolan/vlc/-/blob/3.0.x/modules/codec/subsdec.c, title: "libVLC 3.0 text subtitle decoder (modules/codec/subsdec.c)" }
  - { id: batocera-splash, resource: https://github.com/batocera-linux/batocera.linux/blob/master/package/batocera/core/batocera-splash/batocera-splash.mk, title: "Batocera batocera-splash package (splash.srt)" }
---

# Video

ES plays game videos with `VideoComponent`, an abstract component with one
player per platform: `VideoVlcComponent` (libVLC), and
`VideoPlayerComponent` (the omxplayer process) on old Raspberry Pi
builds[^es-video-h]. MiSTerStation has both, and adds a player built on
FFmpeg for the machines where libVLC is not an option, the DE10-Nano first.

## Module map

| ES | Rust | Feature |
|---|---|---|
| `VideoComponent` | `core/components/video_component.rs` | always |
| `VideoVlcComponent` | `core/components/video_vlc_component.rs` | libVLC part: `vlc` |
| `VideoPlayerComponent` | `core/components/video_player_component.rs` | `omxplayer` |
| `#ifdef _OMX_` where ES creates a video | `core/video/mod.rs`, `create_video_component` | always |
| none | `core/video/{ffmpeg,decoder,pacing,audio_out,subtitles,ffmpeg_sys}.rs`, `ffmpeg_shim.c` | `ffmpeg` |

ES's virtual methods are the trait `VideoPlayer`, its shared state and code
`VideoBase`. A view holds a `VideoComponent`: a `VideoBase` and a boxed
player.

| Feature | Links | Use |
|---|---|---|
| `vlc` | the system's libVLC | an ES replacement on a PC |
| `ffmpeg` | the system's FFmpeg, or a static one | MiSTer, Raspberry Pi, Batocera |
| `omxplayer` | nothing: runs `/usr/bin/omxplayer.bin` | old Raspberry Pi systems |

With both `vlc` and `ffmpeg`, VLC plays. With neither, `NullPlayer` never
opens a file and the component shows its snapshot where the theme shows one
in place of a video; a theme that shows none gets nothing, as ES does for a
game without a video. `--video` then returns at once.

What Batocera adds (pause under a menu, the end of the video, picture
effects, `OptimizeVideo`) is in the
[screensaver and video notes](batocera-screensaver-video.md), the videos
placed by themes in the
[theme rendering notes](batocera-theme-rendering.md), "Video extras".

# The FFmpeg player

`VideoFfmpegComponent` behaves like `VideoVlcComponent`: the file is opened
in the background, the video fades in from black, loops, follows the mute
settings and pauses the power saver. The size, mute and drawing code is
shared with the VLC component.

* **One decoder thread per video** (`decoder::Session`) opens the file,
  decodes with two libavcodec threads and keeps at most 3 pictures ready.
  Buffers are recycled: nothing is allocated per picture once it plays. The
  thread sleeps when it has nothing to do, during a start delay or a pause
  for example.
* **Pictures are converted at the size they are drawn at**, never above the
  video's own. A resized 4:2:0 picture is scaled first, then converted to
  RGB: libswscale's single pass takes 26.9 ms on the DE10-Nano for a 640x480
  picture shown at 467x368, the two passes 17.4 ms, for colors a few levels
  apart.
* **The UI thread does not copy pictures.** A picture is made in the
  texture's own format and swapped with the texture's buffer
  (`Texture::swap_argb`); a copy took 7 to 10 ms at that size.
* **Late pictures are dropped before they are converted** when they are more
  than 40 ms late, at most 4 in a row. A slow CPU loses pictures, not sync.
* **A loop seeks to the start** instead of opening the file again.
* On ARM the scaler is the fast bilinear one and H.264's deblocking filter is
  skipped, to keep small videos in real time.
* `ffmpeg_shim.c` hides FFmpeg's structures behind a few C functions, so the
  Rust code does not depend on their layout, which changes between major
  versions.

## Audio and picture sync

The picture follows the sound as it is heard. Starting both together and
letting each run on its own clock was tried: the sound came 146 to 188 ms
late on a Raspberry Pi 4, because an output holds up to two chunks before
they are heard.

* Each output says when the chunk it is asking for will be heard
  (`audio::chunk_play_time`, see the [audio notes](core-audio.md)). The
  sound's ring (`AudioRing`) derives a clock from it, and the picture's clock
  (`pacing.rs`) follows: at once when more than 100 ms off, by a quarter of
  the difference otherwise.
* The first picture waits for its sound, at most 500 ms. After a pause the
  sound joins the picture.
* A picture is taken one UI frame early, since it is seen a frame later.
* Sound that arrives too late is dropped and replaced by silence. Gaps and
  overlaps of more than 40 ms in the file's timestamps are filled or cut;
  beyond 2 s the timeline jumps.
* When its pictures are ready, the decoder reads ahead for the sound, up to
  half a second.
* If nothing drains the ring for 500 ms, or its output cannot be opened
  again, the video goes on without its sound rather than freezing.

Measured on a Raspberry Pi 4 between a flash and a beep of the same frame,
the sound is 2 to 5 ms from the picture on average, 13 ms at most, with the
framebuffer or GLES, with or without music. With MiSTer's output emulated on
that board the offset is 14 ms.

The sound is mixed with the music and the UI's sounds by `AudioManager`'s
own device (`audio_manager::attach_source`), or by the native output's writer
thread on a build without SDL.

## Subtitles

libVLC draws them itself. The FFmpeg player parses SubRip files
(`subtitles.rs`) and draws white text with a black outline, centered at the
bottom, at libVLC's default size.

* First the file ES writes for the screensaver (`writeSubtitle`), then the
  one beside the video, which libVLC loads by itself[^vlc-input].
* **Beside a video, only `<name>.srt` is tried**: one `open` per video.
  libVLC lists the folder and four subfolders and accepts near names; doing
  that for each game of a folder with thousands of files is too slow on an SD
  card, for files scrapers do not write.
* **The boot video (`--video`) gets libVLC's whole search**[^vlc-subtitles],
  because Batocera puts its version in `splash.srt` beside
  `splash.mp4`[^batocera-splash].
* Text is UTF-8 or UTF-16, else Windows-1252, as libVLC
  decodes[^vlc-subsdec]. Tags are removed.
* Only a regular file of at most 4 MiB is read: a pipe would block the
  thread, and `/dev/zero` fill the memory.

## On a MiSTer

* **The FPGA's video layer.** With MiSTerStation's menu core, a video drawn
  as an upright rectangle is not converted at all: its planes are copied to
  the core, which converts, scales and shows them under a hole in the UI.
  Once this is steady the decoder thread shows the pictures itself, each at
  its time, so slow frames elsewhere cost none. See the
  [compositor notes](mister-fpga.md).
* **During a full-screen motion** drawn at half the size, a video the layer
  cannot take (turned, or with effects) is converted at half its size too: a
  quarter of the bytes to convert, copy and send to the core. A picture or
  two may still have the other size when the motion starts or ends.

# Static FFmpeg

`scripts/build-ffmpeg.sh <target>` builds FFmpeg[^ffmpeg] (an archive pinned
by its checksum) as static libraries in `target/ffmpeg/<target>`, where
`build.rs` looks for it (`FFMPEG_DIR` overrides). It is static because the
MiSTer has no FFmpeg and the versions of Batocera and Raspberry Pi OS differ.

* `armv7-unknown-linux-musleabihf` for the DE10-Nano, with NEON.
* `aarch64-unknown-linux-gnu` for a Raspberry Pi 3, 4 or 5 and Batocera on
  them: glibc 2.17, no crypto extensions, which these boards lack.

Only what game videos use is enabled: the demuxers mp4, matroska/webm, avi,
flv, mpeg, ogg; the decoders h264, hevc, mpeg4, msmpeg4, mpeg1/2, vp8, vp9,
theora, aac, mp3, mp2, ac3, vorbis, opus, pcm, adpcm; local files, no
network. It adds 5.6 MiB to the aarch64 binary. `--disable-iconv` keeps out
musl's `iconv`, which has a known flaw and which no video needs. zig needs
two workarounds, explained in the script: the CPU is given by the compiler
wrapper, not by `--cpu`, and `sysctl` is turned off.

# Costs

* **DE10-Nano**, a 640x480 MPEG-2 video, one thread, per picture: 4.4 ms to
  decode, 8.4 ms to convert at its own size. H.264 costs far more: the player
  drops pictures at 640x480 and HD is not practical. Hence the
  [video conversion guide](../video-conversion.md).
* **Without the FPGA's layer** at 1920x1080, a theme whose system view plays
  a video in a 912x672 box takes 150 % of a core (of two) and shows 20 frames
  a second; its game list with a video, 144 % and 29. With snapshots only:
  4.5 % and 7 %.
* **Memory** per video: 5 pictures at the size drawn, the texture, the
  decoder's own frames (about 20 for H.264) and 384 KiB of sound. About 4 MiB
  for a 320x240 video, 12 to 15 MiB for 640x480.
* A build with the `perf-stats` feature logs a `perf-video` line each second
  while a video plays: pictures decoded, dropped, converted and shown, the
  threads' times and how late the pictures were.

# Deliberate differences

| ES | Here | Why |
|---|---|---|
| the VLC texture is made again at each frame | one texture, updated only when libVLC gives a new picture | nothing to allocate, and an unchanged frame costs nothing |
| VLC's buffer is read without its lock | read under it | no torn picture |
| omxplayer is started with `fork` and `execve` | `std::process::Command`, same arguments and environment | allocating after `fork` in a program with threads is unsafe |
| libVLC's subtitle renderer | FFmpeg player: ES's default font, no shadow, bold, italics or colors, `.srt` only | no other text library |

The libVLC objects are owned by safe types in `video_vlc_component/ffi.rs`:
a media keeps the library alive, and a player that is dropped goes to the
cleanup thread, which stops it, releases it, and only then frees the memory
libVLC's threads write into.

# ES bugs fixed

| ES | Fix |
|---|---|
| a media without a video track is never released | released |
| omxplayer's arguments point at destroyed strings | real values |
| omxplayer's process-wide `SIGCHLD` handler takes the exit status of the program's other children, and `stopVideo` may kill a reused process number | no handler: its players are waited for one by one |
| omxplayer: an unknown `ScreenRotate` leaves buffers uninitialized | empty text |
| `writeSubtitle` crashes when the file cannot be created | logged |
| `mFadeIn` is uninitialized until the first start | 0 |
| a null player from libVLC is used | the video is not played |
| a video's stated size can wrap on 32 bits, and libVLC then writes past the buffer | such a video is not played |
| a video's sound uses a second output; without a sound server the device opens once, so either the music or the video stays silent | FFmpeg player: mixed into `AudioManager`'s device. libVLC keeps its own output |

Batocera bug fixed: with `linearSmooth`, pictures are converted at the size
drawn whatever it is, which a theme can make gigabytes. Both players stop at
4096 pixels a side (`video::MAX_SMOOTH_SIDE`) and the renderer enlarges the
rest.

libswscale writes whole vectors, a little past the end of a picture whose
width is not a multiple of theirs: the buffers have 256 spare bytes
(`SWS_TAIL`).

# Quirks kept

| Quirk | Where |
|---|---|
| `applyTheme` passes `properties ^ SIZE`, which *adds* `SIZE` when it was not asked for | `VideoBase::apply_theme` |
| animations and children are not updated in the last 200 ms of a start delay | `VideoBase::update` |
| the snapshot fades out during the start delay, and the deadline moves while the snapshot loads | `update`, `handle_start_delay` |
| destroying any video component deletes the subtitle file | `Drop for VideoComponent` |
| the players draw their children twice | their `render` |
| the fade-in darkens the picture; the component's opacity only reaches the snapshot | `video_vertices` |
| libVLC starts once, with the subtitle file of the first component | `VideoVlcComponent::setup_vlc` |
| muting takes effect at the next loop, unmuting never during a playback | `handle_looping` |

[^es-video-h]: VideoComponent.h[^vlc-input]:
 libVLC 3.0 LoadSlaves (src/input/input.c)[^vlc-subtitles]:
 libVLC 3.0 subtitles_Detect (src/input/subtitles.c)[^batocera-splash]:
 Batocera batocera-splash package (splash.srt)[^vlc-subsdec]:
 libVLC 3.0 text subtitle decoder (modules/codec/subsdec.c)[^ffmpeg]:
 FFmpeg 9.0.3
