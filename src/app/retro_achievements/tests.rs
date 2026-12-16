//! RetroAchievements: the web API on recorded responses
//! (`tests/fixtures/retroachievements/`), the account and RetroArch
//! settings, the session cache and the indexing run. No network.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::app::guis::test_util::Fixture;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemDataRef;

/// A recorded response of `tests/fixtures/retroachievements/`.
pub fn fixture(name: &str) -> String {
    crate::test_support::fixture_string(&format!("retroachievements/{name}"))
}

/// The recorded responses, by request; the requests are logged (without
/// the web API key).
#[derive(Default)]
pub struct Fixtures {
    pub log: Mutex<Vec<String>>,
    /// Every request fails with this message.
    pub fail: Option<String>,
}

impl Transport for Fixtures {
    fn fetch(&self, url: &str, post: Option<&str>) -> Result<String, String> {
        let shown = url.split("&y=").next().unwrap_or(url).to_owned();
        let shown = match post {
            Some(p) => format!("POST {shown} {p}"),
            None => shown,
        };
        self.log.lock().unwrap().push(shown);
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        if url.contains("API_GetUserSummary") {
            Ok(fixture("user_summary.json"))
        } else if url.contains("API_GetGameInfoAndUserProgress") {
            Ok(fixture("game_info_and_user_progress.json"))
        } else if url.contains("API_GetGameList") && url.contains("i=1&") {
            Ok(fixture("game_list_1.json"))
        } else if url.contains("API_GetGameList") {
            Ok("[]".to_owned())
        } else if post.is_some_and(|p| p.contains("p=good")) {
            Ok(fixture("login_success.json"))
        } else {
            Ok(fixture("login_failure.json"))
        }
    }
}

