# MiSTerStation

<p align="center">
  <img src="assets/brand/misterstation.png" alt="MiSTerStation logo" width="240">
</p>

<p align="center">
  <b>A game frontend in Rust that runs on the CPU alone.</b><br>
  It replaces EmulationStation on RetroPie and on Batocera,
  and brings Batocera's experience to the MiSTer FPGA.
</p>

<p align="center">
  <a href="docs/screenshots.md"><img src="assets/screenshots/readme-carousel.webp" alt="A tour of MiSTerStation: system and game views of six RetroPie and Batocera themes, main menu, game menu, choice of a version, system settings, MiSTer.ini settings, controller mappings, light gun games, Sinden settings and the web page" width="900"></a>
</p>

<sub>Click for all the screenshots. The game artwork, the logos and the
themes shown belong to their owners.</sub>

MiSTerStation is EmulationStation rebuilt in Rust for small machines. It
starts from RetroPie's EmulationStation and keeps every screen, setting
and file it has. On top of that it adds everything Batocera's
EmulationStation does.

The target sets the bar. The DE10-Nano behind the MiSTer FPGA has two
800 MHz Cortex-A9 cores and no GPU, and it shares 500 MB of RAM with the
MiSTer itself. A frontend that is smooth there is light anywhere. Where
a GPU exists, MiSTerStation uses it.

## Light and fast

- **No GPU needed.** A software renderer redraws only the part of the
  screen that changed. A static screen costs almost nothing.
  OpenGL 2.1, OpenGL ES 2.0 and Vulkan are used where a GPU exists.
- **Free when unused.** A feature loads, polls and spawns nothing until
  you open it. The system integration waits on kernel events instead of
  timers.
- **One binary.** The MiSTer build is a single static ARMv7 executable.
  Its texture memory is bounded, and gamelists load on several threads.

## Safe and tested

- **Memory-safe code.** `unsafe` is denied crate-wide. The few modules
  that need it (C libraries, kernel interfaces) are on a reviewed list
  that a test enforces.
- **Native system code, not shell scripts.** Network, Bluetooth, storage
  and updates are handled in Rust. Root writes are atomic, and TLS goes
  through rustls.
- **Closed by default.** The web API is off. Once on, it listens on
  localhost only, and opening it to the network needs a token.
- **Checked against the real thing.** A reference EmulationStation is
  built from source. Its output is compared with MiSTerStation's on the
  same files, down to the rendered pixels. The test suite also runs on
  ARM under qemu.
- **Bugs fixed, quirks kept.** A crash or data loss in
  EmulationStation is fixed and documented. A behavior that themes or
  users rely on stays as it was.

## Drop-in for RetroPie

MiSTerStation reads the same files: `es_systems.cfg`, `es_settings.cfg`,
`es_input.cfg`, `gamelist.xml`, collections and themes. It accepts the
same command-line options and launches emulators through the same
`<command>`. RetroPie themes render exactly as they do in
EmulationStation.

## Drop-in for Batocera

On a Batocera installation, MiSTerStation takes Batocera's conventions:
- `batocera.conf`, its menus, buttons and hotkeys;
- Batocera themes with their format extensions;
- RetroAchievements, the web API, the theme and content downloaders;
- netplay, game options, save states, and the rest of Batocera's
  features.

## Batocera's experience on MiSTer

On a MiSTer, games start as FPGA cores instead of emulators: MGL files
for consoles and computers, `.mra` for arcade games. 195 systems are
configured out of the box. When the core returns to the menu,
MiSTerStation takes the screen back.

The MiSTer's Linux side is managed from MiSTerStation's own SYSTEM
SETTINGS. You never need Main_MiSTer's menu or its scripts for:
- Wi-Fi and Bluetooth pairing;
- network shares and USB game drives (merged with the SD card, as
  Batocera merges its storage);
- `MiSTer.ini` video and audio options;
- updates of the cores, Main_MiSTer and the Linux image.

