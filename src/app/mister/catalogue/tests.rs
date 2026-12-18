use super::*;

const SHIPPED: &str = include_str!("../../../../resources/mister/es_systems.cfg");

/// A catalogue of `systems` (the inside of `<systemList>`) with `attrs`.
fn catalogue(attrs: &str, systems: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n<!-- a <systemList> in a comment -->\n<systemList {attrs}>\n{systems}</systemList>\n"
    )
}

const HEADER: &str = r#"catalogue-format="1" catalogue-revision="2" min-misterstation="0.1.0""#;

const NES: &str = r#"<system>
	<name>nes</name>
	<fullname>Nintendo Entertainment System</fullname>
	<path>/media/fat/games/NES</path>
	<extension>.nes .NES .zip .ZIP</extension>
	<command>mister</command>
	<platform>nes</platform>
	<theme>nes</theme>
	<mister rbf="_Console/NES" folder="NES">
		<slot ext=".nes" type="f" index="1" delay="2"/>
	</mister>
</system>
"#;

const SNES: &str = r#"<system>
	<name>snes</name>
	<fullname>Super Nintendo</fullname>
	<path>/media/fat/games/SNES</path>
	<extension>.sfc .SFC .smc .SMC</extension>
	<command>mister</command>
	<platform>snes</platform>
	<theme>snes</theme>
	<mister rbf="_Console/SNES" folder="SNES">
		<slot ext=".sfc .smc" type="f" index="0" delay="2"/>
	</mister>
</system>
"#;

#[test]
fn the_header_is_read_from_the_root_tag() {
    let h = parse_header(&catalogue(HEADER, "")).unwrap().unwrap();
    assert_eq!(
        h,
        Header {
            format: 1,
            revision: 2,
            min_version: "0.1.0".into()
        }
    );
    // single quotes, a byte order mark, a doctype, other attributes
    let text = "\u{feff}<!DOCTYPE x><systemList a='b' catalogue-format='1'\n catalogue-revision='7' min-misterstation='v1.2'>";
    assert_eq!(parse_header(text).unwrap().unwrap().revision, 7);
    // a user's es_systems.cfg: no catalogue
    assert_eq!(parse_header("<systemList>\n<system/>").unwrap(), None);
    assert_eq!(parse_header("<systemList/>").unwrap(), None);
    // not a systems file, or cut before the tag ends
    for bad in [
        "",
        "<systems>",
        "<systemListing>",
        "<!-- unfinished",
        "<systemList catalogue-format=\"1\"",
    ] {
        assert!(parse_header(bad).is_err(), "{bad}");
    }
    // the attributes must be numbers and a version
    for attrs in [
        r#"catalogue-format="one" catalogue-revision="2" min-misterstation="0.1""#,
        r#"catalogue-format="1" min-misterstation="0.1""#,
        r#"catalogue-format="1" catalogue-revision="0" min-misterstation="0.1""#,
        r#"catalogue-format="1" catalogue-revision="2""#,
        r#"catalogue-format="1" catalogue-revision="2" min-misterstation="soon""#,
    ] {
        assert!(parse_header(&catalogue(attrs, "")).is_err(), "{attrs}");
    }
}

#[test]
fn the_format_and_version_gate_a_catalogue() {
    let h = |format, min: &str| Header {
        format,
        revision: 3,
        min_version: min.into(),
    };
    assert_eq!(h(1, "0.1.0").usable("0.1.0"), Ok(()));
    assert_eq!(h(1, "0.1.0").usable("0.2.0"), Ok(()));
    assert_eq!(
        h(2, "0.1.0").usable("9.0.0"),
        Err(Unusable::Format(2)),
        "a format this MiSTerStation does not know"
    );
    assert_eq!(
        h(1, "0.2.0").usable("0.1.9"),
        Err(Unusable::Version("0.2.0".into()))
    );
    assert_eq!(h(1, "v0.2").usable("0.2.0"), Ok(()));
}

#[test]
fn the_shipped_catalogue_is_valid_with_its_header() {
    let summary = validate(SHIPPED).unwrap();
    let header = summary.header.unwrap();
    assert_eq!(header.format, FORMAT);
    assert!(header.revision >= 1);
    // never more than the MiSTerStation shipping it
    assert_eq!(
        header.usable(crate::app::update_check::PROGRAM_VERSION),
        Ok(())
    );
    assert_eq!(summary.names.len(), 194);
    assert_eq!(summary.names[0], "nes");
}

