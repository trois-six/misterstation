//! The command line diagnostics (not in ES; Degauss's, re-implemented from
//! its documentation, its code is not used), run over SSH, also while
//! MiSTerStation or a core runs:
//!
//! * `--version`, `-V`;
//! * `--check-install`: what MiSTerStation needs to run on this machine;
//! * `--list-systems`: the systems, the folders found and their cores;
//! * `--audit`: every system loaded, its games and images counted, then
//!   the problems;
//! * `--report --system NAME`: one system in detail;
//! * `--dry-run-launch --system NAME [--game FILE]`: the MGL a launch
//!   would write, or the file it would load.
//!
//! `--home` counts as at a normal start. They read what the next start
//! would read and nothing else: no screen, input device, framebuffer,
//! network or Main_MiSTer command, no log file, and no file written
//! ([`file_system_util::forbid_writes`]). What they print holds names,
//! paths and versions, never a setting's value but the theme's name: no
//! password, token or key.
//!
//! Exit status: 0, 1 when something is wrong, 2 for a wrong command line.
//!
//! See `docs/porting/degauss-system-features.md`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::app::emulation_station::{MISTERSTATION_VERSION_STRING, PROGRAM_BUILT_STRING};
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::mister::spec::{LaunchMode, LaunchPlan, MisterSpec};
use crate::app::mister::{cores, framebuffer};
use crate::app::system_data::{LoadSystemError, SystemData, SystemNode};
use crate::core::settings;
use crate::core::theme_data::ThemeData;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::XmlDocument;

/// What the command line asks.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Version,
    CheckInstall,
    ListSystems,
    Audit,
    Report {
        system: String,
    },
    DryRunLaunch {
        system: String,
        game: Option<String>,
    },
}

/// The diagnostic `argv` asks for; `None`: a normal start. An error: the
/// message for a wrong command line.
fn parse(argv: &[String]) -> Option<Result<Command, String>> {
    let options = argv.get(1..)?;
    let value = |name: &str| {
        let at = options.iter().position(|a| a == name)?;
        options
            .get(at + 1)
            .filter(|v| !v.starts_with("--"))
            .cloned()
    };
    let asked = options.iter().find(|a| {
        matches!(
            a.as_str(),
            "--version"
                | "-V"
                | "--check-install"
                | "--list-systems"
                | "--audit"
                | "--report"
                | "--dry-run-launch"
        )
    })?;
    let system = || value("--system").ok_or_else(|| format!("{asked} needs --system NAME"));
    Some(match asked.as_str() {
        "--version" | "-V" => Ok(Command::Version),
        "--check-install" => Ok(Command::CheckInstall),
        "--list-systems" => Ok(Command::ListSystems),
        "--audit" => Ok(Command::Audit),
        "--report" => system().map(|system| Command::Report { system }),
        _ => system().map(|system| Command::DryRunLaunch {
            system,
            game: value("--game"),
        }),
    })
}

/// Runs the diagnostic `argv` asks for and gives the exit status; `None`
/// when it asks for none (the normal start follows).
pub fn main(argv: &[String]) -> Option<i32> {
    let command = match parse(argv)? {
        Ok(command) => command,
        Err(e) => {
            eprintln!("{e}");
            return Some(2);
        }
    };
    file_system_util::forbid_writes();
    file_system_util::set_exe_path(argv.first().map_or("", String::as_str));
    // as `es_main::parse_args`: before the settings are read
    if let Some(at) = argv.iter().position(|a| a == "--home") {
        let Some(home) = argv.get(at + 1) else {
            eprintln!("Invalid home path supplied.");
            return Some(2);
        };
        file_system_util::set_home_path(home);
    }
    Some(run(&command, &mut std::io::stdout()))
}

/// Prints a line; a closed pipe (`| head`) is not an error.
macro_rules! line {
    ($out:expr, $($arg:tt)*) => {{ let _ = writeln!($out, $($arg)*); }};
}

