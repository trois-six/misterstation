---
type: Porting Notes
title: Main program and screensaver (main.cpp, SystemScreenSaver)
description: How ES's main.cpp (command line, startup, main loop, shutdown) and SystemScreenSaver map to es_main.rs and system_screen_saver.rs, with the platform relaunch design, the frame pacing, the frame elision and the MiSTer screen ownership in the main loop, the ES bugs fixed, preserved quirks and deliberate differences.
tags: [porting, es-app, main, command-line, main-loop, frame-pacing, performance, power-saver, screensaver, platform, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-27T12:00:00Z }
sources:
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: es-screensaver, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemScreenSaver.cpp, title: SystemScreenSaver.cpp }
  - { id: es-screensaver-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemScreenSaver.h, title: SystemScreenSaver.h }
  - { id: es-renderer, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp, title: Renderer.cpp }
  - { id: es-window, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp, title: Window.cpp }
  - { id: es-input, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp, title: InputManager.cpp }
  - { id: mister, resource: /MISTER.md, title: MiSTerStation on MiSTer FPGA }
  - { id: batocera-ss, resource: /porting/batocera-screensaver-video.md, title: "Batocera screensaver and video" }
  - { id: baseline, resource: /research/performance-baseline.md, title: "Performance baseline (wave 6, phase A)" }
  - { id: mister-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb.c, the MiSTer framebuffer driver" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
---

# Scope

| ES | Rust |
|---|---|
| `es-app/src/main.cpp` | `src/app/es_main.rs` (`src/main.rs` calls `es_main::main()`) |
| `es-app/src/SystemScreenSaver.{h,cpp}` | `src/app/system_screen_saver.rs` |

Both follow ES function by function[^es-main][^es-screensaver]. The
platform layer ES gets from SDL (window creation inside `Window::init`,
`SDL_Quit` around games, `SDL_PushEvent(SDL_QUIT)`) is done in
`es_main.rs` too, see [the architecture](../ARCHITECTURE.md).

# Command line (`parse_args`)

Every ES option, same texts, same order of processing:

* `--home PATH` is handled first, in its own loop, before any setting is
  read; the second loop then sees `--home` and its value as unknown
  arguments.
* `--resolution`, `--screensize`, `--screenoffset` (2 values),
  `--screenrotate`, `--monitor` (1 value) use C's `atoi` (`c_num::atoi`)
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
  [Batocera settings and startup](batocera-settings-startup.md).
* `--help` prints ES's text byte for byte (checked against the C++
  literal) plus a `MiSTerStation:` section before `Generic switches:`,
  except where ES names itself (see
  [Deliberate differences](#deliberate-differences)).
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
   `PowerSaver::init`, `ViewController::init`, `CollectionSystemManager::init`.
   ES's `MameNames::init` is not called: the MAME names are read on their
   first lookup (see [Deliberate differences](#deliberate-differences)).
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
[integration pass](batocera-integration.md)): `VSync` takes the
VSYNC row's `SavedVSync` unless `--vsync` is given; LOG LEVEL is applied
once the log is open; the game trait provider and the game menu are
registered where ES calls `MameNames::init`; after the splash, the system volume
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
* Sleeping: `lastTime = now`, no frame, then a wait for the event that
  wakes the window, at most one frame period (ES: a 1 ms delay, see
  [frame pacing](#frame-pacing)).
* `deltaTime < 0` becomes 1000. Then `window::update`, `window::render`,
  `renderer::swap_buffers`, `Log::flush`, then the frame pacing wait.
* `SDL_GetTicks` is `video_component::get_ticks` (milliseconds since the
  first call), cast to `int` like ES.
* `quitES`'s `SDL_QUIT` is `platform::take_pushed_quit_event()`, polled
  after the input queue (and before a wait); F4 and the error box's `QUIT`
  push `Event::Quit` into the input manager's queue.
* `SIGTERM`: SDL turns it into `SDL_QUIT` for ES (and still does with the
  SDL backend). With the native backends (framebuffer, desktop window),
  `create_platform_state` installs a handler where ES initializes SDL; it
  sets a flag polled with the pushed quit, and writes the power saver's
  refresh descriptor so that a wait for events ends whichever thread got
  the signal: the program shuts down like on `SDL_QUIT` (gamelists and
  settings saved, log closed). Before that point, as in ES before
  `SDL_Init`, the signal's default action applies.
* `Event::Other` (mouse, window, any SDL event ES ignores) ends waits and
  resets the counters like in ES.
* Besides input and the refresh descriptor, the wait also ends on the
  descriptors registered with `core::wait_fds` (the overlays' netlink
  sockets, the mixer's control events, the `Volume.dat` watch): the
  native backends add them to their `poll` set, SDL uses a helper thread
  only while something is watched (see the
  [overlays notes](batocera-overlays.md), "Watched descriptors").

## Frame pacing

ES's loop is paced by its swap: `SDL_GL_SwapWindow` blocks until the
vertical blank with `VSync` (on by default), so a static screen costs one
redraw per refresh. The software renderer presents nothing when nothing
changed, so before this pass nothing blocked and the loop spun at
13,000-43,000 iterations per second on every static screen, 77-89 % of a
core[^baseline]. The loop now runs at most one frame per display refresh:

* `renderer::swap_buffers` returns a `Swap`: `Unchanged` (nothing shown,
  nothing waited), `Presented` (shown without waiting), `Synced` (shown
  after a wait for the vertical blank). The software backend reports what
  its surface did (`Surface::synced`): the framebuffer waits on
  `FBIO_WAITFORVSYNC` before each copy (MiSTer_fb supports it with its
  vsync interrupt[^mister-fb]; a wait that does not block, as on the
  Raspberry Pi's vc4 DRM framebuffer, stops counting as synced after a
  few frames, see the [native backend notes](backend-native.md)), the
  SDL window surface and the desktop
  window never wait. The GPU backends keep the trait's default, `Synced`:
  they swap every frame and their swap waits with `VSync`, as in ES.
* After a frame that is not `Synced`, `pace` waits until one frame period
  after the frame's start (nothing when the frame took longer). The
  period is `1000 / refresh rate` milliseconds rounded down
  (`frame_period_ms`): 16 ms at 60 Hz, 20 at 50 Hz, a little shorter than
  the display's so a paced loop never falls behind it. The refresh rate
  comes from the platform (`Platform::refresh_rate`, kept by
  `PlatformState` and updated when a launch reopens the display): the
  framebuffer mode's timings (`pixclock` and margins, the kernel's
  `fb_var_to_videomode` arithmetic), SDL's desktop display mode, or 60 Hz
  when unknown (MiSTer_fb sets no pixel clock; the desktop window).
* The wait is a wait for input (`MainLoopHooks::wait_input`): an event
  ends it at once and is kept (`EsLoop::held`) for the next poll, so a key
  press is handled immediately instead of at the next frame. Only one wait
  in a row ends early: after a frame started by an event the wait is a
  plain delay of the rest of the period, so a stream of events (a noisy
  analog stick, an `eventfd` refresh) runs at most two frames per period.
* A `Synced` frame does not wait more: the vertical blank paced it, and
  waiting after it would risk missing the next one (ES starts the next
  frame right after its swap too).
* The loop does not wait after the frame that handled `SDL_QUIT`.
* `deltaTime` stays the time between frame starts, so animations, timers
  and the screensaver run at the same speed; paced frames get 16-17 ms
  deltas like ES's vsynced frames, where the spinning loop gave 0-1 ms.
* The power-saver wait (`SDL_WaitEventTimeout` while in standby), its
  timeouts, `ps_time` and `lastTime` handling are unchanged; the pacing
  wait comes after the frame, where ES's swap blocks.
* `EsLoop::frame` takes the pending refresh event
  (`power_saver::take_refresh_event`) before `window::update`: the update
  takes everything posted until then, a later push wakes the next wait.
  Before, only an update with posted work drained the `eventfd`, so a
  volume change from another thread (which posts nothing) left it
  readable and every power-saver wait returned at once.

## Frame elision

A static screen used to run a whole frame per refresh: the update, then
the render (every component records its draw calls, every vertex is
transformed and bounded) and the comparison of the display list with the
last one, only to find nothing to draw (0.2-1.2 ms on the DE10-Nano[^baseline],
1-7 % of a core). `EsLoop::frame` now always runs `window::update` (timers,
the screensaver countdown, animations and posted work advance exactly as
before) and renders and swaps the frame only when `frame_elision` says it
can change the screen (owner's decision of 2026-11-09: skipping frames
that cannot change is allowed; not in ES):

* **Requests** since the last rendered frame: `frame_elision::request`
  on the UI thread, `frame_elision::wake` from any thread. Every source of
  change asks: input and text input (`window::input`, `window::text_input`),
  posted work and every refresh pushed by another thread
  (`power_saver::push_refresh_event`: posted functions, texture loads,
  HTTP answers, file and network events, volume changes), deferred calls,
  a GUI pushed or removed, help prompts set, a texture updated (a video
  frame, glyphs added to an atlas), the screensaver started, stopped or
  changing its picture, the window put to sleep or woken, a toast or a
  progress card on screen, a running `AnimationController` (also while
  delayed) or Batocera `animate_to`, a video's start delay while it
  changes the frame (ES's snapshot fading in over its first 200 ms and
  out over its last 200 ms, a snapshot still loading, and the end of the
  delay, whose render starts the video; in between, and through
  Batocera's whole delay, the loop is only woken for the next change by
  `power_saver::wake_in`), a video opening or playing (not a paused one,
  which shows its last picture; nor one in MiSTer's FPGA video layer
  under an unchanged frame, whose pictures reach the core without
  frames: see the [compositor notes](mister-fpga.md#buffers-and-pictures)),
  an image loading asynchronously (one that is drawn: a hidden image
  waits for its first draw, which starts its load, and shows nothing
  meanwhile, so it asks for nothing until it is shown; before 2026-11-27
  a theme's hidden image whose path was never drawn kept the loop
  rendering frames that changed nothing at 60 a second: carbon-batocera's
  and canvas's system views, 6 % of the DE10-Nano's CPU), a list
  stepping on its own while a direction is held or fading its title
  overlay (`IList::list_update`: between two steps the screen is static
  for up to 500 ms).
* **The power saver's own change tracking**, whatever its mode
  (`power_saver::frame_due`): a `pause()` without its `resume()`
  (animations, videos, scrapers), a Batocera `hold()` (storyboards,
  toasts, the volume box), and every `wake_in` deadline, which the port
  already sets for each change that comes with time alone: text and list
  marquees, the clock overlay, blinking cursors, password reveals, image
  playlists, animated images, nine-patch fades, list hold-scrolling.
* **Visible change**: one of the last `STATIC_FRAMES` (6, 100 ms at
  60 Hz) rendered frames changed the screen (`Swap` other than
  `Unchanged`). Whatever moves keeps every frame, announced or not, and
  so do animations that change the screen less often than every frame (a
  30 fps video, a slow marquee).
* **Render work**: the frame would start the screensaver or put the
  window to sleep, which `Window::render` does (`window::render_due`, the
  same tests).
* **Safety**: `SAFETY_MS` (250 ms) since the last rendered frame. A change
  no source announces shows within that time rather than at the next
  input.

A skipped frame returns `Swap::Unchanged`: the pacing then waits for input
until the end of the frame period, as after a frame that drew nothing.
Nothing else changes: `TextureResource::next_bind_generation` (the
texture cache's notion of a rendered frame) and the FPS limit only run in
rendered frames, the GPU backends delete dropped textures at the next
rendered frame (at most 250 ms later).

`MISTERSTATION_FRAME_SKIP=0` (or `off`) renders every frame as ES;
`MISTERSTATION_FRAME_SKIP=verify` renders every frame too and logs
`Frame elision: a frame that would have been skipped changed the screen`
for each one it would have skipped wrongly (a missing request).

Tests: `frame_elision` (the decision: requests, runs of unchanged frames,
the safety period across the tick wrap, wakes from another thread, reset
on a new display), `window_impl::tests::window_changes_ask_for_a_frame`
(every window source, `render_due` for the screensaver and sleep),
`power_saver::tests::animations_holds_and_deadlines_keep_frames_drawn`,
`animations::tests::a_running_animation_asks_for_its_frames`,
`i_list::tests::a_held_direction_asks_for_the_frames_between_its_steps`,
`video_component::tests::a_starting_or_playing_video_asks_for_its_frames`,
`image_component::tests::async_images_load_at_first_draw`,
`image_component::tests::a_hidden_loading_image_asks_for_no_frames`,
`renderer::tests::texture_updates_ask_for_a_frame`.

Under a screensaver that covers the screen with opaque pixels (black,
slideshow, video: every behavior but "dim", once started), the frames
that are rendered draw only what shows: the GUI stack, the help and
the frame rate under it are not drawn (`ScreenSaver::hides_screen`,
`window_impl::render`); they are still updated every frame, so their
timers, animations and videos run as in ES and the first frame after
the screensaver shows the state ES would. ES draws them on every frame
under the screensaver. Measured with callgrind over the `screensaver`
phase (360p): the slideshow 551.0 M -> 358.1 M instructions (1.64 M ->
1.06 M per loop: its frames change with every image), the black
screensaver 105.6 M -> 95.3 M (its static frames were already skipped);
dim unchanged. On the DE10-Nano: about 1 ms less per slideshow frame,
for as long as the screensaver runs. Test:
`window_impl::tests::nothing_is_drawn_under_an_opaque_screensaver`.

Not done: the loop still wakes at the refresh rate to run the update
while nothing animates (about 30-40 k instructions per frame); blocking in
the wait for input until the next `wake_in` deadline would remove those
60 wake-ups per second, but needs every time-driven update to set a
deadline, which only part of them do (the same set the 250 ms safety
covers).

# Shutdown

ES's order: GUIs above the view controller removed, `InputManager::deinit`,
`Window::deinit` + `Renderer::deinit` (display closed, then the event
source dropped: `SDL_Quit`), MiSTer screen handed back,
`VideoVlcComponent::deinit` (`video::deinit()`), `MameNames::deinit`,
`CollectionSystemManager::deinit`, `waitForGamelistWrites`,
`SystemData::deleteSystems`, `waitForGamelistWrites` again (Rust threads
are not joined at exit, ES's futures are), `processQuitMode`,
`ProfileDump`, `MiSTerStation cleanly shutting down.` (ES logs its own
name), then `main`'s locals: the screensaver (`~SystemScreenSaver`) and
the window (`~Window`: its remaining GUIs, the view controller and its
views last), log closed.

* `run`'s `WindowLocals` are ES's `Window window; SystemScreenSaver
  screensaver(&window);`: dropped on every return of `run` after they are
  made, they take the screensaver from the window and delete the GUIs
  and the view controller (`view_controller::deinit`) before `run`
  returns. A port bug fixed (found on the cabinet and the Raspberry Pi
  board): the thread-local window kept them until the thread-local
  destructors of `std::process::exit`, where a video screensaver
  stopping its audio reached the music state already destroyed and the
  release build aborted when quitting (or on `SIGTERM`) during the video
  screensaver. `audio_manager::set_video_playing` also does nothing once
  the music state is gone.

# Platform relaunch (`SharedPlatform`)

`PlatformState` holds the `VideoConfig`, a platform factory
(`backend::create`, replaceable in tests) and, on a MiSTer, the screen
owner. `SharedPlatform(Rc<RefCell<PlatformState>>)` is registered with
`file_data::launch_platform::set`; `FileData::launch_game` calls it:

| `launchGame` step | `SharedPlatform` |
|---|---|
| after `InputManager::deinit` + `Window::deinit` | `release(events, for_core)`: drops the shut-down event source, `renderer::deinit()` (window destroyed, `SDL_Quit`); for a MiSTer core also `FbOwner::release_for_core()`, for another command `ScreenOwner::before_command()` (MiSTer: one framebuffer page while it runs) |
| before `Window::init` | `reacquire(for_core)`: for a core `FbOwner::acquire()` first (the device it returns is used), for another command `ScreenOwner::after_command()` (MiSTer: the two pages again), then a new platform: `renderer::init` and the event source returned for `InputManager::init` |

A display that cannot be reopened returns no event source: `Window::init`
then fails, as ES ignores its result there.

# MiSTer

When `framebuffer::is_mister()` and no `--video` was given, the driver
is `fbdev`. `FbOwner` is created with `FbDevice` and a resolution
(`mister_resolution`: `WindowWidth` x `WindowHeight` when both are set,
`fb_cmd1` fixed size; otherwise `Resolution::Auto` 640x480), the screen
acquired before the display is opened, the `SIGUSR1` handler
(`install_reclaim_signal_handler`) installed (and, as with every native
backend, the `SIGTERM` one)[^mister].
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
  timeout. Pacing waits (shorter than a slice) go through the same path.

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
| `renderScreenSaver` copies `ScreenSaverBehavior` (and, over a video, `ScreenSaverGameInfo`) with `getString` on every frame | compared in place through `settings::get_string_with` | same comparisons, no allocation per frame (see the [core utilities notes](core-utils.md), "Performance: the lookup cache") |
| `window.pushGui(ViewController::get())` in `main` | the view controller's forwarding GUI is pushed by `view_controller::init()` (contract); `main` records its id for the shutdown loop | the forwarding GUI belongs to the view controller port |
| the loop is paced by `SDL_GL_SwapWindow` (vertical blank) | `pace`: after a frame whose swap did not wait for the vertical blank, a wait for input until one frame period after the frame's start ([frame pacing](#frame-pacing)) | the software renderer presents nothing on a static screen; without it the loop spins a core |
| every frame of the loop is rendered and swapped | a frame that cannot change the screen is updated but neither rendered nor swapped ([frame elision](#frame-elision)); `MISTERSTATION_FRAME_SKIP=0` restores ES's behavior | the owner's decision of 2026-11-09: the same pixels on screen, without recording and comparing a static frame 60 times per second |
| every GUI is drawn under the screensaver | under an opaque screensaver (not dim) the GUIs, help and frame rate it hides are updated but not drawn | same pixels: the screensaver's full-screen black comes first in its drawing; up to a third of a slideshow frame's work |
| `SDL_Delay(1)` while the window sleeps | a wait for input of at most one frame period | same responsiveness (input ends it) without 1,000 wake-ups per second |
| `MameNames::init()` in `main`, before the systems load: `mamenames.xml`, `mamebioses.xml` and `mamedevices.xml` read and their "Parsing XML file" lines logged at every start | read on the first lookup (Batocera-style laziness): the first arcade or Neo Geo game, while its system loads, so the lines move there; never without such a system | 73 M instructions (about 0.12 s on the DE10-Nano) and 1 MB saved at the start of a setup without arcade or Neo Geo; the read stays inside the system loading (no visible delay later) |
| ES names itself: `--help`'s first lines (`EmulationStation, a graphical front-end for ROM browsing.`, `Written by Alec "Aloshi" Lofquist.`, `Version 2.12.0rp-dev, built ...`), `Game and settings visibility in ES and behaviour of ES:`, `changed via EmulationStation UI.`, the first log line (`EmulationStation - v2.12.0rp-dev, built ...`), `EmulationStation cleanly shutting down.`, `Restarting EmulationStation` | MiSTerStation's name: `MiSTerStation, a graphical front-end for ROM browsing.`, `Ported from EmulationStation, written by Alec "Aloshi" Lofquist.`, `Version <MiSTerStation's version>, built ...` (`MISTERSTATION_VERSION_STRING`, as the main menu's footer), `... in MiSTerStation and behaviour of MiSTerStation:`, `via MiSTerStation UI.`, `MiSTerStation - v<its version>, built ...`, `MiSTerStation cleanly shutting down.`, `Restarting MiSTerStation`; the documentation link (`retropie.org.uk/docs/EmulationStation/`) and the `.emulationstation` paths kept | the owner's decision: what the user reads names MiSTerStation[^decisions]; nothing reads these lines (the log's program name is not a marker other programs look for); ES's version stays where programs read it (ScreenScraper's software name, the web API's `caps`) |
| `SIGTERM` becomes `SDL_QUIT` (SDL's handler) | the same with the SDL backend; the native backends install their own handler, which ends the wait for events ([main loop](#main-loop)) | without SDL, the signal killed the program without the clean shutdown |

# Performance

Frame pacing, measured with the wave 6 harness[^baseline] (labels
`groupA-before` / `groupA-after`, `--tool stats,callgrind`, development
PC under heavy parallel load, desktop window under Xvfb: timings are
noisy, loop counts, syscalls and `Ir` are not):

| Scenario / phase | loops/s | CPU % | read syscalls | callgrind `Ir` of the phase |
|---|---|---|---|---|
| idle / idle (10 s) | 8,190 -> 59.9 | 19.0 -> 2.5 | 163,649 -> 1,198 | 2,753 M -> 268 M |
| screensaver-dim / screensaver | 11,843 -> 58.6 | 37.8 -> 2.4 | 243,960 -> 1,216 | 1,095 M -> 269 M |
| screensaver-black / screensaver | 8,205 -> 59.2 | 31.6 -> 3.3 | 166,940 -> 1,206 | 3,060 M -> 280 M |
| screensaver-slideshow / screensaver | 24,733 -> 58.9 | 66.5 -> 4.4 | 597,632 -> 1,508 | 6,321 M -> 3,556 M |
| dialogs / msgbox-idle | 13,845 -> 61.3 | 55.7 -> 2.3 | 82,902 -> 368 | 586 M -> 106 M |
| gamelist-basic / list-idle | 17,388 -> 61.0 | 81.0 -> 2.3 | 104,646 -> 366 | 2,172 M -> 190 M |
| gamelist-detailed / list-idle | 12,259 -> 58.3 | 86.3 -> 6.0 | 73,468 -> 350 | 1,808 M -> 604 M |
| system-scroll / hold | 3,618 -> 70.3 | 89.3 -> 28.2 | | |
| launch / after (back from the game) | 16,659 -> 61.3 | 85.0 -> 6.3 | 99,938 -> 368 | |

* Static screens: the loop runs at the refresh rate instead of spinning.
  An idle frame costs 86-120 k instructions on the system view (the
  desktop window's event pumping during the wait adds about 30 k; the
  framebuffer's wait is one `poll`), so at 60 Hz on the DE10-Nano (600 M
  instructions per second) about 1.2 % of a core on the system view and
  5 % in a detailed game list (509 k per frame), against a whole core
  before: about 95 % of one A9 core freed whenever the screen is static.
* Animations keep their durations: system carousel 297 -> 294 ms, message
  box close fade 250 -> 250 ms, game launch animations 697 / 611 -> 713 /
  602 ms (presenting frames, first to last). Drawn frames per second are
  capped at the refresh rate (the unpaced loop drew up to 450 per second
  during the carousel animation on the PC); a drawn frame costs the same.
  Grid list holds draw more frames than before (154 -> 179-262 in 4 s):
  frames now get ES's 16-17 ms deltas instead of 0-1 ms ones.
* Screenshots are identical except where the scenario races an animation
  (the system view's info bar band, also different between two runs of
  the same build) and the slideshow's random image.
* RAM: one `Option<Event>` and an `i32`; no thread, timer or descriptor.

# Verification

* `cargo test --lib es_main`: every option, Batocera's options
  and boot video loop, missing and
  invalid values, `--help`, unknown options, `atoi`, `VideoConfig` for
  each driver and renderer, MiSTer default driver and resolution, config
  directory creation, missing `es_systems.cfg`, launch platform with a
  fake factory and screen owner (and its refresh rate), main loop timing:
  polling, quit, sleep, negative delta, power-saver standby, platform
  steps, frame pacing (unchanged and presented frames wait the rest of
  the period, an event ends the wait once, synced and long frames do not
  wait, the period of each refresh rate, the held event of `EsLoop`).
* Measured with the wave 6 harness[^baseline], see
  [Performance](#performance).
* `cargo test --lib system_screen_saver`: 19 tests with fixture systems
  and the null video player (dim/black rendering, swap timer reset, random
  video fades and swaps with game info, fallback, instant mode,
  slideshow, custom media, controls, indexing probes, registration;
  Batocera's overlay, marquee, clock, decorations, custom videos and the
  next video, music hooks).
* `cargo run -- --help` matches ES's help text (MiSTerStation's name
  and version where ES names itself); `--renderer foo` prints the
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
[^baseline]: Performance baseline (wave 6, phase A)
[^mister-fb]: MiSTer_fb.c, the MiSTer framebuffer driver
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
