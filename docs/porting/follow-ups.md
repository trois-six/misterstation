---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation left open by completed porting waves, each with the wave expected to close it.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-10-31T21:00:00Z }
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
  - id: app-scrapers
    resource: /porting/app-scrapers.md
    title: Scrapers porting notes
  - id: es-reference
    resource: /es-reference.md
    title: Reference EmulationStation and differential tests
  - id: mister
    resource: /porting/mister.md
    title: MiSTer integration porting notes
---

# Main loop and platform (wave 4, `es_main`)

| Gap | ES behavior | Fix |
|---|---|---|
| Mouse and window events are dropped by the SDL source[^backend-sdl-gl] | Any SDL event resets the power-saver timer in `main.cpp` | Add an `Event::Other` variant and forward it |
| `BackgroundJoystickInput` not passed to SDL[^backend-sdl-gl] | Sets `SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS` | Add the flag to `VideoConfig` |
| `--video` / `--renderer` command-line options not parsed yet[^mister] | n/a (new options) | Parse them in `es_main` alongside ES's options, incl. `gl-legacy` and `vulkan` renderer kinds |
| `platform::quit_es` records a quit request instead of pushing `SDL_QUIT`[^core-utils] | `SDL_PushEvent(SDL_QUIT)` | Main loop polls `platform::take_pushed_quit_event()` |
| MiSTer reclaim signal[^mister] | n/a | Main loop calls `install_reclaim_signal_handler()` and `take_reclaim_request()` |
| Platform recreation around game launches[^app-data] | `SDL_Quit` / window recreation inside `launchGame` | `es_main` registers a `file_data::launch_platform::LaunchPlatform` implementation |
| Async gamelist saves at exit[^app-data] | Pending futures block at exit | `es_main` calls `gamelist::wait_for_gamelist_writes()` after `delete_systems()` |

# Rendering

| Gap | ES behavior | Fix |
|---|---|---|
| Invalid `ScreenRotate` treated as 0[^backend-native] | Nothing visible (no projection set) | Reproduce: render nothing |
| Window icon embedded in the binary[^backend-sdl-gl] | Loaded from `:/window_icon_256.png` through `ResourceManager` | Use `ResourceManager` once ported (wave 2) |
| Batching and vertex layout duplicated in `gl.rs`, `gl_legacy.rs` and `vulkan.rs`[^backend-vulkan] | n/a | Move them to a shared module compiled with any GPU feature |
| GL font atlas re-uploaded whole once per frame on change[^backend-sdl-gl] | `glTexSubImage2D` per glyph | Track dirty rectangles in `Texture` if profiling shows a cost |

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
| `omxplayer` builds lack ES's `_OMX_` setting defaults[^core-video] | `ScreenSaverOmxPlayer` on and the `Subtitle*` settings | Add them to `settings.rs` under the `omxplayer` feature |
| Views and screensaver must create videos through `video::create_video_component`[^core-video] | `new VideoVlcComponent` / `VideoPlayerComponent` | Done by the view and screensaver ports (wave 4) |
| `video::deinit()` at exit[^core-video] | `VideoVlcComponent::deinit()` in `main.cpp` | `es_main` (wave 4) |

# Input (CEC)

| Gap | ES behavior | Fix |
|---|---|---|
| `cec` / `cec-rpi` features only tested without an adapter, against libCEC 8.1.7[^core-cec] | libCEC with a real adapter, libCEC 4 to 7 on older distributions | Test on a USB adapter, `/dev/cec0` and a Raspberry Pi; run the layout test against the target's libCEC |

# Scrapers

| Gap | ES behavior | Fix |
|---|---|---|
| pugixml error descriptions duplicated between `theme_data` and the scrapers[^app-scrapers] | n/a | Share one mapping |

# Divergences found by the reference ES

| Gap | ES behavior | Fix |
|---|---|---|
| `XML-CONTROL-CHARS`: control characters (raw or `&#1;`-style references) in XML text make the whole file unreadable[^es-reference] | pugixml loads them; ES itself writes such references from scraped descriptions | Replace roxmltree with a port of pugixml's parser |
| `XML-LENIENT-TEXT`: text after the root element or `]]>` inside text rejected[^es-reference] | pugixml accepts both | Same |
| `XML-NO-ELEMENT`: a document without elements parses as empty[^es-reference] | pugixml reports an error | Same |
| `MUSL-STRFTIME-YEAR`: years above 9999 printed with a `+` on the ARM/musl build[^es-reference] | glibc prints the digits only | Format years without libc's `strftime` |

# Utilities

| Gap | ES behavior | Fix |
|---|---|---|
| `remove_common_path(p, p)` and empty delimiters return `""`[^core-utils] | ES throws and aborts | Kept as a deliberate safety deviation |
| `<` inside XML attribute values is rejected[^core-utils] | pugixml accepts it | Pre-process or switch parser if real files need it |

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
[^app-scrapers]: Scrapers porting notes
[^es-reference]: Reference EmulationStation and differential tests
