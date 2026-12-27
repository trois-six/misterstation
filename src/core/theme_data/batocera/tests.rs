//! Characterization of the `batocera` dialect, with themes written from
//! Batocera's theme format (docs/porting/batocera-theme-format.md).

use std::collections::HashMap;
use std::rc::Rc;

use super::super::environment::{DialectSetting, set_environment};
use super::super::menu::{MenuAlignment, MenuTheme};
use super::super::storyboard::{AnimationValue, Easing};
use super::super::{BATOCERA_ROOTS, MAX_VARIABLE_SIZE};
use super::*;

struct Dir {
    _dir: tempfile::TempDir,
    path: String,
}

impl Dir {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = std::fs::canonicalize(dir.path())
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        Self { _dir: dir, path }
    }

    fn write(&self, name: &str, content: &str) -> String {
        let path = format!("{}/{name}", self.path);
        if let Some(parent) = std::path::Path::new(&path).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, content).unwrap();
        path
    }

    fn theme(&self, name: &str, version: u32, body: &str) -> String {
        self.write(
            name,
            &format!("<theme>\n<formatVersion>{version}</formatVersion>\n{body}\n</theme>\n"),
        )
    }
}

/// Installs an environment for the current test thread, restoring the
/// default one when dropped.
struct EnvGuard;

impl EnvGuard {
    fn new(env: ThemeEnvironment) -> Self {
        set_environment(env);
        EnvGuard
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        set_environment(ThemeEnvironment::default());
    }
}

fn env_with(settings: &[(&str, &str)]) -> ThemeEnvironment {
    let map: HashMap<String, String> = settings
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    ThemeEnvironment {
        arch: "mister".to_owned(),
        screen_width: 640,
        screen_height: 360,
        settings: Some(std::sync::Arc::new(move |name: &str| {
            map.get(name).cloned()
        })),
        ..Default::default()
    }
}

fn sys(name: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("system.name".to_owned(), name.to_owned()),
        ("system.theme".to_owned(), name.to_owned()),
        ("system.fullName".to_owned(), format!("Full {name}")),
    ])
}

fn load(path: &str, dialect: DialectSetting) -> ThemeData {
    let mut t = ThemeData::new();
    t.load_file_with(&sys("snes"), path, dialect)
        .unwrap_or_else(|e| panic!("{}", e.what()));
    t
}

fn bato(path: &str) -> ThemeData {
    load(path, DialectSetting::Batocera)
}

fn text<'a>(t: &'a ThemeData, view: &str, elem: &str) -> &'a str {
    t.get_element(view, elem, "")
        .unwrap_or_else(|| panic!("no {view}.{elem}"))
        .get_string("text")
}

// Dialect detection -------------------------------------------------------------

#[test]
fn auto_dialect_detection() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();

    // a RetroPie theme stays in the strict dialect
    let p = dir.theme(
        "rp.xml",
        6,
        r#"<view name="basic"><text name="t"><text>x</text></text></view>"#,
    );
    assert_eq!(
        load(&p, DialectSetting::Auto).dialect(),
        ThemeDialect::RetroPie
    );

    // format version 7
    let p = dir.theme("v7.xml", 7, "");
    assert_eq!(
        load(&p, DialectSetting::Auto).dialect(),
        ThemeDialect::Batocera
    );

    // a filter attribute on a node ES reads
    let p = dir.theme(
        "attr.xml",
        6,
        r#"<view name="basic"><text name="t" ifArch="mister"><text>x</text></text></view>"#,
    );
    assert!(load(&p, DialectSetting::Auto).is_batocera());
    // forced strict: ES ignores the attribute
    assert!(!load(&p, DialectSetting::RetroPie).is_batocera());

    // <theme defaultView>, extra="static", a subset include
    for (name, body) in [
        ("dv.xml", r#"<view name="basic"/>"#),
        (
            "st.xml",
            r#"<view name="system"><image name="i" extra="static"/></view>"#,
        ),
        (
            "sub.xml",
            r#"<include subset="colorset" name="a">./a.xml</include>"#,
        ),
    ] {
        let p = if name == "dv.xml" {
            dir.write(
                name,
                &format!(
                    "<theme defaultView=\"grid\"><formatVersion>4</formatVersion>{body}</theme>"
                ),
            )
        } else {
            dir.theme(name, 4, body)
        };
        dir.theme("a.xml", 4, "");
        assert!(load(&p, DialectSetting::Auto).is_batocera(), "{name}");
    }

    // a construct ES rejects and Batocera accepts: missing include, one
    // number pair, HTML color, Batocera element type and property
    for (name, body) in [
        ("inc.xml", "<include>./missing.xml</include>"),
        (
            "pair.xml",
            r#"<view name="basic"><text name="t"><pos>0.5</pos></text></view>"#,
        ),
        (
            "color.xml",
            r#"<view name="basic"><text name="t"><color>white</color></text></view>"#,
        ),
        (
            "rect.xml",
            r#"<view name="basic"><rectangle name="r"/></view>"#,
        ),
        (
            "prop.xml",
            r#"<view name="basic"><image name="i"><saturation>0.5</saturation></image></view>"#,
        ),
        (
            "sb.xml",
            r#"<view name="basic"><image name="i"><storyboard/></image></view>"#,
        ),
    ] {
        let p = dir.theme(name, 6, body);
        let mut strict = ThemeData::new();
        assert!(
            strict
                .load_file_with(&sys("snes"), &p, DialectSetting::RetroPie)
                .is_err(),
            "{name}"
        );
        assert!(load(&p, DialectSetting::Auto).is_batocera(), "{name}");
    }

    // ES errors on constructs Batocera rejects too stay ES errors
    for (name, body) in [
        (
            "bogus.xml",
            r#"<view name="basic"><bogus name="x"/></view>"#,
        ),
        (
            "badprop.xml",
            r#"<view name="basic"><text name="t"><nope>1</nope></text></view>"#,
        ),
        (
            "badcolor.xml",
            r#"<view name="basic"><text name="t"><color>zz</color></text></view>"#,
        ),
    ] {
        let p = dir.theme(name, 6, body);
        let mut t = ThemeData::new();
        assert!(
            t.load_file_with(&sys("snes"), &p, DialectSetting::Auto)
                .is_err(),
            "{name}"
        );
        assert_eq!(t.dialect(), ThemeDialect::RetroPie);
    }

    // Batocera-only views alone keep a dual theme in the strict dialect
    let p = dir.theme(
        "dual.xml",
        6,
        r#"<view name="basic"/><view name="menu"><menuText name="menutext"/></view><customView name="x"/>"#,
    );
    let t = load(&p, DialectSetting::Auto);
    assert!(!t.is_batocera());
    assert!(!t.has_view("menu"));

    // the dialect found for a root file is remembered
    let p = dir.theme("inc2.xml", 6, "<include>./missing.xml</include>");
    assert!(load(&p, DialectSetting::Auto).is_batocera());
    assert!(BATOCERA_ROOTS.with(|r| r.borrow().contains(&p)));
    super::super::clear_dialect_cache();
    assert!(BATOCERA_ROOTS.with(|r| r.borrow().is_empty()));
}

/// A theme laid out like a Batocera theme whose Batocera parts ES only
/// ignores (synthetic: the constructs of the NeoGeo theme, whose license
/// forbids sharing it): system folders whose `theme.xml` (format version 4)
/// includes a common file of format version 7, which includes a file
/// theming the `menu` view, and `$system` theme music in the system view.
/// (NeoGeo's system files also give their `video` extras a `path`, a
/// property ES rejects, which `auto` already detects everywhere: left out
/// here, so that only constructs ES ignores remain.)
fn neogeo_like(dir: &Dir) -> String {
    dir.write(
        "neo.xml",
        r#"<theme>
    <formatVersion>7</formatVersion>
    <include>./settings.xml</include>
    <view name="system">
        <text name="systemInfo"><fontSize>0.055</fontSize></text>
    </view>
    <view name="system">
        <sound name="bgsound">
            <path>./art/sounds/$system.mp3</path>
        </sound>
    </view>
    <view name="video">
        <textlist name="gamelist"><selectorColor>d10000</selectorColor></textlist>
    </view>
</theme>"#,
    );
    dir.write(
        "settings.xml",
        r#"<theme>
    <formatVersion>7</formatVersion>
    <view name="menu">
        <menuText name="menutext"><fontSize>0.035</fontSize><color>AEB5B5</color></menuText>
        <menuTextSmall name="menutextsmall"><forceUppercase>1</forceUppercase><color>deec00</color></menuTextSmall>
        <menuBackground name="menubg"><color>343434dd</color></menuBackground>
    </view>
</theme>"#,
    );
    dir.write("art/sounds/snes.mp3", "x");
    dir.theme(
        "snes/theme.xml",
        4,
        r#"<include>./../neo.xml</include>
        <view name="system"><image name="logo"><path>./logo.png</path></image></view>"#,
    )
}

