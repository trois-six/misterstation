---
type: Guide
title: Quickstart — Build and Run MiSTerStation
description: How to build MiSTerStation for a PC, a GPU board or the DE10-Nano, run it in a window or full screen, and install it on a MiSTer.
tags: [misterstation, quickstart, build, install]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-02T13:00:00Z }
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

> **Status:** every EmulationStation module is ported; validation on
> real hardware and the review and performance pass remain, see the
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
| DE10-Nano (MiSTer), static ARMv7 | `CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release --target armv7-unknown-linux-musleabihf --no-default-features --features mister-linux-update,music` |

# Run

MiSTerStation reads the same files as EmulationStation, in
`~/.emulationstation` (`es_systems.cfg`, `es_settings.cfg`, `es_input.cfg`,
gamelists, themes), and accepts ES's command-line options.

| Mode | Command |
|---|---|
| Window, software renderer | `misterstation --windowed --resolution 1280 720` |
| Window, OpenGL | `misterstation --video sdl --renderer gl --windowed` |
| Full screen on a framebuffer | `misterstation --video fbdev --renderer software` |
| Demo home, in a window | `scripts/run-demo.sh` |

Like ES, MiSTerStation shows "We can't find any systems!" until
`es_systems.cfg` lists at least one system whose `<path>` holds a file
with one of its extensions; on the first start it writes ES's example
file, whose NES system points to `~/roms/nes`. To try it without setting
up ROMs, `scripts/run-demo.sh` runs it on a temporary home with two
systems, fake ROMs, a gamelist and the carbon theme (fetched by
`scripts/build-es-reference.sh`), leaving `~/.emulationstation` alone.

# Install on a MiSTer

Copy the ARMv7 binary, `resources/` and `resources/mister/` to the MiSTer,
then run `install.sh` over SSH (`--autostart` to start at boot). It needs
`fb_terminal=1` in `MiSTer.ini`. The whole procedure, and how MiSTerStation
shares the screen with the menu core, is in
[MiSTerStation on MiSTer FPGA](/MISTER.md)[^mister].

[^mister]: MiSTerStation on MiSTer FPGA
[^development]: Development
