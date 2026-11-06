---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation or Batocera left open by the porting waves, each with its planned fix.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-06T17:30:34Z }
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
  - id: batocera-gamelist
    resource: /porting/batocera-gamelist.md
    title: Batocera game list views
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
| Mouse drag and wheel on the game carousel (V1) | with mouse and touch input (I8) |
| The software renderer clears the frame to black even under an opaque full-screen layer | a "fully opaque" flag on `Texture` (`renderer/mod.rs`) to skip the clear |
| Rotated quads (`software::triangle`) still use the general per-pixel loop | specialized spans if a screen draws them (none of the profiled ones does) |
| Two network checks: the theme installer's interface-address check and the overlay's default-route check (used by the `cheevos` action) | one shared check |
| The web API's `/addgames` reads the elements of `es_systems.cfg` it needs itself | a public `SystemData::load_system_named` on the existing parsing |
| With `ScrollLoadMedias` on, Batocera fires game-selected and speaks each game while scrolling; the port skips them while scrolling | decide whether to match Batocera (one script per game during fast scrolls) |
| The start-up heap peak is the largest gamelist's parsed document (about 2.2 times the file) on top of the systems loaded meanwhile: with threaded loading on several workers, 8 to 10 MB above the sequential peak with 8,050 games (the DE10-Nano's single worker loads in order); see [the data model notes](/porting/app-data.md) | a smaller document (pugixml port's node array), or a gamelist byte budget on multi-core boards if their start-up time may pay for it |
| `Font::get` canonicalizes its path on every call (one `lstat` per component) | cache the canonical path per font path |
| Release builds use `panic = "abort"`: the texture loader's `catch_unwind` only guards debug and test builds; decode and SVG size limits are what protects release builds | kept deliberately: unwinding tables cost binary size and a panic is a bug to fix |
| MiSTer save-state loading at launch uses guessed per-core shortcuts and delays (`mister::launcher::STATE_LOAD_KEYS`) | verify on the device, core by core |
| RetroAchievements: no hash for Atari Jaguar CD CHD images (CHD metadata has no sessions), encrypted 3DS programs (they need the console's keys) and GameCube/Wii compressed containers (RVZ, WIA, GCZ, WBFS); unlocking on MiSTer once a Main_MiSTer release supports it[^retroachievements] | readers for those formats if wanted; MiSTer detection hook |
| Translation catalogs: parse time and RAM, and the page residency of the CJK and Hangul fonts, are estimates | measure on the DE10-Nano |
| The extra translations of ten languages await human review; Batocera's es_features catalogs are not loaded | review scripts/locale-extra/*.po (see [the locale notes](/porting/batocera-locale.md)); load the feature catalogs |
| Screen reader: espeak start-up, synthesis speed and RAM are estimated for the DE10-Nano; MBROLA voices (16 kHz) would play at the wrong pitch (the output is opened at 22050 Hz) | measure on the board; read the rate from the WAV header |
| Batocera theme properties not rendered yet: video `<shader>` beyond `grayscale` / `negative` (and the video's shader on its snapshot); `menuShader` under the frames of the game scraper, multi-scraper, save-state, volume, notification and info popups and the theme installer (their frames are themed); Batocera's menu layout (screen-relative paddings, title image, full-screen menus) and the hard-coded ES fonts and colors left in some application GUIs (collection and screensaver options, scraper search, fast select); video `linearSmooth` with libVLC; the screensaver's `StretchVideoOnScreenSaver` crop; the grid tile's per-tile video (`gridtile.video`, `showVideoAtDelay`, `:videoplaying` variants)[^theme-rendering] | see the rendering notes' "Deferred" list |
| A Batocera theme defining `md_marquee` probably gets the marquee drawn twice in the grid and detailed views (ES's marquee component plus the Batocera details' copy); carbon doesn't define it | check with a theme defining `md_marquee`, keep one component[^batocera-gamelist] |
| About 250 ms of full-screen redraws (about 67 M instructions each at 720p) follow every menu opening, with or without a Batocera theme; cause not tracked yet (seen with the `menus-batocera` profiling scenario)[^theme-rendering] | find what redraws (a fade, an animation or a dirty rectangle) and redraw only what ES redraws |

[^core-theme]: ThemeData porting notes
[^core-cec]: HDMI-CEC input porting notes
[^es-reference]: Reference comparison against the real EmulationStation
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^retroachievements]: Batocera RetroAchievements
[^batocera-gamelist]: Batocera game list views
