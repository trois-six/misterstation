//! Tests of the running game's save states and achievements.

use super::*;
use crate::app::retro_achievements::tests::Fixtures;
use crate::app::services;
use crate::app::system_data::SystemDataRef;
use crate::app::views::view_controller::test_util::{Env, load_systems, setup, unload_systems};
use crate::core::system_conf;

fn game(system: &SystemDataRef, name: &str) -> FileDataRef {
    let children = system.get_root_folder().get_children();
    children
        .iter()
        .find(|g| g.get_name() == name)
        .unwrap()
        .clone()
}

/// A file of a core's save-state folder, `age` seconds old.
fn state(path: &std::path::Path, age: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let time = std::time::SystemTime::now() - Duration::from_secs(age);
    file.set_modified(time).unwrap();
}

/// A MiSTer whose games are SNES' and an unknown core's, with
/// Main_MiSTer's states under `root`.
fn mister(env: &Env, root: &std::path::Path) -> Vec<SystemDataRef> {
    save_states::reset();
    save_states::set_mister_for_tests(Some(root.to_str().unwrap()));
    env.write("snes/Mario.nes", "");
    env.write("other/Game.nes", "");
    load_systems(
        env,
        &[
            (
                "snes",
                r#"<mister rbf="_Console/SNES" type="f" index="0"/>"#,
            ),
            (
                "other",
                r#"<mister rbf="_Console/NoStates" type="f" index="0"/>"#,
            ),
        ],
    )
}

fn end_mister() {
    save_states::set_mister_for_tests(None);
    save_states::reset();
    unload_systems();
}

fn system<'a>(systems: &'a [SystemDataRef], name: &str) -> &'a SystemDataRef {
    systems.iter().find(|s| s.get_name() == name).unwrap()
}

