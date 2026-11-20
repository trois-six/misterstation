//! Theme XML: the input as a theme file next to the reference harness's
//! theme fixtures (which it can `<include>`), loaded with ES's strict
//! parser, `auto` and MiSTer's `auto`. Invariant: no panic.
#![no_main]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use misterstation::core::theme_data::{DialectSetting, ThemeData};
use misterstation_fuzz as common;

/// The theme folder, the fixtures copied in once.
fn themes() -> &'static PathBuf {
    static THEMES: OnceLock<PathBuf> = OnceLock::new();
    THEMES.get_or_init(|| {
        let dir = common::home("theme").join("themes");
        std::fs::create_dir_all(&dir).unwrap();
        let fixtures = common::repo().join("tools/es-reference/fixtures/themes");
        for entry in std::fs::read_dir(fixtures).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
        dir
    })
}

fuzz_target!(|data: &[u8]| {
    let path = themes().join("fuzz.xml");
    common::write(&path, data);
    let sys = BTreeMap::from([
        ("system.name".to_owned(), "nes".to_owned()),
        ("system.theme".to_owned(), "nes".to_owned()),
        ("system.fullName".to_owned(), "Nintendo".to_owned()),
    ]);
    for dialect in [
        DialectSetting::RetroPie,
        DialectSetting::Auto,
        DialectSetting::AutoAny,
    ] {
        let mut theme = ThemeData::new();
        let _ = theme.load_file_with(&sys, common::str_path(&path), dialect);
    }
});
