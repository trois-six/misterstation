---
type: Porting Notes
title: Video (VideoComponent, VLC, omxplayer and FFmpeg players)
description: How ES's VideoComponent and its VLC and omxplayer players map to MiSTerStation, plus the FFmpeg software player used without libVLC, on MiSTer and on the Raspberry Pi, its static armv7 and aarch64 builds and its performance.
tags: [porting, es-core, video, vlc, omxplayer, ffmpeg, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-11T12:00:00Z }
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
  - { id: libvlc, resource: https://code.videolan.org/videolan/vlc/-/blob/3.0.x/include/vlc/libvlc_media.h, title: libVLC 3 libvlc_media.h }
  - { id: ffmpeg, resource: https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz, title: FFmpeg 9.0.2 }
  - { id: batocera-video, resource: /porting/batocera-screensaver-video.md, title: "Batocera screensaver and video" }
---

# Video: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md).
ES draws game videos with `VideoComponent`, an abstract component whose
players derive from it: `VideoVlcComponent` (libVLC) everywhere and
`VideoPlayerComponent` (the omxplayer process) on Raspberry Pi builds
with `_OMX_`[^es-video-h]. MiSTerStation ports both and adds an FFmpeg
software player for builds without libVLC, the DE10-Nano first.

## Module mapping

| ES | Rust | Feature |
|---|---|---|
| `components/VideoComponent.{h,cpp}` | `src/core/components/video_component.rs` | always |
| `components/VideoVlcComponent.{h,cpp}` | `src/core/components/video_vlc_component.rs` | libVLC part: `vlc` |
| `components/VideoPlayerComponent.{h,cpp}` (`_OMX_`) | `src/core/components/video_player_component.rs` | `omxplayer` |
| `#ifdef _OMX_ ... new Video*Component` at each creation site | `src/core/video/mod.rs` (`create_video_component`) | always |
| `VideoVlcComponent::deinit()` in `main` | `video::deinit()` | always |
| — (new) | `src/core/video/{ffmpeg,decoder,pacing,audio_out,subtitles,ffmpeg_sys}.rs`, `ffmpeg_shim.c` | `ffmpeg` |

## Class structure

ES's virtual functions become a trait:

| ES | Rust |
|---|---|
| `VideoComponent` data members | `VideoBase` (`pub(crate)` fields for the players) |
| `VideoComponent` non-virtual code (`manageState`, `startVideoWithDelay`, `handleStartDelay`, `renderSnapshot`, `applyTheme`, `update`...) | `VideoBase` methods; those that call a virtual take `&mut dyn VideoPlayer` |
| virtual `render`, `setResize`, `setMaxSize`, `startVideo`, `stopVideo`, `handleLooping` | `trait VideoPlayer`, each method gets the `VideoBase` |
| `VideoVlcComponent::render` calling `VideoComponent::render(parentTrans)` | `v.render(self, parent_trans)` inside `VideoPlayer::render` |
| the object views hold (`VideoComponent*`) | `VideoComponent { v: VideoBase, player: Box<dyn VideoPlayer> }`, a `GuiComponent` |
| `new VideoVlcComponent(window, getTitlePath())` | `VideoVlcComponent::new_component(&get_title_path())` (returns a `VideoComponent`) |
| `~VideoVlcComponent` + `~VideoComponent` | `Drop for VideoComponent`: the player's `stop_video`, then the subtitle file removal |

`getTitlePath`, `getTitleFolder` and `writeSubtitle` are free functions
of `video_component.rs`. `SDL_GetTicks` is `video_component::get_ticks`
(a test hook freezes it).

## Public API

* `video::create_video_component(VideoUse::GameList | VideoUse::ScreenSaver)
  -> Rc<RefCell<VideoComponent>>`: the player ES would create there
  (`VideoOmxPlayer` / `ScreenSaverOmxPlayer` with `omxplayer`, else the
  VLC player, else the FFmpeg player, else `NullPlayer`). Views add it as a
  child like ES's `addChild(mVideo)`. Under `_OMX_`, `VideoGameListView`
  also removes the subtitle file first: that stays in the view.
* `VideoComponent`: `set_video`, `set_image`, `set_image_async`,
  `set_default_video`, `set_screensaver_mode`, `set_resize(_v)`,
  `set_max_size(_v)`, `is_playing`, plus every
  `GuiComponent` method (`apply_theme`, `on_show`, `on_hide`,
  `top_window`, `on_screen_saver_activate`, `update`, `render`...).
* `video::deinit()`: called by `es_main` after `window.deinit()`, like
  ES's `VideoVlcComponent::deinit()`[^es-main]. With the FFmpeg player it stops
  the sessions still playing before joining their decoder threads: a
  thread waiting for a free frame never ended, so quitting with a video
  on screen hung (seen on a Batocera Pi cabinet).
* Batocera additions[^batocera-video]: `set_on_video_ended` (the end of
  the file, for the boot video and the screensaver), `set_play_audio`,
  `is_paused`; the trait's `pause_video` / `resume_video` / `is_paused`
  (a video under a menu is paused, not stopped); the `batocera` theme
  properties (`effect`, `loops`, `audio`, `enabled`, `color`,
  `snapshotSource`, `defaultSnapshot`); `video::set_playing_listener`;
  `video::adjust_picture_size` and `OptimizeVideo`.
* `ThemeData::makeExtras` does not create video components in
  ES[^es-theme], so no `"video"` extra factory is registered.

## Feature flags

| Feature | Links | Use |
|---|---|---|
| `vlc` | the system `libvlc.so` (`libvlc-dev`) through a minimal FFI | ES replacement on PCs |
| `omxplayer` | nothing (runs `/usr/bin/omxplayer.bin`); also compiles the renderer's window size and screen offsets (`renderer::get_window_width/height`, `get_screen_offset_x/y`), which only its overlay placement reads | legacy Raspberry Pi systems |
| `ffmpeg` | the system FFmpeg via `pkg-config`, or a static FFmpeg from `FFMPEG_DIR` (see `build.rs`) | builds without libVLC, MiSTer |

With `vlc` and `ffmpeg` both enabled, the VLC player is chosen (the FFmpeg
player is the fallback when VLC is not compiled in). With neither, video
components only show their snapshot.

## FFmpeg player

`VideoFfmpegComponent` is `VideoVlcComponent` with libVLC replaced: same
functions in the same order, same effects on the shared state (asynchronous
parsing polled from `render`, `VlcScreenSaverResolution`, subtitle file
removal outside the screensaver, `PowerSaver::pause`/`resume`,
`setMuteMode`, fade from black, `handleLooping` on end of file). The
`resize`, screensaver scaling, mute condition and quad of the VLC
component are shared functions of `video_vlc_component.rs`, built in every
configuration as ES builds that file.

* A decoder thread per playback (`decoder::Session`) opens the file (the
  parsing step), decodes with libavcodec (2 threads), scales and converts
  with libswscale **at the size the video is drawn at** (never above the
  video's own size), and queues at most 3 pictures. Buffers are
  recycled: no allocation per picture once the queue is full; a size change
  reallocates once. A picture without Batocera's effects is converted to
  the texture's own texels (native-endian `0xAARRGGBB`,
  `AV_PIX_FMT_RGB32`), which `Texture::update_argb` copies without
  reordering a byte; with effects (which work on RGBA bytes) it is
  converted to RGBA as before. On the GPU backends the texture's update
  buffer (a released texture keeps its updates for the upload) is handed
  back after the upload (`Texture::recycle`) and reused by the next
  picture, instead of a new buffer of the whole picture per frame (300 KB
  at 320x240: an `mmap`, a `munmap` and about 75 page faults each); see
  [Performance](#performance).
* Pacing (`pacing.rs`): the UI thread shows the newest queued picture whose
  PTS the clock reached; the clock starts with the first picture and
  restarts at each loop. The decoder skips the conversion of pictures
  already more than 40 ms late (at most 4 in a row), so a slow CPU drops
  pictures instead of drifting.
* Looping: at the end of the file the session reports `Ended`;
  `handle_looping` asks `VideoBase::on_end_reached` (Batocera's `loops`
  and end callback), then re-evaluates `setMuteMode` and restarts it (seek
  to the start, decoders flushed), like VLC's `set_media` + `play`.
* Pause (Batocera, a menu above the video): the session's clock stops,
  the decoder fills its queue and waits, the sound output is released;
  resuming shifts the clock by the pause.
* Audio: when ES would play it (`VideoAudio`, not muted by
  `ScreenSaverVideoMute` in screensaver mode), libswresample converts it
  to stereo S16 at the output's rate (`audio_out::RATE`) into a 2 s ring
  (`audio_out.rs`), mixed in the process with `AudioManager`'s music and
  sounds, where VLC has an output of its own that a sound server mixes:
  * with `sdl`: into `AudioManager`'s device itself
    (`audio_manager::attach_source`), at its 44.1 kHz, after the sounds,
    as `SDL_MixAudio` at full volume (a saturated add). The device opens
    for the video when no sound or song holds it (whatever `EnableSounds`
    says), keeps playing while the video's sound is attached (its
    callback, `AudioManager::stop` and PowerSaver leave it running), and
    pauses then closes as after a sound once the video stops or pauses;
    `deinit` with a video's sound attached (the screensaver's
    `StopMusicOnScreenSaver`) opens it again for the video, as VLC's own
    output played on;
  * otherwise: a device of its own at 48 kHz (`audio::open_audio`), a
    client of the native output (`/dev/MrAudio` on MiSTer, ALSA), whose
    writer thread mixes it with `AudioManager`'s (see the [audio
    notes](core-audio.md), "Output backends").

  It starts with the first picture: on `AudioManager`'s device (4096
  frames, 93 ms per chunk) the first chunk after the start drops the
  sound already due (the time since the start plus one chunk, the one the
  device plays before), so that the sound is not up to two chunks late.
  A playing ring that nothing drained for 500 ms (the music's callback
  stalled on a slow disk, a device lost) drops its oldest samples instead
  of holding the decoder, so the picture goes on. See "ES bugs fixed" for
  why the second SDL device went.
