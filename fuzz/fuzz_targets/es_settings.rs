//! `es_settings.cfg`: the input as `~/.emulationstation/es_settings.cfg`,
//! loaded as at a start (defaults, then the file), read, then saved as ES
//! saves it. Invariant: no panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use misterstation::core::settings;
use misterstation_fuzz as common;

fuzz_target!(|data: &[u8]| {
    let path = common::es_dir("es_settings").join("es_settings.cfg");
    common::write(&path, data);
    // the next use loads the file again
    settings::reset();
    let _ = settings::get_bool("ShowHiddenFiles");
    let _ = settings::get_int("MaxVRAM");
    let _ = settings::get_string("ThemeSet");
    settings::save_file();
});
