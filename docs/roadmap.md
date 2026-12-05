---
type: Roadmap
title: Roadmap — Porting Waves
description: The order in which EmulationStation is ported to MiSTerStation, what each wave covers and its status.
tags: [misterstation, roadmap, porting]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-05T19:00:00Z }
sources:
  - id: follow-ups
    resource: /porting/follow-ups.md
    title: Open porting follow-ups
  - id: nds4mister
    resource: https://github.com/SplashDev88/NDS4MiSTer
    title: "NDS4MiSTer: an experimental hybrid Nintendo DS core for MiSTer"
  - id: dreamster
    resource: https://github.com/skmp/DreamSTer
    title: "DreamSTer: a hybrid Dreamcast core for MiSTer"
---

# Roadmap — Porting Waves

> Part of the [MiSTerStation documentation](index.md).
> See also: [Features](features.md) · [Porting notes](porting/)

The port proceeds in dependency waves, each module ported line by line with
its tests and porting notes.

| Wave | Scope | Status |
|---|---|---|
| 0 | Foundation: math, display-list renderer and software backend, component model, window, module tree | Done |
| 1 | Utilities, settings, log, HTTP; framebuffer + evdev, SDL2 + OpenGL platforms; MiSTer integration | Done |
| 2 | Resources, textures, fonts (FreeType); ThemeData; input; audio and volume | Done |
| 3a | Base components and Window; data model (systems, games, gamelists, metadata, sorts, filters) and game launching | Done |
| 3b | Lists, grids and menus; video (libVLC, FFmpeg, omxplayer); HDMI-CEC with libCEC | Done |
| 4 | Core dialogs; views (system carousel, game lists, grid); collections; all menus; screensavers; scrapers; main loop | Done |
| 5 | Closing the [follow-ups](porting/follow-ups.md)[^follow-ups]; on-device validation on a DE10-Nano and a Raspberry Pi | In progress: tested on a Batocera 43.1 Raspberry Pi 4 cabinet and on a DE10-Nano (2026-11-13 to 2026-11-15: 23 themes compared with the PC, game launches and the return to the menu, the FPGA menu core); follow-ups still open |
| 6 | Full review and performance pass, feature by feature and screen by screen: disk I/O, memory, CPU and GPU work minimized while staying 1:1 with ES (the differential tests and the theme sweep as the safety net) | In progress: [baseline](research/performance-baseline.md) done; first full review (2026-11-09: security, quality, unsafe, dead code, performance) fixed; second full review (2026-11-16, with the menu core and CI) being fixed |
| 7 | MiSTer FPGA acceleration: MiSTerStation's own menu core composing layers at scanout and converting and scaling video in the FPGA, downscaled MPEG-2 video cache ([study](research/mister-fpga-acceleration.md)) | Steps 0 (renderer part), 2 and 3 done ([study](research/mister-fpga-acceleration.md) §6): the NEON and two-core renderer; MiSTerStation's menu core composing the interface and a video layer, tested on the DE10-Nano (video views from up to 167 % to about 55 % of a core); the core loaded automatically, with 1920x1080 by default when it runs (board test to come). Step 1 (MPEG-2 video cache) and step 4 (zero copy) to come |

## Later

| Item | Scope | Status |
|---|---|---|
| Hybrid cores | Cores that run partly on the ARM and take over from Main_MiSTer while a game runs, launched from a script rather than an `.rbf`: NDS4MiSTer[^nds4mister] (`Scripts/NDS.sh --rom <game>.nds`), DreamSTer[^dreamster]. A generic "hybrid script" launch type in `es_systems.cfg`'s `<mister>` slot: MiSTerStation releases the display, inputs and audio as for a core, runs the script, waits for its process to end instead of watching `/tmp/CORENAME` (NDS4MiSTer's supervisor loads `menu.rbf` itself before starting and gives the stock menu back at the end), then loads its own menu core again. To check on the board: the package's kernel module checks the kernel's release string (`6.18.38-MiSTer`; the test board reports `6.18.38+`), its supervisor requires one Main process and verifies every file's SHA-256, and it runs the ARM at 1 GHz. Installation must work offline (the release zip copied to the SD card). About a day or two with a board test; a `.nds` test file from the owner | Planned (owner, 2026-12-05: later) |

[^follow-ups]: Open porting follow-ups
[^nds4mister]: NDS4MiSTer: an experimental hybrid Nintendo DS core for MiSTer
[^dreamster]: DreamSTer: a hybrid Dreamcast core for MiSTer