* Subtitles: libVLC draws the `--sub-file` `writeSubtitle` writes; the
  FFmpeg player parses it (`subtitles.rs`) when the playback starts and at
  each loop, and draws the cues in white with a black outline, centered at
  the bottom, 6.25 % of the picture height (VLC's default relative size),
  with ES's default font.
* `ffmpeg_shim.c` hides every FFmpeg structure behind a small C API, so the
  Rust side does not depend on FFmpeg's struct layouts (which change
  between major versions); `build.rs` compiles it with the `cc` crate
  against the FFmpeg headers it finds.

## Static FFmpeg for the DE10-Nano and the Raspberry Pi

`scripts/build-ffmpeg.sh <target>` builds FFmpeg 9.0.2 (tarball pinned by
SHA-256) as static libraries with zig cc into `target/ffmpeg/<target>`,
where `build.rs` finds it by default (or point `FFMPEG_DIR` at another
prefix), then deletes its source tree:

* `armv7-unknown-linux-musleabihf` (DE10-Nano, also
  `scripts/build-ffmpeg-armv7.sh`): `-mcpu=cortex_a9+neon`, NEON assembly
  enabled, ARM mode.
* `aarch64-unknown-linux-gnu` (Raspberry Pi 3/4/5, Batocera on Pi, built
  by `scripts/build-aarch64.sh`): generic ARMv8-A with NEON (LLVM's
  Cortex-A53/A72/A76 models assume the crypto extensions the Pi SoCs
  lack), glibc 2.17 (`GLIBC` to change it, recorded in the prefix's
  `zig-target`). zig's glibc 2.17 stubs still export `sysctl`, so
  configure finds it, but zig has no `<sys/sysctl.h>` (gone since glibc
  2.32): the script sets `HAVE_SYSCTL` to 0 in `config.h`, as FFmpeg only
  calls it on the BSDs. Static rather than the board's libav*, whose
  majors differ (Batocera 43: libavcodec 61 and 58; Raspberry Pi OS
  Bookworm: 59).