fn run(command: &Command, out: &mut dyn Write) -> i32 {
    let fine = match command {
        Command::Version => {
            line!(
                out,
                "MiSTerStation {MISTERSTATION_VERSION_STRING}, built {PROGRAM_BUILT_STRING}"
            );
            true
        }
        Command::CheckInstall => check_install(out),
        Command::ListSystems => with_systems(out, list_systems),
        Command::Audit => with_systems(out, audit),
        Command::Report { system } => with_system(out, system, report),
        Command::DryRunLaunch { system, game } => with_system(out, system, |out, _, loaded| {
            dry_run_launch(out, loaded, game.as_deref())
        }),
    };
    i32::from(!fine)
}

fn with_systems(
    out: &mut dyn Write,
    f: impl FnOnce(&mut dyn Write, &[SystemNode]) -> bool,
) -> bool {
    if let Some(systems) = SystemData::declared_systems() {
        return f(out, &systems);
    }
    let path = SystemData::get_config_path(false);
    line!(out, "{path} is missing or cannot be read");
    false
}

fn with_system(
    out: &mut dyn Write,
    name: &str,
    f: impl FnOnce(&mut dyn Write, &SystemNode, &SystemData) -> bool,
) -> bool {
    with_systems(out, |out, systems| {
        let Some(node) = systems.iter().find(|s| s.name().eq_ignore_ascii_case(name)) else {
            line!(out, "No system is named \"{name}\" (see --list-systems)");
            return false;
        };
        match load(node) {
            Ok(system) => {
                let fine = f(out, node, &system);
                system.destroy();
                fine
            }
            Err(e) => {
                line!(out, "{name}: {e}");
                false
            }
        }
    })
}

fn load(node: &SystemNode) -> Result<Rc<SystemData>, &'static str> {
    SystemData::load_declared(node).map_err(|e| match e {
        LoadSystemError::NotFound => "cannot be loaded",
        LoadSystemError::NoPathOrExtension(_) => "no <path> or no <extension>",
    })
}

/// The core of a system: `_Console/NES_20250101.rbf`; an error when it is
/// not installed. `None`: no core of its own (`<command>`, arcade).
fn core_of(spec: Option<&MisterSpec>, storage: &cores::Storage) -> Option<Result<String, String>> {
    let spec = spec.filter(|s| s.mode != LaunchMode::Direct)?;
    let rbf = spec.rbf.as_deref()?;
    Some(
        crate::app::mister::core_variants::spellings(rbf)
            .iter()
            .find_map(|rbf| storage.resolve_rbf(rbf))
            .map(|p| {
                p.strip_prefix(&storage.fat)
                    .unwrap_or(&p)
                    .display()
                    .to_string()
            })
            .ok_or_else(|| rbf.to_owned()),
    )
}

fn core_text(core: Option<&Result<String, String>>) -> String {
    match core {
        None => "no core of its own".into(),
        Some(Ok(core)) => core.clone(),
        Some(Err(rbf)) => format!("{rbf} NOT INSTALLED"),
    }
}

/// The folders of a system that exist.
fn present_folders(node: &SystemNode) -> Vec<String> {
    let mut folders = node.folders();
    folders.retain(|f| Path::new(f).is_dir());
    folders
}

fn list_systems(out: &mut dyn Write, systems: &[SystemNode]) -> bool {
    let storage = cores::Storage::default();
    let mut absent = Vec::new();
    for node in systems {
        let folders = present_folders(node);
        if folders.is_empty() {
            absent.push(node);
            continue;
        }
        let core = core_of(node.mister(), &storage);
        line!(
            out,
            "{:<20} {}  [{}]",
            node.name(),
            folders.join(", "),
            core_text(core.as_ref())
        );
    }
    line!(
        out,
        "{} systems with a folder, {} without:",
        systems.len() - absent.len(),
        absent.len()
    );
    for node in absent {
        line!(out, "{:<20} {}", node.name(), node.folders().join(", "));
    }
    true
}