impl Fixtures {
    pub fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

/// The test fixture, with the RetroAchievements keys cleared before and
/// after.
pub struct Env {
    pub f: Fixture,
}

impl Env {
    pub fn new() -> Self {
        let f = Fixture::new();
        clean();
        Self { f }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        clean();
        set_test_transport(None);
    }
}

/// Clears the keys these tests set (the settings are process-wide).
fn clean() {
    for prefix in ["global.retroachievements", "global.retroarch."] {
        for key in system_conf::keys_starting_with(prefix) {
            system_conf::set(&key, "");
        }
    }
    settings::set_bool("RetroachievementsMenuitem", true);
    settings::set_bool("CheevosCheckIndexesAtStart", false);
    cache::clear();
    TOKEN_CHECKED.with(|c| *c.borrow_mut() = None);
}

fn account() -> Account {
    Account {
        user: "xelnia".to_owned(),
        api_key: "KEY".to_owned(),
    }
}

#[test]
fn user_summary_and_profile() {
    let t = Fixtures::default();
    let summary = get_user_summary(&t, &account(), 100);
    assert_eq!(
        t.take_log(),
        vec!["https://retroachievements.org/API/API_GetUserSummary.php?u=xelnia&g=100&a=100"]
    );
    assert_eq!(summary.username, "xelnia");
    assert_eq!(summary.rank, "4616");
    assert_eq!(summary.recently_played.len(), 3);
    assert_eq!(summary.awarded["1"].num_achieved_hardcore, 2);

    let info = to_retro_achievement_info(&summary);
    assert_eq!(info.username, "xelnia");
    assert_eq!(info.points, "8317");
    assert_eq!(info.total_points, "26760");
    // TotalSoftcorePoints is given (0)
    assert_eq!(info.soft_points, "0");
    assert_eq!(info.rank, "4616 / 45654");
    assert_eq!(info.registered, "2021-12-20 03:13:20");
    assert_eq!(
        info.userpic,
        "https://media.retroachievements.org/UserPic/xelnia.png"
    );
    // the game without any achievement won is left out
    let names: Vec<&str> = info.games.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Crazy Kong", "Sonic the Hedgehog"]);
    let sonic = &info.games[1];
    assert_eq!(sonic.id, "1");
    assert_eq!(sonic.console_name, "Mega Drive");
    assert_eq!(
        sonic.badge,
        "https://media.retroachievements.org/Images/067895.png"
    );
    assert_eq!(
        (
            sonic.won_achievements_softcore,
            sonic.won_achievements_hardcore
        ),
        (5, 2)
    );
    assert_eq!(
        (
            sonic.score_softcore,
            sonic.score_hardcore,
            sonic.possible_score
        ),
        (60, 20, 400)
    );

    // without TotalSoftcorePoints: total minus hardcore
    let mut summary = summary;
    summary.total_softcore_points.clear();
    assert_eq!(to_retro_achievement_info(&summary).soft_points, "18443");
}

#[test]
fn profile_errors() {
    // no key: no request
    let t = Fixtures::default();
    let no_key = Account {
        api_key: String::new(),
        ..account()
    };
    let info = to_retro_achievement_info(&get_user_summary(&t, &no_key, 100));
    assert!(t.take_log().is_empty());
    assert_eq!(info.error, API_KEY_REQUIRED);
    assert!(info.username.is_empty());

    // a transport error
    let t = Fixtures {
        fail: Some("Could not resolve hostname".to_owned()),
        ..Fixtures::default()
    };
    let info = to_retro_achievement_info(&get_user_summary(&t, &account(), 100));
    assert_eq!(info.error, "Could not resolve hostname");

    // not JSON
    let summary = parse_user_summary("<html>", "xelnia");
    assert_eq!(summary.status, "INVALID CONTENT");
    assert_eq!(to_retro_achievement_info(&summary).error, "INVALID CONTENT");
}

#[test]
fn game_progress_sorted_earned_first() {
    let t = Fixtures::default();
    let info = get_game_info_and_user_progress(&t, &account(), 1);
    assert_eq!(
        t.take_log(),
        vec!["https://retroachievements.org/API/API_GetGameInfoAndUserProgress.php?u=xelnia&g=1"]
    );
    assert_eq!(info.id, 1);
    assert_eq!(info.title, "Sonic the Hedgehog");
    assert_eq!(info.num_achievements, 4);
    assert_eq!(
        (info.num_awarded_to_user, info.num_awarded_to_user_hardcore),
        (2, 1)
    );
    let order: Vec<&str> = info.achievements.iter().map(|a| a.id.as_str()).collect();
    // earned (hardcore first), then by display order
    assert_eq!(order, ["11", "10", "12", "9"]);
    assert_eq!(info.points(), (15, 68));
    assert_eq!(
        info.achievements[0].badge_url(),
        "https://media.retroachievements.org/Badge/250338.png"
    );
    assert_eq!(
        info.achievements[3].badge_url(),
        "https://media.retroachievements.org/Badge/250336_lock.png"
    );
    assert_eq!(
        info.image_url(),
        "https://media.retroachievements.org/Images/067895.png"
    );

    // errors: id 0, the message as title
    let t = Fixtures {
        fail: Some("Timeout was reached".to_owned()),
        ..Fixtures::default()
    };
    let info = get_game_info_and_user_progress(&t, &account(), 1);
    assert_eq!((info.id, info.title.as_str()), (0, "Timeout was reached"));
    let info = parse_game_info_and_user_progress("nope");
    assert_eq!((info.id, info.title.as_str()), (0, ""));
}

#[test]
fn login_gives_a_token_or_the_error() {
    let t = Fixtures::default();
    assert_eq!(
        login(&t, "xelnia", "good pass"),
        Ok("6r7dKNcsI8M2LW0U".to_owned())
    );
    assert_eq!(
        t.take_log(),
        vec!["POST https://retroachievements.org/dorequest.php r=login2&u=xelnia&p=good%20pass"]
    );
    assert_eq!(
        login(&t, "xelnia", "bad"),
        Err("Invalid User/Password combination. Please try again".to_owned())
    );
    assert_eq!(login(&t, "", "x"), Err(ACCOUNT_REQUIRED.to_owned()));
    assert_eq!(login(&t, "x", ""), Err(ACCOUNT_REQUIRED.to_owned()));
}

#[test]
fn game_lists_make_the_hash_library() {
    let t = Fixtures::default();
    let library = get_game_list(&t, &account(), &[1, 4]).unwrap();
    assert_eq!(
        t.take_log(),
        vec![
            "https://retroachievements.org/API/API_GetGameList.php?i=1&f=1&h=1",
            "https://retroachievements.org/API/API_GetGameList.php?i=4&f=1&h=1",
        ]
    );
    assert_eq!(library.len(), 4);
    assert_eq!(library["32C17D2D007C7599DE30E781FEEDDF58"], "1");
    assert_eq!(library["A13AB653A20FB383337FAB1E52DDB0DF"], "3684");
    // a game without achievements is not matched
    assert!(!library.contains_key("37726C60B139A45ED67EDD82EC716959"));

    let no_key = Account {
        api_key: String::new(),
        ..account()
    };
    assert_eq!(
        get_game_list(&t, &no_key, &[1]),
        Err(API_KEY_REQUIRED.to_owned())
    );
    let mut lib = HashLibrary::new();
    assert!(parse_game_list("{}", &mut lib).is_err());
}

#[test]
fn retroarch_options_follow_the_settings() {
    let _env = Env::new();
    let key = |k: &str| system_conf::get(&format!("global.retroarch.{k}"));

    // never enabled: nothing written
    sync_retroarch_options();
    assert_eq!(key("cheevos_enable"), "");

    system_conf::set_bool(ENABLED, true);
    system_conf::set(USERNAME, "xelnia");
    system_conf::set(TOKEN, "tok");
    system_conf::set_bool("global.retroachievements.hardcore", true);
    system_conf::set(SOUND, "chime");
    sync_retroarch_options();
    assert_eq!(key("cheevos_enable"), "true");
    assert_eq!(key("cheevos_username"), "xelnia");
    assert_eq!(key("cheevos_token"), "tok");
    assert_eq!(key("cheevos_hardcore_mode_enable"), "true");
    assert_eq!(key("cheevos_leaderboards_enable"), "false");
    assert_eq!(key("cheevos_unlock_sound_enable"), "true");
    // the password is not given to RetroArch
    assert_eq!(key("cheevos_password"), "");
    // the options engine writes them for RetroArch
    let config = crate::app::custom_features::retroarch_config(
        &crate::app::custom_features::game_options("megadrive", "/roms/a.md"),
    );
    assert!(config.contains("cheevos_enable = \"true\"\n"));
    assert!(config.contains("cheevos_token = \"tok\"\n"));

    system_conf::set_bool(ENABLED, false);
    sync_retroarch_options();
    assert_eq!(key("cheevos_enable"), "false");
    assert_eq!(key("cheevos_username"), "");
    assert_eq!(key("cheevos_hardcore_mode_enable"), "");
}

#[test]
fn main_menu_entry_needs_a_user() {
    let _env = Env::new();
    assert!(!main_menu_entry());
    system_conf::set_bool(ENABLED, true);
    assert!(!main_menu_entry());
    system_conf::set(USERNAME, "xelnia");
    assert!(is_active());
    assert!(main_menu_entry());
    settings::set_bool("RetroachievementsMenuitem", false);
    assert!(!main_menu_entry());
    settings::set_bool("RetroachievementsMenuitem", true);
}

#[test]
fn token_renewal_once_per_period() {
    let _env = Env::new();
    TOKEN_CHECKED.with(|c| *c.borrow_mut() = None);
    // off: no renewal
    assert_eq!(token_renewal(), None);
    system_conf::set_bool(ENABLED, true);
    system_conf::set(USERNAME, "xelnia");
    // no password: nothing to renew with
    assert_eq!(token_renewal(), None);
    system_conf::set(PASSWORD, "good");
    assert_eq!(
        token_renewal(),
        Some(("xelnia".to_owned(), "good".to_owned()))
    );
    // checked: not again before 120 minutes
    assert_eq!(token_renewal(), None);
    TOKEN_CHECKED.with(|c| {
        *c.borrow_mut() = Instant::now().checked_sub(TOKEN_REFRESH + Duration::from_secs(1));
    });
    assert!(token_renewal().is_some());

    apply_token(Ok("new".to_owned()));
    assert_eq!(system_conf::get(TOKEN), "new");
    assert_eq!(system_conf::get("global.retroarch.cheevos_token"), "new");
    // an error keeps the token
    apply_token(Err("down".to_owned()));
    assert_eq!(system_conf::get(TOKEN), "new");
    TOKEN_CHECKED.with(|c| *c.borrow_mut() = None);
}

#[test]
fn session_cache() {
    cache::clear();
    let info = RetroAchievementInfo {
        username: "xelnia".to_owned(),
        ..RetroAchievementInfo::default()
    };
    assert_eq!(cache::profile(), None);
    cache::set_profile(&info);
    assert_eq!(cache::profile(), Some(info));
    for id in 0..(cache::MAX_GAMES as i32 + 2) {
        cache::set_game(&GameInfoAndUserProgress {
            id,
            ..GameInfoAndUserProgress::default()
        });
    }
    // the oldest are dropped
    assert_eq!(cache::game(0), None);
    assert_eq!(cache::game(1), None);
    assert!(cache::game(2).is_some());
    cache::clear();
    assert_eq!(cache::profile(), None);
    assert_eq!(cache::game(5), None);
}

/// A Mega Drive system with `files` (name, content), registered.
pub fn megadrive(f: &Fixture, files: &[(&str, &[u8])]) -> SystemDataRef {
    let names: Vec<&str> = files.iter().map(|(n, _)| *n).collect();
    let sys = f.system("megadrive", &[PlatformId::SegaMegaDrive], &names);
    for (name, data) in files {
        std::fs::write(format!("{}/megadrive/{name}", f.roms), data).unwrap();
    }
    system_data::with_system_vector(|v| v.push(sys.clone()));
    sys
}

pub fn game(sys: &SystemDataRef, name: &str) -> FileDataRef {
    crate::app::guis::test_util::child(sys.get_root_folder(), name)
}

/// Runs the UI thread's posted functions until `done`.
pub fn pump_until(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(mut posted) = window::take_posted() {
            window::process_posted_functions(&mut posted);
        }
        if done() {
            // what the workers posted last
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(2));
                if let Some(mut posted) = window::take_posted() {
                    window::process_posted_functions(&mut posted);
                }
            }
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Updates the window until the busy popup on top (of result `T`) has
/// handed over its result.
pub fn run_loading<T: Send + 'static>() {
    use crate::app::guis::gui_settings::test_util::top_is;
    let deadline = Instant::now() + Duration::from_secs(30);
    while top_is::<GuiLoading<T>>() {
        assert!(Instant::now() < deadline, "the busy popup stays");
        window::update(16);
        window::flush_deferred();
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn indexing_hashes_and_matches_games() {
    let env = Env::new();
    let f = &env.f;
    let t = Arc::new(Fixtures::default());
    set_test_transport(Some(t.clone()));
    system_conf::set(API_KEY, "KEY");

    let sys = megadrive(
        f,
        &[
            ("sonic.nes", b"MiSTerStation RetroAchievements test ROM"),
            ("hack.nes", b"Another ROM"),
            ("old.nes", b"cached"),
        ],
    );
    // a game hashed before its set was published: it gets its id now
    game(&sys, "old")
        .metadata
        .borrow_mut()
        .set("cheevosHash", "8BD4A97783CDA077C342173DF0A9B51E");

    let (games, consoles) = games_to_index(IndexType::Cheevos, false, None);
    let mut names: Vec<String> = games.iter().map(|g| g.get_name()).collect();
    names.sort();
    // already hashed games are skipped
    assert_eq!(names, ["hack", "sonic"]);
    assert_eq!(consoles, [1]);
    // the netplay CRC32 only: the system has no netplay
    assert!(games_to_index(IndexType::Netplay, true, None).0.is_empty());
    let other: HashSet<String> = ["snes".to_owned()].into_iter().collect();
    assert!(
        games_to_index(IndexType::Cheevos, false, Some(&other))
            .0
            .is_empty()
    );

    start_indexing(IndexType::Cheevos, false, true, None);
    pump_until(|| !DOWNLOADING.with(std::cell::Cell::get) && !hasher::is_running());
    // the hasher's last results reach the UI thread
    pump_until(|| {
        !game(&sys, "sonic")
            .metadata
            .borrow()
            .get("cheevosId")
            .is_empty()
    });
    pump_until(|| {
        !game(&sys, "hack")
            .metadata
            .borrow()
            .get("cheevosHash")
            .is_empty()
    });

    assert_eq!(
        t.take_log(),
        vec!["https://retroachievements.org/API/API_GetGameList.php?i=1&f=1&h=1"]
    );
    let md = |name: &str| {
        let g = game(&sys, name);
        let md = g.metadata.borrow();
        (
            md.get("cheevosHash").to_owned(),
            md.get("cheevosId").to_owned(),
        )
    };
    assert_eq!(
        md("sonic"),
        (
            "32C17D2D007C7599DE30E781FEEDDF58".to_owned(),
            "1".to_owned()
        )
    );
    // hashed, but its game has no achievements
    assert_eq!(
        md("hack"),
        ("37726C60B139A45ED67EDD82EC716959".to_owned(), String::new())
    );
    assert_eq!(md("old").1, "3684");

    // the local games by id
    let games = local_games();
    assert_eq!(games["1"].get_name(), "sonic");
    assert_eq!(
        find_game("3684").map(|g| g.get_name()),
        Some("old".to_owned())
    );
    assert!(find_game("").is_none());

    // everything is indexed: nothing to do, silently
    start_indexing(IndexType::Cheevos, false, true, None);
    assert!(!DOWNLOADING.with(std::cell::Cell::get));
    assert!(t.take_log().is_empty());
}

#[test]
fn indexing_errors_and_nothing_to_index() {
    let env = Env::new();
    let f = &env.f;
    let t = Arc::new(Fixtures {
        fail: Some("Couldn't resolve host name".to_owned()),
        ..Fixtures::default()
    });
    set_test_transport(Some(t.clone()));
    system_conf::set(API_KEY, "KEY");

    // no game: a message (not silent)
    start_indexing(IndexType::Cheevos, false, false, None);
    window::flush_deferred();
    assert!(crate::app::guis::gui_settings::test_util::top_is::<GuiMsgBox>());
    crate::app::guis::test_util::clear_stack();

    let sys = megadrive(
        f,
        &[("sonic.nes", b"MiSTerStation RetroAchievements test ROM")],
    );
    // the download fails: the message, nothing hashed
    start_indexing(IndexType::Cheevos, false, false, None);
    assert!(crate::app::guis::gui_settings::test_util::top_is::<
        GuiLoading<Result<HashLibrary, String>>,
    >());
    run_loading::<Result<HashLibrary, String>>();
    assert!(crate::app::guis::gui_settings::test_util::top_is::<GuiMsgBox>());
    assert!(!DOWNLOADING.with(std::cell::Cell::get));
    assert!(!hasher::is_running());
    assert_eq!(game(&sys, "sonic").metadata.borrow().get("cheevosHash"), "");
    crate::app::guis::test_util::clear_stack();
}

#[test]
fn mister_unlocking_is_display_only_until_detected() {
    set_mister_unlock_for_test(MisterDetection::NotYet);
    assert_eq!(mister_unlock_support(), None);
    assert!(!mister_unlock_detected());
    set_mister_unlock_for_test(MisterDetection::Done(None));
    assert_eq!(mister_unlock_support(), None);
    assert!(mister_unlock_detected());
    set_mister_unlock_for_test(MisterDetection::NotYet);
}

/// rcheevos' marker, wherever it is in the binary (across two 64 KB
/// chunks too).
#[test]
fn main_mister_s_rcheevos_marker() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("MiSTer");
    assert!(!has_rcheevos_marker(&file));
    for at in [0, 1000, 64 * 1024 - 4, 64 * 1024, 200_000] {
        let mut data = vec![0u8; 200_000 + 16];
        data[at..at + 13].copy_from_slice(b"rcheevos/11.6");
        std::fs::write(&file, &data).unwrap();
        assert!(has_rcheevos_marker(&file), "marker at {at}");
    }
    let mut data = vec![b'r'; 300_000];
    data[150_000..150_008].copy_from_slice(b"rcheevos");
    std::fs::write(&file, &data).unwrap();
    assert!(!has_rcheevos_marker(&file));
}

/// The running `MiSTer` process's binary, else `/media/fat/MiSTer`.
#[test]
fn main_mister_binary_of_the_running_process() {
    let proc = tempfile::tempdir().unwrap();
    assert_eq!(
        main_mister_binary(proc.path()),
        std::path::PathBuf::from(MISTER_BINARY)
    );
    for (pid, comm) in [("1", "init\n"), ("self", "MiSTer\n"), ("812", "MiSTer\n")] {
        std::fs::create_dir_all(proc.path().join(pid)).unwrap();
        std::fs::write(proc.path().join(pid).join("comm"), comm).unwrap();
    }
    assert_eq!(main_mister_binary(proc.path()), proc.path().join("812/exe"));
}

/// The RetroAchievements Main Update_All and the installer select:
/// `MiSTer.ini`'s `[RA_*] main=MiSTer_RA` names it, the menu running the
/// official Main.
#[test]
fn the_mains_mister_ini_selects_are_checked_too() {
    let proc = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    assert_eq!(
        mister_main_candidates(proc.path(), r),
        [std::path::PathBuf::from(MISTER_BINARY)]
    );
    std::fs::write(
        r.join("MiSTer.ini"),
        "[MiSTer]\nmain=MiSTer ; the official one\n\n[RA_*]\nMAIN = MiSTer_RA\n\
         [A0CD-*]\n;main=MiSTer_Physical-CD\n[DVD]\nmain=/abs/MiSTer_DVD\n[X]\nmain=gone\n",
    )
    .unwrap();
    std::fs::write(r.join("MiSTer_RA"), b"..rcheevos/12.5..").unwrap();
    std::fs::write(r.join("MiSTer"), b"plain").unwrap();
    let found = mister_main_candidates(proc.path(), r);
    // the official Main, MiSTer_RA; the commented, missing ones left out
    assert_eq!(found[1..], [r.join("MiSTer"), r.join("MiSTer_RA")]);
    assert!(has_rcheevos_marker(&found[2]));
    assert_eq!(
        ini_main_values("main=a\n  Main b\nmainx=c\n; main=d\nmain=\n"),
        ["a", "b"]
    );
}

fn set(key: &'static str, value: &str) -> (&'static str, Option<String>) {
    (key, Some(value.to_owned()))
}

/// The edited lines of Main_MiSTer's configuration; the other lines,
/// comments, order and line ends kept; one line per edited key; keys
/// matched trimmed and in any case (review W2-7).
#[test]
fn main_mister_configuration_text() {
    assert_eq!(
        mister_config_text(
            "",
            &[
                set("username", "u"),
                set("password", "p"),
                set("hardcore", "1")
            ]
        )
        .unwrap(),
        "username=u\npassword=p\nhardcore=1\n"
    );
    let old =
        "# account\nUserName =old\npopup_position=left\n password=x\nusername=dup\n#hardcore=1\n";
    assert_eq!(
        mister_config_text(old, &[set("username", "new"), set("hardcore", "0")]).unwrap(),
        "# account\nusername=new\npopup_position=left\n password=x\n#hardcore=1\nhardcore=0\n"
    );
    assert_eq!(
        mister_config_text(old, &[("username", None), ("password", None)]).unwrap(),
        "# account\npopup_position=left\n#hardcore=1\n"
    );
    // nothing to edit: the same text
    assert_eq!(mister_config_text(old, &[]).unwrap(), old);
    // CRLF kept
    assert_eq!(
        mister_config_text("username=a\r\ndebug=1\r\n", &[set("username", "b")]).unwrap(),
        "username=b\r\ndebug=1\r\n"
    );
    // a line break in a value is refused, not joined
    assert!(mister_config_text(old, &[set("password", "a=b\nc")]).is_err());
    assert!(mister_config_text(old, &[set("username", "a\r")]).is_err());
}

/// What Main_MiSTer reads of its configuration: the last line of a key,
/// keys trimmed, the value's leading blanks skipped.
#[test]
fn main_mister_configuration_values() {
    let c = MisterConfig::parse("# x\nusername = old\nUSERNAME=\t me\npassword=p w\nhardcore=2\n");
    assert_eq!(c.username.as_deref(), Some("me"));
    assert_eq!(c.password.as_deref(), Some("p w"));
    assert_eq!(c.hardcore, Some(true));
    assert!(c.has_account());
    let c = MisterConfig::parse("username=me\r\n#password=x\r\nhardcore=0\r\n");
    assert_eq!(c.username.as_deref(), Some("me"));
    assert_eq!(c.password, None);
    assert_eq!(c.hardcore, Some(false));
    assert!(!c.has_account());
}

/// Only what the user changed in the menu, or what the file lacks, is
/// written; nothing is removed unless RetroAchievements was turned off.
#[test]
fn main_mister_configuration_edits() {
    let file = MisterConfig::parse("username=me\npassword=pw\nhardcore=1\n");
    let shown = MisterMenuValues {
        enabled: true,
        username: "me".to_owned(),
        password: "pw".to_owned(),
        hardcore: true,
    };
    assert!(mister_edits(&file, &shown, &shown).is_empty());
    let off = MisterMenuValues {
        enabled: false,
        ..shown.clone()
    };
    assert_eq!(
        mister_edits(&file, &shown, &off),
        [("username", None), ("password", None)]
    );
    // left off: nothing removed
    assert!(mister_edits(&file, &off, &off).is_empty());
    let changed = MisterMenuValues {
        password: "new".to_owned(),
        hardcore: false,
        ..shown.clone()
    };
    assert_eq!(
        mister_edits(&file, &shown, &changed),
        [set("password", "new"), set("hardcore", "0")]
    );
    // an empty file: the account added; hardcore off is the default
    let empty = MisterConfig::default();
    let values = MisterMenuValues {
        hardcore: false,
        ..shown.clone()
    };
    assert_eq!(
        mister_edits(&empty, &values, &values),
        [set("username", "me"), set("password", "pw")]
    );
    let values = MisterMenuValues {
        enabled: false,
        ..shown
    };
    assert_eq!(
        mister_edits(&empty, &values, &values),
        [set("hardcore", "1")]
    );
}