Both get the same configure flags apart from the architecture ones.

```sh
scripts/build-ffmpeg-armv7.sh            # ~2 min, needs curl, make, python-zig, llvm-nm
CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
  --target armv7-unknown-linux-musleabihf --no-default-features --features ffmpeg
scripts/test-arm.sh --features ffmpeg    # the decoder tests under qemu-arm
scripts/build-aarch64.sh                 # builds the aarch64 FFmpeg the first time (~4 min)
scripts/test-aarch64.sh --features music,ffmpeg   # under qemu-aarch64
```

Only what scraped snaps use is enabled: demuxers mov/mp4, matroska/webm,
avi, flv, mpeg-ps/ts, ogg; video decoders h264, hevc, mpeg4, msmpeg4,
mpeg1/2, vp8, vp9, theora; audio decoders aac, mp3, mp2, ac3, vorbis,
opus, pcm, adpcm; the file protocol; no network, no filters, no devices.
`--cpu` is not passed to configure: zig reads FFmpeg's `-mcpu=cortex-a9`
as "cortex minus a9"; the CPU is set in the compiler wrapper instead.

## Performance

Measured with the ignored test `decoder::tests::bench_decode`
(`MS_VIDEO_BENCH=clip.mp4 cargo test --release --features ffmpeg
bench_decode -- --ignored --nocapture`): single-threaded decoding,
milliseconds per picture, on an Intel Core Ultra 7 265H (x86-64, shared
with other jobs; best of several runs). The clips are 10 s of `testsrc2`
at 30 fps, H.264 High (x264 `medium`) with 96 kb/s stereo AAC, the usual
shape of scraped snaps.

