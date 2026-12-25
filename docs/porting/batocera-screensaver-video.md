---
type: Porting Notes
title: "Batocera screensaver and video"
description: "Batocera's screensaver options (game info, clock, decorations, custom videos, suspend) and what every video gains: pause under menus, end of file, theme properties."
tags: [batocera, screensaver, video, ffmpeg, vlc, boot-video, theme, menus]
status: draft
sources:
  - { id: es-screensaver, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/SystemScreenSaver.cpp", title: "EmulationStation SystemScreenSaver.cpp" }
  - { id: b-screensaver, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemScreenSaver.cpp", title: "Batocera SystemScreenSaver.cpp" }
  - { id: core-video, resource: "/porting/core-video.md", title: "Video porting notes" }
  - { id: b43-screensaver, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/SystemScreenSaver.cpp", title: "Batocera 43.1 SystemScreenSaver.cpp (suspend)" }
  - { id: b43-ss-options, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiGeneralScreensaverOptions.cpp", title: "Batocera 43.1 GuiGeneralScreensaverOptions.cpp (suspend)" }
  - { id: b-ss-options, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGeneralScreensaverOptions.cpp", title: "Batocera GuiGeneralScreensaverOptions.cpp" }
  - { id: b-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (getDecorationsSets, LAUNCH SCREENSAVER)" }
  - { id: b-video, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VideoComponent.cpp", title: "Batocera VideoComponent.cpp" }
  - { id: b-main, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp", title: "Batocera main.cpp (playVideo)" }
  - { id: b-imageio, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ImageIO.cpp", title: "Batocera ImageIO.cpp (adjustPictureSize)" }
  - { id: b-vlc, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VideoVlcComponent.cpp", title: "Batocera VideoVlcComponent.cpp" }
---

# Batocera screensaver and video

ES's screensaver[^es-screensaver] and its controls are kept; Batocera's
options[^b-screensaver] are added on top, with Batocera's defaults. This page
covers them and what Batocera adds to every video. The players themselves
are in the [video notes](core-video.md)[^core-video].

| What | Rust |
|---|---|
| Clock, marquee, decorations, game info (`GameScreenSaverBase`) | `app::system_screen_saver::game_overlay::GameOverlay` |
| Custom videos, next video, music, suspend | `app::system_screen_saver` |
| Menu rows, file browser | `app::guis::gui_screensaver_options` and the general, video and slideshow menus |
| Pause, end of the video, theme properties | `core::components::video_component` |
| `OptimizeVideo`, libVLC options | `core::video::optimized_video_size`, `video_vlc_component` |

# Screensaver

## Overlay

Drawn over the videos and the slideshow, not over "dim" and "black":

* **Game info**: the game's name and its system in the bottom quarter, when
  `SlideshowScreenSaverGameName` is on (default). Always with the slideshow;
  with videos as `ScreenSaverGameInfo` says (`start & end`: 4 s at both
  ends). It replaces the subtitle file ES writes for the player, which only
  omxplayer still needs, since it draws over the window.
* **`ScreenSaverMarquee`** (on): the game's marquee instead of its name.
* **`ScreenSaverDecorations`** (`none`, `systems` by default, `random`): a
  bezel from the user's or the system's decoration folders, and the
  viewport of its `.info` file. A MiSTer has no such folder, so none there
  by default; none on a vertical screen either.
* **`ScreenSaverDateTime`** (off): date and time at the top left, with
  Batocera's formats. Day and month names are English, as Batocera's.

## Custom videos and the next video

* `SlideshowScreenSaverCustomVideoSource` plays the videos of
  `SlideshowScreenSaverVideoDir` (the screenshots folder when empty), with
  its subfolders if asked.
* The next video starts when one ends, or at the swap timeout.
* The stretch options make the media cover the screen and cut the overflow;
  ES deforms it. For a 4:3 video on a 16:9 screen the decoder converts a
  third more pixels.

## Music

`StopMusicOnScreenSaver` (on) stops the background music while a screensaver
runs and restores it after.

## Suspend

SCREENSAVER BEHAVIOR offers SUSPEND[^b43-screensaver][^b43-ss-options] where
the system can (`pm-is-supported --suspend` succeeds).
`batocera-shutdown gui` suspends the system; after the resume the screensaver
ends and the idle time restarts. Elsewhere, as on a MiSTer, a stored
`suspend` is `black`.

Batocera bug fixed: it cancels the screensaver before the window marks it
running, so the first button after a resume was lost. The cancel is
deferred here.

## Menus

ES's three pages are kept and get Batocera's rows[^b-ss-options][^b-menu]:

| Menu | Added rows |
|---|---|
| SCREENSAVER SETTINGS | STOP MUSIC ON SCREENSAVER |
| VIDEO SCREENSAVER | date and time, marquee, decoration set, custom videos with their folder, subfolders and extensions |
| SLIDESHOW SCREENSAVER | game info, date and time, marquee, decoration set; BACKGROUND AUDIO and CUSTOM MEDIA DIR open the file browser |

# Video

## Pause under menus

A video under a menu, or whose element is disabled, is paused and keeps its
last picture[^b-video]. It goes on without reopening the file.

| Player | Pause |
|---|---|
| libVLC | its own pause |
| FFmpeg | the clock stops; the decoder fills its three pictures and waits; the sound output is released for the menu's sounds |
| omxplayer, null | stop and start again |

A paused video stops when it is hidden or the screensaver starts, so only
the videos under open menus hold a decoder (about 4 MiB for a 320x240 one).
Batocera keeps them paused.

## End of the video

The theme's `loops` counts the plays (-1, the default, forever as in ES),
then the end callback decides. The boot video stops at its end, as
Batocera's[^b-main]; the screensaver goes to the next. omxplayer loops by
itself and reports nothing.

## OptimizeVideo

`OptimizeVideo` (on) asks libVLC for pictures no larger than the screen or
the component[^b-imageio]. FFmpeg converts at the drawn size, or at the
video's own size when the setting is off. Batocera's limit of 25 uploads a
second on a Raspberry Pi is not taken: only changed pictures are uploaded.

## libVLC options

libVLC gets the words of the system setting `vlc.commandline`, each media
those of `vlc.options`[^b-vlc].

## Mute

A video is silent when its element's `audio` is off, when `VideoAudio` is
off outside the screensaver, or when `ScreenSaverVideoMute` is on in it. ES
also muted the screensaver without `VideoAudio`. A video with sound lowers
the music while it plays.

## Theme properties

`batocera` themes only; RetroPie themes keep ES's look.

| Property | Rendered |
|---|---|
| `effect` | the scale while a delayed video fades in: `bump` (default), `size`, `none`; `slideRight` is disabled in Batocera and drawn as `none` |
| `loops`, `audio`, `enabled`, `color`, `defaultSnapshot` | yes |
| `snapshotSource` | the views choose the media |
| `path` | on video extras |
| `roundCorners`, `saturation`, `<shader>`, `minSize`, `linearSmooth` | see the [rendering notes](batocera-theme-rendering.md), "Video pictures" |

# Costs

What is off costs nothing. Estimates for a DE10-Nano.

| Feature | Cost |
|---|---|
| Overlay | two texts and one marquee per media; the clock wakes the loop once a second |
| Decorations | two folder listings per session, one small file and one full-screen picture per media |
| Custom videos | one listing per session |
| Pause | the decoder's memory while the menu is open, no CPU |
| Suspend | one check per start with `suspend` and per opening of its menu |

# Deliberate differences

| Batocera | MiSTerStation | Why |
|---|---|---|
| Date formats and custom video rows appear only while their switch is on | always listed | ES's menus list their rows always |
| One settings page | ES's three | ES's menus are kept |
| Fades of 500 ms | 300 ms | ES's timing |
| Custom videos picked at random each time | a shuffled list, each shown once per round | ES's rule for its slideshow |

[^es-screensaver]: EmulationStation SystemScreenSaver.cpp
[^b-screensaver]: Batocera SystemScreenSaver.cpp
[^core-video]: Video porting notes
[^b43-screensaver]: Batocera 43.1 SystemScreenSaver.cpp (suspend)
[^b43-ss-options]: Batocera 43.1 GuiGeneralScreensaverOptions.cpp (suspend)
[^b-ss-options]: Batocera GuiGeneralScreensaverOptions.cpp
[^b-menu]: Batocera GuiMenu.cpp (getDecorationsSets, LAUNCH SCREENSAVER)
[^b-video]: Batocera VideoComponent.cpp
[^b-main]: Batocera main.cpp (playVideo)
[^b-imageio]: Batocera ImageIO.cpp (adjustPictureSize)
[^b-vlc]: Batocera VideoVlcComponent.cpp
