//! `es_input.cfg`: the input as the user's `es_input.cfg`, parsed as the
//! input manager does, every `<inputConfig>` looked up (exactly, then
//! approximately) and loaded into a device's configuration. The
//! `<inputAction>` commands are never run. Invariant: no panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use misterstation::core::input_manager;
use misterstation_fuzz as common;

fuzz_target!(|data: &[u8]| {
    let path = common::es_dir("es_input").join("es_input.cfg");
    common::write(&path, data);
    let _ = input_manager::fuzz_load_input_configs(common::str_path(&path));
});
