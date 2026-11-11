//! Differential test of `Settings` against the reference EmulationStation:
//! defaults, `es_settings.cfg` loading (backward compatibility, odd
//! values) and the exact `saveFile` output after random changes.
//! Skipped when the reference is not built (see `docs/es-reference.md`).
//!
//! The settings instance is process-wide in both programs, so this file
//! holds a single test that runs the scenarios on both sides in turn.
//!
//! ES only reads `es_settings.cfg` when the instance is created, and both
//! programs cache the first `exists()` answer for its path. So each file is
//! loaded the way ES loads it: a new ES process (harness) and a new
//! instance of ours ([`settings::reset`]), each with a home holding the
//! file before the first use of the settings.

mod es_reference;

use std::collections::BTreeMap;
use std::fs;

use es_reference::{Diff, Harness, fmt_b, fmt_f, iterations, rng};
use misterstation::core::settings;
use misterstation::core::utils::file_system_util as fsu;
use rand::Rng;
use rand::seq::IndexedRandom;

/// MiSTerStation's own settings (documented in the core-utils porting
/// notes): present only in our saved file.
const OUR_SETTINGS: &[&str] = &["Renderer", "VideoDriver", "FbDevice"];

/// Keys MiSTerStation adds for Batocera's features
/// (`settings::added_default`): not saved while at their default, so
/// setting them to it on our side only must leave the saved file ES's.
const ADDED_KEYS: &[&str] = &[
    "DrawClock",
    "MiSTerSystemMenus",
    "FolderViewMode",
    "MusicVolume",
    "GunMoveTolerence",
    "INPUT P1NAME",
    "audio.bgmusic",
    // command-line keys, never saved
    "ExitOnRebootRequired",
    "AlternateSplashScreen",
];

/// Sets an added key to its default (the two command-line keys to any
/// value), on our side only.
fn set_added_key_to_default(key: &str) {
    use settings::AddedDefault;
    match settings::added_default(key) {
        Some(AddedDefault::Bool(_)) if key == "ExitOnRebootRequired" => {
            settings::set_bool(key, true)
        }
        Some(AddedDefault::String(_)) if key == "AlternateSplashScreen" => {
            settings::set_string(key, "/boot/splash.png")
        }
        Some(AddedDefault::Bool(v)) => settings::set_bool(key, v),
        Some(AddedDefault::Int(v)) => settings::set_int(key, v),
        Some(AddedDefault::Float(v)) => settings::set_float(key, v),
        Some(AddedDefault::String(v)) => settings::set_string(key, v),
        None => panic!("{key} is not an added key"),
    }
}

