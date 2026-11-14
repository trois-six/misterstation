//! Differential test of `ThemeData` against the reference EmulationStation:
//! every theme file of RetroPie's carbon theme, crafted error cases and
//! randomly generated themes (views, elements, every property type,
//! variables, includes, features) are loaded by both, and the resulting
//! views, elements, properties and variables, or the exception texts, are
//! compared. Skipped when the reference is not built (see
//! `docs/es-reference.md`).
//!
//! ES is compared with the strict `retropie` dialect. Each theme is also
//! loaded with the `auto` dialect detection: a theme ES loads must stay in
//! the `retropie` dialect with the same result, and only a theme ES rejects
//! for a construct Batocera accepts may switch to the `batocera` dialect
//! (a documented deviation). The `auto` dialect of MiSTer mode
//! (`AutoAny`) must give the same result, except for the fixtures written
//! for Batocera (`batocera-*.xml`), whose Batocera-only constructs ES
//! ignores select the `batocera` dialect there: carbon and every random
//! theme stay ES's.

mod es_reference;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use es_reference::{Diff, Harness, carbon_theme_dir, fixtures_dir, fmt_b, fmt_f, iterations, rng};
use misterstation::core::theme_data::{
    DialectSetting, ELEMENT_MAP, ElementPropertyType, Property, ThemeData, clear_dialect_cache,
};
use rand::Rng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;

fn property_type(element_type: &str, prop: &str) -> Option<ElementPropertyType> {
    ELEMENT_MAP
        .iter()
        .find(|(t, _)| *t == element_type)
        .and_then(|(_, props)| props.iter().find(|(p, _)| *p == prop))
        .map(|(_, t)| *t)
}

/// A property as the harness prints it (the slot ES's `get<T>` reads).
fn format_property(element_type: &str, prop: &str, p: &Property) -> String {
    use ElementPropertyType as T;
    match property_type(element_type, prop) {
        Some(T::ResolutionRect | T::NormalizedRect) => format!(
            "{} {} {} {}",
            fmt_f(p.r.x),
            fmt_f(p.r.y),
            fmt_f(p.r.z),
            fmt_f(p.r.w)
        ),
        Some(T::ResolutionPair | T::NormalizedPair) => format!("{} {}", fmt_f(p.v.x), fmt_f(p.v.y)),
        Some(T::ResolutionFloat | T::Float) => fmt_f(p.f),
        Some(T::Path | T::String) => p.s.clone(),
        Some(T::Color) => format!("{:08X}", p.i),
        Some(T::Boolean) => fmt_b(p.b),
        None => "?".to_owned(),
    }
}

