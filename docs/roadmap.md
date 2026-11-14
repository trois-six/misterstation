---
type: Roadmap
title: Roadmap — Porting Waves
description: The order in which EmulationStation is ported to MiSTerStation, what each wave covers and its status.
tags: [misterstation, roadmap, porting]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-14T12:00:00Z }
sources:
  - id: follow-ups
    resource: /porting/follow-ups.md
    title: Open porting follow-ups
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
| 5 | Closing the [follow-ups](porting/follow-ups.md)[^follow-ups]; on-device validation on a DE10-Nano and a Raspberry Pi | To come |
| 6 | Full review and performance pass, feature by feature and screen by screen: disk I/O, memory, CPU and GPU work minimized while staying 1:1 with ES (golden screenshots and differential tests as the safety net) | In progress (phase A: [baseline](research/performance-baseline.md) done) |
| 7 | MiSTer FPGA acceleration: MiSTerStation's own menu core composing layers at scanout and converting and scaling video in the FPGA, downscaled MPEG-2 video cache ([study](research/mister-fpga-acceleration.md)) | Study; the software renderer's NEON and two-core work done and measured on the DE10-Nano (1080p carousel at 15 frames per second: the layers are still needed for 30) |

[^follow-ups]: Open porting follow-ups
