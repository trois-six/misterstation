---
type: Guide
title: Quickstart — Build and Run MiSTerStation
description: How to build MiSTerStation for a PC, a GPU board or the DE10-Nano, run it in a window or full screen, and install it on a MiSTer.
tags: [misterstation, quickstart, build, install]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-10-31T23:00:00Z }
sources:
  - id: mister
    resource: /MISTER.md
    title: MiSTerStation on MiSTer FPGA
  - id: development
    resource: /development.md
    title: Development
---

# Quickstart — Build and Run MiSTerStation

> Part of the [MiSTerStation documentation](/index.md).
> See also: [Features](/features.md) · [Development](/development.md) · [MiSTer FPGA](/MISTER.md)

> **Status:** the port is under way. The engine, data model and platform
> layers are in place, but the views and the main loop are not ported yet,
> so the program does not open its interface yet. See the
> [roadmap](/roadmap.md).

# Requirements

* Rust (stable) and Cargo.
* For the SDL2 / OpenGL builds: `libsdl2-dev` and `pkg-config`.
* For the DE10-Nano build: `cargo-zigbuild` and zig (`pip install ziglang`
  provides `python-zig`).

The full list of development packages is in
[Development](/development.md)[^development].

# Build

| Target | Command |
|---|---|
| PC, development window, software renderer | `cargo build --release` |
| PC or GPU board, SDL2 + OpenGL | `cargo build --release --features gl` |
| GPU board, SDL2 + OpenGL ES 2.0 | `cargo build --release --features gles` |
| DE10-Nano (MiSTer), static ARMv7 | `CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release --target armv7-unknown-linux-musleabihf --no-default-features` |

# Run

MiSTerStation reads the same files as EmulationStation, in
`~/.emulationstation` (`es_systems.cfg`, `es_settings.cfg`, `es_input.cfg`,
gamelists, themes), and accepts ES's command-line options.

| Mode | Command |
|---|---|
| Window, software renderer | `misterstation --windowed --resolution 1280 720` |
| Window, OpenGL | `misterstation --video sdl --renderer gl --windowed` |
| Full screen on a framebuffer | `misterstation --video fbdev --renderer software` |

# Install on a MiSTer

Copy the ARMv7 binary, `resources/` and `resources/mister/` to the MiSTer,
then run `install.sh` over SSH (`--autostart` to start at boot). It needs
`fb_terminal=1` in `MiSTer.ini`. The whole procedure, and how MiSTerStation
shares the screen with the menu core, is in
[MiSTerStation on MiSTer FPGA](/MISTER.md)[^mister].

[^mister]: MiSTerStation on MiSTer FPGA
[^development]: Development