/// Our dump in the harness' format, for the views, elements and variables
/// ES reports (our `ThemeData` cannot enumerate them: see the doc).
fn our_dump(theme: &ThemeData, es_dump: &str) -> String {
    let mut out = String::new();
    let mut view = String::new();
    for line in es_dump.lines() {
        if let Some(name) = line.strip_prefix("view ") {
            view = name.to_owned();
            if theme.has_view(&view) {
                out += &format!("view {view}\n");
            } else {
                out += &format!("(no view {view})\n");
            }
        } else if let Some(rest) = line.strip_prefix(" element ") {
            let name = rest.split(' ').next().unwrap();
            match theme.get_element(&view, name, "") {
                Some(e) => {
                    out += &format!(" element {name} {} extra={}\n", e.r#type, fmt_b(e.extra));
                    let mut props: Vec<(&str, &Property)> = e.properties().collect();
                    props.sort_by(|a, b| a.0.cmp(b.0));
                    for (prop, p) in props {
                        out += &format!("  {prop} = {}\n", format_property(e.r#type, prop, p));
                    }
                }
                None => out += &format!(" (no element {name})\n"),
            }
        } else if let Some(rest) = line.strip_prefix("var ") {
            let name = rest.split(" = ").next().unwrap();
            out += &format!("var {name} = {}\n", theme.get_variable(name));
        }
    }
    out
}

/// Loads one theme on both sides and compares.
fn compare(es: &mut Harness, diff: &mut Diff, path: &str, sys: &BTreeMap<String, String>) {
    let mut args: Vec<String> = vec![path.to_owned()];
    args.extend(sys.iter().map(|(k, v)| format!("{k}={v}")));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let theirs = es.ok("theme.load", &args);

    let mut theme = ThemeData::new();
    let ours = theme.load_file_with(sys, path, DialectSetting::RetroPie);
    compare_auto(diff, path, sys, &theirs, &theme, &ours);
    match (theirs[0].as_str(), ours) {
        ("ok", Ok(())) => {
            let es_dump = &theirs[1];
            let ours = our_dump(&theme, es_dump);
            if es_dump != &ours {
                // compare line by line to name the first difference, and
                // recognize the documented uninitialized-rect deviation
                let mut rect_zero = false;
                for (e, o) in es_dump.lines().zip(ours.lines()) {
                    if e != o && o.ends_with(" = 0 0 0 0") {
                        rect_zero = true;
                    }
                }
                let only_rects = rect_zero
                    && es_dump
                        .lines()
                        .zip(ours.lines())
                        .all(|(e, o)| e == o || o.ends_with(" = 0 0 0 0"));
                diff.eq_or_deviation(
                    format!("theme {path}"),
                    es_dump.clone(),
                    ours,
                    only_rects,
                    "core-theme ES bugs fixed: a rect with neither 2 nor 4 values is uninitialized",
                );
            } else {
                diff.eq(format!("theme {path}"), true, true);
            }
            // views ES does not have must not exist here either
            for view in misterstation::core::theme_data::SUPPORTED_VIEWS {
                let es_has = es_dump.lines().any(|l| l == format!("view {view}"));
                diff.eq(
                    format!("theme {path}: hasView({view})"),
                    es_has,
                    theme.has_view(view),
                );
            }
        }
        ("error", Err(e)) => {
            let ours = e.what().to_owned();
            let deviation = only_sibling_includes_differ(&theirs[1], &ours);
            diff.eq_or_deviation(
                format!("theme {path}: error"),
                theirs[1].clone(),
                ours,
                deviation,
                "core-theme ES bugs fixed: a parseIncludes error names only its own include chain",
            );
        }
        (_, ours) => {
            diff.eq(
                format!("theme {path}: status"),
                format!("{theirs:?}"),
                format!("{:?}", ours.map_err(|e| e.what().to_owned())),
            );
        }
    }
}

/// ES's `parseIncludes` error also carries a `from included file "..."`
/// line for each earlier sibling include (an ES bug the port fixes): the
/// texts match once those leading lines are removed from ES's.
fn only_sibling_includes_differ(es: &str, ours: &str) -> bool {
    const LINE: &str = "    from included file \"";
    const END: &str = "\":\n    ";
    let mut es = es.to_owned();
    while es != ours {
        let Some(start) = es.find(LINE) else {
            return false;
        };
        let Some(len) = es[start + LINE.len()..].find(END) else {
            return false;
        };
        es.replace_range(start..start + LINE.len() + len + END.len(), "");
    }
    true
}

/// The `auto` dialect: the strict result for every theme ES loads; the
/// `batocera` dialect only for themes ES rejects.
fn compare_auto(
    diff: &mut Diff,
    path: &str,
    sys: &BTreeMap<String, String>,
    theirs: &[String],
    strict: &ThemeData,
    strict_result: &Result<(), misterstation::core::theme_data::ThemeException>,
) {
    let mut auto = ThemeData::new();
    let auto_result = auto.load_file_with(sys, path, DialectSetting::Auto);
    if auto.is_batocera() {
        if theirs[0] == "error" {
            diff.record_deviation(
                "core-theme dialects: a theme ES rejects for a construct Batocera accepts loads in the batocera dialect",
                format!("theme {path}: ES {:?}, ours {auto_result:?}", theirs[1]),
            );
        } else if written_for_batocera(path) {
            diff.record_deviation(
                "core-theme dialects: format version 7 and Batocera filter / subset attributes select the batocera dialect",
                format!("theme {path}"),
            );
        } else {
            diff.eq(
                format!("theme {path}: auto dialect"),
                "retropie",
                "batocera",
            );
        }
        return;
    }
    let summary =
        |t: &ThemeData, r: &Result<(), misterstation::core::theme_data::ThemeException>| match r {
            Ok(()) if theirs[0] == "ok" => format!("ok\n{}", our_dump(t, &theirs[1])),
            Ok(()) => "ok".to_owned(),
            Err(e) => format!("error {}", e.what()),
        };
    diff.eq(
        format!("theme {path}: auto dialect = retropie dialect"),
        summary(strict, strict_result),
        summary(&auto, &auto_result),
    );

    // MiSTer mode
    let mut any = ThemeData::new();
    let any_result = any.load_file_with(sys, path, DialectSetting::AutoAny);
    // a root found to be Batocera's is remembered: forget it, so that the
    // `auto` loads of the next comparisons stay independent
    clear_dialect_cache();
    if any.is_batocera() {
        let batocera_fixture = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("batocera-"));
        if batocera_fixture {
            diff.record_deviation(
                "core-theme dialects: in MiSTer mode, Batocera-only constructs ES ignores (views, root elements, variables, $system paths) select the batocera dialect",
                format!("theme {path}"),
            );
        } else {
            diff.eq(
                format!("theme {path}: auto dialect (MiSTer mode)"),
                "retropie",
                "batocera",
            );
        }
        return;
    }
    diff.eq(
        format!("theme {path}: auto dialect (MiSTer mode) = retropie dialect"),
        summary(strict, strict_result),
        summary(&any, &any_result),
    );
}

/// The theme file says it is a Batocera theme: format version 7 or more,
/// or Batocera filter / subset attributes.
fn written_for_batocera(path: &str) -> bool {
    let text = fs::read_to_string(path).unwrap_or_default();
    let version_7 = ["7", "8", "9"]
        .iter()
        .any(|v| text.contains(&format!("<formatVersion>{v}")));
    let attribute = [
        "subset",
        "ifSubset",
        "if",
        "lang",
        "region",
        "tinyScreen",
        "verticalScreen",
        "ifHelpPrompts",
        "ifCheevos",
        "ifArch",
        "ifNotArch",
        "appliesTo",
        "importProperties",
        "defaultView",
        "defaultTransition",
        "extraTransition",
    ]
    .iter()
    .any(|a| text.contains(&format!(" {a}=\"")));
    version_7 || attribute || text.contains("extra=\"static\"")
}

fn sys_vars(name: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("system.name".to_owned(), name.to_owned()),
        ("system.theme".to_owned(), name.to_owned()),
        ("system.fullName".to_owned(), format!("Full {name}")),
    ])
}

