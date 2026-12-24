---
type: Playbook
title: Reference comparison against the real EmulationStation
description: How to build the pinned EmulationStation and its differential-test harness, run the differential tests and ES headless (under Xvfb or offscreen on a real GPU), sweep 23 RetroPie and Batocera themes against ES and Batocera (and on the MiSTer itself, with the official menu and with MiSTerStation's menu core), what they cover, the divergences found and the plan for golden screenshots.
tags: [testing, differential, reference, emulationstation, freetype, xml, strftime, gpu, egl]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-24T17:00:00Z }
sources:
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
  - id: es-cmake
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/CMakeLists.txt
    title: CMakeLists.txt
  - id: es-main
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp
    title: main.cpp
  - id: es-string-util
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/StringUtil.cpp
    title: StringUtil.cpp
  - id: es-time-util
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/TimeUtil.cpp
    title: TimeUtil.cpp
  - id: es-font
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/Font.cpp
    title: Font.cpp
  - id: es-gamelist
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/Gamelist.cpp
    title: Gamelist.cpp
  - id: es-renderer-gl21
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer_GL21.cpp
    title: Renderer_GL21.cpp
  - id: es-image-component
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageComponent.cpp
    title: ImageComponent.cpp
  - id: es-menu-component
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/MenuComponent.cpp
    title: MenuComponent.cpp
  - id: gl21-spec
    resource: https://registry.khronos.org/OpenGL/specs/gl/glspec21.pdf
    title: The OpenGL Graphics System 2.1, section 3.8.8 (texture minification) and 3.8.9 (magnification)
  - id: sdl-offscreen
    resource: https://github.com/libsdl-org/SDL/blob/release-3.2.x/src/video/SDL_egl.c
    title: SDL3 SDL_egl.c (SDL_EGL_InitializeOffscreen, the offscreen driver's EGL device and SDL_HINT_EGL_DEVICE)
  - id: egl-device
    resource: https://registry.khronos.org/EGL/extensions/EXT/EGL_EXT_platform_device.txt
    title: EGL_EXT_platform_device
  - id: pugixml
    resource: https://github.com/zeux/pugixml/tree/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38
    title: pugixml v1.15 (ES's submodule)
  - id: carbon
    resource: https://github.com/RetroPie/es-theme-carbon/tree/b09973e0b0c589cb11fe772c169a6ff5d588b390
    title: RetroPie carbon theme
  - id: retropie-esthemes
    resource: https://github.com/RetroPie/RetroPie-Setup/blob/master/scriptmodules/supplementary/esthemes.sh
    title: RetroPie-Setup esthemes.sh (RetroPie's theme list)
  - id: batocera-themes
    resource: https://updates.batocera.org/themes.json
    title: Batocera's theme installer index
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation
    title: Batocera EmulationStation
  - id: main-menu
    resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp
    title: Main_MiSTer menu.cpp (the keys Main acts on while the framebuffer is shown)
  - id: mister-guide
    resource: /MISTER.md
    title: MiSTerStation on MiSTer FPGA
  - id: mister-fpga
    resource: porting/mister-fpga.md
    title: MiSTer FPGA compositor porting notes
  - id: menu-core-design
    resource: https://github.com/trois-six/misterstation-menu/blob/471761a/docs/design.md
    title: "MiSTerStation menu core: design, known limits (private repository, not published yet)"
  - id: freetype-sys-nopng
    resource: https://crates.io/crates/freetype-sys-nopng/0.24.0
    title: freetype-sys-nopng 0.24 (bundled FreeType 2.13.2)
  - id: core-utils
    resource: /porting/core-utils.md
    title: Core utilities porting notes
  - id: core-resources
    resource: /porting/core-resources.md
    title: Resources, textures and fonts porting notes
  - id: app-data
    resource: /porting/app-data.md
    title: Data model porting notes
---

# Reference comparison against the real EmulationStation

EmulationStation has no test suite (its CI only compiles), so MiSTerStation
is checked against the real thing: the pinned ES[^es] is built locally, its
own sources are linked into a small harness answering a line protocol, and
integration tests feed the same generated inputs to ES and to the Rust port
and compare the results. The same build runs ES headless under Xvfb, the
basis of the planned golden-screenshot comparisons.

## Quick start

```sh
scripts/build-es-reference.sh      # clone + build ES, FreeType and the harness
scripts/test-es-reference.sh       # build if needed, run ES headless, run the tests
tools/es-reference/run-es-headless.sh /tmp/es.png 5   # just a screenshot
ES_GPU=0 scripts/compare-screens.sh system   # both programs on EGL device 0 (a GPU)
tools/theme-sweep/theme_sweep.py run && tools/theme-sweep/theme_sweep.py report   # 23 themes
```

Plain `cargo test` runs the differential tests when the reference is built
and skips them (with a `skipped: ...` line on stderr) when it is not, so the
normal suite stays fast and green on machines without it.
`scripts/test-es-reference.sh` sets `ES_REFERENCE_REQUIRED=1`: a missing
harness is then a failure, never a skip.

Debian packages: `git cmake pkg-config g++ libsdl2-dev libfreeimage-dev
libfreetype-dev libcurl4-openssl-dev rapidjson-dev libasound2-dev
libgl1-mesa-dev libvlc-dev`, plus `xvfb x11-apps imagemagick xdotool` for
the headless run (`xwd`, `convert`, `xdotool`) and `fonts-droid-fallback`
(the CJK fallback font both programs look for).

ES needs FreeImage 3 and does not compile with FreeImage 4, which replaced
it in Debian in December 2026. Without a FreeImage 3 on the system, the
script takes Debian's last packages of it (3.18.0+ds2-11+b5, amd64) from
snapshot.debian.org, checks their SHA-256 and unpacks them under
`target/es-reference/freeimage3`; nothing is installed. Without a network,
copy both `.deb` files there first. A reference built before the change
fails with `harness crashed on ping` (status 127): run the script again.

## Building the reference

`scripts/build-es-reference.sh` is idempotent (a checkout at the right
commit is reused, CMake rebuilds what changed) and writes everything under
`target/es-reference` (`ES_REFERENCE_DIR`):

| Path | Content |
|---|---|
| `src/` | ES at `d9efd746`, with `external/pugixml` fetched at ES's submodule commit `ee86beb` (pugixml v1.15)[^pugixml] |
| `src/emulationstation` | the ES binary (ES's CMake writes executables into the source tree)[^es-cmake] |
| `build/` | ES's CMake build tree (`build.log`) |
| `freetype/` | the FreeType ES and the harness link (see below) |
| `freeimage3/` | FreeImage 3, only when the system has none (see below) |
| `harness-build/es-harness` | the differential harness |
| `themes/carbon/` | RetroPie's carbon theme at `b09973e`[^carbon] |

Configuration: `Release`, `-DGL=ON -DUSE_GL21=ON` (desktop OpenGL 2.1, the
`Renderer_GL21` that MiSTerStation's `gl` feature ports), no CEC, RPI or
OMX (the defaults MiSTerStation's settings and porting notes assume), and
`-DCMAKE_DISABLE_FIND_PACKAGE_pugixml=ON` so ES always uses its pinned
pugixml rather than whatever the distribution ships (pugixml's output
format differs between versions). ES and the harness are compiled with
`-ffp-contract=off`: GCC fuses multiply-adds on ARM, and their single
rounding moved nanosvg's edges (3 carbon SVGs differed from
MiSTerStation's, which Rust never fuses, by 17-55 pixels on aarch64). On
x86-64 GCC makes no fused multiply-add without FMA enabled, so the option
changes nothing there.

**No source patch is needed** with today's toolchain (GCC 16.2, CMake 4.3,
SDL 2.32 through sdl2-compat): the only adjustment is
`-DCMAKE_POLICY_VERSION_MINIMUM=3.5`, which lets CMake 4 configure ES's old
`cmake_minimum_required` calls. Build-only patches, if a future compiler
needs some, go to `tools/es-reference/patches/*.patch`; the script applies
them once after checkout (and re-checks out when they change).

### FreeType

By default ES and the harness are linked against **the same FreeType
sources MiSTerStation compiles**: FreeType 2.13.2 as the
`freetype-sys-nopng` crate bundled it[^freetype-sys-nopng], vendored with
its security fixes in `third_party/freetype/freetype2`, and
built statically with CMake (no zlib, PNG, HarfBuzz, Brotli or bzip2).
Glyph bitmaps, bearings and advances drive every text layout in ES, and
they change between FreeType releases: against Debian's FreeType 2.14.3,
721 of 1508 font comparisons differed (OpenSans Hebrew Condensed Regular
at 8 px: `getHeight(1)` 8 vs 9, `getLetterHeight` 5 vs 7), against the
bundled one none does. So the comparison tests the port, not the
distribution's FreeType. `ES_REFERENCE_SYSTEM_FREETYPE=1` links the system
library instead, to measure what a given ES installation would show.

## Running ES headless

`tools/es-reference/run-es-headless.sh [OUT.png] [SECONDS] [-- ES ARGS]`
copies `tools/es-reference/fixtures/home` (an `es_systems.cfg` with `nes`
and `snes`, empty ROM files, a `gamelist.xml`, a keyboard `es_input.cfg` so
no input configuration screen appears) to a temporary home, links the
carbon theme into it, starts `emulationstation --home H --windowed
--resolution W H --no-splash`[^es-main] under `xvfb-run`, sends the
`ES_KEYS` xdotool keys, captures the X screen with `xwd` + `convert`, then
sends `SIGTERM` (SDL turns it into `SDL_QUIT`) and requires exit status 0.
ES's log is copied to `target/es-reference/es_log.txt`.

Pitfalls handled by the script: under a Wayland desktop session SDL would
open its window on the real desktop (`WAYLAND_DISPLAY` is unset and
`SDL_VIDEODRIVER=x11` forced), sound is sent to SDL's dummy driver, and
`LIBGL_ALWAYS_SOFTWARE=1` selects Mesa's llvmpipe so screenshots do not
depend on the host GPU (a hardware GL context under Xvfb gave black
captures). ES 2.12.0rp-dev starts, renders the carbon system view with
both systems and the help bar, and shuts down cleanly in about 5 s.

`ES_GL_DUMP=DIR` preloads `tools/es-reference/gl-draw-dump.c` (built
with `cc` into the reference directory on first use) into ES only. Every
swap rewrites `DIR/frame.txt` with the draw calls of that frame, so after
the run it holds the frame captured: per `glDrawArrays` the bound texture
(id, size, minification filter), the modelview matrix ES loaded (after
`Renderer::setMatrix`'s rounding), the scissor box and every vertex
(position, texture coordinates, color). The RGBA textures wider than 64
texels are written to `DIR/tex-ID-WxH.rgba` as uploaded. The screenshot
is unchanged by the shim. This is how the screen differences below were
traced to their sizes, positions and filters.

## The harness

`tools/es-reference/harness/` builds `es-harness` from **every** `.cpp` of
`es-core` and `es-app` except `main.cpp`, unchanged, plus:

* `renderer_stub.cpp`: the backend functions of `Renderer_GL21.cpp`
  without a display (no `USE_OPENGL_*` define, so the real backends compile
  to nothing): textures get increasing fake ids, drawing does nothing.
  Fonts, texture data and components work without a GL context.
* `harness.cpp`: the protocol server. It includes ES's headers with
  `#define private public` (after every standard and third-party header) to
  read private state (`Settings` maps, `ThemeData::mViews`, glyphs, text
  cache vertices) without modifying ES.

Protocol: one request per line on stdin, `command<TAB>arg<TAB>...`; one
answer per line, `ok<TAB>field...`, `ex<TAB>what()` when ES throws a C++
exception (what would crash ES), `err<TAB>message` for protocol errors.
Fields escape `\\`, `\t`, `\n`, `\r` and any other byte outside
`0x20..0x7E` as `\xHH`, so arbitrary bytes round-trip. Floats are printed
with `%.9g` (exact for `float`), doubles with `%.17g`. The home path comes
from `ES_HARNESS_HOME`; the working directory is the repository, so `:/`
resources resolve to `resources/` on both sides.

| Prefix | Commands |
|---|---|
| `str.` | every `Utils::String` function except `format` |
| `fs.` | every `Utils::FileSystem` function except `getExePath` |
| `time.` | `stringToTime`, `timeToString`, `DateTime` from ISO / `time_t` (with the `tm` fields), `Duration`, `daysInMonth`, `daysInYear`, `BLANK_DATE` |
| `settings.` | `get*` / `set*` of every type, `loadFile`, `saveFile` (returns the file), a dump of every map |
| `pugi.` | document round trip (`load_buffer` with `parse_default` and encoding detection, then `save` with tab indent, or the error description and offset), `as_int/uint/float/double/bool`, value formatting |
| `theme.` | `loadFile` with system variables: views, elements (type, extra, properties typed as ES reads them), variables and `orderedKeys`, or the `ThemeException` text; the element and feature tables |
| `md.` | metadata declarations, `createFromXML` + `appendToXML`, `getInt`, `getFloat` |
| `platform.` | `PLATFORM_COUNT`, `getPlatformId`, `getPlatformName` |
| `input.` | type names, `Input::string`, `InputConfig` XML round trip and `getMappedTo` / `isMappedLike` / `isMappedTo` / `getInputByName` |
| `mame.` | `getRealName`, `isBios`, `isDevice` |
| `font.` | `sizeText`, `sizeCodePoint`, `wrapText`, `sizeWrappedText`, `getWrappedTextCursorOffset`, `getHeight`, `getLetterHeight`, glyph metrics, `buildTextCache` vertices (a fresh font per request: the atlas holds the same glyphs in the same order on both sides) |
| `texture.` | SVG raster size through `TextureData`; `texture.svgpixels` writes the pixels `initSVGFromMemory` uploads (the renderer stub keeps the data handed to `createTexture`) to a file |
| `system.` | `SystemData` construction, file tree dump, `FileData` names, `getFilesRecursive`, every sort type, metadata edits, `updateGamelist` (returns the file) |

## The differential tests

Shared code is in `tests/es_reference/mod.rs` (harness client, `Diff`
collector, seeded RNG). Every comparison is classified:

* **equal**;
* **documented deviation**: the difference is one the porting notes
  describe (crash avoided, MiSTerStation addition, parser strictness...);
  counted and listed with `ES_REFERENCE_VERBOSE=1`;
* **known divergence**: a reported porting bug (ids below); listed on
  every run, fails only with `ES_REFERENCE_STRICT=1`;
* anything else **fails the test**, printing the input, ES's answer and
  ours (up to `ES_REFERENCE_MAX_PRINT`, default 40).

Corpora are edge cases plus random inputs from a fixed seed
(`ES_REFERENCE_SEED`, size scaled by `ES_REFERENCE_ITERATIONS`).

| Test file | Coverage | Comparisons |
|---|---|---|
| `es_reference_utils.rs` | `Utils::String` on every byte offset of ~450 strings; `Utils::FileSystem` on a temporary tree with relative, absolute, dangling and chained symlinks, hidden and executable files (path functions on ~600 paths and 1500 random pairs, `createDirectory` / `removeFile` on twin trees); `Utils::Time` with 12 formats over 1900-2100 and every `strftime` conversion (flags, widths, modifiers) on years 1 to 2 147 485 547; pugixml values and ~1 360 `load_buffer` + `save` round trips with error descriptions and offsets (edge cases, other encodings, every truncation of two documents, damaged random documents) | ~82 500 |
| `es_reference_settings.rs` | defaults, four `es_settings.cfg` files merged in turn (backward-compatibility renames, odd values, unparsable file, don't-save keys), 300 random changes with periodic byte-exact `saveFile` | ~660 |
| `es_reference_theme.rs` | the 94 theme files of the carbon theme, 28 crafted themes (every error text, includes, placeholders, features, resolution), 400 random themes with includes | ~1 900 |
| `es_reference_data.rs` | metadata declarations and 800 random round trips, `PlatformIds`, `InputConfig` (400 random configs with lookups), `MameNames` on resource-derived names | ~4 400 |
| `es_reference_gamelist.rs` | 150 random ROM trees + gamelists (hidden files, symlink loops, folders matching extensions, arcade assets, missing / absolute / `~` paths, unknown tags): system trees, names, `getFilesRecursive`, all 20 sort types, two `updateGamelist` rounds byte-exact (~720 files, ~270 KB of gamelists, scraped descriptions with control characters, CDATA, comments, `]]>`), plus loading and rewriting ten special gamelists (control characters, text after the root, empty or element-less files, Latin-1, UTF-16) | ~4 400 |
| `es_reference_font.rs` | three fonts at 8 to 100 px with the DejaVu / FreeMono / DroidSansFallback fallbacks: heights, code points, 300 random texts through every layout function and `buildTextCache`; SVG sizes of ES's and carbon's SVGs at five requested sizes; SVG pixels (`initSVGFromMemory`, byte for byte) of the 322 SVG files of MiSTerStation's resources and of carbon at their own height and five others | ~3 500 |
| `es_reference_launch.rs` | the game launch command (SEC-7): 596 generated No-Intro / Redump style ROM paths (and names with `$` and hostile ones) x 15 templates (RetroPie's `runcommand.sh` forms, ES's examples, Batocera's `emulatorlauncher` forms, inner shells, quoted placeholders, `ssh`) against ES's `launchGame` substitution and Batocera's `getlaunchCommand` (the harness's `launch.es` / `launch.batocera`): the command ES's byte for byte, or, where it is repaired or the game refused, ES's own command run and checked to fail (a canary runs, or the program the template names does not get the intended arguments; only the readings the template shows count) or to give exactly our arguments; where ES's fails, ours run too: nothing runs and the program gets the intended arguments, or the game is refused; counted per template | ~8 900 |

All pass; the whole run takes about 30 s.

### Not compared (harness limitations and ES undefined behavior)

* **ES undefined behavior** cannot be reproduced and is excluded from the
  inputs: `scramble` with an input more than one byte longer than the key
  (ES reads `_key[i]` past the key, heap garbage)[^es-string-util];
  `stringToTime` inputs where literal format characters push the cursor
  more than one byte past the string's NUL[^es-time-util];
  `getWrappedTextCursorOffset` with a width `<= 0` (`wrapText` returns `""`
  and ES walks past it)[^es-font]. The port reads zeros there (the
  core-utils notes say so).
* **ES crashes** are not inputs either: empty `scramble` key (division by
  zero), `replace` loops (with `with` containing `replace`), non-numeric
  ratings in `FileFilterIndex` (`std::stod` abort, a documented deviation).
* `ThemeData`: MiSTerStation has no public enumeration of views, elements
  or variables, so the Rust side is probed with the names ES reports (plus
  every supported view); `orderedKeys` order and theme warnings (log lines)
  are not compared.
* Log output is not compared anywhere.
* Image pixels are not compared (FreeImage vs `image` is a documented
  choice); SVG pixels are (`svg_pixels`: nanosvg is ported).
* The harness runs on the build machine (x86-64, glibc, signed `char`,
  64-bit `long`). `scripts/test-arm.sh` runs the same tests with the port
  built for the DE10-Nano (armv7, musl, 32-bit `long`) against that x86
  harness; where ES's own result depends on the platform, the platform of
  the port is accepted: `atoi` of values outside the `int` range
  (`(int)strtol` wraps on x86-64, saturates on 32-bit ARM, which the port
  reproduces there), and SVG rasters whose arcs, rotations or round joins
  go through `sinf`, `cosf`, `tanf`, `acosf`, `atan2f` or `pow`, which
  are the C library's (musl's on the DE10-Nano: 3 of the 1,932 rasters
  of `svg_pixels` differ by 1 to 3 pixels from glibc's, accepted up to 16
  pixels). Time strings are kept ASCII (`char` signedness).
* The ES binary itself is not driven yet beyond start-up and shutdown (see
  the screenshot plan).

## Divergences found

### (b) Porting bugs: found and fixed

No known divergence remains: the reference tests pass with
`ES_REFERENCE_STRICT=1`, natively and on ARM (`scripts/test-arm.sh`).
The first runs found four porting bugs, fixed since:

| Id | Input | ES | MiSTerStation before the fix | Fix |
|---|---|---|---|---|
| `XML-CONTROL-CHARS` | C0 control characters in text or attribute values, raw or as references: `<a>&#1;</a>`, `<a>&#01;</a>`, `<a b="&#27;"/>`, `<a>\x1b[0m</a>` | accepted; written back as `&#01;` | parse error: **the whole file was rejected** (a `gamelist.xml` with such a scraped description lost all its metadata and could not be rewritten) | `core::utils::pugixml`, a port of pugixml 1.15's parser, replaces roxmltree |
| `XML-LENIENT-TEXT` | text outside the root element (`<a/>junk`, `junk<a/>`, `</gameList>\n\0junk`), `]]>` in text (`<a>x]]>y</a>`) | accepted; document-level text dropped, `]]>` written `]]&gt;` | parse error | same |
| `XML-NO-ELEMENT` | a document without any element: `""`, whitespace, comments / PIs / text only | load error `No document element found` | parsed as an empty document | same |
| `MUSL-STRFTIME-YEAR` | `DateTime` / `timeToString` of a year above 9999, only in the musl builds (DE10-Nano) | `%Y` = `172340101` (glibc) | `+172340101` (musl's `strftime`; musl also pads years below 1000 and fails on unknown conversions) | `time_util` formats like glibc's `strftime` itself, on every target |

The XML corpus now compares parse results, error descriptions and error
offsets exactly, with pugixml edge cases (entities, valid and invalid
character references, CDATA, comments, PIs, DOCTYPE with internal
subsets, BOMs, UTF-16 / UTF-32 / Latin-1, unquoted and duplicated
attributes, broken tags, several roots, every truncation of two
documents) and randomly damaged documents; with
`ES_REFERENCE_ITERATIONS=40000`, 80 000 documents match. Minimal repros
of the former divergences stay in `tests/es_reference_utils.rs`
(`xml_round_trip`) and `tests/es_reference_gamelist.rs`, which also
rewrites them with `updateGamelist`[^es-gamelist].

### (a) Documented deviations met

Every other difference observed is described in the porting notes:
`delimitedStringToVector` with an empty delimiter and `removeCommonPath`
with an empty common path (ES throws; core-utils), a rect with
neither 2 nor 4 values reads as zero (ES: uninitialized; core-theme),
`wrapText` cannot hang (core-resources), CEC key names without libCEC
(core-input), "last played" sorts with folders (ES aborts; app-data), and
MiSTerStation's `Renderer` / `VideoDriver` / `FbDevice` settings
(core-utils)[^core-utils][^core-resources][^app-data].

Every ES bug the port fixes is a documented deviation labelled
`<area> ES bugs fixed: ...` (string utilities `endsWith` / `replace` /
`unicode2Chars`, `removeCommonPath` prefix and crash, `resolveSymlink`
NULs, `stringToTime` reads past the end, `delimitedStringToVector` empty
delimiter, `wrapText` hang, theme self-include, `parseIncludes` error
text naming earlier sibling includes). Fixtures named
`es-crash-*.xml` crash ES and run on the port's side only. Rewritten
gamelist entries keep their unknown elements and attributes: the outputs
are equal once the unknown tags, the `id` / `source` attributes, game-only
keys in folders and path-and-name-only entries are stripped (29 such
deviations in the default run; app-data)[^app-data]. Saves reset the
changed flag of the files written, so a second save leaves the entries
saved by the first in place where ES moves them to the end again: the
outputs are equal once the entries are sorted (app-data)[^app-data].

The settings comparison loads each `es_settings.cfg` when the instance is
created: a fresh harness per file and `settings::reset()` on our side,
with the file in place first (both programs cache `exists()`), and it
asserts that ES really loaded it. Until then, both sides silently kept
their defaults.

### (c) Environment finding

Against FreeType 2.14.3 (Debian testing) about half of the glyph metrics
differ from the bundled 2.13.2 by a pixel or more (721 of 1508 font
comparisons); ES's text layout follows whatever FreeType the distribution
ships. Identical results need the same FreeType, which is why the
reference links the bundled one; the core-resources notes, which first
said that only FreeType releases before 2.7 differ, are corrected.

## Golden screenshots: plan (not adopted)

The owner decided on 2026-11-16 not to build this as a required test:
the reference tests and the theme sweep (below) are the checks. The plan
is kept for reference.

Once views and `main` are ported:

1. **Scenarios**: a list of named steps, each an `ES_KEYS` sequence on the
   fixture home (system view, next system, gamelist, detailed view, start
   menu, each settings screen, metadata editor, a message box), run at
   fixed resolutions (1280x720, 640x480 and the DE10-Nano's output modes)
   with deterministic settings (`ScreenSaverTime` 0, `TransitionStyle`
   instant, no video, fixed `ThemeSet`) and a wait long enough for every
   animation to settle before the capture.
2. **ES goldens**: `run-es-headless.sh` per step (llvmpipe, bundled
   FreeType), generated on demand from the pinned commits rather than
   stored, so they always match the build.
3. **MiSTerStation captures**: the same home and keys, through its SDL/GL
   build under Xvfb captured the same way, and through the software
   renderer with a headless backend that writes the frame after the
   scripted events (to be added with the main loop).
4. **Comparison**: per-pixel difference with a tolerance for rasterizer
   anti-aliasing (llvmpipe vs MiSTerStation's software rasterizer),
   reporting PSNR, the maximum difference and a diff
   image per step; exact geometry checks (text positions from the text
   caches, image rectangles) stay in the differential tests above, which
   are far more precise than pixels.


# Screen comparisons

`scripts/compare-screens.sh NAME [seconds]` runs the reference ES and
MiSTerStation headless on the same fixture home (carbon theme), sends the
same keys (`ES_KEYS="Return Down"`, X keysyms through xdotool), waits for
transitions (`ES_SETTLE`, 2 s by default) and compares the screenshots:
pixels differing by more than 2 % and the PSNR, with a diff image in
`target/es-reference/screens/`. `MISTERSTATION_BIN` selects the binary;
pass `-- --video sdl` (binary built with `--features sdl`) to use the SDL
backend like ES.

First results (software renderer, 1280x720): system view, gamelist and main
menu match except on SVG edges (726, 430 and 85 differing pixels out of
921,600; PSNR 40.5, 41.4 and 52.1 dB). Text, layout and colors are pixel
identical.

With Batocera's features (help prompts, CONTROLLER SETTINGS and GAME
SETTINGS entries) the figures were 2988 (system), 3379 (gamelist,
`ES_KEYS=Return`) and 6038 (menu, `ES_KEYS=F5`) with resvg; with nanosvg
ported (SVG rasters identical to ES's, `svg_pixels`) they are 2829, 3144
and 6012. The controller art above the carousel and behind the menu is
now identical.

The figure is ImageMagick 7.1's `AE` with `-fuzz 2%`, which is not a
pixel count: it sums, over the pixels it flags, their mean channel
difference divided by 255 (a pixel 100 levels off on every channel
counts 0.39). The pixels flagged were 18,237 (system), 12,337 (game
list) and 20,026 (menu).

### Causes, traced with `ES_GL_DUMP`

The dumps give ES's exact geometry. The SVG sizes and positions match
ES's: the selected NES logo is a 383x113 texture drawn over 384x113
pixels at (448, 303), the side logos 386x95 and 386x88 textures over
384-pixel quads scaled by 1/1.2 (`logoScale`), the game list's header
logo 308x91 at (186, 8), each at the integer position
`Renderer::setMatrix` rounds to[^es-renderer-gl21][^es-image-component].
What differed was the texture filter. ES creates its image textures
with `GL_TEXTURE_MIN_FILTER` `GL_LINEAR` and `GL_TEXTURE_MAG_FILTER`
`GL_NEAREST`, without mipmaps[^es-renderer-gl21]; GL uses the
minification filter where the footprint rho is above one texel per
pixel (lambda > 0)[^gl21-spec]. The software renderer sampled the
nearest texel at every footprint below two (its box-filtered mip levels
start there). Between one and two it now samples the base level with
`GL_LINEAR`, as llvmpipe does for 8-bit textures (8-bit weights, half a
texel subtracted, clamped or wrapped taps, the row first, then between
rows).

| Screen | Cause | AE before | AE after |
|---|---|---|---|
| system | help prompts (Batocera's QUICK ACCESS and the others) | 2346 | 2346 |
| system | help bar background (2x58 texture over 47 rows: minified) | 32 | 0 |
| system | side logos (386 texels over 320 pixels, opacity 0x80: minified) | 347 | 0 |
| system | selected NES logo (383 texels over 384 pixels, 113 over 113) | 135 | 135 |
| game list | help prompts | 2970 | 2970 |
| game list | help bar background | 42 | 0 |
| game list | header bar (`art/top.png` tinted 8b0000, 196 rows over 115: minified; its red line has a soft upper row in ES) | 136 | 0 |
| game list | header logo (308x91 at its size) | 0 | 0 |
| menu | rows 4 to 7 (GAME SETTINGS inserted before GAME COLLECTION SETTINGS) | 3955 | 3955 |
| menu | frame bottom and version text (see below) | 2011 | 2011 |
| menu | side logos behind the menu's dim overlay | 49 | 0 |
| menu | help bar background | 4 | 0 |
| | **`compare-screens.sh` totals** | **2829 / 3144 / 6012** | **2478 / 2971 / 5965** (menu 6649 since the footer names MiSTerStation, see below) |

(Per-cause figures are summed over rectangles of the flagged pixels and
add up to within 1 % of ImageMagick's totals.)

* **The selected logo: llvmpipe, not ES.** Its footprint is exactly 1
  (383/384 across, 113/113 down), so GL 2.1 magnifies with `GL_NEAREST`,
  which is what the software renderer draws. llvmpipe picks the filter
  per 2x2 pixel quad from derivatives of the interpolated texture
  coordinates, in floating point: rows 404 to 415 of the logo come out
  `GL_NEAREST` (identical to MiSTerStation's), most others `GL_LINEAR`
  (lambda a few ulps above 0), alternating by pairs of rows. Neither
  filter for the whole logo reproduces it: `GL_LINEAR` from a footprint
  of 1 gives 61 instead of 135. On real GPUs (NVIDIA and Intel, see
  "On a real GPU" below) ES draws the logo within one level of the
  software renderer on every pixel: this difference is llvmpipe's
  rasterization, not ES's, and is kept.
* **The menu: Batocera's entries, not rendering.** With eight entries
  instead of seven the list no longer fits 75 % of the screen height, and
  `MenuComponent::updateSize` sums the rows without its `+ 2`: the frame
  is 520 pixels tall instead of 522, which moves its bottom edge and the
  version text up by two pixels[^es-menu-component]; the rows from the
  fourth are different entries. Title and the first three rows are
  identical.
* **The menu's footer: MiSTerStation's name and version (2026-11-08).**
  At the owner's request the footer reads `MISTERSTATION V<crate
  version>-<commit>` (`MISTERSTATION V0.1.0-E1AA5A8`) where ES's reads
  `EMULATIONSTATION V2.12.0RP-DEV`: the band of the frame bottom and the
  version text (rows 590 to 629) goes from 2011 to 2694, the rest of the
  screen is unchanged (3955 above it, 0 below), and the menu figure is
  **6649** (system 2478 and game list 2971 unchanged). The commit's seven
  digits are drawn, so the figure moves by a few tens with the commit the
  binary is built from (6680 at `946a6d0`, 6649 at `e1aa5a8`): compare
  the menu with the figure of the same build, or check that the
  difference stays in that band. The labels renamed MiSTerStation (QUIT
  and RESTART MISTERSTATION, the controller options) are in submenus, not
  on the compared screens; the window title is not in the screenshot.
* What remains on the system view and the game list besides the help
  prompts is the selected logo above: the game list's header logo, the
  controller art, the backgrounds, the carousel band, the texts and the
  side logos are identical (no pixel flagged).

### On a real GPU

`ES_GPU=N scripts/compare-screens.sh NAME [seconds]` runs both programs
on EGL device `N` instead of Xvfb and llvmpipe, through
`tools/es-reference/run-gpu-offscreen.sh es|ms OUT.png [SECONDS] [-- ARGS]`:

* SDL's `offscreen` video driver[^sdl-offscreen] with
  `SDL_HINT_EGL_DEVICE=N` renders through EGL on that device
  (`EGL_EXT_platform_device`[^egl-device]: the render node of a GPU, or
  Mesa's llvmpipe) into a pbuffer. There is no display server at all
  (`DISPLAY` and `WAYLAND_DISPLAY` are unset), so the desktop session is
  never touched and nothing needs root; read-write access to
  `/dev/dri/renderD*` (the `render` group or the seat's ACL) is enough.
  `eglinfo -B` lists the devices in the order SDL numbers them ("Device
  platform"); a device without a driver (Mesa's view of an NVIDIA render
  node) fails to create its context.
* Without an X server there is neither `xwd` nor `xdotool`:
  `tools/es-reference/gpu-offscreen.c`, preloaded into the program (built
  with `cc` into the reference directory on first use), keeps a copy of
  the last frame presented (`glReadPixels` before each
  `SDL_GL_SwapWindow`, the window surface at each
  `SDL_UpdateWindowSurface(Rects)` for the software renderer) and reads
  commands from a FIFO the script writes: `key NAME` pushes
  `SDL_KEYDOWN` and `SDL_KEYUP` of the key SDL names `NAME` (`Return`,
  `Down`, `F5`: the X keysyms the Xvfb scripts send have the same names),
  `shot PATH` writes the copy. The script prints the `GL_VENDOR`,
  `GL_RENDERER` and `GL_VERSION` the program got.
* MiSTerStation runs with `--video sdl --renderer gl` (`MS_RENDERER=software`
  for the software renderer), so `MISTERSTATION_BIN` must be built with
  `--features gl` (or `gles`). `ES_GL_DUMP` works as with Xvfb.
* Same fixture home, keys and settle time as the Xvfb scripts; with
  `ES_GPU` naming llvmpipe, ES's screenshot is identical to the Xvfb one
  (0 pixels differ), which validates the harness.

No package beyond the Xvfb setup's is needed: `libsdl2-dev` (headers),
`libegl1` and the GPU's GL driver (`libegl-mesa0` / `libgl1-mesa-dri`,
or NVIDIA's `libegl-nvidia0`).

Results on the development machine (1280x720, `compare-screens.sh`
figures: ImageMagick AE with `-fuzz 2%`):

| Device | System | Game list (`Return`) | Menu (`F5`) |
|---|---|---|---|
| NVIDIA RTX PRO 2000 Blackwell (driver 620.70), GL renderer | 2346 | 2971 | 5966 |
| NVIDIA, software renderer | 2346 | 2971 | 5965 |
| Intel Arc (Arrow Lake, Mesa 26.2 iris), GL renderer | 2346 | 2971 | 5966 |
| Intel, software renderer | 2346 | 2971 | 5965 |
| llvmpipe (Mesa 26.2, LLVM 22), GL renderer | 2396 | 2971 | 5965 |
| llvmpipe, software renderer (the Xvfb baseline) | 2478 | 2971 | 5965 |

* On both GPUs the selected carousel logo is gone from the system
  figure: what remains is Batocera's help prompts (2346, the table
  above). ES's logo on NVIDIA and on Intel differs from the software
  renderer's by at most one level on 1467 and 1183 of its pixels, from
  MiSTerStation's GL renderer on the same GPU by nothing; on llvmpipe by
  up to 91 levels (2580 pixels above 2 levels). Real GPUs magnify that
  1:1 footprint with `GL_NEAREST`, as GL 2.1 says and as the software
  renderer does.
* NVIDIA and Intel agree with each other on ES's screens to one level
  (blending rounding), and so do MiSTerStation's two renderers on a GPU
  (at most 4 levels, under the 2 % fuzz).
* The game list and menu figures do not depend on the device: they are
  Batocera's help prompts and menu entries. The menu figures of this
  table predate the footer naming MiSTerStation, which adds the same
  footer band on every device (6649 under Xvfb, see above).

#### Start-up checks

The same script checks what the screen shows after loading:
`ES_SPLASH=1` keeps the loading screen (no `--no-splash`),
`ES_EXTRA_SETTINGS` appends lines to the home's `es_settings.cfg`, and
`tools/es-reference/uinput-pad.py SECONDS [BTN_... ] [--axis] [--noise HZ]`
(Debian `python3-evdev`, read-write `/dev/uinput`) creates a gamepad named
like a Batocera cabinet's `GPIO Controller` whose buttons are held from
the start, with an axis off center or a button toggling at `HZ`:

```sh
tools/es-reference/uinput-pad.py 20 BTN_START BTN_SOUTH --axis &
ES_GPU=0 ES_SPLASH=1 ES_SETTLE=0 tools/es-reference/run-gpu-offscreen.sh \
  ms /tmp/start.png 6 -- --vsync 1
```

With a `gles` build, VSync on, the loading screen and no key, the last
frame presented is the system view: on NVIDIA, Intel and llvmpipe with
held buttons and an axis off center, and on NVIDIA also with a button
toggling at 2 kHz and with each `PowerSaverMode`. The loading screen's
"Done." was never left on screen. (With `instant`, which ES's menu only
lets users pick together with instant transitions, both programs stop
animating 200 ms after the last event, as ES's main loop does: ES stays
on the black middle of its start-up fade, MiSTerStation (whose
`instant` power saver forces instant transitions, as Batocera's does) on
the view without its system info bar, which fades in after 2 s.)
This covers MiSTerStation's own side (main loop, power saver waits,
unchanged frames not swapped); a check under a wlroots compositor (frame
callbacks, SDL's Wayland swap interval) needs sway's headless backend
(`WLR_BACKENDS=headless WLR_RENDERER=gles2 sway`, screenshots with
`grim`: Debian `sway grim`). Do not use `gnome-shell --headless` for
it: even with its own D-Bus session and runtime directory it registers
with GDM and watches the running login session.

## Theme sweep

`tools/theme-sweep/theme_sweep.py` renders 23 popular themes with
MiSTerStation and with a reference program and compares the screens: 13
RetroPie themes from RetroPie-Setup's list[^retropie-esthemes] against
the reference ES, 10 Batocera themes from Batocera's installer
index[^batocera-themes] against a local build of Batocera's
EmulationStation[^batocera-es] (43.1, `2c29a330e`, named by
`BATOCERA_ES_BIN`; without it MiSTerStation's screens are only kept). The
themes are pinned by commit in the script (`theme_sweep.py list`); themes
are never committed.

```sh
tools/theme-sweep/theme_sweep.py fetch                  # target/theme-sweep/themes, about 2.5 GB
BATOCERA_ES_BIN=... tools/theme-sweep/theme_sweep.py run --jobs 3
tools/theme-sweep/theme_sweep.py report                 # target/theme-sweep/summary.md
SWEEP_GPU=0 tools/theme-sweep/theme_sweep.py run        # the same on EGL device 0
tools/theme-sweep/theme_sweep.py clean
```

* **Themes**: a shallow, blob-less fetch of the pinned commit, then the
  blobs of the files kept in one request: XML, fonts, shaders and images,
  except the art of systems other than the sweep's five and videos and
  sounds.
* **Home**: five systems (nes, snes, megadrive, arcade, psx), 12 games
  each with an image, a thumbnail, a marquee and full metadata, the
  fixture's settings and input. Every program starts on NES's game list
  (`StartupSystem`, `StartupOnGameList`); RetroPie themes get ES's system
  order and start-up game list views (`SortSystems` empty, `PreloadUI`:
  images sharing a file take each other's size, an ES quirk, so the
  creation order matters).
* **Screens**: the basic run takes the game list, OPTIONS (select), the
  main menu (start) and the system view (back twice); the detailed,
  video and grid runs take their game list, for the styles the theme
  declares. Batocera's ES gets Return and BackSpace swapped (it confirms
  with `b`) and START on F1 (it reloads everything on F5).
* **Passes**: under Xvfb (Mesa's llvmpipe; MiSTerStation with its
  default renderer, GL in the sweep's `--features perf-stats,sdl,gl`
  build) and, with `SWEEP_GPU=0`, on the NVIDIA GPU (SDL's offscreen
  driver, MiSTerStation's software renderer). The first checks the port's
  layout and theme logic with the same rasterizer on both sides; the
  second the software renderer against a real GPU. A difference found in
  neither pass is a port bug.
* **Report**: per screen the pixels differing by more than 5 levels (the
  "2 % fuzz" of the tables; counted by the script since ImageMagick
  7.1.2's `compare -metric AE` no longer reports a pixel count), a diff
  and a side-by-side image, abnormal exits and panics, the log lines
  of one program only and MiSTerStation's frames above 50 ms of CPU.
  `SWEEP_GL_DUMP=1` keeps the reference's last frame's draw calls.
* **Cost**: about 90 minutes per pass with three jobs (146 runs).

### Results (2026-11-08)

Pixels differing by more than 5 levels above the help bar (y < 670),
Xvfb pass / GPU pass. `=`: none in the Xvfb pass. The AE figures of the
game lists are the help bar's (Batocera's prompts, about 1,900 to 2,900).
OPTIONS (about 208,000 pixels, Batocera's entries and the taller popup)
and the main menu (about 19,500, GAME SETTINGS and the footer) are the
documented differences on every RetroPie theme.

| RetroPie theme | System | Basic | Detailed | Video | Grid | Notes |
|---|---|---|---|---|---|---|
| carbon-2021 | 813 / 0 | = | = | = | = | selected logo: llvmpipe's filter choice at a footprint of 1 (documented) |
| simple | = | = | = | | | |
| nbba | 1,161 / 37,351 | = / 46,741 | = / 22,247 | | | GPU pass: texel ties of a 1.25x magnification (ES itself differs by 35,289 between llvmpipe and NVIDIA) |
| clean-look | = | = | = | | | |
| pixel-metadata | = / 100 | = / 169 | = / 88 | = / 456 | | **fixed** (`rasterizeAt`: the game list background drawn 480x272 instead of full screen); GPU pass: one-pixel edges and ties |
| tft | = | = | = | = | | no help bar: AE 0 everywhere |
| cyber | = | = | = | = / 368 | | |
| ComicBook | = / 17,471 | = / 8,618 | = / 9,864 | = / 9,864 | | GPU pass: logos minified more than 2x, the software renderer's mip levels (documented, [native backend](porting/backend-native.md)) |
| art-book | = | = | = | = | | |
| retrorama | 136 / 136 | 36 / 71,101 | 36 / 63,616 | 36 / 64,168 | 36 / 70,784 | at most 6 levels in the Xvfb pass; GPU pass: 1281-pixel backgrounds on 1280 (NVIDIA's bilinear arithmetic; ES differs by 61,238 between llvmpipe and NVIDIA) |
| eudora | 810 / 0 | = / 675 | = | = | | selected logo (documented) |
| switch | 3,082 / 15,627 | = | = | = | | side tiles' filter (at most 24 levels in the Xvfb pass) |
| epicnoir | 1,182 / 555 | = | = | = | 5,271 / 6,198 | **fixed**: the SDL backend panicked (`maxLogoCount` 0); grid: the metadata labels the theme leaves unstyled are drawn, ES's are transparent (`TextComponent` reads an uninitialized opacity: ES bug fixed, documented) |

| Batocera theme | System | Basic | Detailed | Video | Grid | Options | Menu |
|---|---|---|---|---|---|---|---|
| carbon | 200,842 | 91,392 | 262,807 | | 111,565 | 103,728 | 104,128 |
| ckau-book | 140,521 | 11,668 | 229,409 | | 14,371 | 72,399 | 82,902 |
| Alekfull-NX | 86,164 | 14,843 | 9,842 | | 8,836 | 37,054 | 38,986 |
| Alekfull-ARTFLIX | 114,647 | 105,144 | 105,970 | | 15,647 | 61,485 | 66,648 |
| art-book-next | 665,436 | 25,783 | 328,877 | | | 33,686 | 53,587 |
| Hypermax-Plus-PixN | 348,365 | 259,619 | 46,015 | 33,075 | 346,667 | 137,535 | 141,959 |
| minimal | 7,876 (**fixed**, 857,323 before; the rest is "12 GAMES AVAILABLE") | 28,139 | 69,283 | 41,482 | 78,941 | 47,129 | 59,246 |
| iconic | 784,041 | 636,724 | 558,015 | | 633,543 | 358,404 | 321,670 |
| knulli | 420,897 | 277,661 | 480,032 | | 614,394 | 265,900 | 191,320 |
| canvas | 472,474 | 18,197 | 14,450 | | 504,952 | 181,608 | 57,848 |

(Xvfb pass.) Against Batocera's ES the comparison is a review aid, not a
pass/fail: the documented differences cover the whole screen on menus
(ES's menus kept with Batocera's entries, owner's decision), OPTIONS
(ES's popup with Batocera's entries; 43.1 names it VIEW OPTIONS), the
help bar, ES's "N GAMES AVAILABLE" (feature V11), the system data
MiSTerStation bundles (carbon's manufacturer and year texts), and the
reference build itself does not dim the screen under menus
(`:/scroll_gradient.png` fails to load in that build).

### Bugs found and fixed

* `rasterizeAt` (core resources): the 2026-11-05 fix of ES's shared
  source size changed pixel-metadata's game lists (the owner's decision
  keeps the quirk when screens change); restored, a 0x0 raster still
  keeps the size, Batocera themes keep the file's size.
* A carousel with `maxLogoCount` 0 put its logos at infinity: integer
  overflow, then an out-of-range panic in the SDL backend (renderer).
* Batocera themes' `if="{name} ..."` conditions read nothing and dropped
  the node: art-book-next's automatic aspect ratio, carbon's collection
  elements, canvas, ckau-book (theme parser).
* A system theme found to be Batocera's was parsed a third time, the
  middle parse without Batocera's variables logging "expression is
  invalid" errors (system data).
* The carousel's `logoPos` was not implemented: minimal's logos were 72
  pixels too low (system view). Its black background (`staticBackground`
  images) came with Batocera's system view, merged while the sweep ran;
  the figure above is with both.
* Genre names: Batocera 43.1 shows its genre database's names ("Puzzle"
  becomes "Puzzle-Game"); fixed after the sweep, `md_genre` and
  `{game:genre}` show them with Batocera themes and on a Batocera
  installation (`genres::display_genre`, views).

### Open

Found by the sweep, not fixed (see the porting follow-ups):

* Theme `resources/` overrides (theme-format P19), including
  `resources/fontoverrides/<code>.png` glyph images (carbon, ckau-book
  and knulli replace the favorite star `U+F006` with a yellow star image).
* Batocera's system view as an image grid (`<imagegrid>` in the system
  view: canvas's default layout; MiSTerStation showed a text carousel):
  ported on 2026-12-22, not swept again since.
* ckau-book's system view: MiSTerStation draws a column of logos at the
  right edge that Batocera's ES does not.
* art-book-next's system view (logo size, background panels), carbon's
  detailed view icon column (offset, availability dimming, region flag),
  knulli's selection bar height, iconic's backgrounds: not investigated.
* carbon's `md_video` snapshot frame and border shader: the video work
  in progress elsewhere.
* With `PreloadUI` off (Batocera's default), RetroPie themes whose
  images share a file can be sized differently from ES by a pixel (the
  creation order of the views changes which size the quirk passes on).
* CPU: on the GPU pass, Hypermax-Plus-PixN's system view redraws about
  5.7 million pixels per frame continuously (50 to 65 ms of CPU per frame
  on the development machine, far above the DE10-Nano's budget), knulli
  60 to 90 ms frames on its game lists.

### MiSTer pass (2026-11-15)

The same 23 themes, home, settings and screens rendered on the DE10-Nano
itself: the ARMv7 build (`--features mister-linux-update,music,perf-stats`,
NEON kernels, the software renderer's two threads) in MiSTer mode
(`/dev/fb0`, Batocera/RetroPie dialect detection `AutoAny`), at the
sweep's 1280x720 (`--resolution 1280 720`), each screen read pixel for
pixel from the framebuffer and compared with the PC pass of the same code
(x86, `SWEEP_MS_RENDERER=software` under Xvfb) and with the references.

```sh
SWEEP_MS_RENDERER=software tools/theme-sweep/theme_sweep.py run --apps ms,es --jobs 4
SWEEP_MISTER=mister tools/theme-sweep/theme_sweep.py mister-push   # binary, resources, themes (ext4 image; THEME... for a few)
SWEEP_MISTER=mister tools/theme-sweep/theme_sweep.py run           # runs-mister, about 75 minutes
SWEEP_MISTER=mister tools/theme-sweep/theme_sweep.py mister-report # summary-mister.md
SWEEP_MISTER=mister SWEEP_RESOLUTION=1920x1080 tools/theme-sweep/theme_sweep.py run THEME...
SWEEP_MISTER=mister tools/theme-sweep/theme_sweep.py mister-clean
```

* **Board side** (`tools/theme-sweep/mister_board.py`, Python 3.9, no
  dependency): a uinput keyboard fed through a FIFO, the framebuffer
  capture (the `MiSTer_fb` mode and FBIOGET_VSCREENINFO's layout: the
  `8888 1` mode stores B, G, R, A), the idle wait (the program's CPU below
  15 % of a core over a second) and the timestamps of every key and
  capture. Everything lives in `/media/fat/misterstation-sweep` (deleted
  by `mister-clean`): `/media/fat` is exFAT, without symbolic or hard
  links, so the themes and the home travel as an ext4 image (3 GB, about
  5 minutes at 9.5 MB/s) mounted on a loop device.
* **Program**: started and stopped only through Main's launcher
  (`misterstation.sh`, `MS_DIR`, `MS_BIN`, `MS_ARGS`), only while
  `/tmp/CORENAME` is `MENU`, with `--no-splash` and the perf-stats frame
  log (`MISTERSTATION_PERF_LOG`, `MISTERSTATION_PERF_TIMERS`).
* **Keys**: the fixture's `es_input.cfg` for every theme (START on F5,
  also for Batocera themes); F1 would have been safe too: while the
  framebuffer is shown, Main's menu only gets F12, the other function
  keys go to the core[^main-menu][^mister-guide].
* **Timings**: after its screens, every run holds Down 2.4 s on its game
  list, and the basic run Right 2.4 s on the system view (not 2.5 s: the
  carousel's 12th move falls at exactly 2.5 s, which a 2.5 s hold made
  or not depending on the frame times, see the
  [backend notes](porting/backend-native.md), "carbon's list phase in the
  board's before/after runs"). Per screen, the
  frames from the action showing it to its capture; per held key, the
  frames until the screen is still. "Render" is the frame's wall time
  without the wait for the vertical blank (two threads draw it), "fps"
  the frames presented per second while something moves.

Expected differences from the PC pass, by cause (no sweep theme changes
dialect between `auto` and MiSTer mode's `AutoAny`: the dual-theme
difference of the [dialect selection](porting/batocera-theme.md) does not
occur here):

* **MiSTer mode's menu**: SYSTEM SETTINGS in the main menu (Batocera
  menus grow by a row; ES-style menus keep it below the visible rows).
* **The theme's architecture conditions**: MiSTerStation's theme
  architecture is `mister`, so `ifArch="windows,x86,x86_64,..."` parts
  are dropped as on Batocera's ARM boards: carbon-batocera and ckau-book's
  menu blur (`blurfx` subset), text glow sizes and system backgrounds.
  Checked against Batocera's sources on 2026-11-15: Batocera reports its
  image's name from `batocera.arch` (`odroidxu4`, `rk3288`, `h3` on ARMv7
  boards, `bcm2711` on a Raspberry Pi 4), and these lists name the PCs
  and the strongest ARM boards only; no Batocera image exists for the
  DE10-Nano, and `mister` falls with the other ARMv7 boards (see the
  [theme dialect notes](porting/batocera-theme.md), "Environment", which
  also has the Raspberry Pi names fixed that day).
* **Timing**: what moves on its own is captured at another moment
  (captures follow the program's idle state on the board, a fixed delay
  on the PC): descriptions scrolling by themselves, Batocera storyboards
  repeating forever (knulli's hidden-game icon, Hypermax-Plus-PixN's and
  Alekfull-ARTFLIX's animated backgrounds), grid selections pulsing
  (`animateColor`).

Pixels differing from PC MiSTerStation (exactly; `0`: identical). Blank:
style not declared.

| Theme | System | Basic | Options | Menu | Detailed | Video | Grid | Cause |
|---|---|---|---|---|---|---|---|---|
| carbon-2021 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | |
| simple | 0 | 0 | 0 | 0 | 0 | | | |
| nbba | 0 | 0 | 0 | 0 | 0 | | | |
| clean-look | 0 | 0 | 0 | 0 | 0 | | | |
| pixel-metadata | 0 | 0 | 0 | 0 | 11,955 | 11,955 | | description scrolling |
| tft | 0 | 0 | 0 | 0 | 0 | 0 | | |
| cyber | 0 | 0 | 0 | 0 | 0 | 0 | | |
| ComicBook | 0 | 0 | 0 | 0 | 0 | 0 | | |
| art-book | 0 | 0 | 0 | 0 | 10,352 | 6,139 | | description scrolling |
| retrorama | 0 | 0 | 0 | 0 | 0 | 0 | 0 | |
| eudora | 0 | 0 | 0 | 0 | 0 | 0 | | |
| switch | 0 | 0 | 0 | 0 | 0 | 0 | | |
| epicnoir | 0 | 0 | 0 | 0 | 0 | 0 | 2,463 | description scrolling |
| carbon-batocera | 443,209 | 0 | 758,842 | 756,128 | 36,297 | | 4,856 | `ifArch`: blur, system background, glow; menu row |
| ckau-book | 56,766 | 0 | 490,673 | 468,254 | 0 | | 18,275 | `ifArch`: blur, glow; grid `animateColor` |
| Alekfull-NX | 0 | 0 | 0 | 25,730 | 0 | | 0 | menu row |
| Alekfull-ARTFLIX | 876,861 | 775 | 724 | 27,668 | 775 | | 0 | animated system background; menu row; players icon 8 pixels higher (no DejaVu Sans on the board; fixed 2026-11-15) |
| art-book-next | 0 | 0 | 0 | 31,518 | 0 | | | menu row |
| Hypermax-Plus-PixN | 629,122 | 276,867 | 322,658 | 260,376 | 0 | 33,593 | 178,903 | animated backgrounds and storyboards |
| minimal | 0 | 0 | 0 | 137,275 | 14,495 | 14,606 | 14,606 | menu row; description scrolling |
| iconic | 17,787 | 0 | 0 | 32,451 | 0 | | 0 | menu row; description scrolling |
| knulli | 0 | 0 | 0 | 18,808 | 191 | | 5,945 | menu row; hidden icon storyboard; grid selection |
| canvas | 0 | 0 | 0 | 34,012 | 21,739 | | 0 | menu row; description scrolling |

Every RetroPie screen is identical to the PC's except text scrolling by
itself, so the MiSTer screens differ from the reference ES exactly as the
PC software renderer's do (pixels differing by more than 5 levels above
the help bar; the OPTIONS and main menu figures are the documented
differences of every RetroPie theme):

| RetroPie theme | System | Basic | Options | Menu | Detailed | Video | Grid |
|---|---|---|---|---|---|---|---|
| carbon-2021 | 2,037 | 0 | 208,329 | 19,461 | 0 | 0 | 0 |
| simple | 0 | 0 | 209,671 | 18,996 | 0 | | |
| nbba | 32,478 | 51,118 | 210,215 | 19,568 | 31,348 | | |
| clean-look | 0 | 0 | 209,671 | 18,996 | 0 | | |
| pixel-metadata | 100 | 0 | 208,315 | 19,461 | 12,309 | 12,677 | |
| tft | 0 | 0 | 208,329 | 19,457 | 0 | 0 | |
| cyber | 0 | 0 | 208,329 | 19,461 | 0 | 368 | |
| ComicBook | 17,372 | 8,632 | 213,292 | 24,453 | 9,883 | 9,883 | |
| art-book | 0 | 484 | 208,329 | 19,461 | 10,430 | 376 | |
| retrorama | 136 | 416 | 208,567 | 19,701 | 2,955 | 3,568 | 11 |
| eudora | 2,032 | 0 | 208,329 | 19,461 | 0 | 0 | |
| switch | 15,571 | 0 | 208,169 | 19,457 | 31 | 31 | |
| epicnoir | 570 | 0 | 208,329 | 19,461 | 0 | 0 | 6,420 |

(The GPU pass's differences of the software renderer: nbba's texel ties,
ComicBook's mip levels, retrorama's backgrounds; the rest is text
scrolling.) Batocera's ES was not built on the development machine for
this pass (`BATOCERA_ES_BIN` unset): the Batocera themes compare with the
PC only, the 2026-11-08 table above holds for them.

No difference points at the NEON kernels or the two render threads: no
screen without movement differs, but for Alekfull-ARTFLIX's players
icon. Its font (`players.ttf`) has no `S`, whose bearing places every
line: the PC took it from the system's DejaVu Sans, MiSTer Linux has
none. The PC renders the board's frame to the pixel with
`/usr/share/fonts/truetype` hidden; since 2026-11-15 a bundled subset of
DejaVu Sans stands in for the missing system font (see the
[resources notes](porting/core-resources.md), "Bundled fallback fonts"),
and the PC without its fonts renders the PC's frame again. To be
confirmed on the board (see the [follow-ups](porting/follow-ups.md)).

Timings at 1280x720 (milliseconds; render p50 / max). Carousel: Right
held on the system view; lists: Down held on the game list (basic,
then the other styles' `d`etailed, `v`ideo, `g`rid); animated: screens
redrawing continuously without input.

| Theme | Carousel | Basic list | Other lists | Animated |
|---|---|---|---|---|
| carbon-2021 | 29.7 fps, 21.6 / 37.7 | 1.4 / 1.9 | d 11.1 / 30.5, v 7.1 / 30.6, g 2.1 / 19.7 | |
| simple | 39.7 fps, 16.9 / 25.5 | 1.2 / 1.7 | d 8.4 / 24.5 | |
| nbba | 43.6 fps, 14.1 / 32.2 | 2.4 / 3.7 | d 9.5 / 29.8 | |
| clean-look | 39.9 fps, 15.9 / 23.8 | 1.2 / 1.5 | d 6.3 / 25.0 | |
| pixel-metadata | 53.1 fps, 15.4 / 26.1 | 2.4 / 3.6 | d 9.1 / 25.8, v 4.5 / 24.9 | |
| tft | 18.4 fps, 29.9 / 55.3 | 6.7 / 7.8 | d 12.5 / 38.2, v 4.5 / 36.9 | |
| cyber | (vertical: not measured) | 3.2 / 3.4 | d 10.1 / 54.2, v 7.9 / 48.2 | |
| ComicBook | 9.1 fps, 66.2 / 134.4 | 1.5 / 3.9 | d 9.6 / 13.9, v 6.8 / 15.2 | |
| art-book | 20.5 fps, 17.6 / 30.4 | 1.3 / 1.6 | d 6.6 / 24.3, v 5.9 / 22.6 | |
| retrorama | 53.2 fps, 15.1 / 21.6 | 3.8 / 4.0 | d 9.3 / 29.9, v 8.3 / 31.2, g 5.5 / 21.6 | |
| eudora | 21.4 fps, 17.9 / 29.1 | 1.0 / 1.6 | d 9.7 / 27.5, v 9.1 / 21.5 | |
| switch | 19.9 fps, 22.6 / 41.7 | 1.9 / 2.5 | d 9.3 / 27.4, v 8.9 / 30.7 | |
| epicnoir | (vertical: not measured) | 3.3 / 3.5 | d 21.9 / 54.4, v 14.3 / 129.3, g 11.9 / 20.1 | |
| carbon-batocera | 12.3 fps, 50.6 / 138.9 | 3.5 / 5.2 | d 0.8 / 132.8, g 5.4 / 93.4 | grid 28.9 fps, 4.8 |
| ckau-book | (text list: not measured) | 5.3 / 26.3 | d 5.2 / 34.2, g 4.3 / 37.4 | lists 29 to 55 fps, 4 to 5 |
| Alekfull-NX | 13.2 fps, 44.1 / 86.3 | 2.5 / 2.9 | d 6.7 / 27.4, g 4.1 / 64.2 | |
| Alekfull-ARTFLIX | 32.4 fps, 4.0 / 21.7 | 14.4 / 87.2 | d 14.2 / 84.8, g 63.5 / 70.3 | system 13.3 fps, 83.8 |
| art-book-next | 19.1 fps, 59.0 / 92.6 | 4.1 / 4.6 | d 19.3 / 47.1 | |
| Hypermax-Plus-PixN | 5.1 fps, 192.1 / 303.0 | 40.8 / 77.9 | d 8.0 / 28.2, v 32.2 / 60.1, g 48.3 / 94.2 | system 5 fps, 192; lists 19 to 29 fps, 31 to 48 |
| minimal | 29.7 fps, 19.9 / 44.6 | 6.1 / 13.0 | d 6.7 / 31.9, v 4.8 / 25.3, g 11.7 / 33.3 | |
| iconic | 13.7 fps, 14.5 / 177.1 | 2.2 / 3.0 | d 8.8 / 47.0, g 14.6 / 61.5 | |
| knulli | 7.8 fps, 2.1 / 359.6 | 70.1 / 71.4 | d 53.9 / 375.9, g 4.4 / 368.4 | lists 27 to 28 fps, 1 to 5; every screen change 360 to 430 |
| canvas | 23.0 fps, 42.6 / 57.7 | 3.1 / 9.9 | d 8.3 / 22.4, g 1.1 / 1.1 | |

The same at 1920x1080 for heavy themes:

| Theme | Carousel | Basic list | Other lists | Animated |
|---|---|---|---|---|
| carbon-2021 | 11.2 fps, 52.2 / 87.6 | 3.0 / 4.1 | d 18.6 / 63.4, v 12.7 / 59.8, g 5.7 / 40.2 | |
| carbon-batocera | 6.8 fps, 5.7 / 325.0 | 11.6 / 12.7 | d 3.4 / 282.1, g 5.9 / 160.9 | grid 28.1 fps, 5.1; system background 181 |
| art-book-next | 9.9 fps, 133.6 / 205.9 | 8.9 / 11.5 | d 4.2 / 111.4 | |
| Hypermax-Plus-PixN | 2.4 fps, 427.4 / 618.2 | 91.4 / 168.9 | d 14.3 / 48.5, v 71.8 / 134.0, g 106.8 / 198.7 | system 2.4 fps, 426; lists 8 to 12 fps, 70 to 108 |
| knulli | 8.6 fps, 6.7 / 749.5 | 75.9 / 1,086.7 | d 37.1 / 810.3, g 4.5 / 693.8 | every screen change 750 to 1,130 |

Where the heavy frames go (`MISTERSTATION_PERF_TIMERS`, summed over the
two threads, 1280x720): Hypermax-Plus-PixN's system view about 550 ms of
`triangle` (rotated quads, the loop the native backend had not optimized)
and 90 ms of nearest images per frame, 4.3 M pixels drawn; knulli's screen
changes about 740 ms of the `general` pixel loop, 6 to 7 M pixels drawn
(7 times the screen); carbon-batocera's carousel 100 to 145 ms of
`GL_LINEAR` images. The rotated quads and knulli's full-screen gradients
have bit-identical fast loops since 2026-11-15 (see the
[native backend notes](porting/backend-native.md), "Rotated quads and
gradients": on the PC, Hypermax's `triangle` time per frame 30 to 22 ms,
knulli's screen changes 59-138 to 25-34 ms; under qemu-arm the rotated
layers 3 to 3.8 times faster); the board timings above predate them. See
the [follow-ups](porting/follow-ups.md).

### FPGA core pass (2026-11-15)

The MiSTer pass again, with MiSTerStation's own menu core loaded in place
of the official `menu.rbf` (`misterstation-menu`, ABI 1.1), so that every
theme runs on the compositor path: the UI layer, and the FFmpeg videos in
the FPGA's video layer under a transparent key[^mister-fpga]. Both passes
use the same ARMv7 build (`--features
mister-linux-update,music,ffmpeg,perf-stats`), the same home and the same
steps, one after the other on the same board: first on the official menu
(`runs-mister-video`), then with the core (`runs-mister-core`).

```sh
SWEEP_VIDEOS=1 tools/theme-sweep/theme_sweep.py fetch    # + the theme videos the XML names
SWEEP_MISTER=mister SWEEP_VIDEOS=1 tools/theme-sweep/theme_sweep.py mister-push
export SWEEP_MISTER=mister SWEEP_VIDEOS=1 SWEEP_CPU=10 SWEEP_WEBCAM=/dev/video0
SWEEP_RUNS=runs-mister-video tools/theme-sweep/theme_sweep.py run       # official menu
SWEEP_MISTER_CORE=.../output_files/menu.rbf SWEEP_MSTCTL=.../build/tools/mstctl \
  tools/theme-sweep/theme_sweep.py mister-core-load
SWEEP_RUNS=runs-mister-core tools/theme-sweep/theme_sweep.py run        # with the core
tools/theme-sweep/theme_sweep.py mister-core-unload
SWEEP_RUNS=runs-mister-core SWEEP_BASE_RUNS=runs-mister-video \
  tools/theme-sweep/theme_sweep.py mister-compare                       # summary-mister-core.md
tools/theme-sweep/theme_sweep.py mister-clean
```

* **Videos**: the fetch skips videos, so `SWEEP_VIDEOS` gives every game
  of the home a generated video (FFmpeg's `testsrc2`, 640x480, H.264
  4:2:0, 30 fps, 20 s, no sound: the size and kind of a scraped game
  video; `home-videos`) and fetches the videos the themes' XML names for
  the sweep's systems: art-book's static, ckau-book's system videos (NES,
  SNES, Mega Drive, PlayStation: 320x240; arcade 1210x240) and CRT noise,
  Alekfull-ARTFLIX's system videos (856x480 MPEG-4) and effects,
  Hypermax-Plus-PixN's 1920x1080 and 1280x720 backgrounds.
* **Core**: copied to `/media/fat/_Test`, loaded with `load_core` only on
  the menu, the descriptor cleared first (`mstctl clear`); unloaded the
  same way (`mstctl clear`, `mstctl wipe`, `load_core
  /media/fat/menu.rbf`) once MiSTerStation is stopped.
  `mister-core-load` checks the status block's frame counter moves, and
  every run's log has `menu core detected (output 1920x1080, framebuffer
  1280x720)`.
* **Per capture**: the descriptor and the status block, read only from
  `/dev/mem` (`mister_board.py desc`), and again 10 s later (the core's
  frames, the tables it applied, `underruns`); after each game list and
  system view capture, the program's CPU (`/proc/PID/stat`, utime + stime
  of every thread) over those 10 s (`SWEEP_CPU`), and a webcam picture of
  the TV (`SWEEP_WEBCAM`: the composed picture, which `/dev/fb0` does not
  hold where the video plays).
* **Comparison** (`mister-compare`): each capture against the official
  menu's, exactly, and outside the video layer's rectangle (the layer's
  output rectangle mapped back through Main's window, 2 pixels around):
  inside it the core pass's framebuffer holds the key, the official
  pass's the video's picture of that moment.

Results at 1280x720 (70 runs, 139 captures). Video: the layer on (its
rectangle) or the software path kept (fallback). Pixels differing from
the official menu's capture, outside the video's rectangle when the
layer is on:

| Theme | Without video | Video layer | Outside the video | Cause of the other differences |
|---|---|---|---|---|
| carbon-2021 | 6 / 6 identical | video view | 0 | |
| simple, nbba, clean-look, art-book-next | 5 / 5 identical | (no video) | | |
| pixel-metadata | 5 / 5 identical | video view | 0 | **black lines** (below) |
| tft | 5 / 5 identical | video view | 0 | the layer's left part is under an opaque panel |
| cyber | 5 / 5 identical | video view | 0 | **black lines** |
| ComicBook | 5 / 5 identical | video view | 0 | |
| art-book | 4 / 5 | video view | 0 | detailed: description scrolling (7,180) |
| retrorama | 6 / 6 identical | video view | 0 | |
| eudora | 5 / 5 identical | video view | 0 | **black lines** |
| switch | 5 / 5 identical | video view | 0 | |
| epicnoir | 5 / 6 | video view | 0 | grid: description scrolling (1,313) |
| carbon-batocera | 5 / 6 | (no video shown) | | grid: selection pulsing (3,254) |
| ckau-book | 3 / 4 | system view, detailed | 0, 0 | grid: selection pulsing (15,804) |
| Alekfull-NX | 5 / 5 identical | detailed | 0 | |
| Alekfull-ARTFLIX | 1 / 1 identical | basic, detailed, OPTIONS and main menu over them | 0 | system view: **fallback** (`roundCorners`): its video and animated indicators |
| Hypermax-Plus-PixN | 1 / 1 identical | **fallback** everywhere (background videos `rotation` + `roundCorners`) | | animated backgrounds and videos (as in the MiSTer pass) |
| minimal | 4 / 4 identical | detailed, grid, video | 63, 0, 0 | "2212 days ago" became 2213 between the passes; **black lines** (detailed) |
| iconic | 3 / 4 | detailed, grid | 80, 80 | "days ago"; system view: description scrolling (12,535) |
| knulli | 4 / 4 identical | **fallback** (`saturation` + `roundCorners`): detailed, grid | | the videos' pictures; hidden-game icon storyboard |
| canvas | 5 / 5 identical | **fallback** (`roundCorners`): detailed | | the video's picture |

* **No compositor-path difference**: every capture without a video
  playing is identical to the official menu's, pixel for pixel, except
  what moves by itself (the causes of the MiSTer pass) and a clock text;
  with the layer on, no pixel differs outside the video's rectangle, and
  the rectangle in the descriptor is exactly the box the official pass's
  differences cover (carbon-2021: 782,123 - 1138,390 both): detection,
  key and placement are right. The layer stays on under OPTIONS and the
  main menu (Alekfull-ARTFLIX), with their dimming over the video.
* **Fallbacks**: Alekfull-ARTFLIX's system view, Hypermax-Plus-PixN,
  knulli and canvas keep the software path (video layer off in every
  descriptor, the UI layer opaque) and differ from the official menu
  only by the moving pictures. No sweep theme plays a video under a
  screen shader (carbon-batocera's shaders cover no video in these
  screens): that fallback was not exercised. Hypermax-Plus-PixN's video
  view shows its snapshot on both passes (its `md_video` did not start
  by the capture), not investigated.
* **Black lines** (**fixed**): the core's underrun counter grew only on
  the screens whose video the layer shrinks more than 2x vertically
  (pixel-metadata 2.07x: 11,296 lines in 706 frames; cyber 2.22x: 34,028;
  eudora 2.4x: 58,160; minimal's detailed view 3.64x: 94,582), never on
  the 18 others (up to exactly 2.0x, art-book). On the TV those lines are
  black across the whole width (minimal: a band the video's height). The
  core's fetcher keeps four lines per layer and cannot shrink more than
  2x vertically (its known limits[^menu-core-design]); MiSTerStation now
  copies such pictures at their drawn size (libswscale) so that the
  layer's step stays within 2x (`layer_picture_size`, see the
  [compositor notes](porting/mister-fpga.md)). Run again with the fix
  (`runs-mister-core-fix`: the four themes): the four layers show
  pictures copied at their drawn size (308x232, 286x214, 266x200,
  174x130: steps 0.99 to 1.0), no underrun over any 10 s measure, the
  stripes gone on the TV, but 48 to 917 lines while scrolling (each new
  game's first pictures); with the drawn size then kept per player
  across its videos (`runs-mister-core-fix2`: pixel-metadata and
  minimal), none while scrolling either; every capture as before
  (nothing outside the video's rectangle but the clock text); the CPU on
  those screens 52 -> 52 - 55 % (libswscale's scaling; 53 -> 43 % on
  minimal's detailed view, whose copy is 4.5 times smaller). Left: 64
  and 655 lines when such a video view first starts (its first pictures
  are copied before the player was ever placed, see the
  [follow-ups](porting/follow-ups.md)).
* **Webcam**: the composed pictures show each video at its place, under
  what the theme draws over it: carbon-2021's video view,
  pixel-metadata's (with the black stripes before the fix, without
  after), minimal's detailed view (a black band the video's height
  across the screen before the fix), ckau-book's
  NES video inside its television, Alekfull-ARTFLIX's game video under
  its television's curved-glass shading and the pad drawn over it.
* **Core status**: the status block's state `07` at every capture, a
  table applied per video picture (30 per second: 351 to 374 tables in
  702 to 747 frames over the 10 s), no table written while no video
  plays (0 applied), underruns 0 except the 2x cases above.

Timings, 1280x720, official menu -> core: the program's CPU over 10 s on
the screen (% of one core, every thread), and while Down is held on that
game list (the frame log's CPU over the phase; frames presented):

| Theme | Screen | CPU on the screen | CPU while scrolling | Frames presented while scrolling |
|---|---|---|---|---|
| carbon-2021 | video view | 77 -> 52 | 21 -> 20 | 41 -> 25 |
| pixel-metadata | video view | 85 -> 52 | 75 -> 51 | 420 -> 170 |
| tft | video view | 116 -> 50 | 108 -> 51 | 394 -> 31 |
| cyber | video view | 66 -> 52 | 64 -> 53 | 391 -> 64 |
| ComicBook | video view | 108 -> 52 | 112 -> 59 | 470 -> 154 |
| art-book | video view | 69 -> 52 | 72 -> 56 | 464 -> 151 |
| retrorama | video view | 74 -> 51 | 78 -> 71 | 459 -> 182 |
| eudora | video view | 76 -> 52 | 72 -> 56 | 412 -> 171 |
| switch | video view | 93 -> 52 | 87 -> 55 | 435 -> 166 |
| epicnoir | video view | 132 -> 53 | 112 -> 58 | 387 -> 91 |
| ckau-book | system view (320x240 video) | 54 -> 35 | | |
| ckau-book | detailed | 88 -> 54 | 79 -> 52 | 368 -> 36 |
| Alekfull-NX | detailed | 111 -> 52 | 104 -> 57 | 421 -> 138 |
| Alekfull-ARTFLIX | basic / detailed | 167 -> 53 | 166 - 174 -> 73 | 325 - 385 -> 141 |
| minimal | detailed / grid / video | 54 / 116 / 117 -> 53 / 52 / 53 | 57 / 117 / 106 -> 57 / 66 / 57 | 391 - 449 -> 159 - 197 |
| iconic | detailed / grid | 87 -> 56 / 55 | 76 / 96 -> 53 / 65 | 382 / 465 -> 137 / 126 |
| carbon-batocera / art-book-next | detailed (a video starts once the list stops) | 7 -> 8 / 4 -> 4 | 106 -> 64 / 87 -> 54 | 411 -> 186 / 353 -> 243 |
| fallbacks (ARTFLIX system, Hypermax-Plus-PixN, knulli, canvas) | | unchanged (within 5 %; Hypermax's grid 170 -> 139) | unchanged | unchanged |

* With the layer, a video costs its decoding (about 50 % of a core for a
  640x480 H.264 video at 30 fps, the same on every theme) and nothing
  else: the UI is not redrawn per video picture (on every video screen
  with the layer, 0 to 4 frames presented in 8 s instead of about 240,
  only when something else changes), the RGBA conversion and the texture
  upload are gone.
  The heaviest themes gain the most: Alekfull-ARTFLIX 167 -> 53 %,
  epicnoir 132 -> 53 %, tft 116 -> 50 %.
* While scrolling a video list, fewer frames are presented with the core
  because only the list's moves need one (the official menu presents
  every video picture too); each video change still costs the decoder's
  start.
* Screens without a video, the carousels and the fallbacks have the same
  CPU, frame counts and frame times on both passes (within the noise,
  1 to 5 %): the compositor costs nothing visible while no video plays.
* A video copied into the layer (640x480: 460,800 bytes per picture,
  about 4.7 ms of the decoder thread at `/dev/mem`'s 98 MB/s) is
  included in the 50 %.

At 1920x1080 (`SWEEP_RESOLUTION=1920x1080`, `runs-mister-video-1920x1080`
and `runs-mister-core-1920x1080`; carbon-2021, carbon-batocera,
art-book-next, Hypermax-Plus-PixN, knulli, Alekfull-ARTFLIX: 19 runs, 37
captures): 21 captures identical; with the layer on (carbon-2021's video
view, Alekfull-ARTFLIX's game lists and the menus over them) nothing
differs outside the video's rectangle but carbon-2021's "days ago" (115
pixels) and Alekfull-ARTFLIX's description scrolling under OPTIONS; the
rest is the 1280x720 causes (selection pulsing, the fallbacks' pictures,
Hypermax-Plus-PixN's and knulli's animations). Underruns 0.

| Theme | Screen | CPU on the screen | CPU while scrolling |
|---|---|---|---|
| carbon-2021 | video view | 153 -> 58 | 29 -> 25 |
| Alekfull-ARTFLIX | basic / detailed (video) | 155 -> 60 | 152 / 163 -> 89 / 86 |
| carbon-batocera | detailed (its video starts once the list stops) | 8 -> 8 | 127 -> 83 |
| art-book-next | detailed (the same) | 4 -> 4 | 109 -> 67 |
| carbon-batocera | grid (no video) | 95 -> 42 | 50 -> 63 |
| Hypermax-Plus-PixN | basic, grid, video (fallback) | 158 / 167 / 149 -> 167 / 175 / 158 | 158 / 165 / 161 -> 165 / 156 / 157 |
| knulli | detailed, grid (fallback) | 167 / 137 -> 174 / 138 | 164 / 139 -> 163 / 137 |
| the other screens | | unchanged | unchanged |

* The video screens gain as at 1280x720, more in absolute terms:
  Alekfull-ARTFLIX's game list 155 -> 60 %, carbon-2021's video view
  153 -> 58 %.
* carbon-batocera's grid (no video, the selection pulsing) took 95 % on
  the official menu and 42 % with the core for the same pixels drawn (24
  and 28 frames per second), and its scrolling the reverse (50 -> 63 %):
  not investigated (the DDR traffic differs, the official menu's scaler
  reading the 1080p framebuffer, the core reading it itself).
* The fallbacks run 5 to 15 % fewer frames per second with the core at
  1080p (knulli's detailed view 17.7 -> 13.3, Hypermax-Plus-PixN's grid
  7.2 -> 5.9) for the same CPU: within what their animated pictures make
  each capture differ by, not investigated further (see the
  [follow-ups](porting/follow-ups.md)).

[^es]: EmulationStation (RetroPie fork)
[^es-cmake]: CMakeLists.txt
[^es-main]: main.cpp
[^es-string-util]: StringUtil.cpp
[^es-time-util]: TimeUtil.cpp
[^es-font]: Font.cpp
[^es-gamelist]: Gamelist.cpp
[^es-renderer-gl21]: Renderer_GL21.cpp
[^es-image-component]: ImageComponent.cpp
[^es-menu-component]: MenuComponent.cpp
[^gl21-spec]: The OpenGL Graphics System 2.1, section 3.8.8 (texture minification) and 3.8.9 (magnification)
[^sdl-offscreen]: SDL3 SDL_egl.c (SDL_EGL_InitializeOffscreen, the offscreen driver's EGL device and SDL_HINT_EGL_DEVICE)
[^egl-device]: EGL_EXT_platform_device
[^pugixml]: pugixml v1.15 (ES's submodule)
[^carbon]: RetroPie carbon theme
[^freetype-sys-nopng]: freetype-sys-nopng 0.24 (bundled FreeType 2.13.2)
[^core-utils]: Core utilities porting notes
[^core-resources]: Resources, textures and fonts porting notes
[^app-data]: Data model porting notes
[^retropie-esthemes]: RetroPie-Setup esthemes.sh (RetroPie's theme list)
[^batocera-themes]: Batocera's theme installer index
[^batocera-es]: Batocera EmulationStation
[^main-menu]: Main_MiSTer menu.cpp
[^mister-guide]: MiSTerStation on MiSTer FPGA
[^mister-fpga]: MiSTer FPGA compositor porting notes
[^menu-core-design]: MiSTerStation menu core: design
