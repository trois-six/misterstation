use super::*;
use crate::app::mister::system::Roots;

fn args(text: &str) -> Vec<String> {
    std::iter::once("misterstation")
        .chain(text.split_whitespace())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_command_line_is_told_from_a_normal_start() {
    for normal in ["", "--home /x --debug", "--system nes", "--help"] {
        assert_eq!(parse(&args(normal)), None, "{normal}");
    }
    assert_eq!(parse(&args("-V")), Some(Ok(Command::Version)));
    assert_eq!(parse(&args("--home /x --audit")), Some(Ok(Command::Audit)));
    assert_eq!(
        parse(&args("--dry-run-launch --system nes --game a.nes")),
        Some(Ok(Command::DryRunLaunch {
            system: "nes".into(),
            game: Some("a.nes".into())
        }))
    );
    for wrong in [
        "--report",
        "--report --system",
        "--dry-run-launch --system --game",
    ] {
        assert!(matches!(parse(&args(wrong)), Some(Err(_))), "{wrong}");
    }
}

#[test]
fn problems_are_named() {
    let counts = |games, images| Counts { games, images };
    let missing = Err("_Console/NES".to_owned());
    assert_eq!(problems(Some(&missing), &counts(0, 0), true), ["no games"]);
    assert_eq!(
        problems(Some(&missing), &counts(2, 0), true),
        [
            "core _Console/NES not installed",
            "a gamelist.xml, but no game has an image"
        ]
    );
    let there = Ok("_Console/NES_20250101.rbf".to_owned());
    assert!(problems(Some(&there), &counts(2, 1), true).is_empty());
    assert!(problems(None, &counts(2, 0), false).is_empty());
}

#[test]
fn the_mister_side_is_checked() {
    let t = tempfile::tempdir().unwrap();
    let roots = Roots::under(t.path());
    let fat = &roots.media_fat;
    std::fs::create_dir_all(fat.join("linux")).unwrap();
    let fifo = t.path().join("fifo");
    let own = t.path().join("misterstation-menu.rbf");
    let wrong = |checks: &Checks| -> Vec<String> {
        checks
            .iter()
            .filter(|(s, _)| *s == State::Wrong)
            .map(|(_, t)| t.clone())
            .collect()
    };
    let checks = check_mister(&roots, &fifo, &own, true);
    assert_eq!(wrong(&checks).len(), 3, "{checks:?}");
    assert!(checks.last().unwrap().1.contains("restart"));

    std::fs::write(fat.join("MiSTer"), b"\0$VER:261203\0").unwrap();
    for (file, text) in [
        ("menu.rbf", ""),
        ("MiSTer.ini", "[MiSTer]\nfb_terminal=0\n"),
        (
            "linux/user-startup.sh",
            "/media/fat/Scripts/misterstation.sh --boot &\n",
        ),
    ] {
        std::fs::write(fat.join(file), text).unwrap();
    }
    std::fs::write(&fifo, "").unwrap();
    let checks = check_mister(&roots, &fifo, &own, false);
    let text: Vec<&str> = checks.iter().map(|(_, t)| t.as_str()).collect();
    assert!(
        text.contains(&"starts at boot (user-startup.sh)"),
        "{text:?}"
    );
    assert!(
        wrong(&checks)
            .iter()
            .any(|t| t.starts_with("fb_terminal=0")),
        "{checks:?}"
    );
}