| Clip | Decode | RGBA, native size | RGBA, half size | Audio (AAC + resample) |
|---|---|---|---|---|
| 320x240 | 0.38 | 0.07 | 0.21 | 0.05 |
| 640x480 | 1.48 | 0.28 | 0.82 | 0.13 |

Conversion without scaling is libswscale's direct YUV to RGB path;
downscaling costs more than converting at the native size, so the player
converts at the drawn size only when it is smaller (which also shrinks the
texture and the renderer's work).

Cortex-A9 estimate (not measured on hardware; qemu timings are not
meaningful): one 800 MHz A9 core runs this NEON-optimized code roughly 25
to 40 times slower than one core of that x86 machine. On the DE10-Nano
that gives, per picture:

* 320x240 H.264: about 10 to 15 ms to decode (less with the deblocking
  filter skipped), 2 to 3 ms to convert, 2 to 4 ms of audio: about half of
  one core at 30 fps, leaving the other core to the UI. Real time.
* 640x480 H.264: about 40 to 60 ms to decode on one thread, 20 to 30 ms
  with libavcodec's 2 threads, plus about 20 ms to downscale for a half
  size view: above the 33 ms budget, so the decoder drops pictures (the
  timing and the sound stay right).

Realistic limits for the DE10-Nano: 320x240 (or smaller) snaps at up to
30 fps play in real time; 640x480 snaps play with dropped pictures; HD
snaps are not practical. Prefer low-resolution snaps on MiSTer
(`VlcScreenSaverResolution` also lowers the screensaver's conversion
size).

The upload of each picture on the UI thread (`bench_video_update` in
the renderer, 320x240, x86 callgrind, runtime pass of 2026-11-09): with
the picture converted to the texture's texels instead of RGBA bytes,
587.8 k -> 119.1 k instructions per frame when the texture holds its
texels (software renderer), 894.5 k -> 148.8 k on the GPU backends
(released texture), where the reused update buffer also removes one
300 KB allocation per frame.

Memory per playing video, at the converted size W x H: 5 RGBA buffers (3
queued, 1 being converted, 1 being uploaded) plus the texture, libavcodec's
reference and threading frames (about 20 YUV frames of the video's size
for H.264 with 2 threads), and the 2 s audio ring (384 KiB). About 4 MiB
for a 320x240 snap, 12 to 15 MiB for 640x480. No allocation per picture
once playing.

Mixing the sound (2026-11-11, estimate): with `sdl`, the ring is added
to `AudioManager`'s chunk on its device thread, one `SDL_MixAudio` at
full volume per sample (multiply, divide by 128, add, clamp: about 6 to
8 cycles scalar on a Cortex-A9) over two contiguous slices, under the
ring's lock once per 93 ms chunk, no allocation. At 48 kHz stereo that
is 96,000 samples, about 0.6 to 0.8 M cycles a second: under 0.1 % of
one 800 MHz core (44.1 kHz on SDL builds: a little less). It replaces a
second SDL device and its thread (and on SDL's side a second conversion
pass). The DE10-Nano (no `sdl`) keeps its 48 kHz client of the native
writer thread, whose saturated sum costs the same order per sample. The
start's drop is one index move.

## Preserved quirks

| Quirk | Where |
|---|---|
| `applyTheme` passes `properties ^ SIZE` to the base, which *adds* `SIZE` when the caller did not ask for it | `VideoBase::apply_theme` |
| `update` returns before `GuiComponent::update` during the last 200 ms of a start delay: animations and children are not updated meanwhile | `VideoBase::update` |
| During a start delay the snapshot fades out (`mFadeIn = diff / FADE_TIME_MS`) and the deadline keeps moving while the snapshot loads asynchronously | `update`, `handle_start_delay` |
| Destroying any video component deletes the subtitle file | `Drop for VideoComponent` |
| The VLC (and FFmpeg) `render` renders the children twice | players' `render` |
| The fade-in darkens the picture (vertex color), it is not an opacity; the component's opacity only reaches the snapshot | `video_vertices` |
| libVLC is initialised once, with the `--sub-file` of the first component created | `VideoVlcComponent::setup_vlc` |
| `setMuteMode` adds `:no-audio` again at each loop: muting takes effect at the next loop, unmuting never during a playback | VLC and FFmpeg `handle_looping` |

The VLC cleanup worker (`cleanupWorker`, `postCleanupTask`) differs from
ES's in two ways no user sees: a worker is started whenever none is
alive (ES starts one once; here a failed thread start leaves none, and
the tests post tasks after `deinit`, whose tasks would otherwise never
run), and a task that panics is logged and the worker goes on (debug and
test builds; release builds abort on a panic). In tests, the test lock
waits for the worker before it is released, so the power saver a dropped
player resumes is resumed while its test still owns that state (see the
[development guide](../development.md)).

## ES bugs fixed

| ES | Here |
|---|---|
| A media parsed without a video track is replaced without being released (a leak) | the FFmpeg player stops its finished session (`// ES bug fixed:` in `src/core/video/ffmpeg.rs`); the VLC component's `stop_video` releases a media that got no player (`VideoVlcComponent.cpp:410-454`) |
| omxplayer: `argv` slots point at destroyed temporaries (volume, subtitle settings): undefined behavior | the values are used |
| omxplayer: a process-wide `SIGCHLD` handler (`catch_child`, `waitpid(-1)`) reaps every child, stealing the exit status of the program's other children (scripts, system tools, scrapers, whose `wait` fails with `ECHILD`); `stopVideo` may `kill` the pid of a player the handler already reaped (a pid the system may have reused) | no handler: the killed players are kept and reaped without blocking (`try_wait`) at the next start or stop of a player |
| omxplayer: an unknown `ScreenRotate` leaves the window/orientation buffers uninitialized | empty strings |
| `writeSubtitle` crashes when the file cannot be created | logged instead |
| `mFadeIn` is uninitialized until a start or `setImage` | 0 |
| VLC: a NULL player from `libvlc_media_player_new_from_media` is used (`play`, callbacks, format) | the video is not played; its media is released by `stop_video`, `PowerSaver` resumed |
| VLC: the video track's size, read from the file, sizes the surface libVLC renders into (`width * height * 4` bytes, pitch `width * 4`); on 32-bit targets a crafted size wraps to a small buffer libVLC writes past | a video whose surface does not fit is not played, like one without a video track (`surface_fits` in `video_vlc_component.rs`) |
| A video's sound plays on a second output beside `AudioManager`'s (libVLC's; the FFmpeg player's own SDL device until 2026-11-11), relying on a sound server to mix them, as Batocera does with PulseAudio / PipeWire. Without one (Raspberry Pi OS Lite on the vc4 HDMI ALSA device, whose IEC958 format dmix cannot mix) the device opens once: whichever of the music and the video opened last stayed silent (`Video audio: unable to open an audio output: ALSA: Couldn't open audio device: Device or resource busy`), depending on timing, against `VideoAudio` and `VideoLowersMusic`'s intent (both heard, the music ducked) | FFmpeg player: the video's sound is mixed into `AudioManager`'s device with `sdl` (`// ES bug fixed:` in `audio_out.rs`); the native outputs already mixed the two in their writer thread. libVLC keeps its own output (see "Follow-ups") |

Not an ES bug but the player's own: swscale's SIMD converters write whole
vectors, past the end of a row whose size is not a multiple of theirs
(into the next row, written after it). The last row's excess went past
the frame buffer and corrupted the heap on x86-64 (a 618-pixel wide
`md_video` of the NeoGeo theme, `malloc(): corrupted top size`): frame
buffers keep `SWS_TAIL` (256) bytes of spare capacity after the frame
(`ffmpeg_sys::Media::convert`), allocated once per buffer and never
read.

Batocera bug fixed: with `linearSmooth`, Batocera converts the pictures
at the drawn size whatever it is. A theme's `<size>` (or a `minSize`
covering a tall box) asks for gigabytes: an abort on 64-bit, and on
32-bit builds a size in bytes that wraps (`34.1334 60.682` at 1080p is
65536x65536, 0 bytes in 32-bit arithmetic), so the scaler writes the
pictures past a buffer of a few bytes. Both players bound the magnified
size to `video::MAX_SMOOTH_SIDE` (4096 pixels, aspect kept, 64 MiB of
RGBA: above a 4K screen covered by any picture of a usual aspect ratio);
the renderer magnifies larger pictures. The FFmpeg player's frame
buffers (`decoder.rs`), its conversion (`ffmpeg_sys::Media::convert`)
and `Texture::new` also check their sizes in bytes (`checked_mul`), so a
size that wraps is refused (a skipped frame, or a panic for a texture)
rather than writing past a buffer.

