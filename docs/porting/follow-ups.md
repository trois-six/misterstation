---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation or Batocera left open by the porting waves, each with its planned fix.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-05T22:00:00Z }
sources:
  - id: backend-sdl-gl
    resource: /porting/backend-sdl-gl.md
    title: SDL2 and OpenGL backend porting notes
  - id: backend-native
    resource: /porting/backend-native.md
    title: Native backend porting notes
  - id: core-theme
    resource: /porting/core-theme.md
    title: ThemeData porting notes
  - id: core-input
    resource: /porting/core-input.md
    title: Input porting notes
  - id: core-cec
    resource: /porting/core-cec.md
    title: HDMI-CEC input porting notes
  - id: backend-vulkan
    resource: /porting/backend-vulkan.md
    title: Vulkan backend notes
  - id: es-reference
    resource: /es-reference.md
    title: Reference comparison against the real EmulationStation
  - id: theme-rendering
    resource: /porting/batocera-theme-rendering.md
    title: "Batocera theme dialect: rendering in the core components"
  - id: retroachievements
    resource: /porting/batocera-retroachievements.md
    title: Batocera RetroAchievements
---

# Rendering

| Gap | ES behavior | Fix |
|---|---|---|
| Window icon embedded in the binary (`core/backend/sdl.rs`)[^backend-sdl-gl] | Loaded from `:/window_icon_256.png` through `ResourceManager` | Read it with `resource_manager::get_file_data` (ported), keeping the embedded copy as the fallback |
| Batching and vertex layout duplicated in `gl.rs`, `gl_legacy.rs` and `vulkan.rs`[^backend-vulkan] | n/a | Move them to a shared module compiled with any GPU feature |
| GL font atlas re-uploaded whole once per frame on change[^backend-sdl-gl] | `glTexSubImage2D` per glyph | Track dirty rectangles in `Texture` if profiling shows a cost |

# Screen comparisons with the reference ES

| Gap | ES behavior | Fix |
|---|---|---|
| SVG edges are anti-aliased by resvg, so vector images differ from ES on their edges (system view: 726 pixels of 921,600 beyond 2 %)[^es-reference] | nanosvg's rasterizer | Port nanosvg's rasterizer for pixel-identical SVGs |

# Input

| Gap | ES behavior | Fix |
|---|---|---|
| evdev keycodes always use SDL's default (US) keymap, and evdev text input the kernel's default US map[^backend-native] | SDL under X11 follows the desktop layout; SDL on the console (KMSDRM) types text through the tty's keymap | Keycodes: deliberate (KMSDRM's behavior, see the native backend's deliberate differences). Text: read the console keymap (`KDGKBENT`) once at start-up if non-US keyboards matter; the SDL backend is exact |

# Input (CEC)

| Gap | ES behavior | Fix |
|---|---|---|
| `cec` / `cec-rpi` features only tested without an adapter, against libCEC 8.1.7[^core-cec] | libCEC with a real adapter, libCEC 4 to 7 on older distributions | Test on a USB adapter, `/dev/cec0` and a Raspberry Pi; run the layout test against the target's libCEC |

# ES bugs decided, fixes still to make

