//! A `.7z` disc archive of a MiSTer system, listed and checked as at a
//! launch (`mister::unpack::classify`: the header checks, then
//! `sevenz-rust2`'s reader, then the member checks). Invariants: no panic,
//! and no allocation past libFuzzer's RSS limit (`scripts/fuzz.sh` gives
//! this target 512 MB: the largest dictionary accepted is 128 MiB, the
//! largest header 16 MiB), whatever the file holds.
#![no_main]

use std::path::PathBuf;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use misterstation::app::mister::spec::MisterSpec;
use misterstation::app::mister::unpack;
use misterstation::core::utils::pugixml::XmlDocument;
use misterstation_fuzz as common;

/// The PSX system as shipped: `.cue` and `.chd` discs, archives listed.
fn psx() -> &'static MisterSpec {
    static SPEC: OnceLock<MisterSpec> = OnceLock::new();
    SPEC.get_or_init(|| {
        let mut doc = XmlDocument::new();
        assert!(
            doc.load_string(
                r#"<system><name>psx</name>
                   <mister rbf="_Console/PSX" folder="PSX">
                     <slot ext=".cue .chd" type="s" index="1" delay="1"/>
                     <slot ext=".exe" type="f" index="1" delay="1"/>
                   </mister></system>"#,
            )
            .ok()
        );
        MisterSpec::from_system_node(doc.document_element().unwrap())
            .unwrap()
            .unwrap()
    })
}

fn archive() -> &'static PathBuf {
    static ARCHIVE: OnceLock<PathBuf> = OnceLock::new();
    ARCHIVE.get_or_init(|| common::home("sevenz").join("Game.7z"))
}

fuzz_target!(|data: &[u8]| {
    common::write(archive(), data);
    let _ = unpack::classify(psx(), archive());
});