Games can also come from a [RomM](https://romm.app) server at home,
downloaded when they are launched, and the menu music from internet
radios, Audius, Plex or Jellyfin. Both are off until you set them up, and
everything else works without a network.

MiSTerStation also has its own menu core, a fork of the MiSTer menu core
(`misterstation-menu.rbf`) that composes the screen in the FPGA:
- videos are converted and scaled by the FPGA into their own layer, under
  the interface, instead of by the CPU (a video view drops from up to
  167 % to about 55 % of a core);
- it draws the frames of the animations, so a carousel slides at 30 to 60
  frames a second with most themes;
- the interface runs at 1920x1080 with it, 960x540 without it;
- MiSTerStation loads it by itself when the file is installed and falls
  back to the official menu core otherwise. The official `menu.rbf` is
  never replaced.

Videos play with less CPU once converted to MPEG-2. The MiSTer release
ships a tool for that, `tools/convert_videos.py`, which runs on a
computer (Linux, Windows or macOS) over the SD card. It needs Python and
FFmpeg; see [Converting videos](docs/video-conversion.md).

## Controllers

- Keyboards and gamepads keep their EmulationStation mappings, with or
  without SDL2.
- Batocera's controller features are included: player assignments,
  wheels, light guns, and controller notifications.
- On a MiSTer, a pad configured in MiSTerStation also works in the cores,
  and the other way round.
- HDMI-CEC remotes work through libCEC.

The full list is in [Features](docs/features.md).

## Quick start

- **PC**: `cargo run --release` opens a development window. Build with
  `--features gl` for SDL2 and OpenGL.
- **MiSTer**: copy a release and its installer to the SD card, then run
  it from the Scripts menu: [step by step](docs/install-mister.md).
- **Raspberry Pi** (64-bit Raspberry Pi OS, Batocera):
  `scripts/build-aarch64.sh` cross-compiles the aarch64 binary, with
  OpenGL ES 2.0 and video playback.

The [Quickstart](docs/quickstart.md) has the requirements and every build
and install path.

## Documentation

The documentation is in [`docs/`](docs/index.md):
- the [architecture](docs/ARCHITECTURE.md);
- the [MiSTer FPGA integration](docs/MISTER.md);
- the [performance](docs/performance.md) of the DE10-Nano: what is fast,
  what is slow, start-up times and memory;
- the [known limits](docs/porting/follow-ups.md) and the
  [roadmap](docs/roadmap.md);
- for each part of EmulationStation and each Batocera feature, how it was
  built and how it differs.

## Development

The [Development](docs/development.md) guide covers:
- the environment;
- the feature flags;
- the checks, including the test suite on ARM under qemu;
- the conventions.

## Credits

MiSTerStation builds on these projects:
- [EmulationStation](https://github.com/RetroPie/EmulationStation), by
  Alec Lofquist and the RetroPie contributors: MiSTerStation is a port of
  it.
- [Batocera's EmulationStation](https://github.com/batocera-linux/batocera-emulationstation):
  its features are re-implemented here from their behavior.
- [Main_MiSTer](https://github.com/MiSTer-devel/Main_MiSTer): MiSTerStation
  works with it.
- [FreeType](https://freetype.org): renders all text, built in from
  [`third_party/freetype`](third_party/freetype) (its credit is below).

MiSTerStation is not affiliated with RetroPie, Batocera or the MiSTer
project. Third-party licenses are in [`LICENSES/`](LICENSES/).

## License

MIT. See [LICENSE](LICENSE).

The release tarballs also hold [`LICENSES/`](LICENSES/) and
`THIRD-PARTY-NOTICES.txt`, generated for each binary: the licenses of
the Rust crates, the Rust standard library, FFmpeg (LGPL 2.1, linked
statically; its exact source is attached to each release) and musl
(see [`docs/development.md`](docs/development.md), "Where the licences
come from").

Portions of this software are copyright © 2024 The FreeType Project
(www.freetype.org). All rights reserved. This software is based in part
on the work of the Independent JPEG Group.