/// What a loaded system holds.
struct Counts {
    games: usize,
    images: usize,
}

fn count(system: &SystemData) -> Counts {
    let games = system
        .get_root_folder()
        .get_files_recursive(FileType::Game as u32, false);
    let images = games
        .iter()
        .filter(|g| !g.metadata.borrow().get("image").is_empty())
        .count();
    Counts {
        games: games.len(),
        images,
    }
}

/// What is wrong with a system whose folder exists.
fn problems(core: Option<&Result<String, String>>, counts: &Counts, gamelist: bool) -> Vec<String> {
    let mut found = Vec::new();
    if counts.games == 0 {
        found.push("no games".to_owned());
        return found;
    }
    if let Some(Err(rbf)) = core {
        found.push(format!("core {rbf} not installed"));
    }
    if gamelist && counts.images == 0 {
        found.push("a gamelist.xml, but no game has an image".to_owned());
    }
    found
}

fn has_gamelist(system: &SystemData) -> bool {
    Path::new(&system.get_gamelist_path(false)).is_file()
}

fn audit(out: &mut dyn Write, systems: &[SystemNode]) -> bool {
    let storage = cores::Storage::default();
    let (mut loaded, mut games, mut wrong) = (0, 0, Vec::new());
    for node in systems {
        let folders = present_folders(node);
        if folders.is_empty() {
            continue;
        }
        let name = node.name();
        let system = match load(node) {
            Ok(system) => system,
            Err(e) => {
                wrong.push(format!("{name}: {e}"));
                continue;
            }
        };
        let counts = count(&system);
        let core = core_of(node.mister(), &storage);
        line!(
            out,
            "{name:<20} {:>6} games {:>6} images  {}",
            counts.games,
            counts.images,
            folders.join(", ")
        );
        let found = problems(core.as_ref(), &counts, has_gamelist(&system));
        wrong.extend(found.into_iter().map(|p| format!("{name}: {p}")));
        system.destroy();
        loaded += 1;
        games += counts.games;
    }
    line!(
        out,
        "{loaded} systems, {games} games; {} without a folder",
        systems.len() - loaded
    );
    if wrong.is_empty() {
        return true;
    }
    line!(out, "\nProblems:");
    for problem in &wrong {
        line!(out, "  {problem}");
    }
    false
}

fn report(out: &mut dyn Write, node: &SystemNode, system: &SystemData) -> bool {
    line!(out, "name:       {}", node.name());
    line!(out, "full name:  {}", node.full_name());
    for folder in node.folders() {
        let state = if Path::new(&folder).is_dir() {
            ""
        } else {
            "  MISSING"
        };
        line!(out, "folder:     {folder}{state}");
    }
    line!(out, "extensions: {}", system.get_extensions().join(" "));
    let core = core_of(node.mister(), &cores::Storage::default());
    line!(out, "core:       {}", core_text(core.as_ref()));
    let gamelist = has_gamelist(system);
    if gamelist {
        line!(out, "gamelist:   {}", system.get_gamelist_path(false));
    } else {
        line!(out, "gamelist:   none");
    }
    let counts = count(system);
    line!(
        out,
        "games:      {}, {} with an image",
        counts.games,
        counts.images
    );
    let found = problems(core.as_ref(), &counts, gamelist);
    for problem in &found {
        line!(out, "problem:    {problem}");
    }
    found.is_empty()
}

/// The game `wanted` names: its path, its file's name, else a part of
/// it; the first game without one.
fn find_game(system: &SystemData, wanted: Option<&str>) -> Option<FileDataRef> {
    let games = system
        .get_root_folder()
        .get_files_recursive(FileType::Game as u32, false);
    let Some(wanted) = wanted else {
        return games.first().cloned();
    };
    let lower = wanted.to_lowercase();
    let file = |g: &FileDataRef| file_system_util::get_file_name(g.get_path()).to_lowercase();
    games
        .iter()
        .find(|g| g.get_path() == wanted)
        .or_else(|| games.iter().find(|g| file(g) == lower))
        .or_else(|| games.iter().find(|g| file(g).contains(&lower)))
        .cloned()
}

