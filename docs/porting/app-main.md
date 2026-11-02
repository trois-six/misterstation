---
type: Porting Notes
title: Main program and screensaver (main.cpp, SystemScreenSaver)
description: How ES's main.cpp (command line, startup, main loop, shutdown) and SystemScreenSaver map to es_main.rs and system_screen_saver.rs, with the platform relaunch design, the MiSTer screen ownership in the main loop, the ES bugs fixed, preserved quirks and deliberate differences.
tags: [porting, es-app, main, command-line, main-loop, power-saver, screensaver, platform, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-02T21:00:00Z }
sources:
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: es-screensaver, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemScreenSaver.cpp, title: SystemScreenSaver.cpp }
  - { id: es-screensaver-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemScreenSaver.h, title: SystemScreenSaver.h }
  - { id: es-renderer, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp, title: Renderer.cpp }
  - { id: es-window, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp, title: Window.cpp }
  - { id: es-input, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp, title: InputManager.cpp }
  - { id: mister, resource: /MISTER.md, title: MiSTerStation on MiSTer FPGA }
  - { id: batocera-ss, resource: /porting/batocera-screensaver-video.md, title: "Batocera screensaver and video" }
---

# Scope

| ES | Rust |
|---|---|
| `es-app/src/main.cpp` | `src/app/es_main.rs` (`src/main.rs` calls `es_main::main()`) |
| `es-app/src/SystemScreenSaver.{h,cpp}` | `src/app/system_screen_saver.rs` |

Both follow ES function by function[^es-main][^es-screensaver]. The
platform layer ES gets from SDL (window creation inside `Window::init`,
`SDL_Quit` around games, `SDL_PushEvent(SDL_QUIT)`) is done in
`es_main.rs` too, see [the architecture](/ARCHITECTURE.md).

# Command line (`parse_args`)

Every ES option, same texts, same order of processing:

* `--home PATH` is handled first, in its own loop, before any setting is
  read; the second loop then sees `--home` and its value as unknown
  arguments.
* `--resolution`, `--screensize`, `--screenoffset` (2 values),
  `--screenrotate`, `--monitor` (1 value) use C's `atoi` (`es_main::atoi`)
  and print `Invalid <x> supplied.` (no newline) on stderr when the value
  is missing.
* Switches: `--gamelist-only`, `--ignore-gamelist`, `--show-hidden-files`,
  `--draw-framerate`, `--no-exit`, `--no-confirm-quit`, `--no-splash`,
  `--debug` (also `HideConsole` off and the debug log level),
  `--fullscreen-borderless`, `--windowed`, `--vsync on|1|other`,
  `--max-vram N`, `--force-kiosk`, `--force-kid`,
  `--force-disable-filters`, `--scrape`, `--help` / `-h`.
* MiSTerStation adds `--video fbdev|sdl|desktop` (setting `VideoDriver`)
  and `--renderer software|gl|gl-legacy|vulkan` (setting `Renderer`);
  a missing value prints `Invalid video driver supplied.` /
  `Invalid renderer supplied.`, as does an invalid renderer, and exits
  like ES's invalid values. Both settings are saved with the others
  (marked `(p)` in the help).
* Batocera's options are added too (`--video FILE` when the value is not
  a driver name, `--videoduration`, `--exit-on-reboot-required`,
  `--no-startup-game`, `--splash-image`, `--fullscreen`,
  `--anti-aliasing`), with the boot video mode and the ready flag
  `/tmp/emulationstation.ready` written before the main loop: see
  [Batocera settings and startup](/porting/batocera-settings-startup.md).
* `--help` prints ES's text byte for byte (checked against the C++
  literal) plus a `MiSTerStation:` section before `Generic switches:`.
* Exit codes are ES's: `--help` and every invalid value exit with 0;
  a config directory that cannot be created, a window that cannot be
  initialized and an unknown system config error exit with 1.
* There is no `--version` in ES: like any unknown argument it is ignored.

# Startup

`run(argv)` in ES's order:

1. `parse_args`; verify or create `~/.emulationstation`.
2. `Log::init`, `Log::open`, the version line; an `OnExit` guard closes
   the log on every return (`atexit(&onExit)`).
3. `SystemScreenSaver::new()` (registers itself with the window),
   `PowerSaver::init`, `ViewController::init`, `CollectionSystemManager::init`,
   `MameNames::init`.
4. Unless `--scrape`: the platform state is built from the settings
   (`video_config_from_settings`, see below), the display opened and the
   renderer installed (`Renderer::init`'s `createWindow`), then
   `window::init()` (which also registers the theme extras)[^es-window]. Failure logs
   `Window failed to initialize!` and exits with 1. Splash:
   `Loading system config...`.
5. `loadSystemConfigFile`: on error, the same `GuiMsgBox` with a `QUIT`
   button pushing `Event::Quit`.
6. `--scrape`: `run_scraper_cmdline()` and exit with its status.
7. `ViewController::preload`, splash `Done.`, `InputManager::init` with the
   event source of the display, then `goToStart` or the first-run
   `GuiDetectDevice` when `es_input.cfg` is missing or no device is
   configured.

Batocera's additions (see the
[integration pass](/porting/batocera-integration.md)): `VSync` takes the
VSYNC row's `SavedVSync` unless `--vsync` is given; LOG LEVEL is applied
once the log is open; the game trait provider and the game menu are
registered after `MameNames::init`; after the splash, the system volume
is restored from `audio.volume` when set and, with the MiSTer system
menus on, the boot tasks start on a thread; once the systems are loaded,
the first system's theme becomes the UI theme. At exit,
`ViewController::saveState` runs after the GUIs are removed, before the
systems are deleted.

`VideoConfig` reads what `Renderer::createWindow` reads (`MonitorID`,
`WindowWidth/Height`, `ScreenWidth/Height`, `ScreenOffsetX/Y`,
`ScreenRotate`, `Windowed`, `FullscreenBorderless`), `VSync`
(`setSwapInterval`), `BackgroundJoystickInput` (`InputManager::init`'s
SDL hint)[^es-renderer][^es-input], and `VideoDriver`, `Renderer`,
`FbDevice`. An unknown `VideoDriver` or `Renderer` value is logged and
the window fails to initialize.

# Main loop

`main_loop` is ES's loop over a `MainLoopHooks` trait (`EsLoop` in the
program, a scripted fake in the tests):

* `ps_standby = PowerSaver::getState() && ticks - ps_time > getMode()`;
  standby waits with `PowerSaver::getTimeout()`, otherwise polls.
* Every queued event is parsed (`InputManager::parseEvent`); `Quit` ends
  the loop after the current frame. A standby wait ended by an event sets
  `lastTime` (no frame-time jump); a timeout only resets `ps_time`.
* Sleeping: `lastTime = now`, 1 ms delay, no frame.
* `deltaTime < 0` becomes 1000. Then `window::update`, `window::render`,
  `renderer::swap_buffers`, `Log::flush`.
* `SDL_GetTicks` is `video_component::get_ticks` (milliseconds since the
  first call), cast to `int` like ES.
* `quitES`'s `SDL_QUIT` is `platform::take_pushed_quit_event()`, polled
  after the input queue (and before a wait); F4 and the error box's `QUIT`
  push `Event::Quit` into the input manager's queue.
* `Event::Other` (mouse, window, any SDL event ES ignores) ends waits and
  resets the counters like in ES.

# Shutdown

