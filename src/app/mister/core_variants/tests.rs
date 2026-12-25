use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::*;
use crate::core::utils::pugixml::XmlDocument;

fn spec(xml: &str) -> MisterSpec {
    let mut doc = XmlDocument::new();
    assert!(doc.load_string(xml).ok());
    MisterSpec::from_system_node(doc.document_element().unwrap())
        .unwrap()
        .unwrap()
}

fn nes() -> MisterSpec {
    spec(
        r#"<system><name>nes</name><mister rbf="_Console/NES" folder="NES">
             <slot ext=".nes" type="f" index="1" delay="2"/>
           </mister></system>"#,
    )
}

/// Creates empty files under `root`.
fn touch(root: &Path, files: &[&str]) {
    for f in files {
        let p = root.join(f);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }
}

fn ids(variants: &[Variant]) -> Vec<&str> {
    variants.iter().map(|v| v.id.as_str()).collect()
}

#[test]
fn build_dates_are_read_from_main_s_date_code() {
    assert_eq!(build_date("NES_20261116.rbf"), Some(20_261_116));
    assert_eq!(
        build_date("NES_unstable_20261116_1071c5.rbf"),
        Some(20_261_116)
    );
    assert_eq!(build_date("PSX_20261201_abc_DB9.rbf"), Some(20_261_201));
    assert_eq!(build_date("NES.rbf"), None);
    assert_eq!(build_date("NES_2026xx16.rbf"), None);
}

#[test]
fn every_kind_of_variant_is_found_where_update_all_installs_it() {
    let t = tempfile::tempdir().unwrap();
    touch(
        t.path(),
        &[
            "_Console/NES_20260823.rbf",
            "_RA_Cores/Cores/NES.rbf",
            "_Unstable/NES_unstable_20261010_aaaaaa.rbf",
            "_Unstable/NES_unstable_20261116_1071c5.rbf",
            "_Console (Dual SDRAM)/NES_20261120.rbf",
            "_Unstable/NES_DualSDRAM_unstable_20261108_1807e9.rbf",
            "_YCConsole/NESYC2_20260623.rbf",
            "_YCConsole/NES_NativeCVBS.rbf",
            "_LLAPI/NES_LLAPI_20251206.rbf",
            // other cores
            "_Unstable/SNES_unstable_20261215_089c86.rbf",
            "_RA_Cores/Cores/SNES.rbf",
        ],
    );
    let v = installed(t.path(), &nes());
    assert_eq!(
        ids(&v),
        [
            STANDARD,
            RETROACHIEVEMENTS,
            UNSTABLE,
            DUAL_SDRAM,
            DUAL_SDRAM_UNSTABLE,
            YC,
            LLAPI
        ]
    );
    let rbf: Vec<&str> = v.iter().map(|v| v.rbf.as_str()).collect();
    assert_eq!(
        rbf,
        [
            "_Console/NES",
            "_RA_Cores/Cores/NES",
            "_Unstable/NES_unstable",
            "_Console (Dual SDRAM)/NES",
            "_Unstable/NES_DualSDRAM_unstable",
            "_YCConsole/NESYC2",
            "_LLAPI/NES_LLAPI",
        ]
    );
    // the newest unstable build
    assert_eq!(v[2].build, Some(20_261_116));
    assert_eq!(v[1].build, None);
}

