//! The RetroAchievements screens on recorded responses: the profile, a
//! game's achievements, the game lists' `cheevos` action and the menu
//! hooks.

use std::sync::Arc;

use super::*;
use crate::app::guis::gui_game_achievements::{self as games, GuiGameAchievements};
use crate::app::guis::gui_settings::test_util::{row_component, top_is, with_top};
use crate::app::guis::menu_stubs;
use crate::app::retro_achievements::tests::{Env, Fixtures, game, megadrive, run_loading};
use crate::app::retro_achievements::{GameInfoAndUserProgress, PASSWORD, TOKEN, USERNAME};
use crate::core::backend::keycodes::{SDLK_DOWN, SDLK_RETURN, SDLK_x};
use crate::core::gui_component::BasicComponent;
use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
use crate::core::system_conf;

/// A keyboard with X.
fn keyboard() -> InputConfig {
    let cfg = crate::app::guis::test_util::keyboard();
    cfg.map_input(
        "x",
        Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_x, 1, true),
    );
    cfg
}

fn press(cfg: &InputConfig, key: i32) {
    crate::app::guis::test_util::press(cfg, key);
    window::flush_deferred();
}

/// The account, the recorded responses, a local Sonic (`cheevosId` 1),
/// and the view controller's stand-in at the bottom of the stack.
fn setup(env: &Env) -> Arc<Fixtures> {
    let t = Arc::new(Fixtures::default());
    ra::set_test_transport(Some(t.clone()));
    system_conf::set_bool(ra::ENABLED, true);
    system_conf::set(USERNAME, "xelnia");
    system_conf::set(ra::API_KEY, "KEY");
    let sys = megadrive(&env.f, &[("sonic.nes", b"rom")]);
    game(&sys, "sonic")
        .metadata
        .borrow_mut()
        .set("cheevosId", "1");
    window::push_gui(gui_component::make(BasicComponent::default()));
    window::flush_deferred();
    t
}

/// The row `i` of the top menu of type `T`.
fn row<T: GuiComponent + 'static>(
    menu: impl Fn(&T) -> Rc<RefCell<crate::core::components::menu_component::MenuComponent>>,
    i: usize,
) -> (String, String, Option<String>) {
    let menu = with_top::<T, _>(|g| menu(g));
    let c = row_component(&menu, i);
    let c = c.borrow();
    let r = c.as_any().downcast_ref::<AchievementRow>().unwrap();
    (r.title(), r.description(), r.progress_label())
}

fn profile_menu(
    g: &GuiRetroAchievements,
) -> Rc<RefCell<crate::core::components::menu_component::MenuComponent>> {
    g.settings().menu().clone()
}

fn game_menu(
    g: &GuiGameAchievements,
) -> Rc<RefCell<crate::core::components::menu_component::MenuComponent>> {
    g.settings().menu().clone()
}

