---
type: Porting Notes
title: Main program and screensaver (main.cpp, SystemScreenSaver)
description: "The main program and the screen saver: command line, start and shutdown, the main loop with its frame pacing and skipped frames, and how the screen is taken and given back on a MiSTer."
tags: [porting, es-app, main, command-line, main-loop, frame-pacing, performance, power-saver, screensaver, platform, mister]
status: draft
sources:
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/main.cpp, title: main.cpp }
  - { id: es-screensaver, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/SystemScreenSaver.cpp, title: SystemScreenSaver.cpp }
  - { id: es-screensaver-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/SystemScreenSaver.h, title: SystemScreenSaver.h }
  - { id: es-renderer, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/renderers/Renderer.cpp, title: Renderer.cpp }
  - { id: es-window, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Window.cpp, title: Window.cpp }
  - { id: es-input, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/InputManager.cpp, title: InputManager.cpp }
  - { id: mister, resource: /MISTER.md, title: MiSTerStation on MiSTer FPGA }
  - { id: batocera-ss, resource: /porting/batocera-screensaver-video.md, title: "Batocera screensaver and video" }
  - { id: baseline, resource: /performance.md, title: "Performance: what a DE10-Nano can do" }
  - { id: mister-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb.c, the MiSTer framebuffer driver" }
---

# Main program and screen saver

| ES | Rust |
|---|---|
| `es-app/src/main.cpp`[^es-main] | `src/app/es_main.rs` |
| `es-app/src/SystemScreenSaver.{h,cpp}`[^es-screensaver][^es-screensaver-h] | `src/app/system_screen_saver.rs` |

Both follow ES function by function. `es_main.rs` also does what ES gets
from SDL: opening the display, closing it around a game, turning signals
into a quit event ([architecture](../ARCHITECTURE.md)).

# Command line

Every option of ES, with its texts, its order of processing and its exit
codes: `--help` and invalid values exit with 0, a failed start with 1. As
in ES there is no `--version`, and unknown arguments are ignored.

MiSTerStation adds `--video fbdev|sdl|desktop` and
`--renderer software|gl|gl-legacy|vulkan`, both saved in the settings, and
Batocera's options, listed in
[Batocera settings and startup](batocera-settings-startup.md).

# Start

`run(argv)`, in ES's order:

1. The arguments; `~/.emulationstation`; the log.
2. The screen saver, the power saver, the view controller, the
   collections.
3. The display, built from the settings `Renderer::createWindow`
   reads[^es-renderer][^es-input], then `window::init()`[^es-window] and
   the splash screen. An unknown driver or renderer is logged and the
   program exits with 1.
4. The systems. An error shows ES's message box with QUIT.
5. `--scrape` runs the command line scraper and exits.
6. The views, the input devices, then the start screen, or the controller
   detection when `es_input.cfg` is missing.

Batocera's additions come at their places: the log level, the saved
volume, the theme of the first system for the menus, and the last view
saved at exit.

# Main loop

`main_loop` is ES's loop over a `MainLoopHooks` trait, so that tests can
drive it. Events are read first; then the update, the drawing and the
swap. In power saver standby it waits for an event instead of polling. An
event that ends a standby resets the clock, so that nothing jumps.

`SIGTERM` quits like `SDL_QUIT`: gamelists and settings are saved. With
SDL this is SDL's own handler; the framebuffer and desktop backends
install theirs, which also ends a wait for input.

`SIGHUP` reloads, as in many daemons: the same as UPDATE GAMELISTS without
the question, so the pending gamelist changes are saved, and the folders
and gamelists read again. The settings are not read again: MiSTerStation
holds them and writes them itself. ES has no handler, and the signal ends
it without saving.

* During a game, the reload waits for its end.
* While the scraper or the game hashing runs, it is left out and logged.
* Started from a terminal that closed, MiSTerStation quits as with
  `SIGTERM`.
* Started by `nohup`, it ignores the signal.
* With SDL, the signal does not end a standby by itself: with the INSTANT
  and ENHANCED power saver modes, the reload waits for the next input or
  for the screensaver.

## Frame pacing

ES's loop is paced by its swap, which waits for the vertical blank and
redraws the screen each time. The software renderer shows nothing when
nothing changed, so the swap does not wait either; without another brake
the loop spins on a whole core.

* `renderer::swap_buffers` says what it did: `Unchanged`, `Presented`
  (shown without waiting) or `Synced` (it waited for the vertical blank).
  The framebuffer waits on `FBIO_WAITFORVSYNC`[^mister-fb]
  ([backend notes](backend-native.md)); GPU renderers always wait in their
  swap.
* After a frame that is not `Synced`, the loop waits until one frame
  period after the frame's start. The period is rounded down (16 ms at
  60 Hz), so the loop never falls behind the display.
* This wait is a wait for input: a key press is handled at once, not at the
  next frame. Only one wait in a row can end early, so a noisy analog
  stick gives at most two frames per period.

An idle system view costs about 1.2 % of a core of the DE10-Nano this way,
a detailed game list about 5 %, before the frame elision below.

## Frame elision

`window::update` runs at every frame, but a frame that cannot change the
screen is not drawn. Drawing one only to find it equal to the last costs
0.2 to 1.2 ms on the DE10-Nano[^baseline]. `frame_elision` draws when one
of these holds:

* **something asked**: input, work posted by another thread, a GUI pushed
  or removed, a texture updated, a running animation, a video, an image
  that is loading and visible;
* **a time came**: the power saver's deadlines (`wake_in`), used by
  scrolling texts, the clock, blinking cursors, image playlists;
* **the screen is moving**: one of the last 6 drawn frames changed it;
* **the screen saver or the sleep** is due;
* **250 ms passed** since the last drawn frame. A change that nothing
  announces shows within that time.

`MISTERSTATION_FRAME_SKIP=0` draws every frame, as ES.
`MISTERSTATION_FRAME_SKIP=verify` draws them too and logs each one that
would have been skipped wrongly.

Under a screen saver that covers the screen (any but "dim"), what it hides
is updated but not drawn: about 1 ms less per frame of a slideshow.

The loop still wakes at the refresh rate on a still screen. Sleeping until
the next deadline would need every timed change to announce one, and only
some do.

# Shutdown

ES's order: the GUIs, the input, the display, the videos, the collections,
the gamelists, the systems, then the quit action. Two points differ:

* the gamelist writes are waited for again after the systems are deleted,
  since Rust's threads are not joined at exit;
* the window and the screen saver are destroyed before `run` returns, not
  with the thread's other variables: a video screen saver stopping its
  sound at that point would find the sound already destroyed, and abort.

# Around a game

`SharedPlatform` is what `FileData::launch_game` calls
([data model](app-data.md#launching-a-game)):

* `release` drops the display and the input. For a MiSTer core it also
  gives the framebuffer away; for another command on a MiSTer, it goes
  back to one page.
* `reacquire` takes the screen back, creates the display again and returns
  the input devices.

# On a MiSTer

Without `--video`, the driver is `fbdev`, and `FbOwner` takes the screen
from Main before the display opens ([MiSTer](../MISTER.md))[^mister]. The
size is `WindowWidth` x `WindowHeight` when both are set. Otherwise it is
the output's, up to 1920x1080 with MiSTerStation's menu core and up to
960x540 with the official one, where the CPU draws every pixel. Without
uinput, the framebuffer is used without owning it.

At each turn of the loop:

* `SIGTERM` (`misterstation.sh --stop`) quits and brings Main's menu back;
* `SIGHUP` reloads the game lists ([above](#main-loop));
* `SIGUSR1` takes the screen again and creates the display again;
* once a second, `FbOwner::poll()` looks at the screen. When the user goes
  to Main's menu, nothing is updated or drawn. When they start a core
  there, everything is released until the menu core comes back.

Long waits are cut into slices of 250 ms, so that these checks still run.

# Screen saver

States, fades, timeouts, custom media, controls and events are ES's.
Videos come from `video::create_video_component`.

* Batocera's overlay (game information, logo, decoration, clock) replaces
  ES's subtitles, which are written for omxplayer only
  ([screen saver and video](batocera-screensaver-video.md))[^batocera-ss].
* `BackgroundIndexing`: games cannot be read from another thread, so the
  paths to test are copied on the main thread, and the indexing thread
  makes ES's `exists` calls.

# ES bugs fixed

Marked `// ES bug fixed:` in the code.

| Where | In ES | Here |
|---|---|---|
| `startScreenSaver` without a video or image[^es-screensaver] | the swap timer is not reset: past the timeout, "dim" and "black" restart at every frame | reset |
| `--vsync` or `--max-vram` as the last argument | crash | reads an empty value |
| `isFileVideo` on a path without a dot | throws | not a video |
| `stopScreenSaver` before any indexing | joins a thread that never started | checked |
| favorite toggle without a current game | asserts | nothing |
| `--scrape` with the splash screen | throws, no font is loaded | drawn without text |

# Deliberate differences

| ES | MiSTerStation | Why |
|---|---|---|
| redraws and waits at each refresh | [frame pacing](#frame-pacing) and [frame elision](#frame-elision) | same pixels, without a core at work on a still screen |
| waits 1 ms at a time while asleep | waits for input, one frame period at most | 1,000 fewer wake-ups per second |
| reads the MAME names at start | at the first arcade or Neo Geo game | about 0.12 s and 1 MB on the DE10-Nano for a setup without them |
| names itself in `--help`, in the first and last log lines | names MiSTerStation and its version; `--help` credits ES and its author | the user reads the name of the program they run. Paths, and the version other programs read, stay ES's |

# ES quirks kept

* `--max-vram` does not skip its value, which is read again as an unknown
  argument.
* `pickGameListNode` fills and shuffles the list again at each of its 200
  tries when no game has a video.
* Custom media that match both filters, or all of them when both are empty,
  are listed twice.
* Slideshow events carry the file name, video events the path.
* A `ScreenRotate` out of range draws nothing.

[^es-main]: main.cpp
[^es-screensaver]: SystemScreenSaver.cpp
[^es-screensaver-h]: SystemScreenSaver.h
[^es-renderer]: Renderer.cpp
[^es-window]: Window.cpp
[^es-input]: InputManager.cpp
[^mister]: MiSTerStation on MiSTer FPGA
[^batocera-ss]: Batocera screensaver and video
[^baseline]: Performance: what a DE10-Nano can do
[^mister-fb]: MiSTer_fb.c, the MiSTer framebuffer driver
