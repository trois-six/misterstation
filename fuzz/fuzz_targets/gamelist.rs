//! `gamelist.xml`: a system whose ROM folder holds the input as its
//! gamelist, loaded as at a start (the folder scanned, the gamelist parsed
//! and merged). Invariant: no panic, whatever the file holds.
#![no_main]

use std::rc::Rc;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use misterstation::app::system_data::{SystemData, SystemEnvironmentData};
use misterstation::core::settings;
use misterstation_fuzz as common;

/// The ROM folder: a few games and a subfolder, so that the gamelist's
/// paths can name files that exist and files that do not.
fn roms() -> &'static str {
    static ROMS: OnceLock<String> = OnceLock::new();
    ROMS.get_or_init(|| {
        let roms = common::home("gamelist").join("roms/nes");
        std::fs::create_dir_all(roms.join("sub")).unwrap();
        for file in ["a.nes", "b.zip", "sub/c.nes", ".hidden.nes"] {
            common::write(&roms.join(file), b"");
        }
        // synchronous reads, local art looked up
        for (key, value) in [
            ("ParseGamelistOnly", false),
            ("IgnoreGamelist", false),
            ("ShowHiddenFiles", false),
            ("AsyncFileIO", false),
            ("ThreadedLoading", false),
            ("LocalArt", true),
        ] {
            settings::set_bool(key, value);
        }
        common::str_path(&roms).to_owned()
    })
}

fuzz_target!(|data: &[u8]| {
    let roms = roms();
    common::write(&std::path::Path::new(roms).join("gamelist.xml"), data);
    let env = Rc::new(SystemEnvironmentData {
        start_path: roms.to_owned(),
        search_extensions: vec![".nes".to_owned(), ".zip".to_owned()],
        launch_command: "emu %ROM%".to_owned(),
        ..SystemEnvironmentData::default()
    });
    let system = SystemData::new("nes", "Nintendo Entertainment System", env, "nes", false);
    let _ = system.get_game_count();
    let _ = system.get_displayed_game_count();
});