#[test]
fn profile_lists_the_played_games() {
    let env = Env::new();
    let t = setup(&env);
    let cfg = keyboard();

    show();
    assert!(top_is::<
        GuiLoading<(RetroAchievementInfo, Option<Result<String, String>>)>,
    >());
    run_loading::<(RetroAchievementInfo, Option<Result<String, String>>)>();
    assert!(top_is::<GuiRetroAchievements>());
    assert_eq!(t.take_log().len(), 1);

    let menu = with_top::<GuiRetroAchievements, _>(profile_menu);
    assert_eq!(
        menu.borrow().title().borrow().text(),
        "RETROACHIEVEMENTS - XELNIA"
    );
    assert_eq!(
        menu.borrow().subtitle().as_deref(),
        Some("Softcore points: 0\nPoints (hardcore): 8317\nRank: 4616 / 45654")
    );
    assert_eq!(menu.borrow().size(), 2);
    assert_eq!(
        row(profile_menu, 0),
        (
            "Crazy Kong  [Arcade]".to_owned(),
            "490 of 615 hardcore points".to_owned(),
            Some("95% (41 of 43)".to_owned())
        )
    );
    // the local game's name and system
    assert_eq!(
        row(profile_menu, 1),
        (
            "sonic  [MEGADRIVE]".to_owned(),
            "60 of 400 softcore points - 20 of 400 hardcore points".to_owned(),
            Some("22% (5 of 23)".to_owned())
        )
    );

    // X launches only a local game
    let prompts = |g: &mut GuiRetroAchievements| g.get_help_prompts();
    let top = window::peek_gui().unwrap();
    let has_launch = |top: &ComponentRef| {
        let mut t = top.borrow_mut();
        let g = t
            .as_any_mut()
            .downcast_mut::<GuiRetroAchievements>()
            .unwrap();
        prompts(g).iter().any(|(b, l)| b == "x" && l == "launch")
    };
    assert!(!has_launch(&top));
    press(&cfg, SDLK_x);
    assert!(take_launched().is_empty());
    press(&cfg, SDLK_DOWN);
    assert!(has_launch(&top));

    // A: the game's achievements
    press(&cfg, SDLK_RETURN);
    run_loading::<GameInfoAndUserProgress>();
    assert!(top_is::<GuiGameAchievements>());
    t.take_log();

    // the profile is cached for the session
    show();
    assert!(top_is::<GuiRetroAchievements>());
    assert!(t.take_log().is_empty());

    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_x);
    assert_eq!(take_launched(), ["sonic"]);
    // the menus are closed, the results forgotten
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(cache::profile(), None);
}

#[test]
fn game_achievements_screen() {
    let env = Env::new();
    let t = setup(&env);
    let cfg = keyboard();

    games::show(1);
    run_loading::<GameInfoAndUserProgress>();
    assert!(top_is::<GuiGameAchievements>());
    assert_eq!(
        t.take_log(),
        vec!["https://retroachievements.org/API/API_GetGameInfoAndUserProgress.php?u=xelnia&g=1"]
    );
    let menu = with_top::<GuiGameAchievements, _>(game_menu);
    assert_eq!(menu.borrow().title().borrow().text(), "SONIC THE HEDGEHOG");
    assert_eq!(
        menu.borrow().subtitle().as_deref(),
        Some(
            "Achievements (softcore): 2/4\nAchievements (hardcore): 1/4\nPoints: 15/68 - 50% complete"
        )
    );
    let buttons: Vec<String> = menu
        .borrow()
        .buttons()
        .iter()
        .map(|b| b.borrow().get_text().to_owned())
        .collect();
    assert_eq!(buttons, ["LAUNCH", "BACK"]);
    assert_eq!(
        row(game_menu, 0),
        (
            "Ring Collector".to_owned(),
            "Collect 100 rings - Points: 5  \u{F091}  Unlocked on: 2016-03-12 17:47:29 - HARDCORE MODE".to_owned(),
            None
        )
    );
    assert_eq!(
        row(game_menu, 1).1,
        "Complete Green Hill Zone Act 1 in less than 30 seconds - Points: 10  \u{F091}  Unlocked on: 2016-03-12 17:50:00"
    );
    assert_eq!(
        row(game_menu, 3).1,
        "Complete the first act in Green Hill Zone - Points: 3"
    );

    // cached: no request
    games::show(1);
    assert!(t.take_log().is_empty());
    press(&cfg, SDLK_x);
    assert_eq!(take_launched(), ["sonic"]);
}

#[test]
fn errors_show_a_message() {
    let env = Env::new();
    let _t = setup(&env);
    ra::set_test_transport(Some(Arc::new(Fixtures {
        fail: Some("Could not connect".to_owned()),
        ..Fixtures::default()
    })));
    show();
    run_loading::<(RetroAchievementInfo, Option<Result<String, String>>)>();
    assert!(top_is::<GuiMsgBox>());
    crate::app::guis::test_util::clear_stack();

    games::show(1);
    run_loading::<GameInfoAndUserProgress>();
    assert!(top_is::<GuiMsgBox>());
    assert_eq!(cache::game(1), None);
}

