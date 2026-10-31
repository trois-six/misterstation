//! MiSTerStation: a line-by-line Rust port of EmulationStation (RetroPie
//! fork) that runs either as a drop-in EmulationStation replacement launching
//! emulators, or as a MiSTer FPGA frontend launching cores.
//!
//! `core` mirrors `es-core`, `app` mirrors `es-app`. See
//! `docs/ARCHITECTURE.md` for how ES's C++ idioms map to Rust.

pub mod app;
pub mod core;
