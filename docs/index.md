---
okf_version: "0.2"
---

# Product

* [Features](features.md) - Everything MiSTerStation does, by subject, and what is specific to a MiSTer, to a Batocera installation or to a PC and a Raspberry Pi.
* [Screenshots](screenshots.md) - MiSTerStation in pictures - themes, menus, MiSTer settings, controllers, Sinden light guns and the web page.
* [Installing MiSTerStation on a MiSTer](install-mister.md) - Step by step, how to install a MiSTerStation release on a MiSTer from its SD card without SSH, a network or a compiler, then update it, start it with the MiSTer, stop it and remove it.
* [Quickstart](quickstart.md) - How to build MiSTerStation for a PC, a GPU board, a Raspberry Pi or the DE10-Nano, run it in a window or full screen, and install it on a MiSTer.
* [Roadmap](roadmap.md) - What is planned next for MiSTerStation, in the user's terms, without dates.

# Design

* [Architecture and porting rules](ARCHITECTURE.md) - How EmulationStation's C++ structure maps to Rust in MiSTerStation, and the rules every port follows.
* [Performance](performance.md) - What MiSTerStation's main target can and cannot do: the DE10-Nano's budgets, what is fast and slow there, the measured frame rates, start-up times and memory, the reasons behind the design, and how it is measured.

# MiSTer FPGA

* [MiSTerStation on MiSTer FPGA](MISTER.md) - How MiSTerStation takes over the MiSTer Linux framebuffer, launches cores through MGL and /dev/MiSTer_cmd and comes back when the user returns to the menu core, and what it adds on a MiSTer (systems catalogue, CRT output, menu core, physical discs, game drives, core builds, updates without a network).
* [Converting videos for the MiSTer](video-conversion.md) - How to convert the game and theme videos of a MiSTer SD card or USB drive on a computer (Linux, Windows or macOS) with tools/convert_videos.py, so that the DE10-Nano plays them with less CPU, what the tool changes and why it chose MPEG-2, how much space it takes and how it recovers from an interruption.

# Development

* [Reference EmulationStation and differential tests](es-reference.md) - How MiSTerStation is checked against the real EmulationStation - building the pinned ES and its test harness, the differential tests, headless runs and screen comparisons, the sweep of 23 RetroPie and Batocera themes (on the PC, on a GPU and on a MiSTer) - and the differences that are accepted, with their reasons.
* [Development](development.md) - The development packages, feature flags, checks and their continuous integration, regression guards, release packaging, Raspberry Pi builds, performance measurements, test rules and contribution conventions of MiSTerStation.

# Porting notes

* [Porting notes](porting/) - One page per area: how ES's or Batocera's behavior is reproduced, the deliberate differences, the ES bugs fixed and the quirks kept.
* [Known limits](porting/follow-ups.md) - What MiSTerStation does not do, or does differently from EmulationStation and Batocera without meaning to, by subject.
