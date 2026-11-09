//! MiSTerStation: a line-by-line Rust port of EmulationStation (RetroPie
//! fork) that runs either as a drop-in EmulationStation replacement launching
//! emulators, or as a MiSTer FPGA frontend launching cores.
//!
//! `core` mirrors `es-core`, `app` mirrors `es-app`. See
//! `docs/ARCHITECTURE.md` for how ES's C++ idioms map to Rust.

pub mod app;
pub mod core;
#[cfg(test)]
pub(crate) mod test_support;

/// The measurement harness counts every allocation (feature `perf-stats`,
/// see `core::perf_stats`).
#[cfg(feature = "perf-stats")]
#[global_allocator]
static GLOBAL: core::perf_stats::CountingAlloc = core::perf_stats::CountingAlloc;