#[test]
fn the_profile_renews_the_token() {
    let env = Env::new();
    let t = setup(&env);
    system_conf::set(PASSWORD, "good");
    show();
    run_loading::<(RetroAchievementInfo, Option<Result<String, String>>)>();
    let log = t.take_log();
    assert_eq!(log.len(), 2);
    assert!(log[1].starts_with("POST https://retroachievements.org/dorequest.php r=login2"));
    assert_eq!(system_conf::get(TOKEN), "6r7dKNcsI8M2LW0U");
}

#[test]
fn game_lists_cheevos_action_opens_the_achievements() {
    use crate::app::views::gamelist::hooks::{self, MediaAction};
    let env = Env::new();
    let t = setup(&env);
    let sys = crate::app::system_data::system_vector()[0].clone();
    let sonic = game(&sys, "sonic");

    crate::app::es_main::register_save_states_and_viewers();
    let viewer = hooks::media_viewer().unwrap();
    // the other actions go to the image viewers (no media: nothing)
    let stack = window::get_gui_stack_size();
    viewer(&sonic, MediaAction::Video);
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), stack);

    viewer(&sonic, MediaAction::Cheevos);
    run_loading::<GameInfoAndUserProgress>();
    assert!(top_is::<GuiGameAchievements>());
    assert_eq!(t.take_log().len(), 1);

    // no cheevosId: nothing
    sonic.metadata.borrow_mut().set("cheevosId", "");
    let stack = window::get_gui_stack_size();
    viewer(&sonic, MediaAction::Cheevos);
    assert_eq!(window::get_gui_stack_size(), stack);

    hooks::set_save_states(None);
    hooks::set_media_viewer(None);
    crate::app::save_states::reset();
}

#[test]
fn system_view_cheevos_action_opens_the_profile() {
    use crate::app::views::system_view::SystemView;
    let env = Env::new();
    let t = setup(&env);
    let mut v = SystemView::new();
    let stack = window::get_gui_stack_size();

    // the entry is in the main menu (the default): nothing
    assert!(v.on_action("cheevos"));
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), stack);

    // not in the main menu: the profile
    crate::core::settings::set_bool("RetroachievementsMenuitem", false);
    assert!(v.on_action("cheevos"));
    window::flush_deferred();
    run_loading::<(RetroAchievementInfo, Option<Result<String, String>>)>();
    assert!(top_is::<GuiRetroAchievements>());
    assert_eq!(t.take_log().len(), 1);
    crate::app::guis::test_util::clear_stack();

    // no network: a message, no request
    TEST_CONNECTED.set(false);
    cache::clear();
    v.on_action("cheevos");
    window::flush_deferred();
    assert!(top_is::<GuiMsgBox>());
    assert!(t.take_log().is_empty());
    TEST_CONNECTED.set(true);
    crate::app::guis::test_util::clear_stack();

    // RetroAchievements off: nothing
    system_conf::set_bool(ra::ENABLED, false);
    let stack = window::get_gui_stack_size();
    v.on_action("cheevos");
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), stack);
}

#[test]
fn menu_hooks() {
    let _env = Env::new();
    assert!(menu_stubs::retro_achievements().is_none());
    assert!(menu_stubs::find_achievement_games().is_some());
    system_conf::set_bool(ra::ENABLED, true);
    system_conf::set(USERNAME, "xelnia");
    assert!(menu_stubs::retro_achievements().is_some());
}

#[test]
fn points_and_progress_texts() {
    let mut g = RetroAchievementGame {
        score_softcore: 10,
        score_hardcore: 10,
        possible_score: 50,
        won_achievements_softcore: 1,
        total_achievements: 3,
        ..RetroAchievementGame::default()
    };
    assert_eq!(game_points(&g), "10 of 50 hardcore points");
    assert_eq!(game_progress(&g), "33% (1 of 3)");
    g.score_hardcore = 0;
    assert_eq!(game_points(&g), "10 of 50 softcore points");
    g.total_achievements = 0;
    assert_eq!(game_progress(&g), "0% (1 of 0)");
}
