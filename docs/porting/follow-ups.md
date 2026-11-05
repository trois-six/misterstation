---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation left open by completed porting waves, each with the wave expected to close it.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-05T10:00:00Z }
sources:
  - id: backend-sdl-gl
    resource: /porting/backend-sdl-gl.md
    title: SDL2 and OpenGL backend porting notes
  - id: backend-native
    resource: /porting/backend-native.md
    title: Native backend porting notes
  - id: core-utils
    resource: /porting/core-utils.md
    title: Core utilities porting notes
  - id: core-theme
    resource: /porting/core-theme.md
    title: ThemeData porting notes
  - id: core-input
    resource: /porting/core-input.md
    title: Input porting notes
  - id: core-components-base
    resource: /porting/core-components-base.md
    title: Base components and Window porting notes
  - id: app-data
    resource: /porting/app-data.md
    title: Data model porting notes
  - id: core-cec
    resource: /porting/core-cec.md
    title: HDMI-CEC input porting notes
  - id: core-video
    resource: /porting/core-video.md
    title: Video porting notes
  - id: backend-vulkan
    resource: /porting/backend-vulkan.md
    title: Vulkan backend notes
  - id: mister
    resource: /porting/mister.md
    title: MiSTer integration porting notes
---

# Rendering

| Gap | ES behavior | Fix |
|---|---|---|
| Window icon embedded in the binary[^backend-sdl-gl] | Loaded from `:/window_icon_256.png` through `ResourceManager` | Use `ResourceManager` once ported (wave 2) |
| Batching and vertex layout duplicated in `gl.rs`, `gl_legacy.rs` and `vulkan.rs`[^backend-vulkan] | n/a | Move them to a shared module compiled with any GPU feature |
| GL font atlas re-uploaded whole once per frame on change[^backend-sdl-gl] | `glTexSubImage2D` per glyph | Track dirty rectangles in `Texture` if profiling shows a cost |

# Screen comparisons with the reference ES

| Gap | ES behavior | Fix |
|---|---|---|
| SVG edges are anti-aliased by resvg, so vector images differ from ES on their edges (system view: 726 pixels of 921,600 beyond 2 %)[^es-reference] | nanosvg's rasterizer | Port nanosvg's rasterizer for pixel-identical SVGs |

# Themes

| Gap | ES behavior | Fix |
|---|---|---|
| Unknown extra element types are logged and skipped[^core-theme] | Null-pointer crash | Kept as a deliberate safety deviation |

# Input

| Gap | ES behavior | Fix |
|---|---|---|
| Text input is on at startup and cannot be queried[^backend-native] | SDL starts with text input enabled | `InputManager` port must assume it is on (wave 2) |
| evdev keycodes always use the US keymap[^backend-native] | SDL under X11 follows the desktop layout | Only affects the evdev/desktop backends; SDL backend is exact |

# Video

| Gap | ES behavior | Fix |
|---|---|---|

# Input (CEC)

| Gap | ES behavior | Fix |
|---|---|---|
| `cec` / `cec-rpi` features only tested without an adapter, against libCEC 8.1.7[^core-cec] | libCEC with a real adapter, libCEC 4 to 7 on older distributions | Test on a USB adapter, `/dev/cec0` and a Raspberry Pi; run the layout test against the target's libCEC |

# Utilities

| Gap | ES behavior | Fix |
|---|---|---|
| `remove_common_path(p, p)` and empty delimiters return `""`[^core-utils] | ES throws and aborts | Kept as a deliberate safety deviation |

# ES bug or quirk: to decide

Candidates found while sorting the `// ES quirk` markers, left unchanged
because the fix would change visible behavior or theme semantics, or its
intent is unclear. Decided by the owner on 2026-11-04, see the
[decisions](/research/decisions.md) ("ES bugs and quirks"); the fixes are
still to be made.

| Candidate | Why undecided |
|---|---|
| ImageGrid's SIZE-only theme pass resets `zIndex` and `visible`; the "no imagegrid" fallback tests the gridtile element; `centerSelection`'s start offset is counted in entries | theme semantics, changes how existing themes render |
| `rasterizeAt` overwrites the source size of a shared texture | an element without a size inherits another's |
| DateTimeEdit shows 01/01/1970 for an unset date; the metadata editor then always asks "SAVE CHANGES?" and saves a 1970 date | visible text; fix depends on timezone-dependent parsing |
| Detailed and video views keep the previous game's play count and last played on folders | what to show instead is unclear |
| `ViewController::launch` dereferences the current view unchecked | unreachable in practice |
| `Window::setHelpPrompts` sorts against its own comment | visible order of the help bar |
| `parseIncludes` error text accumulates earlier includes' lines | log text compared with ES |
| GuiInputConfig never calls `GuiComponent::update` (no auto-scroll while holding) | visible UI behavior |
| An axis jumping from + to − without passing the dead zone produces no input | event semantics |
| `OptionListComponent::get_selected` panics when no entry is selected (ES aborts), e.g. a setting whose value is not one of the options | probably a bug: select the first entry |
| `--scrape` SIGINT handler sleeps 50 s | dead code path |
| Gamelist saves never reset the changed flag, so entries are rewritten at every later save | same output, extra writes |
| Batch scraping still replaces sortname, video, marquee and thumbnail | only the user-state fields are restored |

# Other follow-ups

