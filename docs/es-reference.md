---
type: Playbook
title: Reference comparison against the real EmulationStation
description: How MiSTerStation is checked against the real EmulationStation - building the pinned ES and its test harness, the differential tests, headless runs and screen comparisons, the sweep of 23 RetroPie and Batocera themes (on the PC, on a GPU and on a MiSTer) - and the differences that are accepted, with their reasons.
tags: [testing, differential, reference, emulationstation, theme-sweep, freetype, gpu, mister]
status: draft
sources:
  - { id: es, resource: "https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d", title: "EmulationStation (RetroPie fork)" }
  - { id: es-cmake, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/CMakeLists.txt", title: "CMakeLists.txt" }
  - { id: es-string-util, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/StringUtil.cpp", title: "StringUtil.cpp" }
  - { id: es-time-util, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/TimeUtil.cpp", title: "TimeUtil.cpp" }
  - { id: es-font, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/Font.cpp", title: "Font.cpp" }
  - { id: es-renderer-gl21, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GL21.cpp", title: "Renderer_GL21.cpp" }
  - { id: es-menu-component, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/MenuComponent.cpp", title: "MenuComponent.cpp" }
  - { id: gl21-spec, resource: "https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf", title: "The OpenGL Graphics System 2.1, sections 3.8.8 (texture minification) and 3.8.9 (magnification)" }
  - { id: sdl-offscreen, resource: "https://github.com/libsdl-org/SDL/blob/release-3.2.x/src/video/SDL_egl.c", title: "SDL3 SDL_egl.c (the offscreen driver's EGL device, SDL_HINT_EGL_DEVICE)" }
  - { id: egl-device, resource: "https://registry.khronos.org/EGL/extensions/EXT/EGL_EXT_platform_device.txt", title: "EGL_EXT_platform_device" }
  - { id: pugixml, resource: "https://github.com/zeux/pugixml/tree/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38", title: "pugixml v1.15 (ES's submodule)" }
  - { id: carbon, resource: "https://github.com/RetroPie/es-theme-carbon/tree/b09973e0b0c589cb11fe772c169a6ff5d588b390", title: "RetroPie carbon theme" }
  - { id: retropie-esthemes, resource: "https://github.com/RetroPie/RetroPie-Setup/blob/master/scriptmodules/supplementary/esthemes.sh", title: "RetroPie-Setup esthemes.sh (RetroPie's theme list)" }
  - { id: batocera-themes, resource: "https://updates.batocera.org/themes.json", title: "Batocera's theme installer index" }
  - { id: batocera-es, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/2c29a330e487210a7d51ad2650bb7b280ea44c86", title: "Batocera EmulationStation 43.1" }
---

# Reference comparison against the real EmulationStation

EmulationStation has no test suite. MiSTerStation is therefore checked
against the real program, the pinned ES[^es], in three ways:

| Check | What is compared | When to run it |
|---|---|---|
| [Differential tests](#the-differential-tests) | functions: the same inputs to ES's code and to the port | every change (`cargo test`) |
| [Screen comparison](#screen-comparisons) | one screen of the default theme | a change to a component |
| [Theme sweep](#theme-sweep) | the main screens of 23 themes | a change to rendering, layout or themes |

## Quick start

```sh
scripts/build-es-reference.sh      # ES, FreeType and the harness (just es-reference)
scripts/test-es-reference.sh       # build if needed, run ES headless, run the tests
ES_KEYS=Return scripts/compare-screens.sh gamelist
tools/theme-sweep/theme_sweep.py fetch
tools/theme-sweep/theme_sweep.py run && tools/theme-sweep/theme_sweep.py report
```

Debian packages: `git cmake pkg-config g++ libsdl2-dev libfreeimage-dev
libfreetype-dev libcurl4-openssl-dev rapidjson-dev libasound2-dev
libgl1-mesa-dev libvlc-dev`, plus `xvfb x11-apps imagemagick xdotool` for
the headless runs and `fonts-droid-fallback`, the CJK font both programs
look for.

## Building the reference

`scripts/build-es-reference.sh` can be run again at any time: it keeps a
checkout at the right commit and rebuilds what changed. Everything goes to
`target/es-reference` (`ES_REFERENCE_DIR` names another folder):

| Path | Content |
|---|---|
| `src/` | ES at `d9efd746`, with pugixml at the commit of ES's submodule[^pugixml] |
| `src/emulationstation` | the ES program (ES's CMake writes it in the source tree)[^es-cmake] |
| `build/`, `build.log` | ES's build |
| `harness-build/es-harness` | the harness of the differential tests |
| `freetype/` | the FreeType both link |
| `freeimage3/` | FreeImage 3, when the system has none |
| `themes/carbon/` | RetroPie's carbon theme[^carbon] |

The options at the head of the script skip a part or change the sources.
The build is a Release build of ES's desktop OpenGL 2.1 renderer, without
CEC, Raspberry Pi or OMX parts. ES's sources are not patched. Three
choices matter:

* **The same FreeType on both sides.** Glyph sizes drive every text layout
  and change between FreeType releases: with Debian's 2.14.3, 721 of 1,508
  font comparisons differ. ES is linked with the FreeType that
  MiSTerStation compiles (`third_party/freetype`, 2.13.2 with security
  fixes), so that the tests check the port and not the distribution.
  `ES_REFERENCE_SYSTEM_FREETYPE=1` links the system's instead.
* **No fused multiply-add** (`-ffp-contract=off`). GCC makes them on ARM
  and Rust does not; they move the edges of SVG pictures.
* **FreeImage 3.** ES does not compile with FreeImage 4, which Debian now
  ships. Without FreeImage 3 on the system, the script takes Debian's last
  packages (amd64) from snapshot.debian.org, checks them and unpacks them
  under `freeimage3/`; nothing is installed. Without a network, copy both
  `.deb` files there first.

When the tests say `harness crashed on ping`, the harness no longer finds
one of its libraries after a system update: run the script again.

## The differential tests

`tests/es_reference_*.rs` send generated inputs to the harness and to the
port, and compare the answers. The harness
(`tools/es-reference/harness/`) is made of every source file of ES but
`main.cpp`, unchanged, a renderer that draws nothing, and a small server.

### Running them

`cargo test` runs them when the reference is built, and skips them with a
`skipped:` line when it is not. `just test-host` makes both a missing
reference and a known divergence failures.

| Variable | Effect |
|---|---|
| `ES_REFERENCE_REQUIRED=1` | fail when the reference is not built |
| `ES_REFERENCE_STRICT=1` | fail on known divergences too |
| `ES_REFERENCE_VERBOSE=1` | list the documented deviations met |
| `ES_REFERENCE_MAX_PRINT=N` | differences printed for a test (40) |
| `ES_REFERENCE_SEED=N` | seed of the random inputs |
| `ES_REFERENCE_ITERATIONS=N` | number of random inputs |

Every comparison is one of these:

* **equal**;
* a **documented deviation**: a difference on purpose, named in the test
  and explained in the porting notes. It is counted;
* a **known divergence**: a bug of the port that is reported and not fixed
  yet (`eq_or_known`). There is none;
* anything else **fails the test**, which prints the input and both
  answers.

### Coverage

| Test file | What it compares | Comparisons |
|---|---|---|
| `es_reference_utils.rs` | string, file system and time functions; XML reading and writing with pugixml's errors, on damaged documents too | ~82,500 |
| `es_reference_settings.rs` | defaults, reading and merging of `es_settings.cfg`, the file saved, byte for byte | ~660 |
| `es_reference_theme.rs` | carbon's 94 files, crafted themes for every error text, 400 random themes | ~1,900 |
| `es_reference_data.rs` | metadata, platforms, input configurations, MAME names | ~4,400 |
| `es_reference_gamelist.rs` | 150 random ROM folders and gamelists: the tree, names, sorts, and the `gamelist.xml` written back, byte for byte | ~4,400 |
| `es_reference_font.rs` | text sizes, wrapping and vertices for three fonts from 8 to 100 px; sizes and pixels of 322 SVG files | ~3,500 |
| `es_reference_launch.rs` | launch commands for 596 ROM names and 15 templates, against ES and Batocera | ~8,900 |

The launch test accepts a command that differs from ES's only where ES's
own command, really run, does something wrong: it executes a part of the
file name, or gives the program other arguments. There, MiSTerStation's
command must give the right arguments, or refuse the game.

The run takes about 30 seconds. `scripts/test-arm.sh` runs the same tests
with the port built for the DE10-Nano, under qemu, against the same
harness.

### Not compared

* **ES's undefined behavior**: reads past the end of a string in
  `scramble`[^es-string-util] and `stringToTime`[^es-time-util], or
  `getWrappedTextCursorOffset` with no width[^es-font]. The result is not
  reproducible.
* **Inputs that crash ES**. Theme fixtures named `es-crash-*.xml` run on
  the port only.
* **Pictures** other than SVG: ES reads them with FreeImage and
  MiSTerStation with a Rust library.
* **Log messages** and the order of a theme's elements.
* **The platform**: the harness is a 64-bit PC program. On ARM the tests
  accept what a 32-bit ES would answer for numbers out of range, and up to
  16 different pixels in an SVG picture, because the C library's `sinf`
  and similar functions are not the same.

### Accepted deviations

| Area | Difference | Why |
|---|---|---|
| Any | the ES bugs fixed: crashes, endless loops, reads past the end, wrong error texts | the project's rule; each porting note lists its own |
| Settings | Batocera's default values; `Renderer`, `VideoDriver` and `FbDevice` added | Batocera's behavior is the default; the settings are MiSTerStation's |
| Settings | the file is written only when it changes | it spares the SD card |
| Gamelists | unknown elements and attributes are kept | ES loses what other programs wrote |
| Gamelists | the entries of one file are merged; a listed file whose name starts with a dot is loaded hidden | Batocera's behavior |
| Gamelists | folders keep the metadata of games | Batocera's behavior |
| Gamelists | a second save leaves the entries where they are; one entry replaces both tags of a file | ES bugs fixed |
| Themes | a theme with Batocera's constructs loads in the `batocera` dialect | see the [theme notes](porting/batocera-theme.md) |
| Input | CEC keys have their names without libCEC | the names are useful in logs |

## Running ES headless

```sh
tools/es-reference/run-es-headless.sh [OUT.png] [SECONDS] [-- ES ARGUMENTS]
```

The script starts ES under Xvfb on a copy of
`tools/es-reference/fixtures/home` (two systems, five games, a keyboard
configuration) with the carbon theme, sends the keys of `ES_KEYS`
(`"Return Down"`, X key names), takes a picture, then quits ES and checks
that it exits cleanly. `ES_RESOLUTION="640 480"` changes the size. ES's
log is copied to `target/es-reference/es_log.txt`.

It forces X11 so that the window never opens on a Wayland desktop, and
Mesa's software rasterizer (llvmpipe) so that the picture does not depend
on the machine's GPU.

`ES_GL_DUMP=DIR` writes the draw calls of the last frame in
`DIR/frame.txt` (textures, filters, matrices, vertices) and the textures.
It is the way to find why a screen differs: it gives ES's exact positions,
sizes and filters.

# Screen comparisons

```sh
scripts/compare-screens.sh NAME [SECONDS]       # system view
ES_KEYS=Return scripts/compare-screens.sh list  # game list
ES_KEYS=F5 scripts/compare-screens.sh menu      # main menu
ES_GPU=0 scripts/compare-screens.sh NAME        # both programs on a GPU
```

It runs ES and MiSTerStation (`target/release/misterstation`, or
`MISTERSTATION_BIN`) on the same home with the same keys, waits for the
transitions (`ES_SETTLE`, 2 seconds) and writes
`target/es-reference/screens/NAME-{es,ms,diff}.png`. The figure printed is
ImageMagick's: it adds up the differences above 2 %, and is not a number
of pixels.

The screens are never identical, because Batocera's features show. At
1280x720 with the software renderer, expect:

| Screen | Figure | Causes |
|---|---|---|
| System view | about 2,480 | Batocera's help prompts; the selected logo (llvmpipe) |
| Game list | about 2,970 | Batocera's help prompts |
| Main menu | about 6,650 | Batocera's entries; the frame, 2 pixels shorter; the footer |

* **The selected logo** is drawn at its own size. OpenGL then takes the
  nearest pixel[^es-renderer-gl21][^gl21-spec], as the software renderer does. llvmpipe
  chooses the filter with rounding errors and smooths some rows. On NVIDIA
  and Intel GPUs, ES's logo is MiSTerStation's within one level.
* **The menu's frame**: with more entries the list no longer fits, and ES
  computes its height in another way[^es-menu-component].
* **The footer** names MiSTerStation, its version and its commit, so the
  figure moves a little with each build.

Texts, layout, colors, backgrounds and the other pictures are identical.

A set of stored reference pictures checked by a required test was
considered and rejected: such pictures would have to be made again for
every new menu entry, and the differential tests check positions more
exactly than pixels.

## On a real GPU

`ES_GPU=N` runs both programs on the EGL device `N`
(`eglinfo -B` lists them) with SDL's `offscreen`
driver[^sdl-offscreen][^egl-device]. No display server is used, so the
desktop session is not touched. MiSTerStation must be built with `gl` or
`gles`; `MS_RENDERER=software` selects the software renderer. The script
below can be used alone:

```sh
ES_GPU=0 tools/es-reference/run-gpu-offscreen.sh es|ms OUT.png [SECONDS] [-- ARGUMENTS]
```

There is no X server to take the picture or send keys: a preloaded library
(`gpu-offscreen.c`) does both. The user needs read and write access to
`/dev/dri/renderD*`.

To check the start-up, `ES_SPLASH=1` keeps the loading screen and
`ES_EXTRA_SETTINGS` adds lines to `es_settings.cfg`.
`tools/es-reference/uinput-pad.py SECONDS [BTN_...] [--axis] [--noise HZ]`
(package `python3-evdev`) makes a gamepad whose buttons are held or
flicker:

```sh
tools/es-reference/uinput-pad.py 20 BTN_START BTN_SOUTH --axis &
ES_GPU=0 ES_SPLASH=1 ES_SETTLE=0 tools/es-reference/run-gpu-offscreen.sh \
  ms /tmp/start.png 6 -- --vsync 1
```

To test under a Wayland compositor, use sway's headless backend
(`WLR_BACKENDS=headless WLR_RENDERER=gles2 sway`, pictures with `grim`).
Do not use `gnome-shell --headless`: even in its own session it interferes
with the user's.

# Theme sweep

`tools/theme-sweep/theme_sweep.py` renders 23 popular themes with
MiSTerStation and with a reference program: 13 RetroPie
themes[^retropie-esthemes] against ES, and 10 Batocera
themes[^batocera-themes] against Batocera's ES 43.1[^batocera-es]. The
script pins the commit of each theme (`list` shows them).

```sh
tools/theme-sweep/theme_sweep.py fetch [THEME...]      # about 2.5 GB
BATOCERA_ES_BIN=... tools/theme-sweep/theme_sweep.py run [--apps ms,es,bato] [--jobs N] [THEME...]
tools/theme-sweep/theme_sweep.py report                # target/theme-sweep/summary.md
SWEEP_GPU=0 tools/theme-sweep/theme_sweep.py run       # on EGL device 0
tools/theme-sweep/theme_sweep.py clean                 # deletes target/theme-sweep
```

`BATOCERA_ES_BIN` names an `emulationstation` built in Batocera's source
tree. Without it, the Batocera themes are rendered by MiSTerStation only,
for review. A full run takes about 90 minutes with three jobs.

* **Home**: five systems (nes, snes, megadrive, arcade, psx) of 12 games,
  each with an image, a thumbnail, a marquee and metadata. Only the
  themes' files for these systems are fetched, without videos and sounds.
* **Screens**: the game list, OPTIONS, the main menu and the system view,
  then the game list in each other style the theme declares.
* **Report**: for each screen, the pixels that differ by more than 5
  levels, a difference picture and both screens side by side; the log
  lines of one program only; crashes; slow frames (with `perf-stats`).

Run it under Xvfb to check layout and theme rules, with the same
rasterizer on both sides, then with `SWEEP_GPU` to check the software
renderer against a real GPU. A difference that only one of the two runs
shows comes from a rasterizer, not from the port.

| Variable | Effect |
|---|---|
| `SWEEP_RESOLUTION=WxH` | screen size (1280x720) |
| `SWEEP_MS_RENDERER=software` | MiSTerStation's renderer |
| `SWEEP_SETTINGS="Key=value,..."` | settings added to every run |
| `SWEEP_STARTUP=SECONDS` | wait before the first key (8) |
| `SWEEP_RUNS=NAME` | folder of the runs |
| `SWEEP_VIDEOS=1` | give each game a 640x480 video, and fetch the themes' videos |
| `SWEEP_GL_DUMP=1` | keep the last frame's draw calls |

## Accepted differences

RetroPie themes against ES. Every screen not named here is identical above
the help bar, apart from texts that scroll by themselves:

| Where | Difference | Why |
|---|---|---|
| Every theme: help bar, OPTIONS, main menu | other entries, a taller popup, the footer | Batocera's features |
| Selected logo (carbon-2021, eudora, epicnoir) and side tiles (switch) | some rows smoother in ES | llvmpipe's filter choice, as above; it disappears on a GPU, but for the tiles |
| nbba, retrorama, pixel-metadata, on a GPU | nearest pixels chosen on the other side of a tie; backgrounds 6 levels apart | the GPU's arithmetic; ES itself differs as much between llvmpipe and NVIDIA |
| ComicBook, on a GPU | logos reduced more than twice are smoother in MiSTerStation | the software renderer averages the pixels; see the [renderer's notes](porting/backend-native.md) |
| epicnoir, grid | labels that ES does not show | ES reads an opacity it never set; bug fixed |
| Themes whose pictures share a file | a size may differ by one pixel | ES gives a picture the size another one used (a quirk that is kept); with `PreloadUI` off the views are made in another order |

Batocera themes against Batocera's ES. The comparison is an aid to a
review and not a test, because the differences cover whole screens:

| Where | Difference | Why |
|---|---|---|
| Menus, OPTIONS, help bar | another layout | ES's menus are kept, with Batocera's entries |
| System view | `N GAMES AVAILABLE`, the manufacturer and the year | ES's text and MiSTerStation's own system data |
| Under a menu | the reference does not darken the screen | its build does not load `:/scroll_gradient.png` |
| carbon, ckau-book, knulli | the favorite star is the font's | a theme's `resources/` folder is [not supported](porting/batocera-theme-format.md#not-supported) |
| Shaders | some effects are missing | no GLSL without a GPU, see the [rendering notes](porting/batocera-theme-rendering.md) |

## MiSTer pass

The same sweep on a DE10-Nano: MiSTerStation runs in MiSTer mode, and the
screens are read from the framebuffer over SSH and compared with those of
the PC.

```sh
SWEEP_MS_RENDERER=software tools/theme-sweep/theme_sweep.py run --apps ms,es   # the PC's screens
export SWEEP_MISTER=HOST                               # the board, as ssh knows it
tools/theme-sweep/theme_sweep.py mister-push [THEME...]
tools/theme-sweep/theme_sweep.py run [THEME...]        # about 75 minutes
tools/theme-sweep/theme_sweep.py mister-report         # summary-mister.md
tools/theme-sweep/theme_sweep.py mister-clean
```

`mister-push` sends the ARMv7 program (`MISTERSTATION_BIN`, the release
build by default; add `perf-stats` for the timings), the resources, the
themes and the home. The themes and the home travel in an ext4 image,
because the SD card's exFAT has no links. All of it is in
`/media/fat/misterstation-sweep`, which `mister-clean` deletes. The board
must be on the menu core. The sweep starts and stops MiSTerStation with
Main's launcher, and stops the one that is running.

The software renderer gives the same pixels on the board as on the PC. The
differences accepted are:

* the SYSTEM SETTINGS entry of the main menu;
* the parts of a theme behind `ifArch`: the board is `mister`, so parts
  kept for PCs are dropped, such as the menu blur of Batocera's carbon and
  of ckau-book;
* what moves by itself (scrolling descriptions, endless storyboards,
  pulsing selections), caught at another moment.

### With the menu core

A second run with [MiSTerStation's menu core](porting/mister-fpga.md)
checks that the layers of the FPGA change nothing but what they should.
`SWEEP_MISTER` stays set for every command:

```sh
SWEEP_VIDEOS=1 tools/theme-sweep/theme_sweep.py fetch
SWEEP_VIDEOS=1 tools/theme-sweep/theme_sweep.py mister-push
export SWEEP_VIDEOS=1 SWEEP_CPU=10 SWEEP_WEBCAM=/dev/video0
SWEEP_RUNS=runs-mister-video tools/theme-sweep/theme_sweep.py run     # the official menu
SWEEP_MISTER_CORE=.../menu.rbf SWEEP_MSTCTL=.../mstctl \
  tools/theme-sweep/theme_sweep.py mister-core-load
SWEEP_RUNS=runs-mister-core tools/theme-sweep/theme_sweep.py run      # the menu core
tools/theme-sweep/theme_sweep.py mister-core-unload
SWEEP_RUNS=runs-mister-core SWEEP_BASE_RUNS=runs-mister-video \
  tools/theme-sweep/theme_sweep.py mister-compare                     # summary-mister-core.md
```

`mstctl` comes from the menu core's repository. `SWEEP_CPU` measures the
program's CPU time on each screen. `SWEEP_WEBCAM` takes a picture of the
television, because the framebuffer does not hold what the FPGA draws
itself. `mister-compare` compares the screens exactly, outside the video's
rectangle, and reports the core's state and its missed lines
(`underruns`), which must be 0.

## Timings

After its screens, each run of the MiSTer pass holds Down on the game list
for 2.4 seconds, and the basic run holds Right on the system view as long.
The report gives the time to draw a frame and the frames shown each second.
The hold is not 2.5 seconds, because the carousel's twelfth move falls
exactly there and would be counted or not at random.

`tools/theme-sweep/cost_sweep.py run`, then `report`, times each kind of
drawing for each theme on the PC. The results on the DE10-Nano are in
[Performance](performance.md).

[^es]: EmulationStation (RetroPie fork)
[^es-cmake]: CMakeLists.txt
[^es-string-util]: StringUtil.cpp
[^es-time-util]: TimeUtil.cpp
[^es-font]: Font.cpp
[^es-renderer-gl21]: Renderer_GL21.cpp
[^es-menu-component]: MenuComponent.cpp
[^gl21-spec]: The OpenGL Graphics System 2.1, sections 3.8.8 (texture minification) and 3.8.9 (magnification)
[^sdl-offscreen]: SDL3 SDL_egl.c (the offscreen driver's EGL device, SDL_HINT_EGL_DEVICE)
[^egl-device]: EGL_EXT_platform_device
[^pugixml]: pugixml v1.15 (ES's submodule)
[^carbon]: RetroPie carbon theme
[^retropie-esthemes]: RetroPie-Setup esthemes.sh (RetroPie's theme list)
[^batocera-themes]: Batocera's theme installer index
[^batocera-es]: Batocera EmulationStation 43.1