The libVLC objects are owned by the types of
`video_vlc_component/ffi.rs`, the only unsafe code of the VLC player:

* `Instance` (`mVLC`) is shared through an `Arc`, and every `Media`
  (hence every `Player`) holds a clone. `VideoVlcComponent::deinit`
  only drops the global handle: the instance is released after the last
  media or player using it, so a `deinit` while a player is alive (an
  extras video, a theme reload) no longer releases the instance under it.
* `Player` owns its media and an `Arc` of the render context. Dropping
  it, however it happens (`stop_video`, the component's `Drop`, which ES
  has as `~VideoVlcComponent` calling `stopVideo`, or any other path),
  hands it to the cleanup thread, which stops the player, releases it,
  then its media, and only then frees the context libVLC's threads write
  into. Before, only an outside `Drop` guaranteed that order.
* libVLC returning no player (`libvlc_media_player_new_from_media`) is an
  ES bug fixed below.
* The frame lock held from libVLC's `lock` callback to its `unlock`
  callback (ES's `SDL_mutex`) is a binary semaphore (`Mutex<bool>` and a
  `Condvar`): the surface is only reached through `with_surface`.

## Deliberate differences

| ES | Here | Why |
|---|---|---|
| VLC frames: `initFromPixels` every render (texture freed and recreated) | one texture of the video size, updated in place, only when libVLC delivered a new frame | no per-frame allocation; unchanged frames cost nothing in the software renderer |
| The VLC buffer is read without the mutex | read under the mutex | no torn frame |
| VLC's `mTexture` is a `TextureResource` (`rasterizeAt` on resize) | a renderer texture | `rasterizeAt` has no effect on pixel textures; the video texture is not counted by `TextureResource::getTotalTextureSize` |
| Unused shadowed members (`VideoVlcComponent::Configuration`, base `mTexture`) | not ported | dead in ES |
| omxplayer started with `fork`, the command line built in the child, `execve` | `std::process::Command` with the same `argv` (empty `argv[0]`), environment (`LD_LIBRARY_PATH` only) and `/dev/null` stdin and stdout; a spawn failing with `EAGAIN`/`ENOMEM` is ES's failed `fork`, any other failure ES's failed `execve` (the component keeps counting a player until `stopVideo`) | allocation after `fork` in a multithreaded process is unsafe; no unsafe code |
| FFmpeg player (new): pictures converted at the drawn size | — | the DE10-Nano never scales twice |
| FFmpeg player on ARM: `SWS_FAST_BILINEAR` and H.264 deblocking skipped | — | keeps 320x240 snaps in real time on a Cortex-A9 |
| FFmpeg player: loop restarts without reopening the file | VLC reopens the input | shorter gap, same behavior |
| FFmpeg subtitles: ES's default font, no italics, approximated VLC style | libVLC's freetype renderer | no libass / VLC text renderer |