#[test]
fn mister_mode_detects_dual_batocera_themes() {
    let _lock = crate::core::test_lock::lock();
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();

    // the NeoGeo-like theme: ES's parse with `auto` (ES ignores all its
    // Batocera parts), Batocera's in MiSTer mode
    let p = neogeo_like(&dir);
    let es = load(&p, DialectSetting::Auto);
    assert!(!es.is_batocera());
    assert!(!es.has_view("menu"));
    assert_eq!(
        es.get_element("system", "bgsound", "sound")
            .unwrap()
            .get_string("path"),
        // ES quirk: relative to the include's path as written
        format!("{}/snes/../art/sounds/$system.mp3", dir.path)
    );
    super::super::clear_dialect_cache();
    let t = load(&p, DialectSetting::AutoAny);
    assert!(t.is_batocera());
    let music = t
        .get_element("system", "bgsound", "sound")
        .unwrap()
        .get_string("path");
    assert!(music.ends_with("/art/sounds/snes.mp3"), "{music}");
    let m = MenuTheme::from_theme(&t, "");
    assert_eq!(m.text_small.color, 0xDEEC00FF);
    // remembered: the other systems sharing the file skip the strict parse
    assert!(BATOCERA_ROOTS.with(|r| r.borrow().contains(&p)));
    super::super::clear_dialect_cache();

    // each signal ES ignores, alone: `retropie` with `auto`, `batocera` in
    // MiSTer mode
    dir.theme("v7.xml", 7, "");
    dir.theme("plain.xml", 4, "");
    for (name, body) in [
        ("inc7.xml", "<include>./v7.xml</include>"),
        ("menu.xml", r#"<view name="basic, menu"/>"#),
        ("screen.xml", r#"<view name="screen"/>"#),
        ("splash.xml", r#"<view name="splash"/>"#),
        ("gc.xml", r#"<view name="gamecarousel"/>"#),
        (
            "custom.xml",
            r#"<customView name="Boxes" inherits="basic"/>"#,
        ),
        (
            "subset.xml",
            r#"<subset name="colorset"><include name="dark">./plain.xml</include></subset>"#,
        ),
        (
            "feature.xml",
            r#"<feature supported="gamecarousel"><view name="basic"/></feature>"#,
        ),
        (
            "manufacturer.xml",
            r#"<feature supported="manufacturer"><view name="basic"/></feature>"#,
        ),
        (
            "var.xml",
            r#"<variables><variable name="c" value="FFFFFF"/></variables>"#,
        ),
        (
            "global.xml",
            r#"<view name="basic"><text name="t"><text>${global.help}</text></text></view>"#,
        ),
        (
            "screenvar.xml",
            r#"<variables><w>${screen.width}</w></variables>"#,
        ),
        (
            "sysvar.xml",
            r#"<view name="system"><text name="t"><text>${system.manufacturer}</text></text></view>"#,
        ),
        (
            "lang.xml",
            r#"<view name="system"><image name="logo"><path>./${lang}/logo.png</path></image></view>"#,
        ),
        (
            "dollar.xml",
            r#"<view name="system"><image name="logo"><path>./$system/logo.png</path></image></view>"#,
        ),
        (
            "country.xml",
            r#"<view name="basic"><image name="flag"><path>./flags/$country.png</path></image></view>"#,
        ),
        (
            "bgsound.xml",
            r#"<view name="system"><sound name="bgsound"><path>./a.mp3</path></sound></view>"#,
        ),
        (
            "dirsound.xml",
            r#"<view name="system"><sound name="directory"><path>./music</path></sound></view>"#,
        ),
    ] {
        let p = dir.theme(name, 4, body);
        assert!(!load(&p, DialectSetting::Auto).is_batocera(), "{name}");
        assert!(load(&p, DialectSetting::AutoAny).is_batocera(), "{name}");
        // forced strict: ES's parse
        assert!(!load(&p, DialectSetting::RetroPie).is_batocera(), "{name}");
        super::super::clear_dialect_cache();
    }

    // a pure ES theme stays ES's in MiSTer mode: ES's variables, an
    // undefined one, ES's sounds, a view and a feature nobody knows
    let p = dir.theme(
        "es.xml",
        4,
        r#"<variables><logo>./art/${system.theme}.svg</logo></variables>
        <include>./plain.xml</include>
        <view name="system"><image name="logo"><path>${logo}</path></image></view>
        <view name="basic, detailed">
            <text name="t"><text>${system.name} ${system.fullName} ${undefined} $5</text></text>
            <sound name="launch"><path>./launch.wav</path></sound>
            <sound name="back, menuOpen"><path>./back.wav</path></sound>
        </view>
        <view name="nonexistent"><text name="x"/></view>
        <feature supported="nope"><view name="basic"/></feature>
        <feature supported="carousel"><view name="system"/></feature>"#,
    );
    let t = load(&p, DialectSetting::AutoAny);
    assert!(!t.is_batocera());
    assert_eq!(
        t.get_element("system", "logo", "image")
            .unwrap()
            .get_string("path"),
        format!("{}/art/snes.svg", dir.path)
    );
    assert_eq!(
        text(&t, "basic", "t"),
        "snes Full snes  $5",
        "ES's parse, unchanged"
    );
    assert!(BATOCERA_ROOTS.with(|r| r.borrow().is_empty()));

    // the constructs `auto` already detects are detected in MiSTer mode too
    let p = dir.theme("attr.xml", 4, r#"<view name="basic" ifArch="mister"/>"#);
    assert!(load(&p, DialectSetting::AutoAny).is_batocera());
    let p = dir.theme("inc-missing.xml", 4, "<include>./missing.xml</include>");
    assert!(load(&p, DialectSetting::AutoAny).is_batocera());
    super::super::clear_dialect_cache();
}

#[test]
fn environment_forces_the_dialect() {
    let dir = Dir::new();
    let p = dir.theme("v7.xml", 7, r#"<view name="basic"><text name="t"/></view>"#);
    {
        let _env = EnvGuard::new(ThemeEnvironment {
            dialect: DialectSetting::RetroPie,
            ..Default::default()
        });
        let mut t = ThemeData::new();
        t.load_file(&sys("snes"), &p).unwrap();
        assert!(!t.is_batocera());
    }
    let mut t = ThemeData::new();
    t.load_file(&sys("snes"), &p).unwrap();
    assert!(t.is_batocera());
}

#[test]
fn a_system_theme_found_batocera_is_parsed_with_its_variables_only() {
    let _env = EnvGuard::new(ThemeEnvironment {
        dialect: DialectSetting::Auto,
        ..env_with(&[])
    });
    let dir = Dir::new();
    let calls = std::cell::Cell::new(0);
    let add = |map: &mut BTreeMap<String, String>| {
        calls.set(calls.get() + 1);
        map.insert("system.cheevos".to_owned(), "true".to_owned());
    };
    // a formatVersion 6 theme the `auto` dialect finds to be Batocera's
    // (an `if` attribute): its conditions read the system's Batocera
    // variables in the only Batocera parse
    let p = dir.theme(
        "b.xml",
        6,
        r#"<view name="basic"><text name="t" if="${system.cheevos}"/></view>"#,
    );
    let mut t = ThemeData::new();
    t.load_system_file(&sys("snes"), &add, &p).unwrap();
    assert!(t.is_batocera());
    assert!(t.get_element("basic", "t", "text").is_some());
    assert_eq!(calls.get(), 1);
    // known now: parsed once, with them
    let mut t = ThemeData::new();
    t.load_system_file(&sys("nes"), &add, &p).unwrap();
    assert!(t.get_element("basic", "t", "text").is_some());
    assert_eq!(calls.get(), 2);
    super::super::clear_dialect_cache();

    // a RetroPie theme never computes them
    let p = dir.theme("r.xml", 6, r#"<view name="basic"><text name="t"/></view>"#);
    let mut t = ThemeData::new();
    t.load_system_file(&sys("snes"), &add, &p).unwrap();
    assert!(!t.is_batocera());
    assert_eq!(calls.get(), 2);
}

#[test]
fn retropie_themes_parse_identically_in_both_dialects() {
    // what ES accepts means the same in the batocera dialect (no binding,
    // no filter): same elements, same properties
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    dir.write("art/bg.png", "x");
    let p = dir.theme(
        "t.xml",
        6,
        r#"<resolution>1280 720</resolution>
        <variables><c>FF0000</c></variables>
        <view name="basic, detailed">
            <image name="bg" extra="true"><pos>640 360</pos><path>./art/bg.png</path><color>${c}</color></image>
            <text name="title"><text>${system.fullName}</text><fontSize>72</fontSize><forceUppercase>1</forceUppercase></text>
            <imagegrid name="g"><padding>128 72 256 144</padding></imagegrid>
        </view>"#,
    );
    let r = load(&p, DialectSetting::RetroPie);
    let b = bato(&p);
    for view in ["basic", "detailed"] {
        for elem in ["bg", "title", "g"] {
            assert_eq!(
                r.get_element(view, elem, ""),
                b.get_element(view, elem, ""),
                "{view}.{elem}"
            );
        }
    }
    assert_eq!(text(&b, "basic", "title"), "Full snes");
}

// Variables ---------------------------------------------------------------------

#[test]
fn variables_last_definition_wins() {
    let _env = EnvGuard::new(env_with(&[("ShowClock", "true")]));
    let dir = Dir::new();
    dir.theme(
        "inc.xml",
        7,
        r#"<variables><color>FF0000</color><fromInc>yes</fromInc></variables>"#,
    );
    let p = dir.theme(
        "t.xml",
        7,
        r#"<variables>
            <a>first</a><a>second</a>
            <system.name>override</system.name>
            <empty></empty>
            <ref>[${undefinedVar}]</ref>
            <undefinedVar>now</undefinedVar>
            <color>00FF00</color>
            <variable name="viaAttr" value="${a}!"/>
            <lang1>${lang}-${global.language}-${region}</lang1>
            <variable name="lang2" value="${lang}-${global.language}-${region}"/>
            <screen>${screen.width}x${screen.height} ${screen.ratio} ${screen.vertical}</screen>
            <arch>${global.architecture}</arch>
            <setting>${settings.ShowClock}/${settings.Nope}</setting>
        </variables>
        <variables if="0"><a>filtered</a></variables>
        <include>./inc.xml</include>
        <view name="basic"><text name="t"><text>${color} ${fromInc} ${themePath}</text></text></view>"#,
    );
    let t = bato(&p);
    assert_eq!(t.get_variable("a"), "second");
    // a theme variable wins over a system / built-in one
    assert_eq!(t.get_variable("system.name"), "override");
    // an empty value is defined
    assert!(t.variables.contains_key("empty"));
    // an undefined reference defines nothing
    assert_eq!(t.get_variable("ref"), "[]");
    assert_eq!(t.get_variable("undefinedVar"), "now");
    assert_eq!(t.get_variable("viaAttr"), "second!");
    // Batocera quirk kept: a value with `${` is an expression, and these
    // strings subtract to 0
    assert_eq!(t.get_variable("lang1"), "0.000000");
    assert_eq!(t.get_variable("lang2"), "en-en-eu");
    assert_eq!(t.get_variable("screen"), "640x360 16/9 false");
    assert_eq!(t.get_variable("arch"), "mister");
    assert_eq!(t.get_variable("setting"), "true/");
    // the included file's variables win (parsed later)
    assert_eq!(t.get_variable("color"), "FF0000");
    // ... but the element was parsed in document order (v7), after them
    assert_eq!(text(&t, "basic", "t"), format!("FF0000 yes {}", dir.path));
    // built-ins are resolved on demand, not stored
    assert!(!t.variables.contains_key("lang"));
    assert_eq!(t.get_variable_with_builtins("lang").as_deref(), Some("en"));
    assert_eq!(t.get_variable_with_builtins("nope"), None);
}

#[test]
fn expression_variables() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<variables>
            <n>5</n>
            <flag>true</flag>
            <sum>${screen.width} / 2</sum>
            <twice>${sum} * 2</twice>
            <concat>${n} + 1</concat>
            <cmp>${screen.width} > 600</cmp>
            <boolCopy>${flag}</boolCopy>
            <str>${screen.width} > 600 ? 'wide' : 'narrow'</str>
            <path>${themePath}/art</path>
            <notExpr>a=b</notExpr>
            <undef>${nope} + 1</undef>
        </variables>"#,
    );
    let t = bato(&p);
    assert_eq!(t.get_variable("sum"), "320.000000");
    // numbers computed by expressions stay numbers
    assert_eq!(t.get_variable("twice"), "640.000000");
    // a text variable is a string: + concatenates
    assert_eq!(t.get_variable("concat"), "51");
    assert_eq!(t.get_variable("cmp"), "1.000000");
    // Batocera quirk kept: a copied boolean becomes a number
    assert_eq!(t.get_variable("boolCopy"), "1.000000");
    assert_eq!(t.get_variable("str"), "wide");
    // not an expression: substitution only
    assert_eq!(t.get_variable("path"), format!("{}/art", dir.path));
    assert_eq!(t.get_variable("notExpr"), "a=b");
    assert_eq!(t.get_variable("undef"), " + 1");
}

#[test]
fn variables_cannot_double_into_gigabytes() {
    // Batocera bug fixed: `${v}${v}` (or `${v}+${v}`) doubled the variable
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let mut vars = String::from("<v0>abcdefgh</v0><e0>abcdefgh</e0>");
    for i in 1..=30 {
        vars += &format!("<v{i}>x${{v{}}}${{v{}}}</v{i}>", i - 1, i - 1);
        vars += &format!("<e{i}>${{e{}}}+${{e{}}}</e{i}>", i - 1, i - 1);
    }
    let p = dir.theme(
        "t.xml",
        7,
        &format!(
            "<variables>{vars}</variables><view name=\"basic\">\
             <text name=\"t\"><text>${{v30}}${{e30}}</text></text></view>"
        ),
    );
    let t = bato(&p);
    assert!(t.variables.values().all(|v| v.len() <= MAX_VARIABLE_SIZE));
    assert!(t.get_variable("v12").len() > MAX_VARIABLE_SIZE / 2);
    assert!(text(&t, "basic", "t").len() <= MAX_VARIABLE_SIZE);
}

#[test]
fn include_fan_out_is_bounded() {
    // Batocera bug fixed: every include was followed (2^n visits)
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    for i in 0..11 {
        let next = format!("<include>./f{}.xml</include>", i + 1);
        dir.theme(&format!("f{i}.xml"), 7, &next.repeat(2));
    }
    dir.theme(
        "f11.xml",
        7,
        r#"<view name="basic"><text name="t"><text>leaf</text></text></view>"#,
    );
    // 2^12 - 1 includes: the first MAX_INCLUDES are followed
    let t = bato(&dir.theme("t.xml", 7, "<include>./f0.xml</include>"));
    assert!(t.includes > MAX_INCLUDES);
    assert!(t.includes < (1 << 12) - 1);
    assert_eq!(text(&t, "basic", "t"), "leaf");
}

#[test]
fn element_nesting_is_bounded() {
    // Batocera bug fixed: nested elements recursed without limit
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let depth = MAX_ELEMENT_DEPTH + 8;
    let nested = (0..=depth)
        .map(|i| format!("<container name=\"c{i}\">"))
        .collect::<String>()
        + &"</container>".repeat(depth + 1);
    let t = bato(&dir.theme("t.xml", 7, &format!("<view name=\"basic\">{nested}</view>")));
    let mut element = t.get_element("basic", "c0", "container").unwrap();
    let mut levels = 0;
    while let Some((_, child)) = element.children().first() {
        element = child;
        levels += 1;
    }
    assert_eq!(levels, MAX_ELEMENT_DEPTH);
}

// Filters -------------------------------------------------------------------------

#[test]
fn filter_attributes() {
    let _env = EnvGuard::new(ThemeEnvironment {
        language: "fr_FR".to_owned(),
        region: "us".to_owned(),
        show_help_prompts: false,
        small_screen: false,
        ..env_with(&[])
    });
    let dir = Dir::new();
    let mut sysmap = sys("snes");
    sysmap.insert("system.cheevos".to_owned(), "true".to_owned());
    let p = dir.theme(
        "t.xml",
        7,
        r#"<view name="basic">
            <text name="ifTrue" if="${screen.width} == 640"/>
            <text name="ifFalse" if="${screen.width} &lt; 100"/>
            <text name="ifInvalid" if="nope +"/>
            <text name="ifBraces" if="{screen.ratio} == '16/9' &amp;&amp; {system.cheevos}"/>
            <text name="ifBracesFalse" if="{system.name} == 'nes'"/>
            <text name="ifBracesMissing" if="{system.nope}"/>
            <text name="arch" ifArch="rpi4,MiSTer"/>
            <text name="archSpace" ifArch="rpi4, mister"/>
            <text name="archNo" ifArch="rpi4|x86_64"/>
            <text name="notArch" ifNotArch="x86_64"/>
            <text name="notArchNo" ifNotArch="mister"/>
            <text name="tiny" tinyScreen="true"/>
            <text name="notTiny" tinyScreen="false"/>
            <text name="tinyOther" tinyScreen="yes"/>
            <text name="vertical" verticalScreen="true"/>
            <text name="help" ifHelpPrompts="true"/>
            <text name="noHelp" ifHelpPrompts="false"/>
            <text name="cheevos" ifCheevos="true"/>
            <text name="langShort" lang="de, FR"/>
            <text name="langFull" lang="fr_fr"/>
            <text name="langNo" lang="de"/>
            <text name="langDefault" lang="default"/>
            <text name="regionUs" region="eu us"/>
            <text name="regionJp" region="jp"/>
            <text name="t"><text>a</text><text lang="fr">b</text><text lang="de">c</text></text>
        </view>"#,
    );
    let mut t = ThemeData::new();
    t.load_file_with(&sysmap, &p, DialectSetting::Batocera)
        .unwrap();
    let has = |e: &str| t.get_element("basic", e, "").is_some();
    for kept in [
        "ifTrue",
        // Batocera's `{name}` is a variable too (`MathExpr::toRPN`)
        "ifBraces",
        "arch",
        "notArch",
        "notTiny",
        "tinyOther",
        "noHelp",
        "cheevos",
        "langShort",
        "langFull",
        "langDefault",
        "regionUs",
    ] {
        assert!(has(kept), "{kept} kept");
    }
    for dropped in [
        "ifFalse",
        "ifInvalid",
        "ifBracesFalse",
        "ifBracesMissing",
        "archNo",
        "archSpace",
        "notArchNo",
        "tiny",
        "vertical",
        "help",
        "langNo",
        "regionJp",
    ] {
        assert!(!has(dropped), "{dropped} dropped");
    }
    // filters apply to property nodes too
    assert_eq!(text(&t, "basic", "t"), "b");
    // region filters register the region subset (Batocera quirk kept)
    let regions: Vec<&str> = t
        .subsets()
        .iter()
        .filter(|s| s.subset == "region")
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(regions, ["eu us", "jp"]);
}

#[test]
fn empty_arch_and_small_screen() {
    let _env = EnvGuard::new(ThemeEnvironment {
        arch: String::new(),
        small_screen: true,
        ..env_with(&[])
    });
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<view name="basic"><text name="a" ifArch="rpi4"/><text name="b" tinyScreen="true"/></view>"#,
    );
    let t = bato(&p);
    // an unknown architecture passes every ifArch
    assert!(t.get_element("basic", "a", "").is_some());
    assert!(t.get_element("basic", "b", "").is_some());
}

// Subsets -----------------------------------------------------------------------

fn subset_theme(dir: &Dir) -> String {
    for (name, color) in [("dark", "000000"), ("light", "FFFFFF"), ("blue", "0000FF")] {
        dir.theme(
            &format!("colors/{name}.xml"),
            7,
            &format!("<variables><bg>{color}</bg></variables>"),
        );
    }
    dir.theme(
        "colors/other.xml",
        7,
        "<variables><other>1</other></variables>",
    );
    dir.theme(
        "sv/h.xml",
        7,
        r#"<view name="system"><text name="layout"><text>h</text></text></view>"#,
    );
    dir.theme(
        "sv/v.xml",
        7,
        r#"<view name="system"><text name="layout"><text>v</text></text></view>"#,
    );
    dir.theme(
        "t.xml",
        7,
        r#"<include subset="colorset" name="dark" displayName="Dark" subSetDisplayName="Colors">./colors/dark.xml</include>
        <include subset="colorset" name="light">./colors/light.xml</include>
        <subset name="systemview" displayName="System view" appliesTo="system">
            <include name="horizontal" displayName="Horizontal">./sv/h.xml</include>
            <include name="vertical" ifArch="x86_64">./sv/v.xml</include>
            <include name="vertical2">./sv/v.xml</include>
        </subset>
        <subset name="opts" appliesTo="basic, detailed">
            <include name="one">./colors/other.xml</include>
        </subset>
        <view name="basic">
            <text name="t"><text>${bg} ${subset.colorset} ${subset.systemview}</text></text>
            <text name="onlyVertical" ifSubset="systemview:vertical|vertical2"/>
            <text name="onlyHorizontal" ifSubset="systemview : horizontal, colorset:dark|light"/>
            <text name="unknownSubset" ifSubset="nosuch:x"/>
        </view>"#,
    )
}

#[test]
fn subsets_default_to_their_first_entry() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let t = bato(&subset_theme(&dir));
    assert_eq!(text(&t, "basic", "t"), "000000 dark horizontal");
    assert_eq!(text(&t, "system", "layout"), "h");
    let has = |e: &str| t.get_element("basic", e, "").is_some();
    assert!(!has("onlyVertical"));
    assert!(has("onlyHorizontal"));
    // an unknown selection passes the whole attribute
    assert!(has("unknownSubset"));

    let s = t.subsets();
    assert_eq!(s.len(), 5);
    assert_eq!(
        s[0],
        Subset {
            subset: "colorset".to_owned(),
            name: "dark".to_owned(),
            display_name: "Dark".to_owned(),
            applies_to: vec![],
            sub_set_display_name: "Colors".to_owned(),
        }
    );
    assert_eq!(s[1].display_name, "light");
    assert_eq!(s[2].sub_set_display_name, "System view");
    assert_eq!(s[2].applies_to, ["system"]);
    // the filtered include is not registered
    assert_eq!(s[3].name, "vertical2");
    assert_eq!(s[4].applies_to, ["basic", "detailed"]);
    assert!(t.has_subsets());
    assert_eq!(t.get_sub_set_names(""), ["colorset", "systemview", "opts"]);
    assert_eq!(t.get_sub_set_names("detailed"), ["opts"]);
    assert_eq!(t.get_default_sub_set_value("systemview"), "horizontal");
    assert_eq!(ThemeData::get_sub_set(s, "colorset").len(), 2);
}

#[test]
fn subsets_follow_the_settings() {
    let _env = EnvGuard::new(env_with(&[
        ("ThemeColorSet", "light"),
        ("ThemeSystemView", "vertical2"),
        ("subset.opts", "nothing"),
    ]));
    let dir = Dir::new();
    let t = bato(&subset_theme(&dir));
    assert_eq!(text(&t, "basic", "t"), "FFFFFF light vertical2");
    assert_eq!(text(&t, "system", "layout"), "v");
    assert!(t.get_element("basic", "onlyVertical", "").is_some());
    assert!(t.get_element("basic", "onlyHorizontal", "").is_none());

    // the per-system setting wins
    let _env = EnvGuard::new(env_with(&[
        ("ThemeColorSet", "light"),
        ("subset.snes.colorset", "dark"),
    ]));
    let t = bato(&format!("{}/t.xml", dir.path));
    assert_eq!(text(&t, "basic", "t"), "000000 dark horizontal");
}

// Includes --------------------------------------------------------------------------

#[test]
fn includes_are_optional_and_system_aware() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    dir.theme(
        "layouts/default.xml",
        6,
        r#"<view name="basic"><text name="layout"><text>default</text></text></view>"#,
    );
    dir.theme(
        "layouts/gw.xml",
        6,
        r#"<view name="basic"><text name="alias"><text>gw</text></text></view>"#,
    );
    dir.write("bad.xml", "<theme><view></theme>");
    dir.write("notheme.xml", "<other/>");
    let p = dir.theme(
        "t.xml",
        6,
        r#"<include>./missing.xml</include>
        <include>./layouts/${system.theme}.xml</include>
        <include>./layouts/$system.xml</include>
        <include>./bad.xml</include>
        <include>./notheme.xml</include>
        <include></include>
        <view name="basic"><text name="t"><text>${system.theme}</text></text></view>"#,
    );
    let t = bato(&p);
    // `$system` fell back to `default`, and the theme folder with it
    assert_eq!(text(&t, "basic", "layout"), "default");
    assert_eq!(t.system_theme_folder(), "default");
    assert_eq!(text(&t, "basic", "t"), "snes");

    // folder aliases: gameandwatch uses gw
    let mut t = ThemeData::new();
    t.load_file_with(&sys("gameandwatch"), &p, DialectSetting::Batocera)
        .unwrap();
    assert_eq!(text(&t, "basic", "alias"), "gw");
    assert_eq!(t.system_theme_folder(), "gameandwatch");
}

#[test]
fn version_7_parses_in_document_order() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let body = r#"<feature supported="carousel"><view name="basic"><text name="t"><text>feature</text></text></view></feature>
        <view name="basic"><text name="t"><text>view</text></text></view>"#;
    // version 6: features after views
    let t = bato(&dir.theme("v6.xml", 6, body));
    assert_eq!(text(&t, "basic", "t"), "feature");
    // version 7: document order
    let t = bato(&dir.theme("v7.xml", 7, body));
    assert_eq!(text(&t, "basic", "t"), "view");

    // features: unsupported skipped, `manufacturer` needs the variable
    let t = bato(&dir.theme(
        "f.xml",
        7,
        r#"<feature supported="manufacturer"><view name="basic"><text name="m"/></view></feature>
        <feature supported="nope"><view name="basic"><text name="n"/></view></feature>
        <feature supported="gamecarousel"><view name="gamecarousel"><gamecarousel name="c"/></view></feature>
        <feature><view name="basic"><text name="o"/></view></feature>"#,
    ));
    assert!(t.get_element("basic", "m", "").is_none());
    assert!(t.get_element("basic", "n", "").is_none());
    assert!(t.get_element("basic", "o", "").is_none());
    assert!(t.get_element("gamecarousel", "c", "gamecarousel").is_some());
}

// Views ---------------------------------------------------------------------------

/// The control center's card has a view, not offered for the game lists.
#[cfg(not(feature = "mister-system"))]
#[test]
fn the_control_center_view() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let t = bato(&dir.theme(
        "f.xml",
        7,
        r#"<view name="basic"><text name="t"/></view>
        <view name="controlcenter"><container name="card"><size>0.5 0.9</size></container></view>"#,
    ));
    let card = t.get_element("controlcenter", "card", "container");
    assert!(card.is_some_and(|e| e.has("size")));
    let views = t.get_views_of_theme();
    assert_eq!(views, [("basic", "basic")]);
}