ES's order: GUIs above the view controller removed, `InputManager::deinit`,
`Window::deinit` + `Renderer::deinit` (display closed, then the event
source dropped: `SDL_Quit`), MiSTer screen handed back,
`VideoVlcComponent::deinit` (`video::deinit()`), `MameNames::deinit`,
`CollectionSystemManager::deinit`, `waitForGamelistWrites`,
`SystemData::deleteSystems`, `waitForGamelistWrites` again (Rust threads
are not joined at exit, ES's futures are), `processQuitMode`,
`ProfileDump`, `EmulationStation cleanly shutting down.`, log closed.

# Platform relaunch (`SharedPlatform`)

`PlatformState` holds the `VideoConfig`, a platform factory
(`backend::create`, replaceable in tests) and, on a MiSTer, the screen
owner. `SharedPlatform(Rc<RefCell<PlatformState>>)` is registered with
`file_data::launch_platform::set`; `FileData::launch_game` calls it:

| `launchGame` step | `SharedPlatform` |
|---|---|
| after `InputManager::deinit` + `Window::deinit` | `release(events, for_core)`: drops the shut-down event source, `renderer::deinit()` (window destroyed, `SDL_Quit`); for a MiSTer core also `FbOwner::release_for_core()` |
| before `Window::init` | `reacquire(for_core)`: for a core `FbOwner::acquire()` first (the device it returns is used), then a new platform: `renderer::init` and the event source returned for `InputManager::init` |

A display that cannot be reopened returns no event source: `Window::init`
then fails, as ES ignores its result there.

# MiSTer

When `framebuffer::is_mister()` and no `--video` was given, the driver
is `fbdev`. `FbOwner` is created with `FbDevice` and a resolution
(`mister_resolution`: `WindowWidth` x `WindowHeight` when both are set,
`fb_cmd1` fixed size; otherwise `Resolution::Auto` 640x480), the screen
acquired before the display is opened, `SIGUSR1`
(`install_reclaim_signal_handler`) and `SIGTERM` handlers installed[^mister].
If the owner cannot be created (no uinput), the framebuffer is used
without ownership.

In the main loop (`EsLoop::platform_step`, at the top of each
iteration):

* `SIGTERM` (`misterstation.sh --stop`) quits like `SDL_QUIT`; shutdown
  presses F12 to show Main's menu.
* `take_reclaim_request()` re-acquires the screen and recreates the
  display (input, window and renderer reinitialized, like a launch
  without a game).
* `FbOwner::poll()` once a second: `Shown` recreates the display,
  `Hidden` stops drawing (no update, no render) until shown again, a
  signal or a core, `CoreRunning` (a core loaded from Main's OSD) releases
  everything like `launchGame`, sleeps in `wait_until_menu()`, then takes
  the screen back.
* Power-saver waits are cut in 250 ms slices so the signals and the
  once-a-second check still run; a slice ended by them counts as a
  timeout.

# SystemScreenSaver

* `SystemScreenSaver::new()`[^es-screensaver-h] returns `Rc<RefCell<_>>` and calls
  `window::set_screen_saver`; the constructor removes the subtitle file
  and creates `~/.emulationstation/tmp/`. `Drop` is the destructor.
* States, fades (300 ms), swap timeouts (`ScreenSaverSwapVideoTimeout`,
  `ScreenSaverSwapMediaTimeout`), `PowerSaver` instant mode skipping the
  fade, `runningScreenSaver`, background audio with `PowerSaver::pause`,
  custom media (`SlideshowScreenSaverMediaDir`, filters, recursion), game
  info subtitles (`writeSubtitle`), stretch, the controls of
  `inputDuringScreensaver` (next, previous, favorite, select / launch
  through `ViewController`), `DefaultScreenSaverCollection` edit mode and
  `screensaver-game-select` events are ES's.
* Videos come from `video::create_video_component(VideoUse::ScreenSaver)`
  (VLC, omxplayer, FFmpeg or the null player).
* Batocera's additions[^batocera-ss]: the game info, marquee, decoration
  and clock overlay (`system_screen_saver::game_overlay`, Batocera's
  `GameScreenSaverBase`), which replaces the game info subtitles (only
  written for omxplayer now); the custom video folder of "random video";
  the next video when one ends; `StopMusicOnScreenSaver` through
  `set_music_hooks`. The media are fitted and clipped in the decoration's
  viewport (the whole screen without decoration, as ES).
* Boot video (`--video FILE`): the players now report the end of the
  file (`set_on_video_ended`), so the boot video stops there, like
  Batocera's `playVideo`[^batocera-ss].
* Background indexing (`BackgroundIndexing`): `FileData` is `Rc` and
  cannot cross threads, so the four media getters' inputs (metadata and
  the local-art base path) are copied on the main thread, from the first
  game not indexed yet (`lastIndex`), and the thread makes the same
  `exists` calls (`MediaProbe`, tested against the getters).

# ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `SystemScreenSaver::startScreenSaver` fallback (`SystemScreenSaver.cpp:295-297`[^es-screensaver]) | only setting a video or an image resets the swap timer: past the swap timeout, "dim", "black" (and "random video" without videos) stop and restart on every frame (subtitle file removal, `PowerSaver` reset, and with `BackgroundIndexing` a new indexing thread per frame) | the fallback resets the timer: they restart once per swap timeout |
| `--vsync` / `--max-vram` as the last argument | read `argv[argc]` and crash | the missing value reads as `""` (vsync off, 0 MB) |
| `isFileVideo` on a path without a dot | throws | not a video |
| `stopScreenSaver` with indexing on and no thread ever started | joins an uninitialized `mThread` | `Option<JoinHandle>` |
| favorite toggle in the screensaver without a current game | asserts | does nothing |
| `--scrape` with the splash on | `renderLoadingScreen` throws (no fonts) | the loading screen is drawn without text, logged |

# Preserved quirks

* `--max-vram` does not skip its value, which is parsed again as an
  argument (and ignored as an unknown one).
* `--help` and invalid option values exit with status 0.
* `pickGameListNode` refills and reshuffles the list on each of the 200
  retries of "random video" when no game has a video.
* Custom media matching both filters (or every file when both are empty)
  are listed twice.
* Slideshow events pass the file name, random video events the path.
* An out-of-range `ScreenRotate` draws nothing (black screen), see the
  backend notes.

# Deliberate differences

| ES | Here | Why |
|---|---|---|
| indexing thread reads `FileData` | strings copied on the main thread | `Rc` is not `Send` |
| unused `getEditingCollection()` call in `handleScreenSaverEditingCollection` | dropped | no effect |
| `renderScreenSaver` copies `ScreenSaverBehavior` (and, over a video, `ScreenSaverGameInfo`) with `getString` on every frame | compared in place through `settings::get_string_with` | same comparisons, no allocation per frame (see the [core utilities notes](/porting/core-utils.md), "Performance: the lookup cache") |
| `window.pushGui(ViewController::get())` in `main` | the view controller's forwarding GUI is pushed by `view_controller::init()` (contract); `main` records its id for the shutdown loop | the forwarding GUI belongs to the view controller port |

# Verification

* `cargo test --lib es_main`: 22 tests (every option, Batocera's options
  and boot video loop, missing and
  invalid values, `--help`, unknown options, `atoi`, `VideoConfig` for
  each driver and renderer, MiSTer default driver and resolution, config
  directory creation, missing `es_systems.cfg`, launch platform with a
  fake factory and screen owner, main loop timing: polling, quit, sleep,
  negative delta, power-saver standby, platform steps).
* `cargo test --lib system_screen_saver`: 19 tests with fixture systems
  and the null video player (dim/black rendering, swap timer reset, random
  video fades and swaps with game info, fallback, instant mode,
  slideshow, custom media, controls, indexing probes, registration;
  Batocera's overlay, marquee, clock, decorations, custom videos and the
  next video, music hooks).
* `cargo run -- --help` matches ES's help text; `--renderer foo` prints the
  error and exits with 0. A full run needs the views (`ViewController`)
  and `CollectionSystemManager`, ported separately.

[^es-main]: EmulationStation main.cpp
[^es-screensaver]: EmulationStation SystemScreenSaver.cpp
[^es-screensaver-h]: EmulationStation SystemScreenSaver.h
[^es-renderer]: EmulationStation Renderer.cpp
[^es-window]: EmulationStation Window.cpp
[^es-input]: EmulationStation InputManager.cpp
[^mister]: MiSTerStation on MiSTer FPGA
[^batocera-ss]: Batocera screensaver and video
