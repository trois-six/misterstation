---
okf_version: "0.2"
---

# Design

* [Architecture and porting rules](ARCHITECTURE.md) - How EmulationStation's C++ structure maps to Rust in MiSTerStation, and the rules every port follows.

# MiSTer FPGA

* [MiSTerStation on MiSTer FPGA](MISTER.md) - How MiSTerStation takes over the MiSTer Linux framebuffer, launches cores through MGL and /dev/MiSTer_cmd, and comes back when the user returns to the menu core.

# Porting notes

* [Porting notes](porting/) - Per-area notes: API mapping, deliberate differences and preserved quirks.