#[test]
fn custom_views_and_view_attributes() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.write(
        "t.xml",
        r#"<theme defaultView="Boxes" defaultTransition="fade &amp; slide">
        <formatVersion>7</formatVersion>
        <view name="basic"><text name="t"/></view>
        <view name="grid" extraTransition="slide" extraTransitionSpeed="300" extraTransitionDirection="vertical">
            <imagegrid name="gamegrid"><autoLayout>4 2</autoLayout></imagegrid>
            <text name="title"><text>grid</text></text>
        </view>
        <customView name="Boxes" inherits="grid" displayName="Big boxes">
            <imagegrid name="gamegrid"><autoLayout>5 3</autoLayout></imagegrid>
        </customView>
        <customView name="Small" inherits="Boxes"/>
        <customView name="Loop" inherits="Loop"/>
        <customView name="Plain"><text name="x"/></customView>
        <view name="grid"><text name="title"><text>patched</text></text></view>
        <customView name="basic, Boxes, nosuch"><text name="help"><text>all</text></text></customView>
        <view name="menu"><menuText name="menutext"/></view>
        </theme>"#,
    );
    let t = bato(&p);
    assert_eq!(t.default_view(), "Boxes");
    assert_eq!(t.default_transition(), "fade & slide");

    let grid = t.view_info("grid").unwrap();
    assert!(!grid.is_custom);
    assert_eq!(grid.extra_transition, "slide");
    assert_eq!(grid.extra_transition_speed, 300.0);
    assert_eq!(grid.extra_transition_direction, "vertical");

    let boxes = t.view_info("Boxes").unwrap();
    assert!(boxes.is_custom);
    assert_eq!(boxes.display_name, "Big boxes");
    assert_eq!(boxes.base_type, "grid");
    assert_eq!(
        t.get_element("Boxes", "gamegrid", "imagegrid")
            .unwrap()
            .get_vec2("autoLayout"),
        Vec2::new(5.0, 3.0)
    );
    // a later <view name="grid"> patches the custom views based on grid
    assert_eq!(text(&t, "Boxes", "title"), "patched");
    assert_eq!(text(&t, "Small", "title"), "patched");
    // the base type is the root ancestor
    let small = t.view_info("Small").unwrap();
    assert_eq!(small.base_type, "grid");
    assert_eq!(small.base_types, ["Boxes", "grid"]);
    assert!(small.is_of_type("Boxes"));
    assert_eq!(small.display_name, "Small");
    assert!(t.is_custom_view("Loop"));
    assert_eq!(t.get_custom_view_base_type("Plain"), "");
    // several names without inherits patch existing views only
    assert_eq!(text(&t, "basic", "help"), "all");
    assert_eq!(text(&t, "Boxes", "help"), "all");
    assert!(!t.has_view("nosuch"));
    assert!(!t.is_custom_view("basic"));

    assert_eq!(
        t.get_views_of_theme(),
        [
            ("basic", "basic"),
            ("grid", "grid"),
            ("Boxes", "Big boxes"),
            ("Small", "Small"),
            ("Loop", "Loop"),
            ("Plain", "Plain"),
        ]
    );
    assert_eq!(
        t.get_view_display_name("Boxes", str::to_uppercase),
        "Big boxes"
    );
    assert_eq!(t.get_view_display_name("grid", str::to_uppercase), "GRID");
    assert_eq!(t.get_view_display_name("other", str::to_uppercase), "other");
    assert!(t.has_view("menu"));
}

