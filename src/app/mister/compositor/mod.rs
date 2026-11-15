//! `mister::compositor`: not an ES file. MiSTerStation's side of its own
//! menu core's compositor (step 3 of `docs/research/mister-fpga-acceleration.md`):
//! when that core runs in place of the official `menu.rbf`, the FPGA
//! composes the UI (Main's Linux framebuffer) over a YUV video layer it
//! converts and scales itself, driven by a descriptor table in DDR
//! ([`abi`], the core's `docs/compositor-abi.md`).

pub mod abi;
