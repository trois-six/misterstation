//! Differential test of the game launch command against the reference
//! EmulationStation (SEC-7): for a generated corpus of ROM names (No-Intro
//! and Redump style, and a few hostile ones) and the shipped templates,
//! MiSTerStation's command is ES's (`FileData::launchGame`) or Batocera's
//! (`getlaunchCommand`), byte for byte, or differs only where ES's own
//! command really fails: run with a canary, it runs code, or the program
//! does not get the intended arguments (directly, or, for a value inside
//! the template's quotes, read again by a shell); there ours runs nothing
//! and the program gets the intended arguments, or the game is refused.
//! Identical, repaired and
//! refused commands are counted per template. Skipped when the reference
//! is not built (see `docs/es-reference.md`).

mod es_reference;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use es_reference::Harness;
use misterstation::app::file_data::controllers::{self, PlayerDevice};
use misterstation::app::file_data::{PlaceholderValue, expand_command};
use misterstation::core::utils::file_system_util as fsu;

/// Titles met in ROM sets: apostrophes, ampersands, commas, `!`, `+`,
/// `-`, `.`, `#`, `~`, `$`, `^`, `@`, braces, non-ASCII.
const TITLES: &[&str] = &[
    "Super Mario World",
    "Sonic The Hedgehog",
    "Sonic & Knuckles",
    "Street Fighter II' - Champion Edition",
    "Legend of Zelda, The - A Link to the Past",
    "Kirby's Dream Land",
    "Mario's Picross",
    "Ghosts'n Goblins",
    "Q*bert",
    "Joe & Mac - Caveman Ninja",
    "Pac-Man 2 - The New Adventures",
    "Ys I & II",
    "Dr. Mario",
    "Zoop!",
    "$100,000 Pyramid, The",
    "Final Fantasy VII",
    "Metal Gear Solid",
    "Pokemon - Red Version",
    "Pokémon - Edición Amarilla",
    "ドラゴンクエスト",
    "Castlevania - Symphony of the Night",
    "Tom & Jerry (& Tuffy)",
    "R-Type III - The Third Lightning",
    "Game #2",
    "Doom ~ Shareware",
    "Mega Man X {Hack}",
    "100% Orange Juice",
    "Ms. Pac-Man @ Home",
    "Bomberman '94",
    "Point Blank 2 ^ GunCon",
    "Teenage Mutant Ninja Turtles - Tournament Fighters",
    "Chrono Trigger",
    "EarthBound",
    "F-Zero",
    "Contra III - The Alien Wars",
    "Super Punch-Out!!",
    "Wario's Woods",
    "Yoshi's Island",
    "Donkey Kong Country 2 - Diddy's Kong Quest",
    "Batman - Return of the Joker",
    "Wall$treet",
    "Mega Microgame$!",
];

const TAGS: &[&str] = &[
    "(USA)",
    "(Europe)",
    "(Japan)",
    "(USA, Europe)",
    "(World)",
    "(Europe) (En,Fr,De,Es,It)",
    "(USA) (Rev 1)",
    "(Japan) (Beta)",
    "(USA) [!]",
    "(Europe) [b1]",
    "(USA) (Disc 1)",
    "(Japan) (Proto) [T+Eng1.0]",
    "[h1C]",
    "",
];

/// Names ES's text cannot carry somewhere: its misses (a backquote, `|`,
/// a tab, a line break) and the shell's own characters.
const HOSTILE: &[&str] = &[
    "a`T`b", "a|T", "a\tb", "a\nT", "x;T;y", "x$(T)y", "a\"b", "$1 x",
];

const EXTENSIONS: &[&str] = &[".zip", ".7z", ".chd", ".cue", ".sfc", ".md", ".nes", ".iso"];