// Elements ------------------------------------------------------------------------

#[test]
fn new_elements_and_properties() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    dir.write("art/a.png", "x");
    dir.write("art/b.png", "x");
    let p = dir.theme(
        "t.xml",
        7,
        r##"<view name="detailed">
            <rectangle name="r"><color>red</color><borderSize>2</borderSize><padding>0.1</padding></rectangle>
            <stackpanel name="sp" orientation="horizontal" reverse="true"><separator>0.5</separator></stackpanel>
            <image name="img" pos="0.5" x="0.25">
                <saturation>2</saturation><roundCorners>0.1</roundCorners><reflexion>0.5 0</reflexion>
                <color>#112233</color><padding>1 2</padding><minSize>0.2 0.3</minSize>
                <path>./art/missing.png</path><path>./art/a.png</path><path>./art/missing2.png</path>
                <default>./art/b.png</default><default>none</default>
            </image>
            <text name="txt"><glowColor>rebeccapurple</glowColor><glowSize>3</glowSize><multiLine>auto</multiLine>
                <fontSize>0.05</fontSize><text>hi</text><unknownProp>1</unknownProp></text>
            <imagegrid name="g"><centerSelection>partial</centerSelection><animate>false</animate></imagegrid>
            <clock name="clk"><fontSize>0.03</fontSize></clock>
            <webimage name="web"><path>https://x/y.png</path><maxSize>0.1 0.1</maxSize></webimage>
            <image name="noext"/>
            <nosuchtype name="z"/>
            <text><text>no name</text></text>
        </view>
        <view name="screen"><controllerActivity name="controllerActivity"><itemSpacing>0.01</itemSpacing></controllerActivity></view>
        <view name="splash"><splash name="splash"><backgroundColor>black</backgroundColor></splash></view>"##,
    );
    let t = bato(&p);

    let r = t.get_element("detailed", "r", "rectangle").unwrap();
    assert_eq!(r.get_uint("color"), 0xFF0000FF);
    assert_eq!(r.get_float("borderSize"), 2.0);
    assert_eq!(r.get_vec4("padding"), Vec4::new(0.1, 0.1, 0.1, 0.1));
    // rectangles and stack panels are extras without extra="true"
    assert_eq!(r.extra_mode(), ExtraMode::Normal);
    assert!(r.extra);

    let sp = t.get_element("detailed", "sp", "stackpanel").unwrap();
    // properties written as attributes
    assert_eq!(sp.get_string("orientation"), "horizontal");
    assert!(sp.get_bool("reverse"));
    assert_eq!(sp.get_float("separator"), 0.5);

    let img = t.get_element("detailed", "img", "image").unwrap();
    assert_eq!(img.get_vec2("pos"), Vec2::new(0.5, 0.5)); // one number: both
    assert_eq!(img.get_float("x"), 0.25);
    assert_eq!(img.get_float("saturation"), 2.0);
    assert_eq!(img.get_vec2("reflexion"), Vec2::new(0.5, 0.0));
    // Batocera bug fixed: #RRGGBB has alpha FF
    assert_eq!(img.get_uint("color"), 0x112233FF);
    assert_eq!(img.get_vec4("padding"), Vec4::new(1.0, 2.0, 1.0, 2.0));
    assert_eq!(img.get_vec2("minSize"), Vec2::new(0.2, 0.3));
    // the last existing path wins; `none` removes
    assert_eq!(img.get_string("path"), format!("{}/art/a.png", dir.path));
    assert!(!img.has("default"));
    assert_eq!(img.extra_mode(), ExtraMode::None);

    let txt = t.get_element("detailed", "txt", "text").unwrap();
    assert_eq!(txt.get_uint("glowColor"), 0x663399FF);
    assert_eq!(txt.get_float("glowSize"), 3.0);
    assert_eq!(txt.get_string("multiLine"), "auto");
    assert!(!txt.has("unknownProp"));

    let g = t.get_element("detailed", "g", "imagegrid").unwrap();
    assert!(!g.get_bool("centerSelection"));
    assert_eq!(g.get_string("centerSelection"), "partial");
    assert!(!g.get_bool("animate"));

    let clk = t.get_element("detailed", "clk", "clock").unwrap();
    assert_eq!(clk.get_float("fontSize"), 0.03); // base class text
    assert_eq!(clk.extra_mode(), ExtraMode::Normal);
    let web = t.get_element("detailed", "web", "webimage").unwrap();
    assert_eq!(web.get_string("path"), "https://x/y.png");
    assert_eq!(web.get_vec2("maxSize"), Vec2::new(0.1, 0.1));

    assert!(t.get_element("detailed", "z", "").is_none());
    assert_eq!(t.get_element_names("detailed", "image"), ["img", "noext"]);
    assert!(
        t.get_element("screen", "controllerActivity", "controllerActivity")
            .is_some()
    );
    assert_eq!(
        t.get_element("splash", "splash", "splash")
            .unwrap()
            .get_uint("backgroundColor"),
        0x000000FF
    );
}