fn dry_run_launch(out: &mut dyn Write, system: &SystemData, game: Option<&str>) -> bool {
    let Some(game) = find_game(system, game) else {
        line!(out, "{}: no such game", system.get_name());
        return false;
    };
    line!(out, "game: {}", game.get_path());
    match game.plan_mister_launch() {
        // ES's launch: its command, before the launch replaces the
        // placeholders (some write files)
        None => {
            let command = &system.get_system_env_data().launch_command;
            line!(out, "command: {command}");
            !command.is_empty()
        }
        Some(Ok(plan)) => print_plan(out, &plan),
        Some(Err(e)) => {
            line!(out, "would not start: {e}");
            false
        }
    }
}

fn print_plan(out: &mut dyn Write, plan: &LaunchPlan) -> bool {
    match plan {
        LaunchPlan::Direct(path) => line!(out, "loads: {}", path.display()),
        LaunchPlan::Mgl(mgl) => match mgl.to_xml() {
            Ok(xml) => line!(out, "MGL:\n{}", xml.trim_end()),
            Err(e) => {
                line!(out, "would not start: {e}");
                return false;
            }
        },
    }
    true
}

/// How a line of `--check-install` stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ok,
    /// Worth knowing, nothing to repair.
    Note,
    Wrong,
}

type Checks = Vec<(State, String)>;

fn check_install(out: &mut dyn Write) -> bool {
    let mister = framebuffer::is_mister();
    line!(
        out,
        "MiSTerStation {MISTERSTATION_VERSION_STRING}, {} mode",
        if mister { "MiSTer" } else { "EmulationStation" }
    );
    let fine = print_checks(out, &check_config());
    #[cfg(any(feature = "mister-system", test))]
    if mister {
        use crate::app::mister::{launcher, menu_core, paths, system::Roots};
        let checks = check_mister(
            &Roots::system(),
            Path::new(paths::CMD_FIFO),
            &menu_core::install_path(),
            launcher::reboot_pending(),
        );
        return print_checks(out, &checks) && fine;
    }
    fine
}

fn print_checks(out: &mut dyn Write, checks: &Checks) -> bool {
    for (state, text) in checks {
        let mark = match state {
            State::Ok => "ok   ",
            State::Note => "note ",
            State::Wrong => "WRONG",
        };
        line!(out, "{mark}  {text}");
    }
    !checks.iter().any(|(state, _)| *state == State::Wrong)
}

/// ES's files, in both modes.
fn check_config() -> Checks {
    let mut checks = Checks::new();
    let folder = PathBuf::from(crate::core::paths::user_es());
    if folder.is_dir() {
        checks.push((State::Ok, format!("configuration: {}", folder.display())));
    } else {
        // a first start creates it
        checks.push((
            State::Note,
            format!("no configuration folder yet: {}", folder.display()),
        ));
    }
    checks.push(check_systems());
    for (file, without) in [
        ("es_settings.cfg", "the defaults apply"),
        ("es_input.cfg", "no controller is configured yet"),
    ] {
        let path = folder.join(file);
        checks.push(if !path.is_file() {
            (State::Note, format!("no {file}: {without}"))
        } else if XmlDocument::new().load_file(&path.to_string_lossy()).ok() {
            (State::Ok, file.to_owned())
        } else {
            (State::Wrong, format!("{} cannot be read", path.display()))
        });
    }
    let sets = ThemeData::get_theme_sets();
    let theme = settings::get_string("ThemeSet");
    checks.push(if sets.is_empty() {
        (State::Wrong, "no theme is installed".to_owned())
    } else if theme.is_empty() || sets.contains_key(&theme) {
        (
            State::Ok,
            format!("theme: {theme} ({} installed)", sets.len()),
        )
    } else {
        // the first one is taken instead
        (State::Note, format!("theme {theme} is not installed"))
    });
    checks
}

