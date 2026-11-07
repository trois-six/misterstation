# MiSTerStation

<p align="center">
	<img src="assets/brand/misterstation.png" alt="MiSTerStation logo" width="240">
</p>

MiSTerStation is EmulationStation rewritten in Rust, line by line: the same
system carousel, game lists, themes, menus, scrapers and screensavers, read
from the same configuration files. It runs as a drop-in replacement for
EmulationStation, launching emulators, and as a frontend for the MiSTer FPGA,
launching cores on a DE10-Nano. It draws with a software renderer on boards
without a GPU, or with OpenGL and OpenGL ES where one is available.

> **Status:** the port is under way and does not run end to end yet. What is
> done and what remains is in the [Roadmap](docs/roadmap.md).

## Highlights

- **The same EmulationStation**: every screen, setting and behavior of the
	RetroPie fork, quirks included, with its `es_systems.cfg`,
	`es_settings.cfg`, `es_input.cfg`, `gamelist.xml` files, themes and
	collections.
- **A MiSTer frontend**: games start as FPGA cores through MGL files, arcade
	games as `.mra`, and MiSTerStation takes the screen back when the menu core
	returns, with 94 MiSTer systems configured out of the box.
- **No GPU needed**: a software renderer that only redraws what changed, for
	the DE10-Nano's two Cortex-A9 cores; OpenGL 2.1 or OpenGL ES 2.0 on PCs and
	Raspberry Pi.
- **Your controllers as configured**: keyboards and gamepads keep their
	EmulationStation mappings, with or without SDL2, and HDMI-CEC remotes work
	through libCEC.
- **Light**: a single static ARMv7 binary, a bounded texture budget,
	background loading, and no work EmulationStation doesn't do.

The complete list is in [Features](docs/features.md).

## Quick start

- **PC**: `cargo run --release` opens a development window; build with
	`--features gl` for SDL2 and OpenGL.
- **MiSTer**: cross-compile the static ARMv7 binary and install it with
	`resources/mister/install.sh`.
- **Raspberry Pi** (64-bit Raspberry Pi OS, Batocera): `scripts/build-aarch64.sh`
	cross-compiles the aarch64 binary, OpenGL ES 2.0 with video playback.

Requirements and every build and installation path are in the
[Quickstart](docs/quickstart.md).

## Documentation

The documentation in [`docs/`](docs/index.md) describes the architecture, the
[MiSTer FPGA integration](docs/MISTER.md), and, for each part of
EmulationStation, how it was ported and what differs. Planned work is in the
[Roadmap](docs/roadmap.md).

## Development

The development environment, the feature flags, the checks (including the
test suite run on ARM under qemu) and the conventions are described in
[Development](docs/development.md).

## Credits

MiSTerStation is a port of [EmulationStation](https://github.com/RetroPie/EmulationStation),
by Alec Lofquist and the RetroPie contributors, and works with
[Main_MiSTer](https://github.com/MiSTer-devel/Main_MiSTer). Third-party
licenses are in [`LICENSES/`](LICENSES/).

## License

MIT — see [LICENSE](LICENSE).