#[test]
fn extra_import_control_and_children() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<view name="system">
            <image name="logo" extra="static"><pos>0.1 0.2</pos><color>FF0000</color>
                <storyboard event="activate"><animation property="opacity" to="1"/></storyboard></image>
            <image name="copy" importProperties="LOGO"><size>0.5 0.5</size></image>
            <text name="md_title" extra="true"><text>a</text></text>
        </view>
        <view name="system">
            <image name="logo"><size>1 1</size></image>
            <text name="md_title" extra="false"/>
            <control name="logo, copy"><opacity>0.5</opacity><color>00FF00</color></control>
            <container name="box">
                <image name="child"><path>{game:image}</path></image>
                <text><text>unnamed child</text></text>
                <rectangle name="r" extra="false"/>
            </container>
            <text name="outer"><text><pos>0.1 0.1</pos><text>inner</text></text></text>
            <textlist name="list"><itemTemplate><text name="label"><text>{grid:label}</text></text><opacity>0.5</opacity></itemTemplate></textlist>
            <imagegrid name="grid"><groupBy>genre</groupBy><groupHeight>0.05</groupHeight><groupBands>true</groupBands>
                <groupTemplate><text name="title"><text>{group:name}</text></text></groupTemplate></imagegrid>
            <textlist name="other"><groupBy>{game:genre}</groupBy><groupTemplate><text name="title"/></groupTemplate></textlist>
            <carousel name="none"><groupTemplate><text name="title"/></groupTemplate></carousel>
        </view>"#,
    );
    let t = bato(&p);

    let logo = t.get_element("system", "logo", "image").unwrap();
    // `extra` is only changed when the attribute is present
    assert_eq!(logo.extra_mode(), ExtraMode::Static);
    assert!(logo.extra);
    assert_eq!(logo.get_vec2("size"), Vec2::new(1.0, 1.0));
    // a <control> keeps the element's type and uses its properties
    assert_eq!(logo.r#type, "image");
    assert_eq!(logo.get_float("opacity"), 0.5);
    assert_eq!(logo.get_uint("color"), 0x00FF00FF);
    assert!(logo.storyboard("activate").is_some());

    let copy = t.get_element("system", "copy", "image").unwrap();
    assert_eq!(copy.get_vec2("pos"), Vec2::new(0.1, 0.2));
    assert_eq!(copy.get_vec2("size"), Vec2::new(0.5, 0.5));
    assert!(copy.storyboard("activate").is_some());
    assert_eq!(copy.extra_mode(), ExtraMode::None);

    // extra="false" on a redefinition does not reset it
    let title = t.get_element("system", "md_title", "text").unwrap();
    assert_eq!(title.extra_mode(), ExtraMode::Normal);

    let bx = t.get_element("system", "box", "container").unwrap();
    assert_eq!(bx.extra_mode(), ExtraMode::Normal);
    let children = bx.children();
    assert_eq!(children.len(), 3);
    assert_eq!(children[0].0, "child");
    assert_eq!(children[0].1.r#type, "image");
    assert_eq!(children[0].1.extra_mode(), ExtraMode::Normal);
    let binding = children[0].1.binding("path").unwrap();
    assert_eq!(binding.source(), "{game:image}");
    assert!(binding.is_single());
    assert_eq!(children[0].1.get_string("path"), "{game:image}");
    assert_eq!(children[1].0, "text");
    assert_eq!(children[1].1.get_string("text"), "unnamed child");
    // a child's own `extra` attribute: "false" leaves it an extra
    assert_eq!(children[2].1.extra_mode(), ExtraMode::Normal);

    // <text> with element children inside a text is a child element
    let outer = t.get_element("system", "outer", "text").unwrap();
    assert!(!outer.has("text"));
    assert_eq!(outer.children()[0].1.get_string("text"), "inner");

    let list = t.get_element("system", "list", "textlist").unwrap();
    let template = list.item_template().unwrap();
    assert_eq!(template.extra_mode(), ExtraMode::Template);
    assert_eq!(template.r#type, "itemTemplate");
    assert_eq!(template.get_float("opacity"), 0.5);
    let label = &template.children()[0].1;
    assert_eq!(label.binding("text").unwrap().source(), "{grid:label}");
    assert!(list.group_template().is_none());

    // the groups of an image grid, their header's template
    let grid = t.get_element("system", "grid", "imagegrid").unwrap();
    assert_eq!(grid.get_string("groupBy"), "genre");
    assert_eq!(grid.get_float("groupHeight"), 0.05);
    assert!(grid.get_bool("groupBands"));
    assert!(grid.item_template().is_none());
    let template = grid.group_template().unwrap();
    assert_eq!(template.extra_mode(), ExtraMode::Template);
    let title = &template.children()[0].1;
    assert_eq!(title.binding("text").unwrap().source(), "{group:name}");
    let other = t.get_element("system", "other", "textlist").unwrap();
    assert!(other.group_template().is_some());
    assert_eq!(other.binding("groupBy").unwrap().source(), "{game:genre}");
    // the other lists have no groups
    let none = t.get_element("system", "none", "carousel").unwrap();
    assert!(none.group_template().is_none());
}

#[test]
fn bindings_storyboards_and_shaders() {
    let _lock = crate::core::test_lock::lock();
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    dir.write("blur.glsl", "x");
    dir.write("menu.glsl", "x");
    dir.write("click.wav", "x");
    let p = dir.theme(
        "t.xml",
        7,
        r#"<view name="detailed">
            <text name="t" extra="true">
                <text>{game:name}</text>
                <color>{game:favorite} ? gold : white</color>
                <visible>exists({game:image})</visible>
                <opacity>{game:rating}</opacity>
                <storyboard event="activate" repeat="2"><animation property="opacity" from="0" to="1" duration="200"/><sound path="./click.wav"/></storyboard>
                <storyboard><animation property="pos" to="0.5 0.5"/></storyboard>
                <storyboard event="activate"><animation property="scale" to="2"/></storyboard>
                <storyboard event=""/>
            </text>
            <text name="plain"><text>{game:name}</text></text>
            <text name="plain"><text>plain</text></text>
            <image name="i"><shader><path>./blur.glsl</path><blur>4</blur><amount>{game:rating}</amount></shader></image>
            <image name="j"><shader>./blur.glsl</shader></image>
        </view>
        <view name="menu">
            <menuBackground name="menubg"><color>FF000080</color><fadeShader><path>./menu.glsl</path></fadeShader></menuBackground>
            <menuIcons name="menuicons"><iconSystem>./blur.glsl</iconSystem><iconCustom>./menu.glsl</iconCustom></menuIcons>
        </view>"#,
    );
    let t = bato(&p);

    let e = t.get_element("detailed", "t", "text").unwrap();
    assert!(e.has_bindings());
    // a bound string has no plain value
    assert!(!e.has("text"));
    assert_eq!(e.binding("text").unwrap().source(), "{game:name}");
    assert!(e.binding("color").unwrap().expression().is_some());
    // a bound boolean is also stored as true
    assert!(e.get_bool("visible"));
    assert_eq!(e.bindings().count(), 4);

    let sb = e.storyboard("activate").unwrap();
    assert_eq!(
        sb.repeat, 1,
        "the later storyboard of the event replaced it"
    );
    assert_eq!(sb.animations[0].property, "scale");
    // the empty <storyboard event=""/> deleted the default one
    assert!(e.storyboard("").is_none());
    assert_eq!(e.storyboards().len(), 1);

    // a plain value replaces the binding
    let plain = t.get_element("detailed", "plain", "text").unwrap();
    assert!(plain.binding("text").is_none());
    assert_eq!(plain.get_string("text"), "plain");

    let i = t.get_element("detailed", "i", "image").unwrap();
    let shader = i.shader("shader").unwrap();
    assert_eq!(shader.path, format!("{}/blur.glsl", dir.path));
    assert_eq!(shader.parameters, [("blur".to_owned(), "4".to_owned())]);
    assert_eq!(shader.bindings[0].0, "amount");
    let j = t.get_element("detailed", "j", "image").unwrap();
    assert_eq!(
        j.shader("shader").unwrap().path,
        format!("{}/blur.glsl", dir.path)
    );
    assert!(j.shader("menuShader").is_none());

    let bg = t.get_element("menu", "menubg", "menuBackground").unwrap();
    assert_eq!(
        bg.shader("fadeShader").unwrap().path,
        format!("{}/menu.glsl", dir.path)
    );

    let m = MenuTheme::from_theme(&t, "");
    assert_eq!(m.background.color, 0xFF000080);
    assert_eq!(m.background.center_color, 0xFF000080);
    assert!(m.background.shader.is_some());
    assert_eq!(
        m.get_menu_icon("iconSystem"),
        format!("{}/blur.glsl", dir.path)
    );
    assert_eq!(
        m.get_menu_icon("iconCustom"),
        format!("{}/menu.glsl", dir.path)
    );
    assert_eq!(m.get_menu_icon("iconQuit"), "");
}

#[test]
fn storyboard_values_use_the_property_types() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<variables><to>0.75</to></variables>
        <view name="basic"><image name="i">
            <storyboard event="open" repeatAt="100">
                <animation property="opacity" from="0" to="${to}" mode="easeInOut"/>
                <animation property="color" to="white" enabled="{game:favorite}"/>
            </storyboard>
        </image></view>"#,
    );
    let t = bato(&p);
    let sb = t
        .get_element("basic", "i", "image")
        .unwrap()
        .storyboard("open")
        .unwrap();
    assert_eq!(sb.repeat_at, 100);
    assert_eq!(sb.repeat, 1);
    assert_eq!(sb.animations[0].to, Some(AnimationValue::Float(0.75)));
    assert_eq!(sb.animations[0].easing, Easing::EaseInOut);
    assert_eq!(sb.animations[1].to, Some(AnimationValue::Color(0xFFFFFFFF)));
    assert!(sb.animations[1].enabled_binding.is_some());
}

