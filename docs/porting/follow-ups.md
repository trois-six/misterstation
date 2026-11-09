---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation or Batocera left open by the porting waves, each with its planned fix.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T19:00:00Z }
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
| MiSTer launches are not refused while an update runs (the restart flag now covers the dangerous moment) | a "no launch while an update runs" message in view_controller.rs |
| `core::utils::zip::Archive::extract_to` follows a link at the destination (the importer removes it first, a small race remains) | create the output with `create_new` / `O_NOFOLLOW` |
| Directory symlinks on USB drives used as Downloader drives are followed, as Downloader does | decide whether to refuse them |
| The security page's "deny anonymous FTP" choice resets with each Linux update (the root hash is readable on the card, see services notes) | persist it across Linux updates |
| `gcdb.rs` cuts a string mid-character at byte 20 (quality review L4) | cut at a character boundary |
| Scraped media fsynced on the UI thread during a manual scrape (quality review L16): durability vs. a stall per image on an SD card | owner decision: drop the fsync for media, or write the file on the download thread |
| ArcadeDB over HTTPS checked through CT logs and an external fetch only (TLS intercepted on the dev network) | one real scrape on the cabinet |
| `VideoVlcComponent::deinit()` can still release the libVLC instance under a live player (unsafe review S5, rest) | hold the instance through an Arc (unsafe wave, RAII player) |
| VLC cleanup worker in tests: it calls `power_saver::resume()`, which panics when no test holds the test lock, so the worker can die for the rest of the run | take the lock in the worker's test path or make resume test-safe |
| `a_video_extra_plays_its_file` assumes the FFmpeg player; with `ffmpeg,vlc` it gets libVLC (OptimizeVideo 32x24, not 64x48) | pin the player in the test |
| Scraper HTTP requests do not wake the main loop when they finish; a background scrape on the UI thread falls back to polling every 250 ms while the loop waits | set `wake_ui_when_done: true` in the scraper requests' options (scraper.rs request(), MDResolveHandle streamed/restart, scraper_engine.rs), then lengthen `threaded_scraper::UI_POLL_MS` |
| `/emukill` sends SIGTERM to every descendant of the frontend (quality review L8) | track the game's process group at launch and signal only it |
| `api_system::runner::spawn` only logs a failed thread start (callers cannot react) | return a Result |
| `evdev::tests::empty_source_has_no_events` asserts a 20 ms wait lasts 20 ms, but a process-wide wake-up from another test can end it early | assert the duration only when no wake-up happened |
| ScreenScraper's `.p2k.cfg` pad-to-keyboard files: Batocera imports them when scraping | with the scraper's media downloads, on a Batocera installation |
| Carbon's grid showed empty tiles (frames and favorite stars, no images or names) on the Batocera cabinet, not reproduced on a PC (software and GLES, the cabinet's gamelists, images and videos) | check on the cabinet after the environment, autoLayout and tile-loading fixes; if still there, an es_log at debug level |
| NeoGeo (batocera dialect): the default md_description box is drawn over the theme's controls extra (zIndex 100); Batocera hides it | check the z-order of the info panel against the extras in the video view |
| Batocera grid tiles: the label is drawn over the bottom of the image where Batocera's carbon draws it below | compare GridTileComponent's label layout with Batocera's |
| Text list selected row: the long name scrolls earlier or faster than Batocera's (Neon-Magenta, NeoGeo) | compare the marquee delay and speed of Batocera's TextListComponent |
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
| Batocera theme properties not rendered yet: video `crt` and `blur` shaders and theme GLSL files (costs in the rendering notes' "Deferred"); the `shadow` shader's soft edges and the `border` shader's mitered and rounded corners are drawn square; Batocera's `FontScale` outside a Batocera installation (applied there; elsewhere it would change ES's rendering)[^theme-rendering] | measure the shapes on the DE10-Nano (`picture_shader::bench_picture_shaders`, `gamelist-video-*` scenarios); `crt` / `blur` on the decoder thread if a theme needs them |
| Grid tile video (`showVideoAtDelay`): decode cost and start latency estimated, not measured; untested with a real video file[^theme-rendering] | measure on the DE10-Nano with carbon's Tiles view and video files |
| On that cabinet, the screen once stayed on the loading screen's "Done." until a key was pressed (sway, GLES, vsync on); not reproduced offscreen on NVIDIA, Intel and llvmpipe (GLES, VSync, loading screen, held or noisy gamepad buttons, every PowerSaverMode: see the reference comparison's start-up checks); SDL 2.32 and 3.2 drop a swap only for a hidden or unconfigured window | check under sway's headless backend (Debian `sway grim`), on the cabinet and on a Pi under KMS |
| Batocera themes: SVG rasterization sized by `OptimizeVRAM`'s `mMaxSize` is not ported; the NeoGeo system view's header art still differs (1,265-1,339 px) | port if a theme's SVGs show it; look at the header's draw |
| Batocera themes: the system view's video extras' decode cost and start latency, and the extras cross-fade's cost, are estimated, not measured[^theme-rendering] | measure on the cabinet and the DE10-Nano with NeoGeo (TransitionStyle fade) |
| Text list glow bakes cost about 10 M instructions per row entering at 720p (about 15 ms on the DE10-Nano with carbon's size 2), all pixels times the ring's offsets | composite only the covered pixels (splat) in `effects::glow_alpha`; measure `gamelist-detailed-batocera` on the board |
| Text list hover row: drawn and `row_at` ready, nothing sets it | with mouse and touch input (I8), with Batocera's click and long-press |
| Theme `resources/` overrides (theme-format P19), including `resources/fontoverrides/<code>.png` glyph images (carbon, ckau-book, knulli: the favorite star U+F006) | resource lookup in the theme set's `resources/` first, image glyphs in text caches |
| Batocera's system view as an image grid (`<imagegrid>` in the system view: canvas's default layout) | port the grid system view |
| ckau-book's system view: an extra column of logos at the right edge; art-book-next's system view (logo size, background panels), carbon's detailed icon column (offset, dimming, region flag), knulli's selection bar height, iconic's backgrounds | investigate with the theme sweep (`SWEEP_GL_DUMP`) |
| Genre names: Batocera 43.1 shows its genre database's names ("Puzzle" becomes "Puzzle-Game") | map free-text genres to genre IDs as Batocera does |
| RetroPie themes with `PreloadUI` off (Batocera's default): images sharing a file can be sized a pixel differently from ES (view creation order) | preload for RetroPie themes outside a Batocera installation (ES's behavior) |
| CPU: Hypermax-Plus-PixN's system view redraws about 5.7 M pixels per frame continuously (50 to 65 ms per frame on the PC), knulli 60 to 90 ms frames on its game lists | profile on the DE10-Nano, find what animates |
| Per-system SHADER SET, VIDEO FILTER and DECORATIONS rows for the legacy `<features>` flags on a Batocera installation | port them with the per-system legacy rows (ratio, rewind, smooth...) if a catalog uses these flags |


[^core-theme]: ThemeData porting notes
[^core-cec]: HDMI-CEC input porting notes
[^es-reference]: Reference comparison against the real EmulationStation
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^retroachievements]: Batocera RetroAchievements
