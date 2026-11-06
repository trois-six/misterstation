---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation or Batocera left open by the porting waves, each with its planned fix.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-06T08:00:00Z }
sources:
  - id: core-theme
    resource: /porting/core-theme.md
    title: ThemeData porting notes
  - id: core-cec
    resource: /porting/core-cec.md
    title: HDMI-CEC input porting notes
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

# Screen comparisons with the reference ES

| Gap | ES behavior | Fix |
|---|---|---|
| SVG edges are anti-aliased by resvg, so vector images differ from ES on their edges (system view: 726 pixels of 921,600 beyond 2 %)[^es-reference] | nanosvg's rasterizer | Port nanosvg's rasterizer for pixel-identical SVGs |

# Input (CEC)

| Gap | ES behavior | Fix |
|---|---|---|
| `cec` / `cec-rpi` features only tested without an adapter, against libCEC 8.1.7[^core-cec] | libCEC with a real adapter, libCEC 4 to 7 on older distributions | Test on a USB adapter, `/dev/cec0` and a Raspberry Pi; run the layout test against the target's libCEC |

# Other follow-ups

| Item | Fix |
|---|---|
| Batocera's game name decorations (V4) apply with batocera themes only: its defaults (favorite star, folder icon, trailing spaces, gun icons) would change the RetroPie game list | decided: opt-in decorations only (see the decisions); to implement |
| Mouse drag and wheel on the game carousel (V1) | with mouse and touch input (I8) |
| The software renderer clears the frame to black even under an opaque full-screen layer | a "fully opaque" flag on `Texture` (`renderer/mod.rs`) to skip the clear |
| Rotated quads (`software::triangle`) still use the general per-pixel loop | specialized spans if a screen draws them (none of the profiled ones does) |
| Theme storyboards and bindings are shared within a theme only (about 30 KB per Batocera system) | `Arc` instead of `Rc` in `theme_data`, `storyboard_animator.rs`, `theme_ext.rs` |
| Two network checks: the theme installer's interface-address check and the overlay's default-route check (used by the `cheevos` action) | one shared check |
| The web API's `/addgames` reads the elements of `es_systems.cfg` it needs itself | a public `SystemData::load_system_named` on the existing parsing |
| With `ScrollLoadMedias` on, Batocera fires game-selected and speaks each game while scrolling; the port skips them while scrolling | decide whether to match Batocera (one script per game during fast scrolls) |
| `file_system_util::exists` keeps a copy of every path it caches (1.37 MB with 8,050 games) | share or intern the cached paths |
| The start-up heap peak now comes from the gamelist parse buffers of the systems loading in parallel | bound the buffers held at once (parse, then drop each buffer before the next system) |
| `Font::get` canonicalizes its path on every call (one `lstat` per component) | cache the canonical path per font path |
| Release builds use `panic = "abort"`: the texture loader's `catch_unwind` only guards debug and test builds; decode and SVG size limits are what protects release builds | kept deliberately: unwinding tables cost binary size and a panic is a bug to fix |
| MiSTer save-state loading at launch uses guessed per-core shortcuts and delays (`mister::launcher::STATE_LOAD_KEYS`) | verify on the device, core by core |
| RetroAchievements: no hash for Atari Jaguar CD CHD images (CHD metadata has no sessions), encrypted 3DS programs (they need the console's keys) and GameCube/Wii compressed containers (RVZ, WIA, GCZ, WBFS); unlocking on MiSTer once a Main_MiSTer release supports it[^retroachievements] | readers for those formats if wanted; MiSTer detection hook |
| `sevenz-rust2` (Linux updater) and `chd` (RetroAchievements CHD hashes) link lzma-rust2 0.16 and 0.22 | align the versions so one LZMA decoder is linked |
| Translation catalogs: parse time and RAM, and the page residency of the CJK and Hangul fonts, are estimates | measure on the DE10-Nano |
| Messages still built in English from pieces (format! messages and status labels of the MiSTer system screens, content installer, Zaparoo) and ES's option values shown as identifiers (power saver modes, SAVE METADATA modes, transition styles); the extra translations of ten languages await human review; Batocera's es_features catalogs are not loaded | rewrite into one template per case and tr() the option names; review scripts/locale-extra/*.po (see [the locale notes](/porting/batocera-locale.md)); load the feature catalogs |
| Screen reader: espeak start-up, synthesis speed and RAM are estimated for the DE10-Nano; MBROLA voices (16 kHz) would play at the wrong pitch (the output is opened at 22050 Hz) | measure on the board; read the rate from the WAV header |
| Batocera theme properties not rendered yet: image `.gif` / `.apng` / `.m3u` playlists and `shared`; video `<shader>`, `minSize`, `linearSmooth`; `menuShader` (needs a renderer function rasterizing the current display list into a rectangle, or a blur of the cached fadeShader frame); the 4 px `vscrolleffect` fades of vertical text marquees; the grid tile's `gridtile.*` sub-elements (carbon's selected-tile `animateColor` goes through them); screen effects on the legacy GL and Vulkan backends[^theme-rendering] | see the rendering notes' "Deferred" list |

[^core-theme]: ThemeData porting notes
[^core-cec]: HDMI-CEC input porting notes
[^es-reference]: Reference comparison against the real EmulationStation
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^retroachievements]: Batocera RetroAchievements