#[test]
fn carbon_theme() {
    let Some(mut es) = Harness::start_with_shared_home() else {
        return;
    };
    let mut diff = Diff::new("ThemeData (carbon)");
    let carbon = carbon_theme_dir();
    assert!(carbon.is_dir(), "missing {}", carbon.display());
    let mut files: Vec<(String, String)> = vec![(
        carbon.join("theme.xml").to_str().unwrap().to_owned(),
        "retropie".to_owned(),
    )];
    for entry in fs::read_dir(&carbon).unwrap() {
        let entry = entry.unwrap();
        let theme = entry.path().join("theme.xml");
        if theme.is_file() {
            let name = entry.file_name().to_str().unwrap().to_owned();
            files.push((theme.to_str().unwrap().to_owned(), name));
        }
    }
    files.sort();
    for (path, name) in &files {
        compare(&mut es, &mut diff, path, &sys_vars(name));
    }
    eprintln!("compared {} carbon theme files", files.len());
    diff.finish();
}

#[test]
fn crafted_themes() {
    let Some(mut es) = Harness::start_with_shared_home() else {
        return;
    };
    let mut diff = Diff::new("ThemeData (crafted)");
    let dir = fixtures_dir().join("themes");
    let mut files: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "xml") && !is_include(p))
        .map(|p| p.to_str().unwrap().to_owned())
        .collect();
    files.sort();
    files.push(dir.join("does-not-exist.xml").to_str().unwrap().to_owned());
    for path in &files {
        if is_es_crash(Path::new(path)) {
            // ES overflows its stack on these: only ours is run
            let mut theme = ThemeData::new();
            match theme.load_file_with(&sys_vars("nes"), path, DialectSetting::RetroPie) {
                Err(e) if e.what().contains("Too many nested includes") => diff.record_deviation(
                    "core-theme ES bugs fixed: a theme including itself overflows the stack",
                    format!("theme {path}: ES crashes, ours {:?}", e.what()),
                ),
                ours => {
                    diff.eq(
                        format!("theme {path}"),
                        "an include depth error".to_owned(),
                        format!("{:?}", ours.map_err(|e| e.what().to_owned())),
                    );
                }
            }
            continue;
        }
        compare(&mut es, &mut diff, path, &sys_vars("nes"));
    }
    diff.finish();
}

