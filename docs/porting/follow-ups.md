---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation or Batocera left open by the porting waves, each with its planned fix.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-08T13:53:12Z }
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

# Input (CEC)

| Gap | ES behavior | Fix |
|---|---|---|
| `cec` / `cec-rpi` features only tested without an adapter, against libCEC 8.1.7[^core-cec] | libCEC with a real adapter, libCEC 4 to 7 on older distributions | Test on a USB adapter, `/dev/cec0` and a Raspberry Pi; run the layout test against the target's libCEC |

# Other follow-ups

| Item | Fix |
|---|---|
| Mouse drag and wheel on the game carousel (V1) | with mouse and touch input (I8) |
| Rotated quads (`software::triangle`) still use the general per-pixel loop | specialized spans if a screen draws them (none of the profiled ones does) |
| `GL_LINEAR` minification costs the software renderer about 20 % over the nearest texel on the grid (grid scrolling frame about 24 ms against 20 ms on the DE10-Nano, estimated from PC counts; 34 ms before the vectorized filtering); qemu-arm emulates the NEON loops through helpers and runs them 1.5x slower, so the A9 gain is only estimated from the generated code | measure `bench_spans` and `gamelist-grid` on the board (perf-stats); if the NEON passes underdeliver there, a scalar packed variant for 32-bit ARM |
| The start-up heap peak is the largest gamelist's parsed document (about 2.2 times the file) on top of the systems loaded meanwhile: with threaded loading on several workers, 8 to 10 MB above the sequential peak with 8,050 games (the DE10-Nano's single worker loads in order); see [the data model notes](/porting/app-data.md) | a smaller document (pugixml port's node array), or a gamelist byte budget on multi-core boards if their start-up time may pay for it |
| Release builds use `panic = "abort"`: the texture loader's `catch_unwind` only guards debug and test builds; decode and SVG size limits are what protects release builds | kept deliberately: unwinding tables cost binary size and a panic is a bug to fix |
| MiSTer save-state loading at launch uses guessed per-core shortcuts and delays (`mister::launcher::STATE_LOAD_KEYS`) | verify on the device, core by core |
| RetroAchievements: no hash for Atari Jaguar CD CHD images (CHD metadata has no sessions), encrypted 3DS programs (they need the console's keys) and GameCube/Wii compressed containers (RVZ, WIA, GCZ, WBFS); unlocking on MiSTer once a Main_MiSTer release supports it[^retroachievements] | readers for those formats if wanted; MiSTer detection hook |
| Translation catalogs: parse time and RAM, and the page residency of the CJK and Hangul fonts, are estimates; Batocera's feature catalogs (es-features.po: 9-11 ms and 630 KB on a PC) | measure on the DE10-Nano |
| The extra translations of ten languages await human review | review scripts/locale-extra/*.po (see [the locale notes](/porting/batocera-locale.md)) |
| Screen reader: espeak start-up, synthesis speed and RAM are estimated for the DE10-Nano; MBROLA voices (16 kHz) would play at the wrong pitch (the output is opened at 22050 Hz) | measure on the board; read the rate from the WAV header |
| Batocera theme properties not rendered yet: video `<shader>`s without a cheap per-picture equivalent (`shadow`, `scanlines`, `crt`, `blur`, `border`, theme GLSL; `shadow` could be drawn as geometry, `scanlines` with the row parity passed to the decoder); Batocera's `FontScale` outside a Batocera installation (applied there; elsewhere it would change ES's rendering)[^theme-rendering] | see the rendering notes' "Deferred" list |
| Grid tile video (`showVideoAtDelay`): decode cost and start latency estimated, not measured; untested with a real video file[^theme-rendering] | measure on the DE10-Nano with carbon's Tiles view and video files |
| On that cabinet, the screen once stayed on the loading screen's "Done." until a key was pressed (sway, GLES, vsync on); not reproduced offscreen on NVIDIA, Intel and llvmpipe (GLES, VSync, loading screen, held or noisy gamepad buttons, every PowerSaverMode: see the reference comparison's start-up checks); SDL 2.32 and 3.2 drop a swap only for a hidden or unconfigured window | check under sway's headless backend (Debian `sway grim`), on the cabinet and on a Pi under KMS |
| Batocera themes: the detailed view's `md_video` (Batocera creates it when the theme defines one) and the folder snapshot (Batocera's thumbnail grid) | port with DetailedContainer's video |
| Batocera themes: Batocera downscales images larger than their component's max size at load (ImageIO `FILTER_BOX`, its `OptimizeVRAM`), then filters them; here they keep their size (or `OptimizeVRAM`'s 2x steps) and are minified by the renderer: minified edges differ by a gray level or two (NeoGeo system view: about 1,050-1,600 px per region) | port the load-time box rescale for batocera themes (also saves memory) |
| Batocera themes: the system view's video extras' decode cost and start latency are estimated, not measured; image extras' `{random:...}` paths are not drawn; `staticBackground*` elements, the `fade` transitions' extras cross-fade, the snapshot storyboard and the playlists' 0.7 s skip are not ported; delayed videos fade from black over 200 ms (Batocera: opacity over 400 ms)[^theme-rendering] | measure on the cabinet and the DE10-Nano with NeoGeo; port with the system view's remaining Batocera parts |
| Text list glow bakes cost about 10 M instructions per row entering at 720p (about 15 ms on the DE10-Nano with carbon's size 2), all pixels times the ring's offsets | composite only the covered pixels (splat) in `effects::glow_alpha`; measure `gamelist-detailed-batocera` on the board |
| Text list hover row: drawn and `row_at` ready, nothing sets it | with mouse and touch input (I8), with Batocera's click and long-press |

[^core-theme]: ThemeData porting notes
[^core-cec]: HDMI-CEC input porting notes
[^es-reference]: Reference comparison against the real EmulationStation
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^retroachievements]: Batocera RetroAchievements