| Item | Fix |
|---|---|
| Theme textures and fonts of a shared theme file are opened once per system (each system spells `.../<system>/../art/...` differently) | key them with `theme_data::file_cache_key` in `core/resources` (about 30 opens) |
| `Font::get` canonicalizes its path on every call (one `lstat` per component) | cache the canonical path per font path |
| `FileData::new` calls `get_file_name`, `get_stem` and `get_extension` per game, each returning a new `String` | borrow slices of `generic_path` |
| MiSTer controller screens: `add_main_mappings` reads the event node, `/proc/bus/input/devices`, `device.bin`, `/dev/mem` and `MiSTer.ini` twice per pad on the GUI thread; `save_main_mapping` / `reset_main_mappings` write on the GUI thread | load through `GuiLoading`, parse `MiSTer.ini` once per pad or per `init` |
| Closing SOUND SETTINGS re-initializes the volume control twice (re-reads `device.bin` and `Volume.dat`) | re-initialize only when something changed |
| `mister::system::enabled()` stats the `MiSTer_fb` node on every call (about ten per SYSTEM SETTINGS build) | cache the framebuffer detection once per process |
| `gun_manager::rescan()` runs for the duplicate "device added" event of each pad present at start-up | skip devices already open |
| evdev `Event::TextInput` allocates one `String` per typed character (only while text input is on) | a small inline buffer |
| Closing NETWORK SETTINGS waits for the Wi-Fi worker, up to 2 s per request if `wpa_supplicant` hangs | asynchronous close (changes the worker's lifetime rules) |
| Settings are saved through a DOM copy (about 7 allocations per setting) | write them with `xml_writer::Writer` in `settings::save_file_to` (same bytes) |
| The XML parser's inner scan loop is a straight port of pugixml's (about 138 M instructions at the large start-up) | a faster byte scan, with the parser's equivalence tests |
| MAME names are loaded at start-up even with no arcade or Neo Geo system (73 M instructions) | load them on first use; the "Parsing XML file mamenames.xml" log moves |
| SIGTERM outside MiSTer mode kills the program without ES's clean shutdown (no SDL_QUIT equivalent) | turn SIGTERM into a quit event in every build |
| ScreenScraper non-404 HTTP errors still show "Error parsing XML" | report "HTTP <code>" and the first line of the body |
| Joysticks are opened twice at startup: with evdev, one fd per startup pad stays open after unplugging until the next launch | coordinated fix in `input_manager` and both backends |
| Release builds use `panic = "abort"`: the texture loader's `catch_unwind` only guards debug and test builds; decode and SVG size limits are what protects release builds | kept: unwinding tables cost binary size and a panic is a bug to fix |
| `sTextureMap` keeps expired entries | bounded by the number of files |
| MiSTer save-state loading at launch uses guessed per-core shortcuts and delays (`mister::launcher::STATE_LOAD_KEYS`) | verify on the device, core by core |
| RetroAchievements: no hash for CHD images and a few consoles (Jaguar CD, FM Towns, GameCube, Wii, PS3, `.dosz`, 3DS, `.arduboy`, `.cso`); the `cheevos` theme action of the system view; unlocking on MiSTer once a Main_MiSTer release supports it | CHD codecs; system view actions; MiSTer detection hook |
| Three zip readers (hasher/CBZ, content installer, MiSTer updater) | one shared `core::utils::zip` |
| A finished theme preview download does not wake the main loop | post a wake-up from the web image component |
| Web API: `/addgames` for a system that is not loaded answers 404; `/quit?confirm=menu` shows its own box instead of the QUIT menu | load the system from es_systems.cfg; make `gui_menu::open_quit_menu` reachable |
| Volume changes made outside MiSTerStation (other programs, Main_MiSTer's keys) are not shown; battery and network changes appear within a minute | ALSA control events and a `Volume.dat` watch, netlink, in the main loop's wait |
| The controller activity bar reads players and guns through allocating accessors | non-allocating accessors in `input_manager` and `gun_manager` |
| Translation catalogs: parse time and RAM, and the page residency of the CJK and Hangul fonts, are estimates | measure on the DE10-Nano |
| MiSTerStation's own messages (MiSTer system screens, web API, Zaparoo), the on-screen keyboard's key labels and country names have no translations; Batocera's `es_features` catalogs are not loaded | translators from `resources/locale/misterstation.pot`; load the feature catalogs |
| Scripting and screen reader: Batocera fires game-selected only while the game list is shown; the port's views have no showing flag, so a list rebuilt while hidden announces its cursor (event and speech) | a showing flag on the views |
| Screen reader: espeak start-up, synthesis speed and RAM are estimated for the DE10-Nano; MBROLA voices (16 kHz) would play at the wrong pitch (the output is opened at 22050 Hz) | measure on the board; read the rate from the WAV header |
| Text-entry tests of five callers still drive ES's popup, so test builds default to it instead of the on-screen keyboard | move them to the keyboard, then drop the test-build default in `gui_text_edit_popup.rs` |
| Batocera's `webimage` theme element | theme components (Batocera waves) |
| Batocera theme dialect: sharing identical elements across systems; rendering of Batocera elements, binding evaluation, storyboard playback; theme environment (`set_environment`) and `FileCacheScope` wiring at load | Batocera waves 1 (systems) and 2 (components, views) |
| Launch splash, stacked toasts for ES's popups and "reboot required" are not wired into the views and menus yet | Batocera wave 2 (views and menus) |

[^backend-sdl-gl]: SDL2 and OpenGL backend porting notes
[^backend-native]: Native backend porting notes
[^core-utils]: Core utilities porting notes
[^mister]: MiSTer integration porting notes
[^core-theme]: ThemeData porting notes
[^core-input]: Input porting notes
[^core-components-base]: Base components and Window porting notes
[^app-data]: Data model porting notes
[^core-cec]: HDMI-CEC input porting notes
[^core-video]: Video porting notes
[^backend-vulkan]: Vulkan backend notes