Candidates found while sorting the `// ES quirk` markers. Decided by the
owner on 2026-11-04, see the [decisions](/research/decisions.md) ("ES
bugs and quirks"): the help bar order and ImageGrid's theme semantics
stay ES's quirks, the other candidates are bugs, fixed and listed in
their porting notes, except this one, still to be made.

| Bug | Where | Decision |
|---|---|---|
| `rasterizeAt` overwrites the source size of a shared texture: an element without a size inherits another's | `core/resources/texture_resource.rs`, test in `core/components/image_component.rs` | fixed only if the screen comparisons with ES stay identical, else kept |

# Other follow-ups

| Item | Fix |
|---|---|
| The software renderer clears the frame to black even under an opaque full-screen layer | a "fully opaque" flag on `Texture` (`renderer/mod.rs`) to skip the clear |
| Rotated quads (`software::triangle`) still use the general per-pixel loop | specialized spans if a screen draws them (none of the profiled ones does) |
| Theme storyboards and bindings are shared within a theme only (about 30 KB per Batocera system) | `Arc` instead of `Rc` in `theme_data`, `storyboard_animator.rs`, `theme_ext.rs` |
| Two network checks: the theme installer's interface-address check and the overlay's default-route check (used by the `cheevos` action) | one shared check |
| The web API's `/addgames` reads the elements of `es_systems.cfg` it needs itself | a public `SystemData::load_system_named` on the existing parsing |
| With `ScrollLoadMedias` on, Batocera fires game-selected and speaks each game while scrolling; the port skips them while scrolling | decide whether to match Batocera (one script per game during fast scrolls) |
| `file_system_util::exists` keeps a copy of every path it caches (1.37 MB with 8,050 games) | share or intern the cached paths |
| The start-up heap peak now comes from the gamelist parse buffers of the systems loading in parallel | bound the buffers held at once (parse, then drop each buffer before the next system) |
| `OptimizeVRAM` only reduces images whose sides are multiples of the reduction factor (much real box art has an odd height) | keep the original size on `Texture` for `mip_for`, and compute the footprint from it in `software.rs` (`rect`, `triangle`) |
| The "OPTIMIZE IMAGES VRAM USE" switch is shown with the GPU renderers, where it does nothing | hide it in `gui_menu.rs` outside the software renderer |
| Theme textures of a shared theme file are loaded once per system: each system spells `.../<system>/../art/...` differently and `TextureResource::get` keys textures by generic path (fonts are shared through their canonical path)[^core-theme] | key them with `theme_data::file_cache_key` in `core/resources/texture_resource.rs` (about 30 loads with carbon) |
| `Font::get` canonicalizes its path on every call (one `lstat` per component) | cache the canonical path per font path |
| `gun_manager::rescan()` runs for the duplicate "device added" event of each pad present at start-up | skip devices already open |
| evdev `Event::TextInput` allocates one `String` per typed character (only while text input is on) | a small inline buffer |
| Joysticks present at start-up are opened twice (ES quirk); with evdev, one fd per such pad stays open after unplugging until the next launch[^core-input] | coordinated fix in `input_manager` and both backends |
| Release builds use `panic = "abort"`: the texture loader's `catch_unwind` only guards debug and test builds; decode and SVG size limits are what protects release builds | kept deliberately: unwinding tables cost binary size and a panic is a bug to fix |
| `sTextureMap` keeps the entries of dropped textures, as in ES | remove the entry when the texture drops (as the baked variants do); bounded by the number of files meanwhile |
| MiSTer save-state loading at launch uses guessed per-core shortcuts and delays (`mister::launcher::STATE_LOAD_KEYS`) | verify on the device, core by core |
| RetroAchievements: no hash for CHD images and a few consoles (Jaguar CD, FM Towns, GameCube, Wii, PS3, `.dosz`, 3DS, `.arduboy`, `.cso`); unlocking on MiSTer once a Main_MiSTer release supports it[^retroachievements] | CHD codecs; MiSTer detection hook |
| Three zip readers (`app/hasher/zip.rs` and the CBZ viewer, `app/content_installer/zip.rs`, `app/mister/system/update/zip.rs`) | one shared `core::utils::zip` |
| A finished web image download (theme previews, achievement badges) does not wake the main loop | post a wake-up from `web_image_component.rs` when the request ends |
| Volume changes made outside MiSTerStation (other programs, Main_MiSTer's keys) are not shown; battery and network changes appear within a minute | ALSA control events and a `Volume.dat` watch, netlink, in the main loop's wait |
| The controller activity bar reads players and guns through allocating accessors (`last_known_players_device_indexes`, `gun_manager::guns`) | non-allocating accessors in `input_manager` and `gun_manager` |
| Translation catalogs: parse time and RAM, and the page residency of the CJK and Hangul fonts, are estimates | measure on the DE10-Nano |
| MiSTerStation's own messages (MiSTer system screens, web API, Zaparoo), the on-screen keyboard's key labels and country names have no translations; Batocera's `es_features` catalogs are not loaded | translators from `resources/locale/misterstation.pot`; load the feature catalogs |
| Screen reader: espeak start-up, synthesis speed and RAM are estimated for the DE10-Nano; MBROLA voices (16 kHz) would play at the wrong pitch (the output is opened at 22050 Hz) | measure on the board; read the rate from the WAV header |
| Batocera theme properties not rendered yet: text `reflexion`, `extraTextColor` and marquee scrolling; image `.gif` / `.apng` / `.m3u` playlists and `shared`; video `roundCorners` / `saturation` / `<shader>`; nine-patch `animateColor`; `menuShader`; the 30 Hz cap of infinite storyboards; theme shaders on the GL / GLES backends[^theme-rendering] | see the rendering notes' "Deferred" list |

[^backend-sdl-gl]: SDL2 and OpenGL backend porting notes
[^backend-native]: Native backend porting notes
[^core-theme]: ThemeData porting notes
[^core-input]: Input porting notes
[^core-cec]: HDMI-CEC input porting notes
[^backend-vulkan]: Vulkan backend notes
[^es-reference]: Reference comparison against the real EmulationStation
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^retroachievements]: Batocera RetroAchievements