/// Files only meant to be included by other fixtures.
fn is_include(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("inc-"))
}

/// Files on which ES crashes (an ES bug the port fixes).
fn is_es_crash(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("es-crash-"))
}

// Random themes -------------------------------------------------------------------

fn random_value(rng: &mut StdRng, t: Option<ElementPropertyType>) -> String {
    use ElementPropertyType as T;
    let pick = |rng: &mut StdRng, v: &[&str]| (*v.choose(rng).unwrap()).to_owned();
    match t {
        Some(T::ResolutionPair | T::NormalizedPair) => pick(
            rng,
            &[
                "0.5 0.5",
                "1 2",
                "0 0",
                "-1.5 1e2",
                "1",
                "abc",
                "0.1 0.2 0.3",
                "",
                " 1",
                "1 ",
                "${v1} 0.5",
            ],
        ),
        Some(T::ResolutionRect | T::NormalizedRect) => pick(
            rng,
            &[
                "0 0 1 1", "0.1 0.2", "1 2 3 4", "1", "", "1 2 3", "0.5  0.5", "${v2}",
            ],
        ),
        Some(T::ResolutionFloat | T::Float) => pick(
            rng,
            &["1.5", "abc", "", "1e3", "-0.25", " 2", "0x10", "${v1}"],
        ),
        Some(T::Path) => pick(
            rng,
            &[
                "./a.png",
                "./missing.png",
                "~/x.png",
                ":/frame.png",
                ":/nope.png",
                "/abs.png",
                "",
                "sub/b.svg",
                "../themes/x.svg",
                "${v3}/a.png",
                "./inc-a.xml",
            ],
        ),
        Some(T::String) => pick(
            rng,
            &[
                "left",
                "center",
                "x",
                "${system.name}",
                "${undefined}",
                "${unterminated",
                "}{${v1}",
                "",
                "a b",
            ],
        ),
        Some(T::Color) => pick(
            rng,
            &[
                "FF00FF",
                "ff00ff80",
                "zz",
                "12345",
                "",
                "0x12",
                "1234567890",
                "${v4}",
                "AbCdEf",
            ],
        ),
        Some(T::Boolean) => pick(
            rng,
            &["true", "false", "1", "0", "yes", "", "True", "no", "Y"],
        ),
        None => pick(rng, &["1", "x"]),
    }
}

fn random_element(rng: &mut StdRng, out: &mut String) {
    let types: Vec<&str> = ELEMENT_MAP.iter().map(|(t, _)| *t).collect();
    let t = if rng.random_bool(0.03) {
        "bogus"
    } else {
        types.choose(rng).unwrap()
    };
    let names = [
        "e1",
        "e2",
        "logo",
        "md_name",
        "e1, e2",
        "e2 e3",
        "",
        "background",
    ];
    let extra = ["", " extra=\"true\"", " extra=\"false\"", " extra=\"1\""]
        .choose(rng)
        .unwrap();
    let name = names.choose(rng).unwrap();
    *out += &format!("<{t} name=\"{name}\"{extra}>");
    let props: Vec<&str> = ELEMENT_MAP
        .iter()
        .find(|(et, _)| *et == t)
        .map(|(_, p)| p.iter().map(|(n, _)| *n).collect())
        .unwrap_or_default();
    for _ in 0..rng.random_range(0..5) {
        let prop = if props.is_empty() || rng.random_bool(0.02) {
            "unknownProp"
        } else {
            props.choose(rng).unwrap()
        };
        let value = random_value(rng, property_type(t, prop));
        *out += &format!("<{prop}>{value}</{prop}>");
    }
    *out += &format!("</{t}>");
}