## Batocera additions

See [the Batocera screensaver and video notes](batocera-screensaver-video.md)[^batocera-video]:
pause under menus, end of the video, `OptimizeVideo`, libVLC options,
the mute condition, the video theme properties and what the software
renderer does not draw. The `video` theme extras of `batocera` themes (the
system view's console videos, `{random}` and `.m3u` playlists, Batocera's
undelayed start without fade) are described in [the theme rendering
notes](batocera-theme-rendering.md), "Video extras": their player
comes from `video::create_extra_video_component` (`VideoComponent::new_extra`,
`VideoVlcComponent::new_extra`, `VideoFfmpegComponent::new_extra`: no
subtitles, no title folder). Their playlists skip the first 0.7 s of each
video: libVLC's `:start-time=0.7`, and in the FFmpeg player
`Session::set_start_us` (each playback and loop starts there: the
pictures before are decoded but not converted, the sounds before not
resampled; the clock starts at the first picture shown).

## Follow-ups

* Done: `settings.rs` takes ES's `_OMX_` defaults with `omxplayer`[^es-settings],
  `es_main` calls `video::deinit()` after `window::deinit()`, and the
  views, `SystemScreenSaver` and the video viewer create their video with
  `create_video_component`.
* The size the static FFmpeg (`scripts/build-ffmpeg-armv7.sh`,
  `FFMPEG_DIR`) adds to the DE10-Nano binary is still to be measured. On
  aarch64 it adds 5.6 MiB: `scripts/build-aarch64.sh` gives a 15.3 MiB
  stripped binary (16,036,360 bytes), 9.7 MiB (10,183,200 bytes) without
  `ffmpeg`.