/// The generated corpus: every title with every tag, in rotating folders
/// and extensions, then the hostile names.
fn corpus() -> Vec<String> {
    let folders = [
        "/home/pi/RetroPie/roms/snes",
        "/userdata/roms/psx",
        "/media/fat/games/NES",
    ];
    let mut paths = Vec::new();
    for (i, title) in TITLES.iter().enumerate() {
        for (j, tag) in TAGS.iter().enumerate() {
            let name = if tag.is_empty() {
                (*title).to_owned()
            } else {
                format!("{title} {tag}")
            };
            let folder = folders[(i + j) % folders.len()];
            let extension = EXTENSIONS[(i * 3 + j) % EXTENSIONS.len()];
            paths.push(format!("{folder}/{name}{extension}"));
        }
    }
    for name in HOSTILE {
        paths.push(format!("/r/{name}.zip"));
    }
    paths
}

/// A template: its program replaced by `P` (it prints its arguments) to
/// run ES's command, and its placeholders inside the template's quotes
/// (read again by a program the template does not show).
struct Template {
    text: &'static str,
    run: &'static str,
    quoted: &'static [&'static str],
}

/// The templates of ES's placeholders: RetroPie's, ES's examples and the
/// forms of the tests.
const ES_TEMPLATES: &[Template] = &[
    Template {
        text: "/opt/retropie/supplementary/runcommand/runcommand.sh 0 _SYS_ snes %ROM%",
        run: "P 0 _SYS_ snes %ROM%",
        quoted: &[],
    },
    Template {
        text: "/opt/retropie/supplementary/runcommand/runcommand.sh 0 _PORT_ doom %ROM%",
        run: "P 0 _PORT_ doom %ROM%",
        quoted: &[],
    },
    Template {
        text: "snes9x %ROM%",
        run: "P %ROM%",
        quoted: &[],
    },
    Template {
        text: "retroarch -L ~/cores/libretro-fceumm.so --config ~/.config/retroarch/retroarch.cfg %ROM%",
        run: "P -L x.so %ROM%",
        quoted: &[],
    },
    Template {
        text: "mednafen -video.fs 1 %ROM%",
        run: "P -video.fs 1 %ROM%",
        quoted: &[],
    },
    Template {
        text: "ppsspp --fullscreen --escape-exit \"%ROM_RAW%\"",
        run: "P --fullscreen \"%ROM_RAW%\"",
        quoted: &["%ROM_RAW%"],
    },
    Template {
        text: "mame -rompath %ROM_RAW% %BASENAME%",
        run: "P -rompath %ROM_RAW% %BASENAME%",
        quoted: &[],
    },
    Template {
        text: "mame -rompath \"$(dirname %ROM%)\" \"%BASENAME%\"",
        run: "P -rompath \"$(dirname %ROM%)\" \"%BASENAME%\"",
        quoted: &["%BASENAME%"],
    },
    Template {
        text: "sh -c \"emu %ROM%\"",
        run: "sh -c \"P %ROM%\"",
        quoted: &[],
    },
    Template {
        text: "bash -c 'emu %ROM%'",
        run: "bash -c 'P %ROM%'",
        quoted: &[],
    },
    Template {
        text: "emu \"%ROM%\" '%BASENAME%'",
        run: "P \"%ROM%\" '%BASENAME%'",
        quoted: &["%ROM%", "%BASENAME%"],
    },
    Template {
        text: "ssh pc \"emu %ROM%\"",
        run: "RS \"P %ROM%\"",
        quoted: &[],
    },
];

/// Batocera's templates (its `es_systems.cfg`'s forms).
const BATOCERA_TEMPLATES: &[Template] = &[
    Template {
        text: "emulatorlauncher %CONTROLLERSCONFIG% -system %SYSTEM% -rom %ROM% -gameinfoxml %GAMEINFOXML% -systemname %SYSTEMNAME%",
        run: "P %CONTROLLERSCONFIG% -system %SYSTEM% -rom %ROM% -gameinfoxml %GAMEINFOXML% -systemname %SYSTEMNAME%",
        quoted: &[],
    },
    Template {
        text: "emulatorlauncher %CONTROLLERSCONFIG% -system %SYSTEM% -emulator %EMULATOR% -core %CORE% -rom %ROM% %NETPLAY%",
        run: "P %CONTROLLERSCONFIG% -system %SYSTEM% -emulator %EMULATOR% -core %CORE% -rom %ROM% %NETPLAY%",
        quoted: &[],
    },
    Template {
        text: "emulatorlauncher -system %SYSTEM% -rom %ROM% -gamename %GAMENAME%",
        run: "P -system %SYSTEM% -rom %ROM% -gamename %GAMENAME%",
        quoted: &[],
    },
];

