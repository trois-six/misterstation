---
type: Porting Notes
title: "Batocera screensaver and video: game info overlay, decorations, clock, custom videos, pause on menus, end of videos, video theme properties"
description: "How MiSTerStation adds Batocera's screensaver options (clock, marquee, decorations, custom video folder, game info, stop music) and video behaviors (pause under menus, end-of-video reporting for the boot video and the screensaver, OptimizeVideo, libVLC options, video theme properties), with their costs on the DE10-Nano and what is not rendered without a GPU."
tags: [batocera, screensaver, video, ffmpeg, vlc, boot-video, theme, menus]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-21T12:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (SV1-SV9, VI1-VI6)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format specification" }
  - { id: rendering, resource: /porting/batocera-theme-rendering.md, title: "Rendering of Batocera theme extensions" }
  - { id: core-video, resource: /porting/core-video.md, title: "Video porting notes" }
  - { id: b-screensaver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemScreenSaver.cpp, title: "Batocera SystemScreenSaver.cpp" }
  - { id: b43-screensaver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/SystemScreenSaver.cpp, title: "Batocera 43.1 SystemScreenSaver.cpp (suspend)" }
  - { id: b43-ss-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiGeneralScreensaverOptions.cpp, title: "Batocera 43.1 GuiGeneralScreensaverOptions.cpp (suspend)" }
  - { id: b-ss-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGeneralScreensaverOptions.cpp, title: "Batocera GuiGeneralScreensaverOptions.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (getDecorationsSets, LAUNCH SCREENSAVER)" }
  - { id: b-video, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VideoComponent.cpp, title: "Batocera VideoComponent.cpp" }
  - { id: b-vlc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VideoVlcComponent.cpp, title: "Batocera VideoVlcComponent.cpp" }
  - { id: b-imageio, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ImageIO.cpp, title: "Batocera ImageIO.cpp (adjustPictureSize)" }
  - { id: b-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp (playVideo)" }
  - { id: es-screensaver, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemScreenSaver.cpp, title: "EmulationStation SystemScreenSaver.cpp" }
---

# Batocera screensaver and video

Wave 3g of the Batocera features[^features]: SV2-SV8, VI1-VI3, VI5,
VI6, re-implemented from Batocera's behavior[^b-screensaver][^b-vlc],
Batocera's behavior by default[^decisions]. ES's screensaver (its
controls, previous/next, favorites, background audio, background
indexing, editing collection) is kept: Batocera's additions sit on top
of it.

| Item | Rust |
|---|---|
| SV2 clock, SV3 marquee, SV4 decorations, SV6 game info | `app::system_screen_saver::game_overlay::GameOverlay` (Batocera's `GameScreenSaverBase`) |
| SV5 custom video folder, next video at the end, SV1 hooks | `app::system_screen_saver` |
| SV7 menu rows, file browser | `app::guis::gui_screensaver_options` (`add_browsable_path`, row helpers), the general, video and slideshow menus |
| SV8 LAUNCH SCREENSAVER | already in QUICK ACCESS (`gui_menu`, M4) |
| Pause under menus, end of video, `loops`, theme properties | `core::components::video_component` (`VideoBase`, `VideoPlayer::pause_video` / `resume_video` / `is_paused`) |
| VI1 `OptimizeVideo`, VI3 `vlc.commandline` / `vlc.options` | `core::video::optimized_video_size`, `video_vlc_component`, `video::ffmpeg` |
| Boot video stopping at its end | `app::es_main::play_video` (`set_on_video_ended`) |

# Screensaver

## Overlay (SV2, SV3, SV4, SV6)

Drawn over the video of "random video" and the images of "slideshow"
(not over "dim" and "black"), as Batocera's `GameScreenSaverBase`[^b-screensaver]:

* game info: the game's name (white, glow) and its system's full name
  (grey, smaller) in the bottom quarter of the media's viewport, in the
  menu theme's font at 1/16 of the viewport height. Built when
  `SlideshowScreenSaverGameName` is on (Batocera's default: on); shown by
  the slideshow always, by the video when `ScreenSaverGameInfo` is not
  `never` (`start & end`: 4 s at the start and before the swap, 150 ms
  fades);
* `ScreenSaverMarquee` (default on): the game's marquee, when it exists,
  replaces the name (centered at 16 % of the height, 40 % x 22 % box);
* `ScreenSaverDecorations` (`none`, `systems` default, `random`): a bezel
  set of the user (`decorations`) or system (`system.decorations`)
  decoration folders: `<set>/systems/<system>.png` for the `default*`
  sets, else `<set>/default.png`. `systems` takes the `global.bezel` set
  (when it is a `default*` set with system images), else `default`, else
  `default_unglazed`, else a random set. The `.info` file next to the image
  (`top left bottom right width height`) gives the viewport the media is
  fitted and clipped in. Not drawn on a vertical screen; the system name is
  not drawn over a `systems` decoration. None on a MiSTer by default (no
  decoration folder);
* `ScreenSaverDateTime` (default off): the date (`ScreenSaverDateFormat`,
  `%Y-%m-%d`, `%d-%m-%Y`, `%A, %B %d`, `%b %d, %Y`) and the time
  (`ScreenSaverTimeFormat`, `%H:%M:%S`, `%I:%M %p`, `%p %I:%M`) at the top
  left, refreshed when the second changes; Batocera's Korean format fixes
  for `system.language` `ko_KR`. English day and month names (C locale,
  as Batocera's `strftime`).

The game info replaces ES's subtitle file (`writeSubtitle`, drawn by the
player): the subtitle file is only written for omxplayer, which draws
above the window (Batocera's `ScreenSaverOmxPlayer` branch).

## Custom videos (SV5) and the next video

* `SlideshowScreenSaverCustomVideoSource`: "random video" plays the videos
  of `SlideshowScreenSaverVideoDir` (the screenshots folder when empty),
  recursively with `SlideshowScreenSaverVideoRecurse`, matching
  `SlideshowScreenSaverVideoFilter` (ES's key, shared with its slideshow).
  ES's custom media keys of the slideshow are kept.
* When a "random video" video ends, the next one is shown (Batocera's
  `setOnVideoEnded` posting `nextVideo`), before the swap timeout.
* `StretchVideoOnScreenSaver` and `SlideshowScreenSaverStretch`: the
  video or image covers the screen, its overflowing sides cut equally
  (Batocera's `setMinSize`), where ES stretched it out of its aspect
  ratio. Cost: the FFmpeg player converts the pictures to the covering
  size (a 4:3 video on a 16:9 screen: a third more pixels than ES's
  stretch, on the decoder thread).

## Music (SV1)

`StopMusicOnScreenSaver` (default on) stops the background music while
any screensaver runs and restores it after. The music player is wave 3d's:
it registers `system_screen_saver::set_music_hooks(Some(MusicHooks { stop,
restore }))`; without hooks nothing happens.

## Suspend (SV9)

Batocera's `suspend` screensaver type[^b43-screensaver]: SCREENSAVER
BEHAVIOR offers it after SLIDESHOW[^b43-ss-options] when the system can suspend (`/usr/sbin/pm-suspend`
and `/usr/bin/pm-is-supported` exist and `pm-is-supported --suspend`
succeeds, `api_system::is_scripting_supported(ScriptId::Suspend)`, asked
when the menu opens). When the screensaver starts with it and the system
can suspend, `batocera-shutdown gui` suspends the system (the call
returns after the resume), then the screensaver ends: the window
cancels it, sets the idle time back to 0 (Batocera's `cancelScreenSaver`
does) and wakes a sleeping window. Where the system cannot suspend (a
MiSTer, a Pi, a stored `suspend` copied from another machine) it is
`black`: the same opaque rectangle, music stop and timers.

* Batocera bug fixed: Batocera cancels the screensaver from inside its
  start, before the window marks it running, so the cancel does nothing:
  after the resume an invisible screensaver stays "running" and the
  first button pressed only ends it. The cancel is deferred
  (`window::defer`) until the window has marked it running, so the
  resumed system answers its first button.
* Cost: one `pm-is-supported --suspend` per screensaver start with
  `suspend` and per SCREENSAVER SETTINGS opening (Batocera's checks);
  nothing otherwise.

## Menus (SV7)

ES's pages are kept[^decisions]; Batocera's rows[^b-ss-options] are added
after ES's:

| Menu | Added rows |
|---|---|
| SCREENSAVER SETTINGS | STOP MUSIC ON SCREENSAVER (when `audio.bgmusic`), after SCREENSAVER BEHAVIOR |
| VIDEO SCREENSAVER | SHOW DATE TIME, DATE FORMAT, TIME FORMAT, USE MARQUEE AS GAME INFO, DECORATION SET USED (when a decoration folder exists; neither with omxplayer), USE CUSTOM VIDEOS, CUSTOM VIDEO DIRECTORY (file browser), USE VIDEOS IN SUBFOLDERS OF CUSTOM DIRECTORY, CUSTOM VIDEO FILE EXTENSIONS |
| SLIDESHOW SCREENSAVER | BACKGROUND AUDIO and CUSTOM MEDIA DIR open the file browser (Batocera's `addBrowsablePath`); then SHOW GAME INFO, SHOW DATE TIME, DATE FORMAT, TIME FORMAT, USE MARQUEE AS GAME INFO, DECORATION SET USED |

Text entries (filters) use the on-screen keyboard when `UseOSK` is on
(`GuiTextEditPopup` redirects to it).

# Video

## Pause under menus

Batocera's `manageState`[^b-video]: a playing video whose window is no
longer the top one (a menu opened) or whose element is disabled is
**paused**, not stopped, and resumed when the menu closes, without
reopening the file. Its last picture stays drawn.

| Player | Pause | Resume |
|---|---|---|
| libVLC | `libvlc_media_player_set_pause(1)` | `libvlc_media_player_play` |
| FFmpeg | the session's clock stops (`Session::pause`); the decoder fills its 3-picture queue and waits; the sound output is released for the menu's sounds (the ring keeps its samples) | the clock shifted by the pause (`FramePacer::shift`), the output claimed again |
| omxplayer, null | stop (the trait's default) | start again |

A paused video is stopped when its component is hidden or the screensaver
starts (Batocera keeps it paused): only the videos under open menus hold
their decoder. `PowerSaver` is resumed while paused (no frames needed).

## End of the video

Players report the end of the file (`VideoBase::on_end_reached`):

1. the theme's `loops` (Batocera; -1, the default, loops forever as ES):
   once played, the video is stopped and forgotten;
2. the end callback (`set_on_video_ended`): returning `false` stops the
   video.

The boot video (`--video FILE`) registers a callback: it now stops at the
end of the file, like Batocera's `playVideo`[^b-main]. The screensaver's
callback moves to the next video. omxplayer loops by itself (`--loop`)
and reports nothing.

## OptimizeVideo (VI1)

`OptimizeVideo` (default on): libVLC is asked for pictures no larger
than the screen or, when smaller, the component's target size
(Batocera's `adjustPictureSize`[^b-imageio], read once when the media is
parsed). The FFmpeg player already converted at the drawn size; with the
setting off it now converts at the video's own size (Batocera's "off").
Batocera's Raspberry Pi 25 fps upload cap is not taken: the software
renderer only uploads changed pictures, and the FFmpeg pacing already
drops late pictures.

## libVLC options (VI3)

`libvlc_new` gets Batocera's `--no-video-title-show`, then the
space-separated tokens of the `vlc.commandline` system setting; each media
gets the tokens of `vlc.options` (`libvlc_media_add_option`).

## Mute

Batocera's condition: the element's `audio` off, or `VideoAudio` off
outside the screensaver, or `ScreenSaverVideoMute` in it (ES also muted
the screensaver when `VideoAudio` was off).

## Video theme properties (VI2, `batocera` dialect only)

| Property | Rendered |
|---|---|
| `effect` (`bump` default, `size`, `slideRight`, `none`) | yes: while a delayed video fades in (its opacity, over 400 ms, over its snapshot), its scale follows Batocera's curve (bump: `sin(pi/2 f) + sin(pi f)/2`; size: cubic ease out) around its origin, the snapshot shrinking unless the effect is `none`; `slideRight` is commented out in Batocera, drawn as `none` |
| `loops` | yes |
| `audio` | yes (mute) |
| `enabled` | yes (disabled: paused, or never started) |
| `color` | yes: multiplies the vertex color (no per-pixel cost) |
| `snapshotSource`, `defaultSnapshot` | stored (`Configuration::snapshot_source`) / default image of the snapshot; the views choose the snapshot media |
| `roundCorners`, `saturation` | yes: applied to each picture where the player converts it (FFmpeg: on the decoder thread after `sws_scale`; libVLC: before the upload), see [the rendering notes](batocera-theme-rendering.md); `roundCorners` rounds the snapshot image too; `saturation` keeps values above 1 (as for images) |
| `<shader>` | `grayscale`, `negative` and `pixelate` applied to each picture with the other picture effects; `shadow`, `scanlines` and `border` drawn as rectangles with the picture; the snapshot image gets the shader (baked as an image's); `crt`, `blur` and theme GLSL files not rendered on pictures, see [the rendering notes](batocera-theme-rendering.md) |
| `minSize` | yes: the video covers the box, its overflowing sides cut equally (texture coordinates cropped; the FFmpeg player converts pictures to the covering size); the snapshot fits in the box |
| `linearSmooth` | yes: pictures converted to the drawn size even when larger (FFmpeg's scaler interpolates; libVLC is asked for pictures of the drawn size) |
| `path` (video extras) | not rendered: no `video` extra kind is registered (ES has no video extras) |

RetroPie themes never reach these: their videos keep ES's look (no start
effect).

## Shaders (VI5, VI6)

The menu background blur (`fadeShader`) and the pointwise `screenshader`
effects are rendered by the software renderer[^rendering]; `crt`,
`pixelate` and custom GLSL screen shaders are not (like Batocera's GL 2.1
renderer).
Running the shader files on the GL / GLES backends is left to those
backends (`src/core/backend/gl*`, `src/core/renderer/*`).

## Players report playback to the music

`video::set_playing_listener(Some(f))`: `f(true)` when a video with an
audible sound track starts or resumes, `f(false)` when it stops or pauses
(Batocera's `AudioManager::setVideoPlaying`, used to lower the music,
AU5). Registered by the music player (wave 3d).

# Menu hooks

`menu_stubs::screensaver_video_rows` and `video_options_rows` stay empty:
Batocera has no screensaver or video row outside the screensaver menus
that ES's menus lack (OPTIMIZE VIDEO VRAM USAGE is in OTHER SETTINGS
already; VIDEO OPTIONS' FPS LIMIT is the overlays' row).

# Costs (DE10-Nano estimates)

| Feature | When used | When unused |
|---|---|---|
| Overlay | per media item: two text layouts (glow baked once), one marquee image load; the clock: one text rebuild per second, the loop woken once per second (`power_saver::wake_in`) during a still slideshow | not built (one settings read per media item) |
| Decorations | the decoration folders listed once per screensaver session (two `readdir`), 1-2 `stat` and one small JSON read per media item, one full-screen image | `none`: nothing; no folder (MiSTer): two `stat` per session |
| Custom videos | one listing per screensaver session | none |
| Pause | the paused decoder session and texture stay in memory while the menu is open (about 4 MiB for a 320x240 snap); no CPU (the decoder waits on a full queue) | none |
| End callback, loops | one test per loop | none |
| OptimizeVideo | one setting read per media parse; smaller libVLC buffers | none |
| Effects, color | one transform per frame during the fade in; color: none | none |
| Playing listener | one call per start / stop | none |

# Deviations

| Batocera | MiSTerStation | Why |
|---|---|---|
| Paused videos stay paused when hidden or under the screensaver | stopped | bounded memory: only videos under open menus keep a decoder |
| DATE FORMAT / TIME FORMAT and the custom video rows appear only while their switch is on (the menu is rebuilt) | always listed | ES's menus list their custom rows always |
| Single SCREENSAVER SETTINGS page | ES's three pages, Batocera's rows added | ES's menus are kept |
| Fades 500 ms | ES's 300 ms | ES's timing kept |
| Custom videos picked at random each time | shuffled list, each shown once per round | ES's custom media pattern |

# Verification

* `video_component` tests: pause and resume under a menu, stops of a
  paused video (hidden, screensaver, new path), the end callback and
  `loops`, the Batocera properties (and their absence with RetroPie
  themes), the start effects' transform.
* `video` tests: `adjustPictureSize`, `OptimizeVideo` sizes, the playing
  listener; `pacing`: the clock shifted by a pause.
* `video_vlc_component` tests: libVLC arguments with `vlc.commandline`,
  the mute condition, the color shift (with `vlc`).
* `video::ffmpeg` tests (feature `ffmpeg`): the end reported and the video
  stopped, pause and resume where it was, `OptimizeVideo` off.
* `system_screen_saver` tests: game info labels, overlay only when
  needed, marquee, clock and formats (Korean fixes), decorations and their
  viewport, custom videos and the next video at the end, music hooks.
* Menu tests: the added rows, their saves, the file browser rows,
  `suspend` offered where the system can suspend.
* Suspend (SV9): `suspend_suspends_then_ends_or_is_black` (the script
  run, nothing drawn, `black` without `pm-suspend`),
  `window_impl::a_suspend_ends_the_screensaver_and_restarts_the_idle_time`.

[^features]: Inventory of Batocera EmulationStation features (SV1-SV9, VI1-VI6)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^rendering]: Rendering of Batocera theme extensions
[^b-screensaver]: Batocera SystemScreenSaver.cpp
[^b-ss-options]: Batocera GuiGeneralScreensaverOptions.cpp
[^b-video]: Batocera VideoComponent.cpp
[^b-vlc]: Batocera VideoVlcComponent.cpp
[^b-imageio]: Batocera ImageIO.cpp (adjustPictureSize)
[^b-main]: Batocera main.cpp (playVideo)
[^b43-screensaver]: Batocera 43.1 SystemScreenSaver.cpp (suspend)
[^b43-ss-options]: Batocera 43.1 GuiGeneralScreensaverOptions.cpp (suspend)
