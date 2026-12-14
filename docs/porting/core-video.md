---
type: Porting Notes
title: Video (VideoComponent, VLC, omxplayer and FFmpeg players)
description: How ES's VideoComponent and its VLC and omxplayer players map to MiSTerStation, plus the FFmpeg software player used without libVLC, on MiSTer and on the Raspberry Pi, its static armv7 and aarch64 builds and its performance.
tags: [porting, es-core, video, vlc, omxplayer, ffmpeg, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-13T23:00:00Z }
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
  - { id: ffmpeg, resource: https://ffmpeg.org/releases/ffmpeg-9.0.3.tar.xz, title: FFmpeg 9.0.3 }
  - { id: vlc-subtitles, resource: https://code.videolan.org/videolan/vlc/-/blob/3.0.x/src/input/subtitles.c, title: "libVLC 3.0 subtitles_Detect (src/input/subtitles.c)" }
  - { id: vlc-input, resource: https://code.videolan.org/videolan/vlc/-/blob/3.0.x/src/input/input.c, title: "libVLC 3.0 LoadSlaves (src/input/input.c)" }
  - { id: vlc-subsdec, resource: https://code.videolan.org/videolan/vlc/-/blob/3.0.x/modules/codec/subsdec.c, title: "libVLC 3.0 text subtitle decoder (modules/codec/subsdec.c)" }
  - { id: batocera-splash, resource: https://github.com/batocera-linux/batocera.linux/blob/master/package/batocera/core/batocera-splash/batocera-splash.mk, title: "Batocera batocera-splash package (splash.srt)" }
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
components only show their snapshot (see below).

### Builds without a video player

ES always has libVLC, so a build with neither `vlc` nor `ffmpeg` (the
default DE10-Nano build) has no ES equivalent. Its `NullPlayer`
(`src/core/video/mod.rs`) plays nothing (`VideoPlayer::plays_videos` is
`false`) and the component shows its snapshot in place of the video
(`VideoBase::snapshot_without_player`):

* the snapshot shows where the theme shows one in place of a video: as
  for a game without a video (`showSnapshotNoVideo`), or as during a
  start delay that never ends (`showSnapshotDelay` with a `delay`), i.e.
  Batocera's `showSnapshots()`; it fades in over 200 ms when the game
  changes, as the snapshot of a game without a video does (`batocera`
  themes: opaque at once, as Batocera's snapshot before its video fades
  in);
* a theme that shows no snapshot (neither property) shows nothing, as ES
  does for a game without a video; without a video path ES's conditions
  apply unchanged;
* no video is ever started: no start delay runs, no frame is requested
  (`frame_elision`), nothing is opened or read, no timer;
* `--video` (the boot video) returns at once with a warning instead of
  drawing black frames until the ready flag.

The tests of the playback logic of views and theme extras (the system
view's console videos, grid tiles) hold `video::NullPlayerStarts`, a
test-only switch under which the `NullPlayer` starts its videos like a
player whose media never opens, so they check the same state in every
build.

Our bug fixed (2026-11-13, seen on a DE10-Nano with carbon and a scraped
gamelist): `NullPlayer` behaved like a VLC component whose media has no
video track, ES's behavior for a broken video file, kept for the real
players: `renderSnapshot` only draws the snapshot without a video path or
during the delay, so every game with a `<video>` showed an empty box in
the video view (which ES picks as soon as one game has a video), against
the intent stated by the `vlc`/`ffmpeg` features (Cargo.toml: without a
player "video components only show their snapshot"). It also kept the
playing path set, so the video view asked for a new frame every frame
(no frame elision) on the board.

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
  reallocates once. A picture without Batocera's effects, or whose only
  effect is `roundCorners` (it changes the alpha byte alone,
  `PictureEffects::alpha_only`, applied by `apply_alpha`), is converted
  to the texture's own texels (native-endian `0xAARRGGBB`,
  `AV_PIX_FMT_RGB32`): the UI thread hands such a picture to a texture
  holding its texels in RAM without copying it (`Texture::swap_argb`:
  the decoder's buffers are words, the texture's previous texels go back
  to the decoder for its next picture; on the DE10-Nano a 467x368
  picture's copy took 7 to 10 ms of the UI thread), and
  `Texture::update_argb` copies it without reordering a byte into the
  others (a released texture of a GPU backend); with other effects (which work on RGBA bytes) it is
  converted to RGBA as before. 8-bit 4:2:0 pictures converted to another
  size go in **two passes** (`ffmpeg_shim.c`'s `ms_video_convert`): the
  planes scaled first (planar, into a frame kept for the size), then
  converted at their new size; libswscale's single pass, which scales
  straight into packed RGB in C, took about three times as long on the
  DE10-Nano (see [Performance](#performance)). The colors are the single
  pass's within libswscale's rounding of the planes (a few levels:
  `a_scaled_picture_converts_in_two_passes_to_the_one_pass_colors`). On the GPU backends the texture's update
  buffer (a released texture keeps its updates for the upload) is handed
  back after the upload (`Texture::recycle`) and reused by the next
  picture, instead of a new buffer of the whole picture per frame (300 KB
  at 320x240: an `mmap`, a `munmap` and about 75 page faults each); see
  [Performance](#performance).
* The decoder thread sleeps on its condition variable between commands
  (`play`, `stop`, `restart`, a picture taken...). It looks at the sound
  ring again every 50 ms only while a sound plays and is not paused (the
  ring's reader does not signal it); through a theme's start delay,
  under a menu that paused the video, after the end and for a silent
  video it waits without a timeout (it used to wake 20 times a second
  there: 2026-11-16 performance review, PERF-6).
* Pacing (`pacing.rs`): the UI thread shows the newest queued picture whose
  PTS the clock reached (one UI frame early); the clock starts with the
  first picture, restarts at each loop and, with sound, follows the sound
  (see "Audio and picture sync"). The decoder skips the conversion of pictures
  already more than 40 ms late (at most 4 in a row), so a slow CPU drops
  pictures instead of drifting. On MiSTer's video layer the decoder
  thread shows them itself once the player is steady, 8 ms before their
  time (see "MiSTer FPGA compositor").
* Looping: at the end of the file the session reports `Ended`;
  `handle_looping` asks `VideoBase::on_end_reached` (Batocera's `loops`
  and end callback), then re-evaluates `setMuteMode` and restarts it (seek
  to the start, decoders flushed), like VLC's `set_media` + `play`.
  From the `restart` call until the decoder thread takes it, no picture
  is due (`show_due_frame`): the end of the previous loop, still queued,
  is dropped by the thread. (Quality fix: one shown in between made the
  player start the sound ring, which the thread's restart then stopped:
  the loop played without sound and the decoder stalled once the ring
  was full. Seen as a flake of the start time test under load.)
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

  Sync (2026-11-11, see "Audio and picture sync" below): the picture
  follows the sound as it is heard, as VLC's and ffplay's do. A playing
  ring that nothing drained for 500 ms (the music's callback
  stalled on a slow disk, a device lost) drops its oldest samples instead
  of holding the decoder, so the picture goes on. See "ES bugs fixed" for
  why the second SDL device went.
* Subtitles: libVLC draws the `--sub-file` `writeSubtitle` writes; the
  FFmpeg player parses it (`subtitles.rs`) when the playback starts and at
  each loop, and draws the cues in white with a black outline, centered at
  the bottom, 6.25 % of the picture height (VLC's default relative size),
  with ES's default font. Files are decoded as libVLC does
  (`subtitles::decode`: UTF-16 and UTF-8 byte order marks, UTF-8 while the
  cues are valid UTF-8, then Windows-1252, `subsdec`'s default[^vlc-subsdec] for
  Western locales); `<b>`, `<u>`, `<s>`, `<font>` tags and `{\...}`
  override codes are removed (not drawn), `<i>` is recognized.
* Sidecar subtitles: libVLC also loads the subtitle file next to the
  media by itself[^vlc-input] (`sub-autodetect-file`, on by default) for
  every video; the `--sub-file`, when it loads, goes first. Batocera's
  `--video` boot video relies on it: its build writes
  `splash.srt`[^batocera-splash] beside `splash.mp4` (the version, over
  the first two seconds). The FFmpeg player's decoder thread reads the
  file when it has opened a media with a video stream, before reporting
  it opened (`Session::open_with`, `subtitles::Sidecar`), never on the
  UI thread, and nothing when no video plays; the player shows those
  cues when the `--sub-file` gives none (the screensaver's, which ES's
  precedence keeps first; with the FFmpeg player Batocera draws the game
  information itself and no `--sub-file` is written, so a screensaver
  video shows its own `.srt`), at each loop too:
  * every video (the gamelist's, the screensaver's, the theme extras'):
    `<video base name>.srt` in the video's folder only
    (`Sidecar::Exact`, the owner's choice of 2026-11-14): one open
    attempt, no folder listed, no subfolder, no language suffix;
  * the boot video (`VideoComponent::set_sidecar_detection(true)`, only
    `es_main::play_video`): libVLC 3.0's whole detection
    (`Sidecar::Detect`, `subtitles::sidecar_files`), the first file that
    gives cues. It follows `subtitles_Detect` and `LoadSlaves` with
    their defaults[^vlc-subtitles]: the media's folder and its
    `Subtitles`, `subtitles`, `Subs`, `subs` folders
    (`sub-autodetect-path`); names compared without extension as
    lowercase ASCII words (`strcpy_trim`); the same name first
    (`MATCH_ALL`), then the name followed by other words (`MATCH_LEFT`,
    `splash.en.srt`), names with words only in front of it or without
    it ignored (`sub-autodetect-fuzzy` 3); by path within each, as
    libVLC builds them (`<folder>/./subs/x.srt` before `<folder>/x.srt`);
    hidden files and non-regular files skipped. The folders are listed
    once per playback, not at each loop.

  A subtitle file (the `--sub-file` and the sidecar ones) is opened
  without blocking and read only when it is a regular file of at most
  4 MiB (`subtitles::read_cues`, a refused one logged): a FIFO named
  `x.srt` blocked the decoder thread, and quitting with it (the threads
  are joined), and a link to `/dev/zero` filled the memory. Its parsing
  is linear (a line of a million `<` took minutes on the A9), and a cue
  time past `i64`'s range skips its cue (it overflowed). Tests:
  `only_bounded_regular_files_are_read`,
  `unclosed_tags_are_kept_in_linear_time`, `huge_times_skip_their_cue`.

  libVLC's `vlc` player needs nothing: `libvlc_draws_the_sidecar_subtitles`
  checks it with libVLC 3.0.
* `ffmpeg_shim.c` hides every FFmpeg structure behind a small C API, so the
  Rust side does not depend on FFmpeg's struct layouts (which change
  between major versions); `build.rs` compiles it with the `cc` crate
  against the FFmpeg headers it finds.

  Our bug fixed (2026-11-14, seen on the DE10-Nano with a Batocera theme
  whose system view and screensaver play videos with sound): the shim's
  input channel layout (`ms_video_enable_audio`) was an uninitialized
  stack variable handed to `av_channel_layout_copy`, which uninits its
  destination first: when the stack's garbage read as a custom order
  (`AV_CHANNEL_ORDER_CUSTOM`), FFmpeg freed the garbage map pointer and
  the decoder thread died in `free` (SIGSEGV, exit 139), a few seconds
  after the theme loaded or at the screensaver's first video. It is
  zeroed now; `enabling_the_sound_over_a_dirty_stack` fills the stack
  with that order before enabling the sound (glibc aborts on the old
  code).

### MiSTer FPGA compositor

On MiSTer with MiSTerStation's menu core, while the picture is a plain
quad (no screen effect, no picture effect but Batocera's `saturation`
and `roundCorners`, a grey vertex color, axis-aligned), the player
takes the FPGA's video layer (`Session::set_fpga`): the
decoder thread copies each picture's 4:2:0 planes (`Media::yuv420`, or
libswscale's `yuv420p` through `Media::convert_yuv420` when they do not
fit a buffer or have another format) into the compositor's ring instead
of converting them to RGBA, the due picture is shown by the layer
(same pacing), and the quad is drawn as the renderer's video key (the
saturation in the layer's colour matrix, the rounded corners through
the key's alpha mask). A
picture finding no free buffer within 200 ms goes to the texture as
before. Once the layer shows the video through the key of the last
rendered frame, the decoder thread shows the next pictures itself, each
at its time (`Session::set_direct`, `FramePacer::due_direct`), instead
of the UI taking one per loop: a loop held on several refreshes by slow
frames elsewhere on the screen no longer drops pictures. Details,
differences and costs in the [compositor notes](mister-fpga.md).

### Half-size motion frames (MiSTer)

While a full-screen motion is drawn at half the resolution (the software
renderer's half-size frames and its rasterizer's on MiSTer's menu core,
which the core scales 2x; `renderer::frame_halved`, set by the backend at
each frame it draws), a picture converted at the drawn size (Batocera's
`OptimizeVideo`, or `linearSmooth`) is converted at the size those frames
draw it: halved along each halved axis (`frame_output_size`). The video's
own size (the setting off) is kept, and so is a picture in the FPGA's
video layer (its planes are copied as they are).

* **Why**: a video the layer cannot take (a turned or effect-laden one:
  Hypermax-Plus-PixN's system view, `rotation -4`, 933x737 at 1080p)
  goes to the frames as a texture. Its 2.75 MB of texels were converted,
  copied into the texture and, by the rasterizer, uploaded through
  `/dev/mem` (about 28 ms at 98 MB/s, the core idle meanwhile) for every
  picture, and the half-size frame then sampled every other texel. At
  half the size: a quarter of the bytes converted, copied and uploaded,
  sampled at a texel a pixel, as a 1080p frame samples a picture
  converted at its drawn size.
* **Deviation (motion frames only)**: the half-size frames draw the
  picture converted at half the size instead of the full-size picture
  minified (like the half-size copies of `motion_mips`, which leave the
  turned quads alone). The pictures already converted (at most
  `QUEUE_FRAMES`, 100 ms at 30 fps) keep their size: the first full-size
  frames after a motion may still show one converted for the motion,
  magnified 2x, until the next picture; the first half-size frames of a
  motion show the full-size ones, as before. Accepted by the owner on
  2026-12-10, with the frames captured during a motion (a `fadeShader`
  background, a screenshot) that can hold such a picture.
* **Free when unused**: one thread-local read per drawn video frame; the
  texture is made again only when the size changes (a motion starting or
  ending).
* **Measured** (DE10-Nano, menu core 2.2, interleaved against main
  `bf03d455`): Hypermax-Plus-PixN's idle system view 13.9 -> 15.0 fps on
  average (the rasterizer's upload 29 to 35 -> 15 to 17 ms a frame, the
  main thread's CPU about 6 ms less), its held carousel within its
  spread; the 1080p decode still takes about one core. Details in
  [the main thread's motion frame](../research/main-thread-motion-frame.md),
  "Fourth round".

### Audio and picture sync

The first version started the sound with the first picture and let both
run on their own clocks: on the Raspberry Pi 4 the sound was 146 to 188
ms late (measured below), in every mode. Two causes:

* the output's latency: a chunk mixed by `AudioManager`'s callback is
  heard two chunks (186 ms) later, SDL's ALSA backend opening the
  hardware with two periods of the 4096-frame spec (read on the board:
  `period_size 4096`, `buffer_size 8192`) and calling back as soon as a
  write returned; the start only compensated one chunk;
* the decoder only ran 3 pictures (100 ms) ahead of the clock, and an
  interleaved file has its sound no further ahead than its pictures: the
  output, which takes the sound 186 ms plus a chunk ahead of the picture,
  ran dry every chunk and the sound slipped until the ring held a chunk
  when asked, about 150 ms behind.

How it works now:

* every output tells its callback when the chunk it fills will be heard
  (`audio::chunk_play_time`): the callback's time plus two chunks on SDL
  (exact for its ALSA backend; ffplay assumes the same of every SDL
  backend), the ALSA delay (`SNDRV_PCM_IOCTL_DELAY`) for the native ALSA
  output, the writer's pacing clock for MrAudio and the null device, plus
  the client's samples already queued in the writer's chunk (see the
  [audio notes](core-audio.md), "Output backends");
* the `AudioRing` keeps the timeline of its sound (the PTS of the first
  frame pushed after a clear, then frame by frame, kept in sync by the
  later PTS as libVLC does, see below) and records, for each
  chunk taken, when its first PTS is heard; its clock is the earliest of
  the last 8 (a callback that ran late, or a chunk mixed while SDL was
  filling its buffer, is heard earlier than estimated, never later);
* the picture's clock (`pacing.rs`) follows it: at once when more than
  100 ms off, a quarter of the way per frame otherwise. The first picture
  of a playback waits for its sound (at most 500 ms): about 0.2 s on SDL,
  during the video's fade-in, where VLC also prerolls, instead of the
  first 0.2 s of sound being dropped. After a pause the sound joins the
  picture instead (silence first, or the part already due dropped);
* sound the decoder did not provide in time is replaced with silence and
  dropped when it arrives (VLC drops late audio blocks): a slow decoder
  costs sound, not sync;
* the PTS of each decoded audio frame keeps the timeline in sync
  (`AudioRing::push_from`; the first version kept only the first one and
  counted samples after it, so a file whose sound starts after its
  picture, or has a gap, played the picture ahead or behind for the rest
  of the loop): a sound starting more than 40 ms after the playback's
  start (`start_us`) is preceded by that much silence (the picture
  follows the playback's start, as with libVLC, which plays silence for
  missing sound); a later PTS more than 40 ms past the timeline gets
  silence first (a gap), one more than 40 ms before it drops what was
  already played (an overlap); past 2 s, a timestamp discontinuity, the
  timeline moves to it instead. The anchor of a chunk starting with
  silence is the PTS before all the silence left (it was the chunk's
  part only, wrong past a chunk of silence). Tests:
  `a_sound_starting_late_is_preceded_by_silence`,
  `later_pts_keep_the_timeline_in_sync`;
* an output that cannot be opened again when a paused video resumes
  (the ALSA device taken by another program, `/dev/MrAudio` failing)
  drops the video's sound: it plays on silent with its own clock. Its
  decoder waited for a ring nothing played, and the picture froze;
* with its picture queue full, the decoder reads the file ahead for the
  sound (the video packets wait in the shim's queue of 128, moved without
  copy) until the ring holds 0.5 s;
* a picture is taken one UI frame before its time (the running average
  of the UI's frame interval, 25 to 500 fps), since it is seen a frame
  later (the end of the render, the next vertical blank);
* both streams' timestamps count from the file's start
  (`AVFormatContext.start_time`), not each from its own.

Measured on the Raspberry Pi 4 (Raspberry Pi OS Lite trixie, vc4 HDMI
ALSA without a sound server, SDL 2.32.4, `scripts/build-aarch64.sh`
build) with a 10 s clip (30 fps, AAC 48 kHz) flashing white with a 1 kHz
beep on the same frame every 2 s: the beep's onset in a capture of the
`snd-aloop` loopback the app played into (same 4096/8192-frame ALSA
setup as the HDMI device, 1.5 ms capture periods), the flash polled in
`/dev/fb0` (fbdev) or in the scanned-out DRM buffer (GLES) every 0.3 ms,
both on `CLOCK_MONOTONIC`; 15 to 23 flashes per run over 3 to 4 loops.
Positive: the sound is late.

| Mode | Before: mean (min, max) | After: mean (min, max) |
|---|---|---|
| fbdev, music | +163.6 ms (+146.2, +177.1) | +3.4 ms (-3.6, +10.6) |
| fbdev, no music | +170.9 ms (+157.0, +187.8) | +4.7 ms (-3.5, +11.9) |
| GLES, music | +165.2 ms (+155.1, +173.2) | -3.0 ms (-12.8, +5.3) |
| GLES, no music | +170.8 ms (+154.1, +181.4) | -3.5 ms (-11.1, +2.1) |
| fbdev, paused 3 s under a menu | | +4.2 ms (-3.7, +11.6) |
| GLES, random video screensaver | | -1.8 ms (-9.0, +6.5) |
| MiSTer path (no `sdl`, MrAudio emulated) | | +14.4 ms (+6.0, +21.0) |

The first flash of a playback is as close as the others. Before, the
sound also drifted 20 to 30 ms later within each loop (the decoder's
underruns); now the spread is the UI's frame (16.7 ms). The MiSTer row
ran a build without SDL on the board, `/dev/MrAudio` being a FIFO read at
48 kHz into the loopback by a small reader: its 10 ms of silence written
at open (absorbed by the FPGA after a core load only) explain most of the
offset. What the TV adds (its picture processing, its HDMI audio) is not
measured.

Cost: per UI frame, one more lock of the ring and the earliest of 8
anchors; per output chunk, one anchor recorded; the read-ahead holds up
to 128 compressed video packets (their data is the demuxer's, moved, a
few tens of KiB for a snap) and 0.5 s of the 2 s ring that already
existed. No allocation per frame or chunk; the shim's 128 empty packets
(about 13 KiB) are allocated with the audio decoder.

## Static FFmpeg for the DE10-Nano and the Raspberry Pi

`scripts/build-ffmpeg.sh <target>` builds FFmpeg 9.0.3 (tarball pinned by
SHA-256) as static libraries with zig cc into `target/ffmpeg/<target>`,
where `build.rs` finds it by default (or point `FFMPEG_DIR` at another
prefix), then deletes its source tree. `--disable-iconv` keeps the libc's
`iconv` out of the binary: configure links it even with
`--disable-autodetect`, and musl's (zig 0.17.1's) still has
CVE-2026-6042 in its GB18030 path, which only a subtitle charset
MiSTerStation never sets could reach; no video needs a charset
conversion.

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

Measured on the DE10-Nano (2026-12-13, the same bench in an armv7
`perf-stats` test build, one thread, the board otherwise idle; a 640x480
MPEG-2 snap converted by `tools/convert-videos`, a silent sound track
added for the bench), milliseconds per picture:

| Decode | `0xAARRGGBB` 640x480 (no scaling) | 467x368, one pass | 467x368, two passes | RGBA 467x368, two passes | 320x240, one pass / two |
|---|---|---|---|---|---|
| 4.4 | 8.4 | 26.9 | **17.4** | 13.9 | 10.9 / 10.2 |

(467x368: Hypermax-Plus-PixN's turned system video in the rasterizer's
half-size frames.) A width multiple of 16 (464, 480) gains nothing: the
second pass is not libswscale's NEON path. In the process, beside the UI
(`perf-video`'s thread CPU times, the eleventh round of
[the main thread's motion frame](../research/main-thread-motion-frame.md)),
the conversion took 30 ms of the decoder thread's CPU a picture in one
pass, 17 to 19 in two.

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
sync's cost is in "Audio and picture sync".

Measured on the DE10-Nano (2026-11-14, FFmpeg build with `perf-stats`,
software renderer at 1920x1080 on the framebuffer, a Batocera cabinet
theme (NeoGeo) whose system view plays a video in a 912x672 box and
whose video view plays the scraped snaps, screensaver `random video`).
CPU is the process's, in percent of one core (two cores: 200 %); frame
times are `render_list`'s (both renderer threads drawing):

| Screen | CPU | Frames shown per s | Frame ms (median / p90) |
|---|---|---|---|
| System carousel, system video playing | 150 % | 19.6 | 46 / 48 |
| Carousel scrolling (one move per 1.5 s) | 153 % | 14.8 | 46 / 96 |
| Game list (video view), snap playing | 144 % | 28.8 | 31 / 31 |
| Game list scrolling (one move per 2.5 s, snaps restarting) | 78 % | 12.1 | 31 / 48 |
| Main menu open | 6 % | 0.4 | 12 / 12 |

The same scenario with the build without FFmpeg (snapshots instead of
videos): 4.5 % (carousel), 50 % (carousel scrolling), 7 % (game list),
12 % (game list scrolling), 6 % (menu). The renderer's time goes to
the scaled images (the video texture and the full-screen background:
37 to 56 ms of the two threads per frame), the wait for the vertical
blank (6 to 10 ms) and the copy to the framebuffer (5 ms).

The pictures' way to the screen (2026-12-12, `perf-stats` builds): the
log gets a `perf-video` line about once a second while a video plays,
summed over the sessions: pictures decoded, dropped late by the
decoder, converted to RGBA, copied into the FPGA compositor's buffers,
shown by the UI's frames (`taken`) or by the decoder thread (`direct`),
superseded, the UI's calls finding the queue empty, the decoder
thread's milliseconds decoding, converting or copying and waiting, and
how late the pictures were shown (`lag`, negative: early by the
lead). `MISTERSTATION_PERF_OFF=video-direct` leaves the video layer's
pictures to the UI's frames, for the board's comparisons. Since
2026-12-13 the line also has the decoder thread's own CPU time decoding
and converting (`decode_cpu_ms`, `convert_cpu_ms`: without its waits
for a core), the UI thread's copies of the pictures into the texture
(`copy_ms`), and the menu core's rasterizer over the same second
(`perf_stats::raster`): its frames and their time from its busy clocks
(`core_frames`, `core_ms`), the main thread's waits for it before an
upload and the uploads' writes and kilobytes, the half-size frames'
areas and changes in kilopixels, those whose changes were unknown (and
why: a motion's first frame, a forced repaint, the last frame not the
rasterizer's, the bottom image moving) and those drawn in part.
`MISTERSTATION_PERF_OFF=video-two-pass` converts in libswscale's single
pass.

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
| FFmpeg player on MiSTer's menu core: during a full-screen motion drawn at half the resolution, pictures converted at the size those frames draw them | — | a quarter of the conversion, the texture copy and the rasterizer's upload per picture (see "Half-size motion frames") |
| FFmpeg player on ARM: `SWS_FAST_BILINEAR` and H.264 deblocking skipped | — | keeps 320x240 snaps in real time on a Cortex-A9 |
| FFmpeg player: loop restarts without reopening the file | VLC reopens the input | shorter gap, same behavior |
| FFmpeg subtitles: ES's default font, no italics, approximated VLC style | libVLC's freetype renderer | no libass / VLC text renderer |
| FFmpeg subtitles: white text and a black outline, no shadow, no bold, underline, strike-through or colors | libVLC's default style also draws a half-transparent shadow, and the tags | kept small; the splash's version line looks the same apart from the shadow |
| FFmpeg sidecar subtitles: SubRip (`.srt`) only; with a `splash.ass` (or another format libVLC reads) beside `splash.srt`, libVLC shows the first by name, here the `.srt` | libVLC reads about twenty formats (`SLAVE_SPU_EXTENSIONS`) | one parser; Batocera writes `.srt` |
| FFmpeg sidecar subtitles of the gamelist's, the screensaver's and the theme extras' videos: only `<video base name>.srt` beside the video (libVLC's whole detection for the boot video only) | libVLC detects them for every video: its subfolders `Subtitles`, `subtitles`, `Subs`, `subs`, names with words after the video's (`snap.en.srt`), names differing in case or punctuation (`strcpy_trim`), an upper-case `.SRT` | one open attempt per video start on the DE10-Nano instead of listing the snaps folder (often thousands of files) and four subfolders, for files scrapers don't write (the owner's choice, 2026-11-14) |
| No video player: the snapshot stands in for the video, `--video` returns at once | — | ES always has libVLC (see "Builds without a video player") |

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
  and lip sync by eye and ear (measured at the outputs: within 12 ms,
  see "Audio and picture sync"; the TV's own delays are not).
* To measure on a DE10-Nano: the MiSTer path's sync through the real
  `/dev/MrAudio` (emulated on the Raspberry Pi: +14 ms), and the
  writer's margin with less than 16 KiB queued (no underrun while the
  music decodes on the Cortex-A9).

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
  is dropped (`deinit`); libVLC 3.0 drawing a `splash.srt` beside the
  clip (`libvlc_draws_the_sidecar_subtitles`, `--features vlc`).
* `video/mod.rs`: without a player, the snapshot standing in for the
  video (carbon's `showSnapshotNoVideo` fade-in, a never-ending delay,
  no snapshot configured, no video path, a `batocera` theme), no start
  and no frame requested.
* `video/subtitles.rs`: libVLC's decoding (byte order marks, UTF-8 then
  Windows-1252 cue by cue), tags removed, sidecar name matching and the
  order of the files found, the exact name of the other videos
  (`<video base name>.srt` only); `ffmpeg.rs`: the boot video drawing
  its `splash.srt`, a gamelist video and a theme extra finding
  `splash.srt` but not `splash.en.srt` (which the boot video finds), the
  screensaver's `--sub-file` going first, then the video's own file.
* `video_player_component.rs`: omxplayer command lines (gamelist,
  screensaver with subtitles, mute, rotation); a killed player is reaped
  while another child keeps its exit status.
* FFmpeg: decoding, scaling, pacing, looping and resizing of the fixtures
  (H.264 + AAC in MP4, MPEG-4 in AVI), audio reaching the ring, the player
  end to end against the VLC component's behavior (asynchronous parse,
  max size, fade, loop, screensaver scaling, subtitles), on x86 and on
  armv7 under qemu with the static FFmpeg.
* `audio_out.rs`: the ring mixed into a chunk (saturated add, from its
  first frame), its clock (waiting, then when a PTS is heard, the
  earliest of the last chunks), late sound dropped instead of played
  late, a resumed sound joining the picture (silence, or the due part
  dropped), a playing ring nothing drains dropping its oldest samples
  (its timeline moving past them), and on a fake output refusing a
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
[^vlc-subtitles]: libVLC 3.0 subtitles_Detect (src/input/subtitles.c)
[^vlc-input]: libVLC 3.0 LoadSlaves (src/input/input.c)
[^vlc-subsdec]: libVLC 3.0 text subtitle decoder (modules/codec/subsdec.c)
[^batocera-splash]: Batocera batocera-splash package (splash.srt)
