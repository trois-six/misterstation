use std::fs;

use super::super::launcher::{GameChoice, plan_with};
use super::super::mgl::PathStyle;
use super::super::spec::LaunchPlan;
use super::*;
use crate::core::utils::pugixml::XmlDocument;

struct Fake {
    dir: tempfile::TempDir,
}

impl Fake {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn layout(&self) -> Layout {
        Layout::under(self.dir.path())
    }
    /// Creates `rel`, below `/media`.
    fn add(&self, rel: &str) {
        let path = self.dir.path().join("media").join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
    fn missing(&self, query: &Query) -> Vec<String> {
        let media = format!("{}/media/", self.dir.path().display());
        missing(&self.layout(), query)
            .iter()
            .map(|m| m.to_string().replace(&media, ""))
            .collect()
    }
    /// What launching `rom` (below `/media`) with the shipped catalogue's
    /// `system` misses; `None` when it is not checked.
    fn launch(&self, system: &str, rom: &str, choice: &GameChoice) -> Option<Vec<String>> {
        let spec = spec(system);
        let rom = self.dir.path().join("media").join(rom);
        let plan = plan_with(&spec, &rom, PathStyle::Absolute, choice, None).unwrap();
        let LaunchPlan::Mgl(mgl) = plan else {
            panic!("direct")
        };
        Query::launch(&spec, &mgl, &rom).map(|q| self.missing(&q))
    }
}

fn catalogue() -> XmlDocument {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/mister/es_systems.cfg"
    ))
    .unwrap();
    let mut doc = XmlDocument::default();
    assert!(doc.load_string(&text).ok());
    doc
}

fn spec(system: &str) -> MisterSpec {
    let doc = catalogue();
    doc.child("systemList")
        .unwrap()
        .children_named("system")
        .find(|s| s.child("name").is_some_and(|n| n.text().get() == system))
        .and_then(|s| MisterSpec::from_system_node(s).unwrap())
        .unwrap_or_else(|| panic!("no system {system}"))
}

#[test]
fn the_table_is_about_systems_of_the_catalogue() {
    for system in systems() {
        spec(system);
        let first = NEEDS.iter().position(|n| n.0 == system).unwrap();
        let count = needs(system).count();
        assert!(
            NEEDS[first..first + count].iter().all(|n| n.0 == system),
            "{system} is not in one block"
        );
    }
    for (system, home, files, extensions) in NEEDS {
        assert!(!home.is_empty() && !files.is_empty(), "{system}");
        assert!(
            files.split('|').any(|f| !f.starts_with('@')),
            "{system}: nothing to show"
        );
        assert!(
            extensions
                .split(' ')
                .all(|e| extensions.is_empty() || (e.starts_with('.') && e == e.to_lowercase())),
            "{system}: {extensions}"
        );
    }
}

#[test]
fn a_disc_system_game_uses_the_bios_of_the_nes_folder() {
    let f = Fake::new();
    let any = GameChoice::default();
    let asked = ["fat/games/NES/boot.rom / boot0.rom"];
    let of = |system: &str, rom: &str| f.launch(system, rom, &any).unwrap();
    assert_eq!(of("fds", "fat/games/NES/Zelda.fds"), asked);
    assert_eq!(
        of("nes", "fat/games/NES/Zelda.fds"),
        [format!("{} (.fds)", asked[0])]
    );
    assert!(of("nes", "fat/games/NES/Mario.nes").is_empty());
    f.add("fat/games/NES/boot0.rom");
    assert!(of("fds", "fat/games/NES/Zelda.fds").is_empty());
    assert!(of("nes", "fat/games/NES/Zelda.fds").is_empty());
}

#[test]
fn a_set_name_gives_its_own_home_folder() {
    let f = Fake::new();
    let any = GameChoice::default();
    let game = "fat/games/WonderSwan/a.wsc";
    f.add("fat/games/WonderSwan/boot1.rom");
    assert_eq!(
        f.launch("wonderswan", game, &any).unwrap(),
        ["fat/games/WonderSwanColor/boot1.rom (.wsc)"]
    );
    f.add("fat/games/WonderSwanColor/boot1.rom");
    assert!(f.launch("wonderswan", game, &any).unwrap().is_empty());

    // a catalogue that does not keep the core's folder
    let mut old = spec("fds");
    old.same_dir = false;
    f.add("fat/games/NES/boot0.rom");
    let games = [PathBuf::from("/x/a.fds")];
    let query = Query::library(&old, games.iter().map(PathBuf::as_path));
    assert_eq!(f.missing(&query), ["fat/games/FDS/boot.rom / boot0.rom"]);
}

#[test]
fn a_cd_bios_next_to_the_game_will_do() {
    let f = Fake::new();
    let any = GameChoice::default();
    let game = "fat/games/PSX/FF7/FF7.cue";
    assert_eq!(
        f.launch("psx", game, &any).unwrap(),
        ["fat/games/PSX/boot.rom / boot0.rom"]
    );
    f.add("fat/games/PSX/cd_bios.rom");
    assert!(f.launch("psx", game, &any).unwrap().is_empty());

    // the Mega CD only looks in the folder above the game's
    let game = "fat/games/MegaCD/Sonic/Sonic.cue";
    f.add("fat/games/MegaCD/Sonic/cd_bios.rom");
    assert_eq!(f.launch("segacd", game, &any).unwrap().len(), 1);
    f.add("fat/games/MegaCD/cd_bios.rom");
    assert!(f.launch("segacd", game, &any).unwrap().is_empty());
}

#[test]
fn the_first_folder_main_finds_is_the_one() {
    let f = Fake::new();
    let any = GameChoice::default();
    let game = "fat/games/AtariLynx/a.lnx";
    f.add("fat/games/AtariLynx/boot.rom");
    assert!(f.launch("atarilynx", game, &any).unwrap().is_empty());
    f.add("usb0/games/AtariLynx/b.lnx");
    assert_eq!(
        f.launch("atarilynx", game, &any).unwrap(),
        ["usb0/games/AtariLynx/boot.rom / boot0.rom"]
    );
}

#[test]
fn files_kept_elsewhere_will_do() {
    let f = Fake::new();
    let query = |system: &str| {
        let s = spec(system);
        Query::library(&s, std::iter::empty())
    };
    let (jaguar, amiga) = (query("atarijaguar"), query("amiga"));
    assert_eq!((f.missing(&jaguar).len(), f.missing(&amiga).len()), (1, 1));
    f.add("fat/config/Jaguar.f2");
    f.add("fat/KICK.ROM");
    assert!(f.missing(&jaguar).is_empty() && f.missing(&amiga).is_empty());

    let ql = query("ql");
    assert_eq!(f.missing(&ql).len(), 1);
    f.add("fat/_Computer/QL.rom");
    assert!(f.missing(&ql).is_empty());
}

#[test]
fn another_core_is_not_judged() {
    let f = Fake::new();
    let choice = GameChoice {
        core: "_Console/Other".into(),
        ..GameChoice::default()
    };
    assert_eq!(f.launch("psx", "fat/games/PSX/a.cue", &choice), None);
    // the core the system names, chosen by hand
    let choice = GameChoice {
        core: "_Unstable/PSX_unstable".into(),
        ..GameChoice::default()
    };
    assert!(f.launch("psx", "fat/games/PSX/a.cue", &choice).is_some());
    assert!(!knows("snes9x") && knows("snes"));
}
