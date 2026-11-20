//! `es_systems.cfg`: the input as `~/.emulationstation/es_systems.cfg`,
//! read as the systems' configuration is (`<system>` entries, then the
//! `es_systems_*.cfg` overlays of the folder), without creating the
//! systems (no ROM folder is scanned). Invariant: no panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use misterstation::app::system_data;
use misterstation_fuzz as common;

fuzz_target!(|data: &[u8]| {
    let path = common::es_dir("es_systems").join("es_systems.cfg");
    common::write(&path, data);
    let _ = system_data::get_known_system_names();
});