#[test]
fn path_rules() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    dir.write("root.png", "x");
    dir.write("sub/own.png", "x");
    dir.theme(
        "sub/inc.xml",
        7,
        r#"<view name="system">
            <image name="a"><path>./root.png</path></image>
            <image name="b"><path>./own.png</path></image>
            <image name="c" extra="true"><path>{random:fanart}</path></image>
            <image name="d" extra="true"><path>{random:nope}</path></image>
            <image name="e"><path>{random}</path></image>
            <video name="v" extra="true"><path>{random:image}</path></video>
        </view>"#,
    );
    let p = dir.theme("t.xml", 7, "<include>./sub/inc.xml</include>");
    let t = bato(&p);
    let path = |e: &str| {
        t.get_element("system", e, "")
            .unwrap()
            .get_property("path")
            .map(|p| p.s.clone())
    };
    // missing next to the include: retried next to the root theme file
    assert_eq!(path("a"), Some(format!("{}/root.png", dir.path)));
    assert_eq!(path("b"), Some(format!("{}/sub/own.png", dir.path)));
    // {random...} only in system view extras, images and video {random}
    assert_eq!(path("c").as_deref(), Some("{random:fanart}"));
    assert_eq!(path("d"), None);
    assert_eq!(path("e"), None);
    assert_eq!(path("v"), None);
}

#[test]
fn resolution_applies_to_batocera_themes_too() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<resolution>1280 720</resolution>
        <view name="basic"><rectangle name="r"><pos>640</pos><size>128 72</size><borderSize>2</borderSize></rectangle>
        <text name="t"><fontSize>72</fontSize></text></view>"#,
    );
    let t = bato(&p);
    let r = t.get_element("basic", "r", "rectangle").unwrap();
    assert_eq!(r.get_vec2("pos"), Vec2::new(0.5, 640.0 / 720.0));
    assert_eq!(r.get_vec2("size"), Vec2::new(0.1, 0.1));
    assert_eq!(r.get_float("borderSize"), 2.0);
    assert_eq!(
        t.get_element("basic", "t", "")
            .unwrap()
            .get_float("fontSize"),
        0.1
    );
}

#[test]
fn per_game_files_and_clone() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<variables><v>1</v></variables><view name="detailed"><text name="a" extra="true"/></view><view name="basic"/>"#,
    );
    let game = dir.theme(
        "games/sonic.xml",
        7,
        r#"<view name="detailed"><image name="extra1" extra="true"/><text name="t"><text>${v}</text></text></view>"#,
    );
    let t = bato(&p);
    let mut clone = t.clone_view("detailed");
    assert!(clone.has_view("detailed"));
    assert!(!clone.has_view("basic"));
    assert!(clone.append_file(&game, true));
    assert_eq!(
        clone
            .get_element("detailed", "extra1", "")
            .unwrap()
            .extra_mode(),
        ExtraMode::PerGame
    );
    assert_eq!(
        clone.get_element("detailed", "a", "").unwrap().extra_mode(),
        ExtraMode::Normal
    );
    assert_eq!(text(&clone, "detailed", "t"), "1");
    // appending a file needs a batocera theme
    assert!(!ThemeData::new().append_file(&game, true));
    assert!(!clone.append_file(&format!("{}/missing.xml", dir.path), true));
}

#[test]
fn theme_name_rule_and_menu_defaults() {
    let _lock = crate::core::test_lock::lock();
    let _env = EnvGuard::new(ThemeEnvironment {
        theme_set: "Next-Pixel".to_owned(),
        ..env_with(&[])
    });
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<view name="system"><carousel name="systemcarousel"><defaultTransition>instant</defaultTransition></carousel></view>
        <view name="menu"><menuGroup name="menugroup"><alignment>center</alignment><lineSpacing>3</lineSpacing></menuGroup>
        <menuText name="menutext"><selectorGradientType>horizontal</selectorGradientType><fontSize>0.04</fontSize></menuText>
        <menuTextSmall name="menutextsmall"><color>123456FF</color></menuTextSmall></view>"#,
    );
    let t = bato(&p);
    assert_eq!(
        t.get_element("system", "systemcarousel", "carousel")
            .unwrap()
            .get_string("defaultTransition"),
        "fade & slide"
    );

    let m = MenuTheme::from_theme(&t, "");
    assert!(m.group.visible);
    assert_eq!(m.group.alignment, MenuAlignment::Center);
    assert_eq!(m.group.line_spacing, 3.0);
    assert!(!m.text.selector_gradient_type);
    assert_eq!(m.text.font.as_ref().unwrap().size, Some(0.04));
    // the small text's color also colors the group headers
    assert_eq!(m.text_small.color, 0x123456FF);
    assert_eq!(m.group.color, 0x123456FF);

    // ES's look for a retropie theme and by default
    let r = load(&dir.theme("r.xml", 6, ""), DialectSetting::RetroPie);
    assert_eq!(MenuTheme::from_theme(&r, ""), MenuTheme::default());
    super::super::menu::set_default_theme(Some(Rc::new(t)));
    assert!(super::super::menu::get_menu_theme().group.visible);
    super::super::menu::set_default_theme(None);
    assert_eq!(*super::super::menu::get_menu_theme(), MenuTheme::default());
}