fn check_systems() -> (State, String) {
    let es_path = SystemData::get_config_path(false);
    #[cfg(any(feature = "mister-system", test))]
    let (path, refused) = {
        use crate::app::mister::catalogue;
        let choice = catalogue::choose(
            Path::new(&crate::core::paths::user_es()),
            &es_path,
            crate::app::update_check::PROGRAM_VERSION,
            false,
        );
        let refused = choice.refused.map_or_else(String::new, |why| {
            format!("; installed catalogue unused: {why}")
        });
        (choice.path, refused)
    };
    #[cfg(not(any(feature = "mister-system", test)))]
    let (path, refused) = (es_path, "");
    match SystemData::declared_systems() {
        Some(systems) if !systems.is_empty() => (
            State::Ok,
            format!("systems: {} in {path}{refused}", systems.len()),
        ),
        _ => (
            State::Wrong,
            format!("{path} is missing or declares no system{refused}"),
        ),
    }
}

/// The MiSTer around MiSTerStation: Main_MiSTer, its INI, the start at
/// boot. `fifo`: Main's command FIFO; `menu_core`: MiSTerStation's own.
#[cfg(any(feature = "mister-system", test))]
fn check_mister(
    roots: &crate::app::mister::system::Roots,
    fifo: &Path,
    menu_core: &Path,
    reboot_pending: bool,
) -> Checks {
    use crate::app::mister::system::{info, ini, main_root_dir};

    let mut checks = Checks::new();
    let fat = &roots.media_fat;
    checks.push(match info::main_version(&fat.join("MiSTer")) {
        Some(version) => (State::Ok, format!("Main_MiSTer {version}")),
        None => (State::Wrong, "Main_MiSTer's version is unknown".to_owned()),
    });
    if let Some(version) = info::linux_version(roots) {
        checks.push((State::Ok, format!("Linux image {version}")));
    }
    checks.push(if fifo.exists() {
        (State::Ok, "Main_MiSTer takes commands".to_owned())
    } else {
        (
            State::Wrong,
            format!("{} is missing: is Main_MiSTer running?", fifo.display()),
        )
    });
    checks.push(if fat.join("menu.rbf").is_file() {
        (State::Ok, "menu core: menu.rbf".to_owned())
    } else {
        (State::Wrong, "menu.rbf is missing".to_owned())
    });
    checks.push(if menu_core.is_file() {
        (
            State::Ok,
            "MiSTerStation's menu core is installed".to_owned(),
        )
    } else {
        (
            State::Note,
            "MiSTerStation's menu core is not installed (optional)".to_owned(),
        )
    });
    let root = main_root_dir(roots);
    checks.push(match ini::main_ini_path(roots, &root) {
        Some(path) if path.is_file() => (State::Ok, format!("INI in use: {}", path.display())),
        Some(path) => (
            State::Note,
            format!("no {}: Main_MiSTer uses its defaults", path.display()),
        ),
        None => (
            State::Wrong,
            "the INI selected in Main_MiSTer is gone".to_owned(),
        ),
    });
    if ini::main_config(roots, &root).is_some_and(|c| c.uint("fb_terminal") == Some(0)) {
        checks.push((
            State::Wrong,
            "fb_terminal=0: MiSTerStation cannot show its screen".to_owned(),
        ));
    }
    let startup = std::fs::read_to_string(fat.join("linux/user-startup.sh")).unwrap_or_default();
    let starts = startup
        .lines()
        .any(|l| !l.trim_start().starts_with('#') && l.contains("misterstation.sh"));
    checks.push(if starts {
        (State::Ok, "starts at boot (user-startup.sh)".to_owned())
    } else {
        (
            State::Note,
            "not started at boot: Scripts > misterstation starts it".to_owned(),
        )
    });
    if reboot_pending {
        checks.push((
            State::Note,
            "an update waits for a restart: no core can be launched before".to_owned(),
        ));
    }
    checks
}

#[cfg(test)]
mod tests;