#[test]
fn a_longer_named_core_is_another_core() {
    let t = tempfile::tempdir().unwrap();
    // Main's prefix lookup of _Console/N64 would load N64_80MHz
    touch(
        t.path(),
        &[
            "_Console/N64_20260726.rbf",
            "_Console/N64_80MHz_20250811.rbf",
        ],
    );
    let n64 =
        spec(r#"<system><name>n64</name><mister rbf="_Console/N64" type="f" index="1"/></system>"#);
    let v = find(t.path(), &n64, STANDARD).unwrap();
    assert_eq!(v.rbf, "_Console/N64_20260726");
    assert_eq!(
        pinned(t.path(), "_Console/N64").unwrap(),
        "_Console/N64_20260726"
    );
    // a DB9 build is the standard core, and the dual build is in the folder
    touch(
        t.path(),
        &[
            "_Console/PSX_20261201_abc_DB9.rbf",
            "_Console/PSX_DualSDRAM_20261201_abc_DB9.rbf",
        ],
    );
    let psx =
        spec(r#"<system><name>psx</name><mister rbf="_Console/PSX" type="s" index="1"/></system>"#);
    assert_eq!(ids(&installed(t.path(), &psx)), [STANDARD, DUAL_SDRAM]);
    assert_eq!(
        find(t.path(), &psx, DUAL_SDRAM).unwrap().rbf,
        "_Console/PSX_DualSDRAM"
    );
}

#[test]
fn auto_prefers_the_preference_then_the_other_build_never_unstable() {
    let t = tempfile::tempdir().unwrap();
    let nes = nes();
    touch(t.path(), &["_Unstable/NES_unstable_20261116_1071c5.rbf"]);
    assert_eq!(choose(t.path(), &nes, "", false).unwrap(), None);
    assert_eq!(choose(t.path(), &nes, "auto", true).unwrap(), None);

    touch(t.path(), &["_RA_Cores/Cores/NES.rbf"]);
    // the standard build is missing: the RetroAchievements one
    let v = choose(t.path(), &nes, "", false).unwrap().unwrap();
    assert_eq!(v.kind, Kind::RetroAchievements);

    touch(t.path(), &["_Console/NES_20260823.rbf"]);
    let v = choose(t.path(), &nes, "", false).unwrap().unwrap();
    assert_eq!(v.kind, Kind::Standard);
    let v = choose(t.path(), &nes, "", true).unwrap().unwrap();
    assert_eq!(v.kind, Kind::RetroAchievements);
    // an explicit choice wins over the preference
    let v = choose(t.path(), &nes, UNSTABLE, true).unwrap().unwrap();
    assert_eq!(v.kind, Kind::Unstable);
}

#[test]
fn an_explicit_choice_not_installed_is_an_error() {
    let t = tempfile::tempdir().unwrap();
    touch(t.path(), &["_Console/NES_20260823.rbf"]);
    let e = choose(t.path(), &nes(), RETROACHIEVEMENTS, false).unwrap_err();
    assert!(matches!(e, MisterError::CoreNotFound(_)), "{e}");
    assert!(e.to_string().contains("ra build"), "{e}");
    // an id the system does not have
    assert!(choose(t.path(), &nes(), "_Computer/MSX", false).is_err());
}

const MSX1: &str = r#"<system><name>msx</name><mister rbf="_Computer/MSX1" folder="MSX1">
    <slot ext=".dsk" type="s" index="1" delay="1"/>
    <slot ext=".rom" type="f" index="2" delay="1"/>
    <slot ext=".cas" type="f" index="5" delay="1" rbf="_Computer/MSX" minbuild="20261118"/>
    <core rbf="_Computer/MSX" label="Unified MSX" minbuild="20261118">
      <slot ext=".dsk" type="s" index="1" delay="1"/>
      <slot ext=".rom" type="f" index="3" delay="1"/>
    </core>
  </mister></system>"#;

#[test]
fn a_compatible_core_older_than_its_minimum_build_is_not_offered() {
    let t = tempfile::tempdir().unwrap();
    let msx = spec(MSX1);
    // the old 1chipMSX core has the unified core's name
    touch(t.path(), &["_Computer/MSX_20250101.rbf"]);
    assert!(installed(t.path(), &msx).is_empty());
    assert_eq!(choose(t.path(), &msx, "", false).unwrap(), None);
    assert!(choose(t.path(), &msx, "_Computer/MSX", false).is_err());

    touch(t.path(), &["_Computer/MSX_20261212.rbf"]);
    let v = installed(t.path(), &msx);
    assert_eq!(ids(&v), ["_Computer/MSX"]);
    assert_eq!(v[0].kind, Kind::Compatible);
    assert_eq!(v[0].core, Some(0));
    assert_eq!(v[0].rbf, "_Computer/MSX");
    // AUTO without the MSX1 core: the unified core
    assert_eq!(
        choose(t.path(), &msx, "", false).unwrap().unwrap().core,
        Some(0)
    );
    // with it: the MSX1 core
    touch(t.path(), &["_Computer/MSX1_20250101.rbf"]);
    assert_eq!(
        choose(t.path(), &msx, "", false).unwrap().unwrap().kind,
        Kind::Standard
    );
    assert_eq!(installed_build(t.path(), "_Computer/MSX"), Some(20_261_212));
}

#[test]
fn systems_without_an_mgl_core_have_no_variants() {
    let t = tempfile::tempdir().unwrap();
    touch(t.path(), &["_Arcade/x.rbf"]);
    let arcade = spec(r#"<system><name>arcade</name><mister mode="direct"/></system>"#);
    assert!(!applies_to(&arcade));
    assert!(installed(t.path(), &arcade).is_empty());
    assert_eq!(choose(t.path(), &arcade, "", false).unwrap(), None);
}

#[test]
fn ra_set_names_keep_the_game_s_set() {
    assert_eq!(ra_setname(None, "_Console/NES"), "RA_NES");
    assert_eq!(ra_setname(Some("FDS"), "_Console/NES"), "RA_FDS");
    assert_eq!(ra_setname(None, "NES"), "RA_NES");
}

#[test]
fn a_folder_is_listed_again_only_when_its_time_changes() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("_Console");
    touch(t.path(), &["_Console/NES_20260823.rbf"]);
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let set_time = |time| {
        fs::File::open(&dir).unwrap().set_modified(time).unwrap();
    };
    set_time(old);
    assert_eq!(rbf_names(&dir).len(), 1);
    // a file appears but the time is put back: the listing is kept
    touch(t.path(), &["_Console/SNES_20260823.rbf"]);
    set_time(old);
    assert_eq!(rbf_names(&dir).len(), 1);
    // the time changes: listed again
    set_time(old + Duration::from_secs(10));
    assert_eq!(rbf_names(&dir).len(), 2);
    // within FAT's 2 seconds of the folder's time: never trusted
    touch(t.path(), &["_Console/GBA_20260823.rbf"]);
    assert_eq!(rbf_names(&dir).len(), 3);
    touch(t.path(), &["_Console/N64_20260823.rbf"]);
    assert_eq!(rbf_names(&dir).len(), 4);
    assert!(rbf_names(&t.path().join("missing")).is_empty());
}

/// The Power Macintosh core's 100 MHz build, renamed by the distribution:
/// found under both names, from an `es_systems.cfg` written with either,
/// and never taken for the 70 MHz one.
#[test]
fn a_renamed_core_is_found_under_both_names() {
    let mac = |rbf: &str| {
        spec(&format!(
            r#"<system><name>macppc</name><mister rbf="_Computer/{rbf}" folder="MacPPC7300">
                 <slot ext=".vhd" type="s" index="0" delay="1"/>
                 <core rbf="_Computer/MacPPC7300" label="70 MHz"/>
               </mister></system>"#
        ))
    };
    for written in ["MacPPC7300OC", "MacPPC7300_OC"] {
        let spec = mac(written);
        let auto = |files: &[&str]| {
            let t = tempfile::tempdir().unwrap();
            touch(t.path(), files);
            choose(t.path(), &spec, "", false).unwrap().map(|v| v.rbf)
        };
        let auto = |files: &[&str]| auto(files).unwrap_or_default();
        assert_eq!(
            auto(&["_Computer/MacPPC7300OC_20261220.rbf"]),
            "_Computer/MacPPC7300OC"
        );
        assert_eq!(
            auto(&["_Computer/MacPPC7300_OC_20261120.rbf"]),
            "_Computer/MacPPC7300_OC"
        );
        // both: the name the distribution keeps up to date
        assert_eq!(
            auto(&[
                "_Computer/MacPPC7300_OC_20261120.rbf",
                "_Computer/MacPPC7300OC_20261220.rbf",
                "_Computer/MacPPC7300_20261220.rbf"
            ]),
            "_Computer/MacPPC7300OC"
        );
        // the 70 MHz build alone
        assert_eq!(
            auto(&["_Computer/MacPPC7300_20261220.rbf"]),
            "_Computer/MacPPC7300"
        );
        // chosen beside an old 100 MHz file, whose name starts with its own
        let t = tempfile::tempdir().unwrap();
        touch(
            t.path(),
            &[
                "_Computer/MacPPC7300_OC_20261120.rbf",
                "_Computer/MacPPC7300_20261220.rbf",
            ],
        );
        let v = choose(t.path(), &spec, "_Computer/MacPPC7300", false)
            .unwrap()
            .unwrap();
        assert_eq!(v.rbf, "_Computer/MacPPC7300_20261220");
        assert_eq!(
            ids(&installed(t.path(), &spec)),
            [STANDARD, "_Computer/MacPPC7300"]
        );
    }
    assert_eq!(spellings("_Console/NES"), ["_Console/NES"]);
}