/// The saved file without MiSTerStation's own settings, with our home path
/// written `$HOME`.
fn without_ours(saved: &str) -> String {
    let home = misterstation::core::utils::file_system_util::get_home_path();
    saved
        .replace(&home, "$HOME")
        .lines()
        .filter(|l| {
            !OUR_SETTINGS
                .iter()
                .any(|k| l.contains(&format!("<string name=\"{k}\" ")))
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Settings files, each loaded by a new instance.
const FILES: &[&str] = &[
    // a typical file, with the backward-compatibility renames
    r#"<?xml version="1.0"?>
<bool name="SaveGamelistsOnExit" value="false" />
<bool name="SlideshowScreenSaverCustomImageSource" value="true" />
<bool name="ShowHelpPrompts" value="false" />
<int name="ScreenSaverSwapImageTimeout" value="12000" />
<int name="MaxVRAM" value="80" />
<float name="ScreenSaverBehaviorFloat" value="0.25" />
<string name="SlideshowScreenSaverImageDir" value="~/pics" />
<string name="ThemeSet" value="carbon" />
<string name="TransitionStyle" value="slide" />
"#,
    // odd values: pugixml's as_bool / as_int / as_float rules
    r#"<bool name="DrawFramerate" value="yes" />
<bool name="EnableSounds" value="0" />
<bool name="ParseGamelistOnly" value="True" />
<bool name="NoValue" />
<int name="ScreenSaverTime" value="0x1F" />
<int name="ScraperResizeWidth" value="abc" />
<int name="Big" value="99999999999" />
<float name="Weird" value="1e40" />
<float name="Half" value=".5" />
<string name="Empty" value="" />
<string name="Special" value="a &amp; b &lt;c&gt; &quot;q&quot; 'x'" />
<string name="Tab" value="a&#9;b&#10;c" />
<map name="Collections" type="int"><int name="x" value="1" /><int name="y" value="-2" /></map>
<map name="Unsupported" type="string"><string name="x" value="1" /></map>
"#,
    // a file pugixml cannot parse: ignored with an error
    "<bool name=\"x\" value=\"true\"",
    // the don't-save settings, which are still loaded
    r#"<bool name="Debug" value="true" />
<bool name="IgnoreGamelist" value="true" />
<int name="ScreenWidth" value="640" />
<int name="MonitorID" value="2" />
<string name="UIMode" value="Kid" />
<bool name="SaveGamelistsOnExit" value="true" />
"#,
];

/// A value each file of [`FILES`] gives (`settings.dump` line), when ES can
/// parse it.
const LOADED: &[Option<&str>] = &[
    Some("string SaveGamelistsMode never"),
    Some("int ScreenSaverTime 31"),
    None,
    Some("bool Debug 1"),
];

const KEYS: &[&str] = &[
    "ShowHelpPrompts",
    "MaxVRAM",
    "ThemeSet",
    "Debug",
    "ScreenWidth",
    "NewBool",
    "NewInt",
    "NewFloat",
    "NewString",
    "SaveGamelistsMode",
    "UIMode",
    "ScreenSaverTime",
    "Windowed",
    "",
    "Ünï",
];

/// Every value ES holds, read back through our getters (the home paths
/// written `$HOME`). Returns ES's values (`settings.dump`).
fn compare_values(es: &mut Harness, diff: &mut Diff, our_home: &str, step: &str) -> Vec<String> {
    let es_home = es.home_path();
    let lines = es.ok("settings.dump", &[]);
    for line in &lines {
        let line = line.replace(&es_home, "$HOME");
        let mut parts = line.splitn(3, ' ');
        let (kind, name) = (parts.next().unwrap(), parts.next().unwrap());
        let value = parts.next().unwrap_or("").to_owned();
        let ours = match kind {
            "bool" => fmt_b(settings::get_bool(name)),
            "int" => settings::get_int(name).to_string(),
            "float" => fmt_f(settings::get_float(name)),
            "string" => settings::get_string(name).replace(our_home, "$HOME"),
            _ => {
                let map = settings::get_map(name);
                let entries: Vec<String> = map.iter().map(|(k, v)| format!("{k}={v}")).collect();
                diff.eq(format!("{step}: map {name}"), value, entries.join(" "));
                continue;
            }
        };
        diff.eq(format!("{step}: {kind} {name}"), value, ours);
    }
    lines
}

/// A home folder of ours, made the home path, with `.emulationstation`
/// holding `cfg` (if any) as `es_settings.cfg`.
fn our_home(cfg: Option<&str>) -> (tempfile::TempDir, String) {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().to_str().unwrap().to_owned();
    fs::create_dir_all(home.path().join(".emulationstation")).unwrap();
    if let Some(cfg) = cfg {
        fs::write(home.path().join(".emulationstation/es_settings.cfg"), cfg).unwrap();
    }
    fsu::set_home_path(&path);
    (home, path)
}

#[test]
fn settings() {
    let mut diff = Diff::new("Settings");
    // ES's own keys default to Batocera's values (documented deviation,
    // checked at the end); the rest of the logic is compared with ES's
    // defaults
    settings::use_es_defaults(true);

    // 1. each file loaded at the creation of the instance, then saved
    for (i, text) in FILES.iter().enumerate() {
        let Some(mut es) = Harness::start() else {
            return;
        };
        fs::write(
            es.home.path().join(".emulationstation/es_settings.cfg"),
            text,
        )
        .unwrap();
        let (_home, our_home_path) = our_home(Some(text));
        settings::reset();

        let step = format!("es_settings.cfg #{i}");
        let values = compare_values(&mut es, &mut diff, &our_home_path, &step);
        // the comparison is not vacuous: ES did load the file
        if let Some(marker) = LOADED[i] {
            assert!(
                values.iter().any(|v| v == marker),
                "{step}: ES did not load the file ({marker:?} missing)"
            );
        }

        let our_cfg = format!("{our_home_path}/.emulationstation/es_settings.cfg");
        let theirs = es
            .ok1("settings.save", &[])
            .replace(&es.home_path(), "$HOME");
        settings::save_file();
        let ours = fs::read_to_string(&our_cfg).unwrap();
        // ES writes at every save; as Batocera, a file whose values did
        // not change since they were read is left as it is
        diff.eq_or_deviation(
            format!("{step}: saveFile() with nothing changed"),
            theirs,
            without_ours(&ours),
            ours == *text,
            "core-utils: es_settings.cfg written only when its content changes",
        );

        // a change, then the file both write
        let flip = !settings::get_bool("DrawFramerate");
        es.ok("settings.setbool", &["DrawFramerate", &fmt_b(flip)]);
        settings::set_bool("DrawFramerate", flip);
        let theirs = es
            .ok1("settings.save", &[])
            .replace(&es.home_path(), "$HOME");
        settings::save_file();
        let ours = fs::read_to_string(&our_cfg).unwrap();
        diff.eq(
            format!("{step}: saveFile() after a change"),
            theirs,
            without_ours(&ours),
        );
    }

    // 2. an instance created without a file, then changed at random and
    // saved now and then
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut rng = rng();
    let (_home, our_home_path) = our_home(None);
    settings::reset();
    let our_cfg = format!("{our_home_path}/.emulationstation/es_settings.cfg");
    let es_home = es.home_path();
    let es_norm = move |s: String| s.replace(&es_home, "$HOME");

    // the first save of an instance created without a file
    let theirs = es_norm(es.ok1("settings.save", &[]));
    settings::save_file();
    let ours = fs::read_to_string(&our_cfg).unwrap();
    diff.eq("saveFile() of the defaults", theirs, without_ours(&ours));
    compare_values(&mut es, &mut diff, &our_home_path, "defaults");

    // random changes, saved now and then
    for i in 0..iterations(300) {
        let key = *KEYS.choose(&mut rng).unwrap();
        // now and then, an added key set to its default on our side only
        if rng.random_range(0..10) == 0 {
            set_added_key_to_default(ADDED_KEYS.choose(&mut rng).unwrap());
        }
        match rng.random_range(0..6) {
            0 => {
                let v = rng.random_bool(0.5);
                es.ok("settings.setbool", &[key, &fmt_b(v)]);
                settings::set_bool(key, v);
            }
            1 => {
                let v: i32 = rng.random_range(-100_000..100_000);
                es.ok("settings.setint", &[key, &v.to_string()]);
                settings::set_int(key, v);
            }
            2 => {
                let v: f32 = rng.random_range(-10.0..10.0);
                // the harness parses the text with strtof: exact for %.9g
                let text = fmt_f(v);
                es.ok("settings.setfloat", &[key, &text]);
                settings::set_float(key, text.parse().unwrap());
            }
            3 => {
                let v = ["", "x", "a&b", "<\"'>", "on exit", "é\tz"]
                    .choose(&mut rng)
                    .unwrap();
                es.ok("settings.setstring", &[key, v]);
                settings::set_string(key, v);
            }
            4 => {
                let mut map = BTreeMap::new();
                let mut args = vec![key.to_owned()];
                for _ in 0..rng.random_range(0..3) {
                    let (k, v) = (
                        ["a", "b", "z", "é"].choose(&mut rng).unwrap().to_string(),
                        rng.random_range(-5..5),
                    );
                    map.insert(k.clone(), v);
                    args.push(format!("{k}={v}"));
                }
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                es.ok("settings.setmap", &args);
                settings::set_map(key, &map);
            }
            _ => {
                // getX of a missing key inserts its default (ES quirk)
                let kind = ["bool", "int", "float", "string"].choose(&mut rng).unwrap();
                let theirs = es.ok1(&format!("settings.get{kind}"), &[key]);
                let ours = match *kind {
                    "bool" => fmt_b(settings::get_bool(key)),
                    "int" => settings::get_int(key).to_string(),
                    "float" => fmt_f(settings::get_float(key)),
                    _ => settings::get_string(key).replace(&our_home_path, "$HOME"),
                };
                let theirs = theirs.replace(&es.home_path(), "$HOME");
                diff.eq(format!("get{kind}({key:?}) at step {i}"), theirs, ours);
            }
        }
        if i % 25 == 24 {
            let theirs = es_norm(es.ok1("settings.save", &[]));
            settings::save_file();
            let ours = fs::read_to_string(&our_cfg).unwrap();
            diff.eq(
                format!("saveFile() at step {i}"),
                theirs,
                without_ours(&ours),
            );
        }
    }
    compare_values(&mut es, &mut diff, &our_home_path, "end");

    // MiSTerStation's own settings are the only extra lines we write: the
    // added keys at their default are not saved.
    for key in ADDED_KEYS {
        set_added_key_to_default(key);
    }
    let theirs = es_norm(es.ok1("settings.save", &[]));
    settings::save_file();
    let ours = fs::read_to_string(&our_cfg).unwrap();
    diff.eq(
        "saveFile() with the added keys at their default",
        theirs,
        without_ours(&ours),
    );
    for key in ADDED_KEYS {
        assert!(
            !ours.contains(&format!("name=\"{key}\"")),
            "{key} saved at its default"
        );
    }
    let ours = fs::read_to_string(&our_cfg).unwrap();
    for key in OUR_SETTINGS {
        if ours.contains(&format!("<string name=\"{key}\" ")) {
            diff.record_deviation(
                "core-utils: MiSTerStation settings Renderer, VideoDriver, FbDevice",
                format!("{key} saved"),
            );
        }
    }

    // 3. our defaults of ES's own keys are Batocera's
    settings::use_es_defaults(false);
    if let Some(mut es) = Harness::start() {
        let (_home, _) = our_home(None);
        settings::reset();
        for key in settings::BATOCERA_DEFAULTED_KEYS {
            let (theirs, ours) = match *key {
                "EnableSounds" | "SortAllSystems" | "ThreadedLoading" => (
                    es.ok1("settings.getbool", &[key]),
                    fmt_b(settings::get_bool(key)),
                ),
                "MaxVRAM" | "ScraperResizeWidth" => (
                    es.ok1("settings.getint", &[key]),
                    settings::get_int(key).to_string(),
                ),
                _ => (
                    es.ok1("settings.getstring", &[key]),
                    settings::get_string(key),
                ),
            };
            diff.eq_or_deviation(
                format!("default of {key}"),
                theirs,
                ours,
                true,
                "core-utils: ES keys default to Batocera's values",
            );
        }
    }

    diff.finish();
}
