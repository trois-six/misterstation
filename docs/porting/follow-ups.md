---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation left open by completed porting waves, each with the wave expected to close it.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T13:00:00Z }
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
| The development window (minifb) loses a key pressed and released between two polls (xdotool's synthetic keys)[^es-reference] | SDL delivers every key event | Use `--features sdl --video sdl` for comparisons; event-based input for the dev window if needed |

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