/// Loads Batocera's own carbon theme (not in the repository: it is
/// CC BY-NC-SA) for a few systems, when `BATOCERA_CARBON_DIR` names a
/// checkout of <https://github.com/fabricecaruso/es-theme-carbon>.
#[test]
fn batocera_carbon_smoke() {
    let Ok(dir) = std::env::var("BATOCERA_CARBON_DIR") else {
        return;
    };
    let _lock = crate::core::test_lock::lock();
    let _env = EnvGuard::new(ThemeEnvironment {
        screen_width: 1280,
        screen_height: 720,
        ..env_with(&[])
    });
    let root = format!("{dir}/theme.xml");
    let cache = std::env::var("BATOCERA_CARBON_CACHE")
        .is_ok()
        .then(super::super::FileCacheScope::new);
    for system in [
        "snes",
        "nes",
        "megadrive",
        "psx",
        "gameandwatch",
        "mame",
        "favorites",
        "zzz",
    ] {
        let start = std::time::Instant::now();
        let mut t = ThemeData::new();
        t.load_file(&sys(system), &root)
            .unwrap_or_else(|e| panic!("{system}: {}", e.what()));
        let elapsed = start.elapsed();
        assert!(t.is_batocera());
        let views: Vec<&str> = t.views.iter().map(|(k, _)| k.as_ref()).collect();
        let elements: usize = t.views.iter().map(|(_, v)| v.elements.len()).sum();
        eprintln!(
            "{system}: {elapsed:?}, views {views:?}, {elements} elements, {} subsets, default view {:?}",
            t.subsets().len(),
            t.default_view()
        );
        assert!(t.has_view("system"));
        assert!(t.has_view("menu"));
    }
    drop(cache);
}

#[test]
fn file_cache_scope_shares_parsed_files() {
    // a scope shares the theme set listing with every thread
    let _lock = crate::core::test_lock::lock();
    let dir = Dir::new();
    let inc = dir.theme(
        "inc.xml",
        6,
        r#"<view name="basic"><text name="t"><text>one</text></text></view>"#,
    );
    let a = dir.theme("a.xml", 6, "<include>./inc.xml</include>");
    let load_text = || {
        let t = load(&a, DialectSetting::RetroPie);
        text(&t, "basic", "t").to_owned()
    };
    {
        let _scope = super::super::FileCacheScope::new();
        assert_eq!(load_text(), "one");
        // the file changes on disk: the scope keeps the parsed version
        std::fs::write(
            &inc,
            r#"<theme><formatVersion>6</formatVersion><view name="basic"><text name="t"><text>two</text></text></view></theme>"#,
        )
        .unwrap();
        assert_eq!(load_text(), "one");
        let _nested = super::super::FileCacheScope::new();
        assert_eq!(load_text(), "one");
        // a worker with its own scope takes part in the pass; a thread
        // without one reads the disk
        std::thread::scope(|s| {
            s.spawn(|| {
                let _scope = super::super::FileCacheScope::new();
                assert_eq!(load_text(), "one");
            });
            s.spawn(|| assert_eq!(load_text(), "two"));
        });
    }
    // no scope: read again
    assert_eq!(load_text(), "two");
    assert!(super::super::LOADING_PASS.lock().unwrap().is_none());
}

#[test]
fn extras_of_any_type_use_registered_factories() {
    use crate::core::gui_component::{BasicComponent, ComponentRef, make};
    fn make_rectangle() -> ComponentRef {
        make(BasicComponent::default())
    }
    super::super::register_extra_factory("rectangle", make_rectangle);
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<view name="system"><rectangle name="r"><zIndex>4</zIndex></rectangle><container name="c"/></view>"#,
    );
    let t = Rc::new(bato(&p));
    // the container has no component yet: skipped quietly
    let extras = ThemeData::make_extras(&t, "system");
    assert_eq!(extras.len(), 1);
    assert_eq!(extras[0].borrow().get_z_index(), 4.0);
}

// Sharing across systems ----------------------------------------------------------

/// Whether `a` and `b` hold the same views and elements (each element equal,
/// shared or not).
fn same_views(a: &ThemeData, b: &ThemeData) -> bool {
    a.views.len() == b.views.len()
        && a.views.iter().zip(&b.views).all(|((ka, va), (kb, vb))| {
            ka == kb
                && va.info == vb.info
                && va.elements.len() == vb.elements.len()
                && va
                    .elements
                    .iter()
                    .zip(&vb.elements)
                    .all(|((na, ea), (nb, eb))| na == nb && ea == eb)
        })
}

#[test]
fn identical_elements_are_shared_across_systems() {
    let _lock = crate::core::test_lock::lock();
    let _env = EnvGuard::new(env_with(&[("subset.nes.colorset", "light")]));
    let dir = Dir::new();
    let root = subset_theme(&dir);
    dir.theme(
        "views.xml",
        7,
        r#"<view name="detailed">
            <text name="name"><text>${system.name}</text><pos>0.1 0.2</pos></text>
            <image name="logo"><path>./${system.theme}.png</path></image>
            <text name="same"><text>{game:name}</text><pos>0.1 0.2</pos>
                <storyboard><animation property="opacity" from="0" to="1" duration="200"/></storyboard>
                <text name="child"><text>child</text></text>
            </text>
            <image name="other"><path>{game:image}</path>
                <storyboard><animation property="opacity" from="0" to="1" duration="200"/></storyboard>
            </image>
        </view>
        <customView name="mine" inherits="detailed">
            <text name="extra2" extra="true"><text>${system.fullName}</text></text>
        </customView>"#,
    );
    let text = std::fs::read_to_string(&root).unwrap();
    std::fs::write(
        &root,
        text.replace("</theme>", "<include>./views.xml</include>\n</theme>"),
    )
    .unwrap();

    let systems = ["snes", "nes", "megadrive"];
    for s in systems {
        dir.write(&format!("{s}.png"), "");
    }
    let load_all = || -> Vec<ThemeData> {
        systems
            .iter()
            .map(|s| {
                let mut t = ThemeData::new();
                t.load_file_with(&sys(s), &root, DialectSetting::Batocera)
                    .unwrap_or_else(|e| panic!("{}", e.what()));
                t
            })
            .collect()
    };
    let alone = load_all();
    let shared = {
        let _scope = super::super::FileCacheScope::new();
        load_all()
    };

    // the same answers as themes loaded without sharing
    for (a, b) in alone.iter().zip(&shared) {
        assert!(same_views(a, b));
    }
    fn el<'a>(t: &'a ThemeData, view: &str, name: &str) -> &'a ThemeElement {
        t.get_element(view, name, "").unwrap()
    }
    let (snes, nes, md) = (&shared[0], &shared[1], &shared[2]);
    assert_eq!(el(snes, "detailed", "name").get_string("text"), "snes");
    assert_eq!(el(nes, "detailed", "name").get_string("text"), "nes");
    assert_eq!(
        el(nes, "basic", "t").get_string("text"),
        "FFFFFF light horizontal"
    );
    assert_eq!(
        el(md, "basic", "t").get_string("text"),
        "000000 dark horizontal"
    );

    // identical elements share their properties (children included), in a
    // custom view too; elements that differ after substitution don't
    for view in ["detailed", "mine"] {
        let same = el(snes, view, "same");
        assert!(same.shares_properties(el(md, view, "same")));
        assert!(same.shares_properties(el(nes, view, "same")));
        assert!(
            same.children()[0]
                .1
                .shares_properties(&el(nes, view, "same").children()[0].1)
        );
        assert!(!el(snes, view, "name").shares_properties(el(nes, view, "name")));
        assert!(!el(snes, view, "logo").shares_properties(el(md, view, "logo")));
    }
    assert!(el(snes, "detailed", "same").shares_properties(el(snes, "mine", "same")));
    assert!(el(snes, "basic", "t").shares_properties(el(md, "basic", "t")));
    assert!(!el(snes, "basic", "t").shares_properties(el(nes, "basic", "t")));
    assert!(!el(snes, "mine", "extra2").shares_properties(el(nes, "mine", "extra2")));
    // the bindings and storyboards stay per element, equal
    assert_eq!(el(snes, "detailed", "same"), el(nes, "detailed", "same"));
    assert!(el(snes, "detailed", "same").has_bindings());
    assert!(el(snes, "detailed", "same").storyboard("").is_some());
    // the lists kept for the theme's life have no spare capacity
    let ext = el(snes, "detailed", "same").ext.as_deref().unwrap();
    assert_eq!(ext.storyboards.capacity(), ext.storyboards.len());
    assert_eq!(ext.bindings.capacity(), ext.bindings.len());
    assert_eq!(ext.children.capacity(), ext.children.len());
    let animations = &ext.storyboards[0].animations;
    assert_eq!(animations.capacity(), animations.len());
    // identical storyboards and bindings share one Arc within a theme and
    // across the themes of the pass
    use std::sync::Arc;
    let sb = |t: &ThemeData, name: &str| el(t, "detailed", name).storyboard("").unwrap().clone();
    let binding = |t: &ThemeData| {
        el(t, "detailed", "same")
            .bindings()
            .next()
            .unwrap()
            .1
            .clone()
    };
    assert!(Arc::ptr_eq(&sb(snes, "same"), &sb(snes, "other")));
    assert!(Arc::ptr_eq(&sb(snes, "same"), &sb(nes, "same")));
    assert!(Arc::ptr_eq(&binding(snes), &binding(md)));

    // without a pass nothing is shared between themes
    assert!(
        !el(&alone[0], "detailed", "same").shares_properties(el(&alone[2], "detailed", "same"))
    );
    assert!(!Arc::ptr_eq(&sb(&alone[0], "same"), &sb(&alone[2], "same")));
    assert_eq!(sb(&alone[0], "same"), sb(&alone[2], "same"));
    assert!(!Arc::ptr_eq(&binding(&alone[0]), &binding(&alone[2])));
    assert!(Arc::ptr_eq(&sb(&alone[0], "same"), &sb(&alone[0], "other")));
    assert!(super::super::LOADING_PASS.lock().unwrap().is_none());
}