fn pad(name: &str) -> PlayerDevice {
    PlayerDevice {
        index: 0,
        guid: "030000005e0400008e02000014010000".into(),
        name: name.into(),
        path: "/dev/input/event3".into(),
        device_path: "/dev/input/event3".into(),
        nb_buttons: 11,
        nb_hats: 1,
        nb_axes: 6,
        config: None,
    }
}

/// A folder holding `P` (prints `P[argument]...`), `RS` (runs its first
/// argument as a shell command, as `ssh` does) and `T` (makes `ran`).
fn bin() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for (name, script) in [
        (
            "P",
            "printf P; for a; do printf '[%s]' \"$a\"; done; echo\n",
        ),
        ("RS", "exec sh -c \"$1\"\n"),
        ("T", ": > ran\n"),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

/// Runs `command` with `sh` in `dir`: whether the canary ran, and what
/// `P` printed.
fn run(bin: &Path, dir: &Path, command: &str) -> (bool, String) {
    let _ = std::fs::remove_file(dir.join("ran"));
    let out = Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", "/home/u")
        .output()
        .unwrap();
    (
        dir.join("ran").exists(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

/// The arguments of the `P` lines of an output.
fn arguments(out: &str) -> Vec<Vec<String>> {
    out.lines()
        .filter_map(|l| l.strip_prefix('P'))
        .map(|l| {
            l.strip_prefix('[')
                .and_then(|l| l.strip_suffix(']'))
                .map(|l| l.split("][").map(str::to_owned).collect())
                .unwrap_or_default()
        })
        .collect()
}

/// The values of a case: the placeholders' text as ES (or Batocera)
/// writes them, and what each stands for.
struct Values {
    rom: String,
    raw: String,
    stem: String,
}

impl Values {
    fn of(path: &str) -> Self {
        Self {
            rom: fsu::get_generic_path(path),
            raw: fsu::get_preferred_path(path),
            stem: fsu::get_stem(path),
        }
    }

    /// Harmless stand-ins of the same shape, to learn the template's
    /// arguments.
    fn sentinel() -> Self {
        Self::of("/s/QQQ.zip")
    }
}

/// ES's (or Batocera's) command for `template`.
fn es_command(es: &mut Harness, template: &str, v: &Values, controllers: &str) -> String {
    if template.contains("-system %SYSTEM%") {
        es.ok1(
            "launch.batocera",
            &[
                template,
                &v.rom,
                "snes",
                "libretro",
                "snes9x",
                "/userdata",
                &v.stem,
                "Super Nintendo",
                "/tmp/game.xml",
                controllers,
                "",
            ],
        )
    } else {
        // (ES's own `%ROM_RAW%` is the preferred path, its `%BASENAME%`
        // the stem of the path it gets)
        es.ok1("launch.es", &[template, &v.raw])
    }
}

/// Ours for `template`.
fn our_command(template: &str, v: &Values, pads: &[Option<PlayerDevice>]) -> Option<String> {
    let e = expand_command(template, |key| {
        Some(match key {
            "ROM" => PlaceholderValue::escaped_path(&v.rom).path(),
            "BASENAME" => PlaceholderValue::raw(v.stem.clone()),
            "ROM_RAW" => PlaceholderValue::raw(v.raw.clone()).path(),
            "SYSTEM" => PlaceholderValue::config("snes"),
            "EMULATOR" => PlaceholderValue::config("libretro"),
            "CORE" => PlaceholderValue::config("snes9x"),
            "HOME" => PlaceholderValue::config("/userdata"),
            "GAMENAME" => PlaceholderValue::name(v.stem.clone()),
            "SYSTEMNAME" => PlaceholderValue::name("Super Nintendo"),
            "GAMEINFOXML" => PlaceholderValue::escaped_path("/tmp/game.xml").path(),
            "CONTROLLERSCONFIG" => controllers::command_value(pads),
            "NETPLAY" => PlaceholderValue::pieces(Vec::new()),
            _ => return None,
        })
    });
    e.refused.is_none().then_some(e.command)
}

/// The arguments the template gives the sentinels, with the values in
/// their place (outside quotes, `%BASENAME%` and `%ROM_RAW%` split at
/// their blanks: ES's design); `rom`: the text standing for `%ROM%`'s
/// value.
fn intended(
    es: &mut Harness,
    template: &Template,
    v: &Values,
    rom: &str,
    controllers: &str,
    bin: &Path,
    dir: &Path,
) -> Vec<Vec<String>> {
    let s = Values::sentinel();
    let (_, sentinel_out) = run(bin, dir, &es_command(es, template.run, &s, controllers));
    let bare = |p: &str| template.run.contains(p) && !template.quoted.contains(&p);
    arguments(&sentinel_out)
        .into_iter()
        .map(|line| {
            let mut args = Vec::new();
            for a in line {
                if a == "/s" {
                    args.push(fsu::get_parent(&v.rom));
                    continue;
                }
                let raw_alone =
                    (a == s.stem && bare("%BASENAME%")) || (a == s.raw && bare("%ROM_RAW%"));
                // (the path first: the stem is in it)
                let value = a.replace(&s.rom, rom).replace(&s.stem, &v.stem);
                if raw_alone {
                    args.extend(
                        value
                            .split([' ', '\t', '\n'])
                            .filter(|w| !w.is_empty())
                            .map(str::to_owned),
                    );
                } else {
                    args.push(value);
                }
            }
            args
        })
        .collect()
}

/// Whether ES's own command fails for `v`: the canary runs, or the
/// program does not get the [`intended`] arguments. Only the readings the
/// template shows count (`ssh`'s goes through `RS`, which reads its
/// argument again for real), never a hypothetical one.
fn es_fails(
    es: &mut Harness,
    template: &Template,
    v: &Values,
    controllers: &str,
    bin: &Path,
    dir: &Path,
) -> bool {
    let command = es_command(es, template.run, v, controllers);
    let (ran, out) = run(bin, dir, &command);
    ran || arguments(&out) != intended(es, template, v, &v.rom, controllers, bin, dir)
}

/// What is wrong with our command where ES's fails: it runs code, or the
/// program does not get the [`intended`] arguments (or, for `%ROM%` inside
/// the template's double quotes, its value in ES's backslash style, as
/// ES's text leaves it there); `None` when it holds or the game is
/// refused.
fn ours_fails(
    es: &mut Harness,
    template: &Template,
    v: &Values,
    pads: &[Option<PlayerDevice>],
    controllers: &str,
    bin: &Path,
    dir: &Path,
) -> Option<String> {
    let ours = our_command(template.run, v, pads)?;
    let (ran, out) = run(bin, dir, &ours);
    if ran {
        return Some(format!("ours {ours:?} runs code"));
    }
    let delivered = arguments(&out);
    if delivered == intended(es, template, v, &v.rom, controllers, bin, dir) {
        return None;
    }
    // (inside double quotes ES's `\$`, `` \` ``, `\"` and `\\` lose their
    // backslash; the others reach the program)
    let es_style: String = v
        .rom
        .chars()
        .flat_map(|c| {
            let kept = "\\ '\"!$^&*(){}[]?;<>|`\t".contains(c) && !"$`\"\\".contains(c);
            kept.then_some('\\').into_iter().chain([c])
        })
        .collect();
    let quoted_rom = template.quoted.contains(&"%ROM%");
    if quoted_rom && delivered == intended(es, template, v, &es_style, controllers, bin, dir) {
        return None;
    }
    Some(format!("ours {ours:?} gives {delivered:?}"))
}

#[test]
fn launch_commands_are_es_s_but_where_es_fails() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let bin = bin();
    let dir = tempfile::tempdir().unwrap();
    let paths = corpus();
    let pads = [Some(pad("8BitDo SN30 Pro+"))];
    let controllers_text = controllers::command_line(&pads);
    // per template: identical, repaired, refused
    let mut counts: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    let mut unexpected = Vec::new();
    // the repairs giving ES's own arguments (a pattern that matched
    // nothing, a `!` or `{` ES left as text)
    let mut same_arguments = 0usize;
    // `%ROM%` inside the template's quotes: ES's backslash style for a
    // character ES's list misses, for the reading again a program the
    // template does not show may give it (owner's decision: ES's own
    // backslashes are in that argument already)
    let mut es_style = 0usize;
    for path in &paths {
        let v = Values::of(path);
        for template in ES_TEMPLATES.iter().chain(BATOCERA_TEMPLATES) {
            let reference = es_command(&mut es, template.text, &v, &controllers_text);
            let ours = our_command(template.text, &v, &pads);
            let count = counts.entry(template.text).or_default();
            match ours {
                Some(ours) if ours == reference => count[0] += 1,
                ours => {
                    count[if ours.is_some() { 1 } else { 2 }] += 1;
                    let fails = es_fails(
                        &mut es,
                        template,
                        &v,
                        &controllers_text,
                        bin.path(),
                        dir.path(),
                    );
                    let same = !fails
                        && our_command(template.run, &v, &pads).is_some_and(|ours| {
                            let es_run = es_command(&mut es, template.run, &v, &controllers_text);
                            let (ran, out) = run(bin.path(), dir.path(), &ours);
                            !ran && (false, out) == run(bin.path(), dir.path(), &es_run)
                        });
                    let style = !fails
                        && !same
                        && our_command(template.run, &v, &pads).is_some_and(|ours| {
                            let es_run = es_command(&mut es, template.run, &v, &controllers_text);
                            let (ran, out) = run(bin.path(), dir.path(), &ours);
                            let (_, es_out) = run(bin.path(), dir.path(), &es_run);
                            let unescape = |s: &str| {
                                s.replace("\\|", "|")
                                    .replace("\\\t", "\t")
                                    .replace("\\`", "`")
                            };
                            !ran && template.text.contains("\"%ROM%\"") && unescape(&out) == es_out
                        });
                    if same {
                        same_arguments += 1;
                    } else if style {
                        es_style += 1;
                    } else if !fails {
                        unexpected.push(format!(
                            "{template:?} {path:?}: ES's {reference:?} works, ours {ours:?}",
                            template = template.text
                        ));
                    } else if let Some(wrong) = ours_fails(
                        &mut es,
                        template,
                        &v,
                        &pads,
                        &controllers_text,
                        bin.path(),
                        dir.path(),
                    ) {
                        // (where ES fails, ours must hold: the program gets
                        // the value, nothing runs; or the game is refused)
                        unexpected.push(format!(
                            "{template:?} {path:?}: ES's {reference:?} fails, {wrong}",
                            template = template.text
                        ));
                    }
                }
            }
        }
    }
    let total: [usize; 3] = counts
        .values()
        .fold([0; 3], |a, c| [a[0] + c[0], a[1] + c[1], a[2] + c[2]]);
    eprintln!(
        "[es-reference/launch] {} names x {} templates: {} identical to ES's, {} repaired, \
         {} refused (each one an ES failure, but {same_arguments} repairs giving ES's own \
         arguments and {es_style} `%ROM%` repairs in ES's backslash style inside quotes)",
        paths.len(),
        counts.len(),
        total[0],
        total[1],
        total[2]
    );
    for (template, [same, repaired, refused]) in &counts {
        eprintln!("  {same:>5} {repaired:>5} {refused:>5}  {template}");
    }
    assert!(unexpected.is_empty(), "{}", unexpected.join("\n"));
    // the shipped RetroPie and Batocera forms: ES's text for every
    // ordinary name (`-gamename %GAMENAME%` repairs the names Batocera's
    // quotes let expand: `$1`, `$!`, `Q*bert`...)
    for template in ES_TEMPLATES[..5].iter().chain(&BATOCERA_TEMPLATES[..2]) {
        let [_, repaired, refused] = counts[template.text];
        assert!(
            repaired + refused <= HOSTILE.len(),
            "{:?}: {repaired} repaired, {refused} refused",
            template.text
        );
    }
}