#[test]
fn a_mister_core_s_states_are_listed_and_loaded_on_a_new_launch() {
    let env = setup();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("SNES");
    let systems = mister(&env, root.path());
    let mario = game(system(&systems, "snes"), "Mario");
    state(&dir.join("Mario_1.ss"), 100);
    let running = RunningGame::new(&mario, String::new());
    // saved while the game runs: the folder is listed at each request
    state(&dir.join("Mario_3.ss"), 10);
    let json = running.states_json();
    let (newest, oldest) = (json.find("\"SLOT 3\""), json.find("\"SLOT 1\""));
    assert!(newest.unwrap() < oldest.unwrap(), "{json}");
    assert!(json.starts_with(r#"[{"id":3,"title":"SLOT 3","subtitle":""#));
    assert!(json.contains(r#""image":"""#));

    assert_eq!(running.restart_at(2), Err(LoadError::NoSuchState));
    let restart = running.restart_at(1).unwrap();
    restart.launch(&mario);
    assert_eq!(save_states::take_launched_for_tests().len(), 1);
    let (_, picked) = save_states::pending_for_tests().unwrap();
    assert_eq!(picked.slot, 1);
    crate::app::mister::launcher::set_pending_state_load(None);

    // the game did not end when asked: not launched again later
    if let Some(at) = Instant::now().checked_sub(RESTART_WITHIN + Duration::from_secs(1)) {
        Restart { at, ..restart }.launch(&mario);
        assert!(save_states::take_launched_for_tests().is_empty());
    }

    // a core without a known shortcut: listed, not loaded
    let other = game(system(&systems, "other"), "Game");
    state(&root.path().join("NoStates/Game_2.ss"), 5);
    let running = RunningGame::new(&other, String::new());
    assert!(running.states_json().contains("SLOT 2"));
    assert_eq!(running.restart_at(2), Err(LoadError::CoreCannotLoad));
    end_mister();
}

#[test]
fn the_state_asked_for_is_found_after_a_renumbering() {
    let _lock = crate::core::test_lock::lock();
    let state = |slot: i32, file: &str, date: i64| {
        let mut s = SaveState::pseudo(slot);
        file.clone_into(&mut s.file_name);
        s.creation_date = date;
        Rc::new(s)
    };
    let restart = Restart {
        creation_date: 20,
        file_name: "g.state2".to_owned(),
        slot: 2,
        at: Instant::now(),
    };
    let found = |states: &[Rc<SaveState>]| restart.find(states).map(|s| s.file_name.clone());
    // renamed: the date
    let states = [state(2, "g.state2", 30), state(1, "g.state1", 20)];
    assert_eq!(found(&states).as_deref(), Some("g.state1"));
    // two of the same second: the file too
    let states = [state(1, "g.state1", 20), state(2, "g.state2", 20)];
    assert_eq!(found(&states).as_deref(), Some("g.state2"));
    // written again: the file
    let states = [state(1, "g.state1", 10), state(3, "g.state2", 40)];
    assert_eq!(found(&states).as_deref(), Some("g.state2"));
    // else the slot
    let states = [state(1, "a", 10), state(2, "b", 40)];
    assert_eq!(found(&states).as_deref(), Some("b"));
    assert_eq!(found(&[]), None);
}

#[test]
fn the_account_s_progress_is_asked_once_a_minute() {
    let env = setup();
    let root = tempfile::tempdir().unwrap();
    let systems = mister(&env, root.path());
    let mario = game(system(&systems, "snes"), "Mario");
    state(&root.path().join("SNES/Mario_1.ss"), 100);
    let site = Arc::new(Fixtures::default());
    ra::set_test_transport(Some(site.clone()));

    // no account, then no achievements for the game: nothing asked
    let running = RunningGame::new(&mario, String::new());
    assert_eq!(running.achievements_json(), "[]");
    assert_eq!(running.achievements_summary(), "");
    system_conf::set(ra::ENABLED, "1");
    system_conf::set(ra::USERNAME, "xelnia");
    system_conf::set(ra::API_KEY, "key");
    let running = RunningGame::new(&mario, String::new());
    assert_eq!(running.achievements_json(), "[]");
    assert!(site.take_log().is_empty());

    mario.metadata.borrow_mut().set("cheevosId", "1".to_owned());
    let running = RunningGame::new(&mario, String::new());
    assert!(site.take_log().is_empty(), "nothing asked at the launch");
    assert_eq!(running.achievements_summary(), "50% (2 of 4)");
    let json = running.achievements_json();
    assert_eq!(site.take_log().len(), 1);
    assert!(
        json.starts_with(
            r#"[{"id":11,"title":"Ring Collector","subtitle":"5 Points - Collect 100 rings","image":"https://media.retroachievements.org/Badge/250338.png"}"#
        ),
        "{json}"
    );
    assert!(json.contains("Badge/250336_lock.png"));

    // hardcore: the softcore unlock does not count; Main_MiSTer earns
    // nothing here, so its states stay available
    system_conf::set("global.retroachievements.hardcore", "1");
    let running = RunningGame::new(&mario, String::new());
    assert_eq!(
        running.achievements_summary(),
        "25% (1 of 4) - HARDCORE MODE"
    );
    assert!(
        running
            .achievements_json()
            .contains("Badge/250337_lock.png")
    );
    assert!(running.states_json().contains("SLOT 1"));

    // the site down when a refresh is due: the last answer kept
    ra::set_test_transport(Some(Arc::new(Fixtures {
        fail: Some("down".to_owned()),
        ..Fixtures::default()
    })));
    lock(&running.achievements.as_ref().unwrap().progress).asked = None;
    assert_eq!(
        running.achievements_summary(),
        "25% (1 of 4) - HARDCORE MODE"
    );

    ra::set_test_transport(None);
    for key in [
        ra::ENABLED,
        ra::USERNAME,
        ra::API_KEY,
        "global.retroachievements.hardcore",
    ] {
        system_conf::set(key, "");
    }
    end_mister();
}

#[test]
fn a_restart_needs_a_running_game() {
    let _lock = crate::core::test_lock::lock();
    assert_eq!(services::restart_at_state(1), Err(LoadError::NoSuchState));
    assert_eq!(slot_of(" -1\n"), Some(-1));
    assert_eq!(slot_of("one"), None);
    assert_ne!(etag("a"), etag("b"));
    assert_eq!(message("OK"), r#"{"msg":"OK"}"#);
}