/// With `BATOCERA_CARBON_DIR` (see `batocera_carbon_smoke`): the systems
/// of a loading pass answer exactly as when loaded alone, and how many
/// elements they share.
#[test]
fn batocera_carbon_sharing() {
    let Ok(dir) = std::env::var("BATOCERA_CARBON_DIR") else {
        return;
    };
    let _lock = crate::core::test_lock::lock();
    let _env = EnvGuard::new(ThemeEnvironment {
        screen_width: 1280,
        screen_height: 720,
        ..env_with(&[])
    });
    let root = format!("{dir}/theme.xml");
    let systems = [
        "snes",
        "nes",
        "megadrive",
        "psx",
        "mame",
        "favorites",
        "zzz",
    ];
    let load_all = || -> Vec<ThemeData> {
        systems
            .iter()
            .map(|s| {
                let mut t = ThemeData::new();
                t.load_file(&sys(s), &root)
                    .unwrap_or_else(|e| panic!("{s}: {}", e.what()));
                t
            })
            .collect()
    };
    let alone = load_all();
    let shared = {
        let _scope = super::super::FileCacheScope::new();
        load_all()
    };
    for ((a, b), s) in alone.iter().zip(&shared).zip(systems) {
        assert!(same_views(a, b), "{s}");
    }
    let first = &shared[0];
    for (t, s) in shared.iter().zip(systems).skip(1) {
        let (mut total, mut same) = (0, 0);
        for (view, v) in &t.views {
            for (name, e) in &v.elements {
                total += 1;
                if first
                    .get_element(view, name, "")
                    .is_some_and(|f| f.shares_properties(e))
                {
                    same += 1;
                }
            }
        }
        eprintln!("{s}: {same} of {total} elements share their properties with snes");
        assert!(same * 2 > total, "{s}: {same} of {total}");
    }
    // the storyboards and bindings of the pass, and the distinct ones
    type Ptrs = (Vec<*const Storyboard>, Vec<*const Binding>);
    fn walk(e: &ThemeElement, ptrs: &mut Ptrs) {
        ptrs.0
            .extend(e.storyboards().iter().map(std::sync::Arc::as_ptr));
        ptrs.1
            .extend(e.bindings().map(|(_, b)| std::sync::Arc::as_ptr(b)));
        for (_, child) in e.children() {
            walk(child, ptrs);
        }
    }
    let distinct = |themes: &[ThemeData]| {
        let mut ptrs: Ptrs = (Vec::new(), Vec::new());
        for t in themes {
            for (_, v) in &t.views {
                for (_, e) in &v.elements {
                    walk(e, &mut ptrs);
                }
            }
        }
        let (mut storyboards, mut bindings) = ptrs;
        let all = (storyboards.len(), bindings.len());
        storyboards.sort_unstable();
        storyboards.dedup();
        bindings.sort_unstable();
        bindings.dedup();
        (all, storyboards.len(), bindings.len())
    };
    let ((sb_all, b_all), sb_alone, b_alone) = distinct(&alone);
    let (_, sb_shared, b_shared) = distinct(&shared);
    eprintln!(
        "{sb_all} storyboards, {b_all} bindings: {sb_alone} and {b_alone} distinct alone, \
         {sb_shared} and {b_shared} in a pass"
    );
    assert!(sb_shared < sb_alone && b_shared < b_alone);
}

#[test]
fn shared_elements_are_copied_before_a_change() {
    let _lock = crate::core::test_lock::lock();
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let root = dir.theme(
        "t.xml",
        7,
        r#"<view name="detailed"><text name="t"><text>base</text><pos>0.5 0.5</pos></text></view>"#,
    );
    let game = dir.theme(
        "game.xml",
        7,
        r#"<view name="detailed"><text name="t"><text>game</text></text></view>"#,
    );
    let (a, b) = {
        let _scope = super::super::FileCacheScope::new();
        (bato(&root), bato(&root))
    };
    let t = |t: &ThemeData| t.get_element("detailed", "t", "").unwrap().clone();
    assert!(t(&a).shares_properties(&t(&b)));

    // a per-game theme file appended to a copy changes the copy only
    let mut per_game = a.clone_view("detailed");
    assert!(per_game.append_file(&game, true));
    assert_eq!(t(&per_game).get_string("text"), "game");
    assert_eq!(t(&per_game).get_vec2("pos"), t(&a).get_vec2("pos"));
    assert_eq!(t(&a).get_string("text"), "base");
    assert_eq!(t(&b).get_string("text"), "base");
    assert!(t(&a).shares_properties(&t(&b)));
}

// Templates and imports -----------------------------------------------------------

#[test]
fn an_import_is_the_template_with_its_own_changes() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    dir.theme(
        "parts/badge.xml",
        7,
        r#"<template name="badge" type="image" extra="true" opacity="0.5"><size>0.1 0.1</size><path>./b.png</path></template>
        <template name="label" type="text"><text>from a file</text></template>"#,
    );
    let p = dir.theme(
        "t.xml",
        7,
        r#"<include>./parts/badge.xml</include>
        <variables><which>badge</which></variables>
        <view name="detailed">
            <import template="${which}" name="fav" opacity="0.25"><size>0.2 0.3</size></import>
            <import template="label"/>
            <import template="block"/>
        </view>
        <template name="label" type="text"><text>from the theme</text></template>
        <template name="block"><import template="label" name="inner"/><padding>0.1 0.1</padding></template>"#,
    );
    let t = bato(&p);

    let fav = t.get_element("detailed", "fav", "image").unwrap();
    assert_eq!(fav.get_vec2("size"), Vec2::new(0.2, 0.3));
    assert_eq!(fav.get_float("opacity"), 0.25);
    assert_eq!(fav.extra_mode(), ExtraMode::Normal);

    // without a name, the template's; a file included later defines it again
    assert_eq!(text(&t, "detailed", "label"), "from a file");

    // without a type, a container; an import inside a template
    let block = t.get_element("detailed", "block", "container").unwrap();
    let (name, inner) = &block.children()[0];
    assert_eq!(
        (name.as_str(), inner.get_string("text")),
        ("inner", "from a file")
    );
}

#[test]
fn imports_inside_elements_and_item_templates() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<template name="row" type="text"><text>{grid:label}</text></template>
        <view name="basic">
            <container name="box"><import template="row" name="a"/><import template="row" name="b"/></container>
            <textlist name="gamelist"><itemTemplate><import template="row"/></itemTemplate></textlist>
        </view>"#,
    );
    let t = bato(&p);
    let names =
        |e: &ThemeElement| -> Vec<String> { e.children().iter().map(|(n, _)| n.clone()).collect() };
    let container = t.get_element("basic", "box", "container").unwrap();
    assert_eq!(names(container), ["a", "b"]);
    let list = t.get_element("basic", "gamelist", "textlist").unwrap();
    assert_eq!(names(list.item_template().unwrap()), ["row"]);
}

#[test]
fn filters_apply_to_templates_and_imports() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<template name="x" type="text"><text>kept</text></template>
        <template name="x" type="text" if="1 == 2"><text>filtered</text></template>
        <view name="basic">
            <import template="x" name="yes" if="1 == 1"/>
            <import template="x" name="no" if="1 == 2"/>
        </view>"#,
    );
    let t = bato(&p);
    assert_eq!(text(&t, "basic", "yes"), "kept");
    assert!(t.get_element("basic", "no", "").is_none());
}

#[test]
fn bad_imports_are_skipped_and_bounded() {
    use std::fmt::Write as _;

    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let mut body = String::from(
        r#"<template name="self"><import template="self"/><text name="t"><text>x</text></text></template>
        <template><text name="t"/></template>
        <template name="d0" type="container"><text name="t"><text>x</text></text></template>"#,
    );
    // each template imports the previous one twice: 2^30 elements
    for i in 1..=30 {
        let p = i - 1;
        write!(
            body,
            r#"<template name="d{i}"><import template="d{p}"/><import template="d{p}"/></template>"#
        )
        .unwrap();
    }
    body.push_str(
        r#"<view name="basic"><import template="nope" name="n"/><import template="self"/>
        <import template="d30"/><text name="last"><text>read</text></text></view>"#,
    );
    let p = dir.theme("t.xml", 7, &body);
    let t = bato(&p);
    assert!(t.get_element("basic", "n", "").is_none());
    assert_eq!(
        t.get_element("basic", "self", "").unwrap().children().len(),
        1
    );
    assert!(t.get_element("basic", "d30", "").is_some());
    assert_eq!(text(&t, "basic", "last"), "read");
}

#[test]
fn a_per_game_file_uses_the_templates_of_the_theme() {
    let _env = EnvGuard::new(env_with(&[]));
    let dir = Dir::new();
    let p = dir.theme(
        "t.xml",
        7,
        r#"<template name="x" type="text"><text>shared</text></template><view name="detailed"/>"#,
    );
    let game = dir.theme(
        "game.xml",
        7,
        r#"<view name="detailed"><import template="x" name="t" extra="true"/></view>"#,
    );
    let mut t = bato(&p).clone_view("detailed");
    assert!(t.append_file(&game, true));
    assert_eq!(text(&t, "detailed", "t"), "shared");
}
