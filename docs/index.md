---
okf_version: "0.2"
---

# Product

* [Features](features.md) - The complete feature set MiSTerStation reproduces from EmulationStation, plus the MiSTer FPGA and platform additions, each with its porting status.
* [Installing MiSTerStation on a MiSTer](install-mister.md) - Step by step, how to install a MiSTerStation release on a MiSTer from its SD card without SSH, a network or a compiler, then update it, start it with the MiSTer, stop it and remove it.
* [Quickstart](quickstart.md) - How to build MiSTerStation for a PC, a GPU board, a Raspberry Pi or the DE10-Nano, run it in a window or full screen, and install it on a MiSTer.
* [Roadmap](roadmap.md) - The order in which EmulationStation is ported to MiSTerStation, what each wave covers and its status.

# Design

* [Architecture and porting rules](ARCHITECTURE.md) - How EmulationStation's C++ structure maps to Rust in MiSTerStation, and the rules every port follows.

# MiSTer FPGA

* [MiSTerStation on MiSTer FPGA](MISTER.md) - How MiSTerStation takes over the MiSTer Linux framebuffer, launches cores through MGL and /dev/MiSTer_cmd, and comes back when the user returns to the menu core.
* [Converting videos for the MiSTer](video-conversion.md) - How to convert the game and theme videos of a MiSTer SD card or USB drive on a computer (Linux, Windows or macOS) with tools/convert_videos.py, so that the DE10-Nano plays them with less CPU, what the tool changes, how much space it takes and how it recovers from an interruption.

# Development

* [Reference EmulationStation and differential tests](es-reference.md) - How to build the pinned EmulationStation and its differential-test harness, run the differential tests and ES headless (under Xvfb or offscreen on a real GPU), sweep 23 RetroPie and Batocera themes against ES and Batocera (and on the MiSTer itself, with the official menu and with MiSTerStation's menu core), what they cover, the divergences found and the plan for golden screenshots.
* [Development](development.md) - The development packages, feature flags, verification commands, ARM builds (DE10-Nano, Raspberry Pi) and test runs, and contribution conventions of MiSTerStation.

# Research

* [Research](research/) - Analyses of other EmulationStation forks and what MiSTerStation could take from them.

# Porting notes

* [Porting notes](porting/) - Per-area notes: API mapping, deliberate differences and preserved quirks.
