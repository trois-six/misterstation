---
type: Playbook
title: Reference comparison against the real EmulationStation
description: How to build the pinned EmulationStation and its differential-test harness, run the differential tests and ES headless, what they cover, the divergences found and the plan for golden screenshots.
tags: [testing, differential, reference, emulationstation, freetype, xml]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-10-31T23:45:00Z }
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
  - id: pugixml
    resource: https://github.com/zeux/pugixml/tree/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38
    title: pugixml v1.15 (ES's submodule)
  - id: carbon
    resource: https://github.com/RetroPie/es-theme-carbon/tree/b09973e0b0c589cb11fe772c169a6ff5d588b390
    title: RetroPie carbon theme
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
(the CJK fallback font both programs look for). All were installed on the
development machine; nothing is missing.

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
| `harness-build/es-harness` | the differential harness |
| `themes/carbon/` | RetroPie's carbon theme at `b09973e`[^carbon] |

Configuration: `Release`, `-DGL=ON -DUSE_GL21=ON` (desktop OpenGL 2.1, the
`Renderer_GL21` that MiSTerStation's `gl` feature ports), no CEC, RPI or
OMX (the defaults MiSTerStation's settings and porting notes assume), and
`-DCMAKE_DISABLE_FIND_PACKAGE_pugixml=ON` so ES always uses its pinned
pugixml rather than whatever the distribution ships (pugixml's output
format differs between versions).

**No source patch is needed** with today's toolchain (GCC 16.2, CMake 4.3,
SDL 2.32 through sdl2-compat): the only adjustment is
`-DCMAKE_POLICY_VERSION_MINIMUM=3.5`, which lets CMake 4 configure ES's old
`cmake_minimum_required` calls. Build-only patches, if a future compiler
needs some, go to `tools/es-reference/patches/*.patch`; the script applies
them once after checkout (and re-checks out when they change).

### FreeType

By default ES and the harness are linked against **the same FreeType
sources MiSTerStation compiles**: the `freetype-sys-nopng` crate's bundled
FreeType 2.13.2[^freetype-sys-nopng], located with `cargo metadata` and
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
| `pugi.` | document round trip (`parse_default`, then `save` with tab indent), `as_int/uint/float/double/bool`, value formatting |
| `theme.` | `loadFile` with system variables: views, elements (type, extra, properties typed as ES reads them), variables and `orderedKeys`, or the `ThemeException` text; the element and feature tables |
| `md.` | metadata declarations, `createFromXML` + `appendToXML`, `getInt`, `getFloat` |
| `platform.` | `PLATFORM_COUNT`, `getPlatformId`, `getPlatformName` |
| `input.` | type names, `Input::string`, `InputConfig` XML round trip and `getMappedTo` / `isMappedLike` / `isMappedTo` / `getInputByName` |
| `mame.` | `getRealName`, `isBios`, `isDevice` |
| `font.` | `sizeText`, `sizeCodePoint`, `wrapText`, `sizeWrappedText`, `getWrappedTextCursorOffset`, `getHeight`, `getLetterHeight`, glyph metrics, `buildTextCache` vertices (a fresh font per request: the atlas holds the same glyphs in the same order on both sides) |
| `texture.` | SVG raster size through `TextureData` |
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
| `es_reference_utils.rs` | `Utils::String` on every byte offset of ~450 strings; `Utils::FileSystem` on a temporary tree with relative, absolute, dangling and chained symlinks, hidden and executable files (path functions on ~600 paths and 1500 random pairs, `createDirectory` / `removeFile` on twin trees); `Utils::Time` with 12 formats over 1900-2100; pugixml values and ~630 document round trips | ~80 000 |
| `es_reference_settings.rs` | defaults, four `es_settings.cfg` files merged in turn (backward-compatibility renames, odd values, unparsable file, don't-save keys), 300 random changes with periodic byte-exact `saveFile` | ~660 |
| `es_reference_theme.rs` | the 94 theme files of the carbon theme, 28 crafted themes (every error text, includes, placeholders, features, resolution), 400 random themes with includes | ~1 900 |
| `es_reference_data.rs` | metadata declarations and 800 random round trips, `PlatformIds`, `InputConfig` (400 random configs with lookups), `MameNames` on resource-derived names | ~4 400 |
| `es_reference_gamelist.rs` | 150 random ROM trees + gamelists (hidden files, symlink loops, folders matching extensions, arcade assets, missing / absolute / `~` paths, unknown tags): system trees, names, `getFilesRecursive`, all 20 sort types, two `updateGamelist` rounds byte-exact (~780 files, ~260 KB of gamelists) | ~4 200 |
| `es_reference_font.rs` | three fonts at 8 to 100 px with the DejaVu / FreeMono / DroidSansFallback fallbacks: heights, code points, 300 random texts through every layout function and `buildTextCache`; SVG sizes of ES's and carbon's SVGs at five requested sizes | ~1 600 |

All pass; the whole run takes about 30 s.

### Not compared (harness limitations and ES undefined behavior)

* **ES undefined behavior** cannot be reproduced and is excluded from the
  inputs: `scramble` with an input more than one byte longer than the key
  (ES reads `_key[i]` past the key, heap garbage)[^es-string-util];
  `stringToTime` inputs where literal format characters push the cursor
  more than one byte past the string's NUL[^es-time-util];
  `getWrappedTextCursorOffset` with a width `<= 0` (`wrapText` returns `""`
  and ES walks past it)[^es-font]. The port reads zeros there, which the
  porting notes describe only for the first byte past the end (core-utils
  says "reads past the end see `'\0'`"): worth a sentence in those notes.
* **ES crashes** are not inputs either: empty `scramble` key (division by
  zero), `replace` loops (with `with` containing `replace`), non-numeric
  ratings in `FileFilterIndex` (`std::stod` abort, a documented deviation).
* `ThemeData`: MiSTerStation has no public enumeration of views, elements
  or variables, so the Rust side is probed with the names ES reports (plus
  every supported view); `orderedKeys` order and theme warnings (log lines)
  are not compared.
* Log output is not compared anywhere.
* SVG and image pixels are not compared (nanosvg vs resvg, FreeImage vs
  `image` are documented choices); only raster sizes.
* The harness runs on the build machine (x86-64, glibc, signed `char`,
  64-bit `long`). `scripts/test-arm.sh` runs the same tests with the port
  built for the DE10-Nano (armv7, musl, 32-bit `long`) against that x86
  harness; where ES's own result depends on the platform, the platform of
  the port is accepted: `atoi` of values outside the `int` range
  (`(int)strtol` wraps on x86-64, saturates on 32-bit ARM, which the port
  reproduces there). Time strings are kept ASCII (`char` signedness).
* The ES binary itself is not driven yet beyond start-up and shutdown (see
  the screenshot plan).

## Divergences found

### (b) Porting bugs: known divergences

The three `XML-*` divergences come from
`core::utils::xml_writer::parse_with` (roxmltree) accepting a different
language than pugixml's `parse_default`, which every ES file loader uses.
`MUSL-STRFTIME-YEAR` comes from `time_util` delegating to the C library's
`strftime`, which is musl on the DE10-Nano (ES uses glibc); it only
affects dates ES itself could not have produced from a sane gamelist.

| Id | Input | ES (pugixml) | MiSTerStation |
|---|---|---|---|
| `XML-CONTROL-CHARS` | C0 control characters in text or attribute values, raw or as references: `<a>&#1;</a>`, `<a>&#01;</a>`, `<a b="&#27;"/>`, `<a>\x1b[0m</a>` | accepted; written back as `&#01;` | parse error (`malformed entity reference`, `a non-XML character`): **the whole file is rejected** |
| `XML-LENIENT-TEXT` | text outside the root element (`<a/>junk`, `junk<a/>`, `</gameList>\n\0junk`), `]]>` in text (`<a>x]]>y</a>`) | accepted; document-level text dropped, `]]>` written `]]&gt;` | parse error |
| `XML-NO-ELEMENT` | a document without any element: `""`, whitespace, comments / PIs / text only | load error `No document element found` | parsed as an empty document |
| `MUSL-STRFTIME-YEAR` | `DateTime` / `timeToString` of a year above 9999 (garbage dates), only in the musl builds (DE10-Nano target, `scripts/test-arm.sh`) | `%Y` = `172340101` (glibc) | `+172340101` (musl's `strftime`) |

Impact: `XML-CONTROL-CHARS` and `XML-LENIENT-TEXT` make MiSTerStation
drop a whole `gamelist.xml` that ES reads fine; `es_reference_gamelist.rs`
shows it: with

```xml
<gameList><game><path>./a.nes</path><name>A</name><desc>x&#1;y</desc></game></gameList>
```

ES loads `name=A desc=x\u{1}y` while MiSTerStation keeps the file-name
default `name=a` and no metadata[^es-gamelist]. ES itself writes such
references when a scraped description contains a control character, so a
real ES gamelist can hit this. MiSTerStation's `updateGamelist` then
cannot rewrite the file either (it stops on the parse error, so edits made
in MiSTerStation are not saved), while ES rewrites it normally.
`XML-NO-ELEMENT` only changes which error is logged (ES: "Error parsing XML
file", MiSTerStation: "Could not find <gameList> node"), and empty
`es_systems.cfg` / `es_input.cfg` / `es_settings.cfg` files fail the same
way in both; `ThemeData` already reproduces ES's text. Minimal repros are
in `tests/es_reference_utils.rs` (`xml_round_trip`) and
`tests/es_reference_gamelist.rs`.

### (a) Documented deviations met

Every other difference observed is described in the porting notes:
`delimitedStringToVector` with an empty delimiter and `removeCommonPath`
with an empty common path (ES throws; core-utils), XML parse error texts
and CDATA merged into text (core-utils), roxmltree's rejection of
duplicated attributes and undeclared prefixes (core-theme), a rect with
neither 2 nor 4 values reads as zero (ES: uninitialized; core-theme),
`wrapText` cannot hang (core-resources), CEC key names without libCEC
(core-input), "last played" sorts with folders (ES aborts; app-data), and
MiSTerStation's `Renderer` / `VideoDriver` / `FbDevice` settings
(core-utils)[^core-utils][^core-resources][^app-data].

### (c) Environment finding

The core-resources notes state that rendering differs only against a
FreeType older than 2.7. Against FreeType 2.14.3 (Debian testing) about
half of the glyph metrics differ by a pixel or more; ES's text layout
follows whatever FreeType the distribution ships. Identical results need
the same FreeType, which is why the reference links the bundled one.

## Golden screenshots: plan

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
   anti-aliasing (llvmpipe vs MiSTerStation's software rasterizer, nanosvg
   vs resvg edges), reporting PSNR, the maximum difference and a diff
   image per step; exact geometry checks (text positions from the text
   caches, image rectangles) stay in the differential tests above, which
   are far more precise than pixels.

[^es]: EmulationStation (RetroPie fork)
[^es-cmake]: CMakeLists.txt
[^es-main]: main.cpp
[^es-string-util]: StringUtil.cpp
[^es-time-util]: TimeUtil.cpp
[^es-font]: Font.cpp
[^es-gamelist]: Gamelist.cpp
[^pugixml]: pugixml v1.15 (ES's submodule)
[^carbon]: RetroPie carbon theme
[^freetype-sys-nopng]: freetype-sys-nopng 0.24 (bundled FreeType 2.13.2)
[^core-utils]: Core utilities porting notes
[^core-resources]: Resources, textures and fonts porting notes
[^app-data]: Data model porting notes