* Open: the libVLC player (feature `vlc`) and the screen reader's speech
  (`audio::SdlOutput`) still open an output of their own beside
  `AudioManager`'s, so on an exclusive ALSA device without a sound server
  they lose the race the FFmpeg player no longer runs (see "ES bugs
  fixed"). libVLC can be given an audio callback output
  (`libvlc_audio_set_callbacks`) feeding the same mixing.
* To check on the Raspberry Pi's TV (vc4 HDMI, no sound server): music
  ducked and the snap's sound heard together in the video view and the
  random-video screensaver, in both the fbdev and the SDL/GLES modes,
  and the sound's start in sync with the picture.

## Verification

* `video_component.rs`: the state machine with a recording fake player
  (show/hide, path changes, screensaver, `topWindow`, visibility, start
  delay and fades with a frozen clock, `PowerSaver` instant mode, theme
  properties, snapshot conditions, opacity, `writeSubtitle` output).
* `video_vlc_component.rs`: `resize`, screensaver scaling, vertices, mute
  condition, `libvlc_new` arguments, and a real playback of
  `tests/fixtures/video/red_blue_64x48.mp4` through libVLC (skipped when
  libVLC cannot start); a player dropped while rendering is stopped
  first; a media keeps the libVLC instance alive after the global handle
  is dropped (`deinit`).
* `video_player_component.rs`: omxplayer command lines (gamelist,
  screensaver with subtitles, mute, rotation); a killed player is reaped
  while another child keeps its exit status.
* FFmpeg: decoding, scaling, pacing, looping and resizing of the fixtures
  (H.264 + AAC in MP4, MPEG-4 in AVI), audio reaching the ring, the player
  end to end against the VLC component's behavior (asynchronous parse,
  max size, fade, loop, screensaver scaling, subtitles), on x86 and on
  armv7 under qemu with the static FFmpeg.
* `audio_out.rs`: the ring mixed into a chunk (saturated add, the start's
  drop, nothing dropped by a resume's `pull`), a playing ring nothing
  drains dropping its oldest samples, and on a fake output refusing a
  second open a video's sound and `AudioManager`'s sounds played mixed
  (`video_sound_and_sounds_share_an_exclusive_output`: `AudioManager`'s
  device with `sdl`, the native writer thread without);
  `audio_manager.rs`: an attached source opening the device, mixed after
  the music and the sounds, kept playing by `stop`, PowerSaver and
  `deinit`, refused without a device. The ES reference harness sends
  sound to SDL's dummy driver: no differential test observes it, so this
  deviation is covered by these unit tests.

[^es-video-h]: VideoComponent.h
[^batocera-video]: Batocera screensaver and video
[^es-main]: main.cpp
[^es-theme]: ThemeData.cpp
[^es-settings]: Settings.cpp