#[test]
fn a_small_catalogue_is_valid() {
    let s = validate(&catalogue(HEADER, &format!("{NES}{SNES}"))).unwrap();
    assert_eq!(s.names, ["nes", "snes"]);
    assert_eq!(s.header.unwrap().revision, 2);
}

/// Each broken rule is reported with the system.
#[test]
fn broken_systems_are_refused() {
    let cases: Vec<(String, &str)> = vec![
        (format!("{NES}{NES}"), "nes: a second system"),
        (
            NES.replace("<fullname>Nintendo Entertainment System</fullname>", ""),
            "nes: empty <fullname>",
        ),
        (
            NES.replace(
                "<platform>nes</platform>",
                "<platform>nes, holodeck</platform>",
            ),
            "unknown platform holodeck",
        ),
        (
            NES.replace(
                r#"<mister rbf="_Console/NES" folder="NES">
		<slot ext=".nes" type="f" index="1" delay="2"/>
	</mister>"#,
                "",
            ),
            "nes: no <mister>",
        ),
        (
            NES.replace(r#"type="f" index="1""#, r#"type="x" index="1""#),
            "nes:",
        ),
        (
            NES.replace(r#"index="1""#, r#"index="12""#),
            "slot index 12",
        ),
        (NES.replace(r#"delay="2""#, r#"delay="9""#), "slot delay 9"),
        (
            NES.replace(r#"ext=".nes""#, r#"ext=".nes .""#),
            "slot extension .",
        ),
        (
            NES.replace(r#"ext=".nes""#, r#"ext=".nes .nes""#),
            ".nes claimed by two slots",
        ),
        (NES.replace(".nes .NES", ".nes .NES .fds"), ".fds"),
        (
            NES.replace("_Console/NES", "_Console/NES.rbf"),
            "core _Console/NES.rbf",
        ),
        (
            NES.replace("_Console/NES", "/media/fat/NES"),
            "core /media/fat/NES",
        ),
        (
            NES.replace(r#"folder="NES""#, r#"folder="FAMICOM,NES""#),
            "folder= does not start with NES",
        ),
        (NES.replace(".zip .ZIP", ".7z"), ".7z without .zip"),
        (
            NES.replace(
                r#"<mister rbf="_Console/NES" folder="NES">"#,
                r#"<mister mode="direct" folder="NES">"#,
            )
            .replace(".nes .NES .zip .ZIP", ".mra .zip"),
            ".zip on a system that cannot unpack it",
        ),
        // two systems of one folder listing its zips
        (
            format!(
                "{NES}{}",
                NES.replace("<name>nes</name>", "<name>fds</name>")
            ),
            "nes: archives listed by nes, fds",
        ),
        // the folder's zips are NES's: it cannot launch an .fds
        (
            format!(
                "{NES}{}",
                NES.replace("<name>nes</name>", "<name>fds</name>")
                    .replace(".nes .NES .zip .ZIP", ".fds")
                    .replace(r#"ext=".nes""#, r#"ext=".fds""#)
            ),
            "nes cannot launch fds's .fds from a zip",
        ),
    ];
    for (systems, expected) in cases {
        let e = validate(&catalogue(HEADER, &systems)).unwrap_err();
        assert!(e.contains(expected), "{expected}: {e}");
    }
    // not a catalogue at all
    assert!(validate("<systemList>").is_err());
    assert!(
        validate(&catalogue(HEADER, ""))
            .unwrap_err()
            .contains("no system")
    );
    assert!(validate("<?xml version=\"1.0\"?><other/>").is_err());
    let bad_header = r#"catalogue-format="1" catalogue-revision="x" min-misterstation="0.1""#;
    assert!(validate(&catalogue(bad_header, NES)).is_err());
}

/// The errors are capped.
#[test]
fn at_most_a_few_errors_are_reported() {
    let systems: String = (0..20)
        .map(|i| {
            NES.replace("<name>nes</name>", &format!("<name>n{i}</name>"))
                .replace("<theme>nes</theme>", "")
        })
        .collect();
    let e = validate(&catalogue(HEADER, &systems)).unwrap_err();
    assert_eq!(e.lines().count(), MAX_ERRORS);
}

/// A home with ES's file (`es_revision`: its catalogue revision, `None`
/// for a user's file without one) and, when given, an installed catalogue.
fn home(es_revision: Option<u32>, installed: Option<&str>) -> (tempfile::TempDir, String) {
    let t = tempfile::tempdir().unwrap();
    let es = t.path().join("es_systems.cfg");
    let attrs = es_revision.map_or_else(String::new, |r| {
        format!(r#"catalogue-format="1" catalogue-revision="{r}" min-misterstation="0.1.0""#)
    });
    std::fs::write(&es, catalogue(&attrs, NES)).unwrap();
    if let Some(text) = installed {
        let path = installed_path(t.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let es = es.to_string_lossy().into_owned();
    (t, es)
}

fn revision(r: u32) -> String {
    catalogue(
        &format!(r#"catalogue-format="1" catalogue-revision="{r}" min-misterstation="0.1.0""#),
        NES,
    )
}

#[test]
fn a_newer_installed_catalogue_is_used() {
    let (t, es) = home(Some(1), Some(&revision(2)));
    let c = choose(t.path(), &es, "0.1.0", false);
    assert_eq!(c.source, Source::Installed);
    assert_eq!(c.path, installed_path(t.path()).to_string_lossy());
    assert_eq!(c.revision, Some(2));
    assert_eq!(c.refused, None);
    // a user's es_systems.cfg without a revision counts as revision 0
    let (t, es) = home(None, Some(&revision(1)));
    assert_eq!(
        choose(t.path(), &es, "0.1.0", false).source,
        Source::Installed
    );
}

#[test]
fn the_built_in_catalogue_is_the_fallback() {
    // nothing installed: ES's file, its revision read only when asked
    let (t, es) = home(Some(1), None);
    let c = choose(t.path(), &es, "0.1.0", false);
    assert_eq!(
        c,
        Choice {
            path: es.clone(),
            source: Source::BuiltIn,
            revision: None,
            refused: None
        }
    );
    assert_eq!(choose(t.path(), &es, "0.1.0", true).revision, Some(1));
    // a MiSTerStation release brought a newer built-in catalogue
    let (t, es) = home(Some(3), Some(&revision(2)));
    let c = choose(t.path(), &es, "0.1.0", false);
    assert_eq!((c.source, c.revision), (Source::BuiltIn, Some(3)));
    assert!(c.refused.unwrap().contains("not newer"));
    // the same revision: the built-in one
    let (t, es) = home(Some(2), Some(&revision(2)));
    assert_eq!(
        choose(t.path(), &es, "0.1.0", false).source,
        Source::BuiltIn
    );
}

#[test]
fn a_broken_or_unusable_installed_catalogue_is_not_used() {
    let needs = catalogue(
        r#"catalogue-format="1" catalogue-revision="5" min-misterstation="9.0.0""#,
        NES,
    );
    let format2 = catalogue(
        r#"catalogue-format="2" catalogue-revision="5" min-misterstation="0.1.0""#,
        NES,
    );
    for (text, why) in [
        ("garbage", "no <systemList>"),
        ("", "no <systemList>"),
        ("<systemList><system/></systemList>", "not a catalogue"),
        (needs.as_str(), "needs MiSTerStation 9.0.0"),
        (format2.as_str(), "catalogue format 2"),
    ] {
        let (t, es) = home(Some(1), Some(text));
        let c = choose(t.path(), &es, "0.1.0", false);
        assert_eq!((c.source, c.path.as_str()), (Source::BuiltIn, es.as_str()));
        assert!(c.refused.as_deref().unwrap().contains(why), "{why}: {c:?}");
    }
}

#[test]
fn es_systems_custom_wins_without_reading_anything() {
    let (t, _) = home(Some(1), Some(&revision(9)));
    let custom = t.path().join("es_systems_custom.cfg");
    let c = choose(t.path(), &custom.to_string_lossy(), "0.1.0", true);
    assert_eq!(c.source, Source::Custom);
    assert_eq!(c.path, custom.to_string_lossy());
}