fn random_views(rng: &mut StdRng, out: &mut String) {
    let views = [
        "system",
        "basic",
        "detailed",
        "grid",
        "video",
        "basic, detailed",
        "detailed video",
        "foo",
        "system,grid",
    ];
    for _ in 0..rng.random_range(0..3) {
        *out += &format!("<view name=\"{}\">", views.choose(rng).unwrap());
        for _ in 0..rng.random_range(0..4) {
            random_element(rng, out);
        }
        *out += "</view>";
    }
}

fn random_theme(rng: &mut StdRng, include: Option<&str>) -> String {
    let mut out = String::from("<theme>");
    match rng.random_range(0..20) {
        0 => {}
        1 => out += "<formatVersion>2</formatVersion>",
        2 => out += "<formatVersion>x</formatVersion>",
        3 => out += "<formatVersion> </formatVersion>",
        _ => out += "<formatVersion>4</formatVersion>",
    }
    if rng.random_bool(0.2) {
        out += [
            "<resolution>1280 720</resolution>",
            "<resolution>640</resolution>",
            "<resolution>800 x</resolution>",
        ]
        .choose(rng)
        .unwrap();
    }
    if rng.random_bool(0.6) {
        out += "<variables>";
        for (k, v) in [
            ("v1", "0.25"),
            ("v2", "0 0 0.5 0.5"),
            ("v3", "./sub"),
            ("v4", "00FF00"),
        ] {
            if rng.random_bool(0.6) {
                out += &format!("<{k}>{v}</{k}>");
            }
        }
        if rng.random_bool(0.2) {
            out += "<system.name>override</system.name><v1>dup</v1><v5>${v1}x</v5>";
        }
        out += "</variables>";
    }
    if let Some(inc) = include {
        if rng.random_bool(0.7) {
            out += &format!("<include>{inc}</include>");
        }
        if rng.random_bool(0.05) {
            out += "<include>./inc-missing.xml</include>";
        }
    }
    random_views(rng, &mut out);
    if rng.random_bool(0.3) {
        let feature = [
            "carousel",
            "video",
            "z-index",
            "visible",
            "nope",
            "carousel video",
        ]
        .choose(rng)
        .unwrap();
        out += &format!("<feature supported=\"{feature}\">");
        random_views(rng, &mut out);
        out += "</feature>";
    }
    out += "</theme>";
    out
}

#[test]
fn random_themes() {
    let Some(mut es) = Harness::start_with_shared_home() else {
        return;
    };
    let mut diff = Diff::new("ThemeData (random)");
    let mut rng = rng();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("sub")).unwrap();
    for f in ["a.png", "sub/b.svg"] {
        fs::write(root.join(f), b"x").unwrap();
    }
    for i in 0..iterations(400) {
        // an include (itself random, without includes) and the main file
        let inc = random_theme(&mut rng, None);
        fs::write(root.join("inc-a.xml"), inc).unwrap();
        let main = random_theme(&mut rng, Some("./inc-a.xml"));
        let path = root.join(format!("theme{i}.xml"));
        fs::write(&path, &main).unwrap();
        let before = diff.failures();
        compare(
            &mut es,
            &mut diff,
            path.to_str().unwrap(),
            &sys_vars("snes"),
        );
        if diff.failures() > before {
            eprintln!(
                "theme{i}.xml: {main}\ninc-a.xml: {}",
                fs::read_to_string(root.join("inc-a.xml")).unwrap()
            );
        }
    }
    diff.finish();
}
