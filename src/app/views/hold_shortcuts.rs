//! One-second hold shortcuts on A, B, X and Y: not an ES file,
//! re-implemented from the behaviour of Degauss's "Options → Shortcuts"
//! (its README; Degauss's code is not used).
//!
//! Each face button can be given a shortcut run when it is held one second
//! while browsing (the system view and the game lists): a setting per
//! button (`HoldShortcutA`... [`SETTINGS`]), empty (NONE) by default.
//!
//! * A short press keeps the button's action: the press is held back
//!   until the release (or until another press of the same device), then
//!   given to the view followed by the release, so the view does what a
//!   plain press does. With NONE, or where the shortcut can do nothing (a
//!   folder for ADD/REMOVE FAVORITE, the system view for NEXT LETTER), the
//!   press goes to the view at once, as without this feature (Batocera's
//!   500 ms long presses of the game lists included).
//! * A hold runs the shortcut once, when the second is over, and the
//!   release is then swallowed.
//! * The buttons are the input names before the swaps (`a`, `b`, `x`,
//!   `y` of the controller's mapping, whatever `InvertButtons` and
//!   `InvertXYButtons` say), as Degauss names its hold rows by the
//!   physical controls.
//! * No timer or thread: the held press arms the main loop's wake-up after
//!   the hold time (`power_saver::wake_in`), and the view controller's
//!   update counts the frame times while a press is held. With every
//!   shortcut at NONE, a press costs four cached settings reads.

use rand::Rng;

use crate::app::file_data::{FileDataRef, FileType};
use crate::app::system_data;
use crate::app::views::view_controller;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{n_, tr};
use crate::core::settings;
use crate::core::window;

/// The hold time, in milliseconds (Degauss's one second).
pub const HOLD_TIME: i32 = 1000;

/// The settings of the watched buttons (input names before the swaps).
pub const SETTINGS: [(&str, &str); 4] = [
    ("HoldShortcutA", "a"),
    ("HoldShortcutB", "b"),
    ("HoldShortcutX", "x"),
    ("HoldShortcutY", "y"),
];

/// A shortcut, Degauss's commands mapped to MiSTerStation's actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Degauss's Cycle View: the next GAMELIST VIEW STYLE of the theme.
    CycleView,
    /// Random Game: a random entry of the list, a random system in the
    /// system view.
    RandomGame,
    /// Random Favourite: a random favorite game, shown in its list.
    RandomFavorite,
    /// Add/Remove Favourite: the selected game.
    Favorite,
    /// Game Information: Batocera's game menu (its information and
    /// options).
    GameOptions,
    /// Search This Folder: the quick search (every game in the system
    /// view).
    Search,
    /// Jump to Letter: the next letter, as QUICK JUMP LETTER's R2.
    NextLetter,
    /// Actions: the game list options (SELECT), the quick access menu in
    /// the system view.
    Options,
    /// Menu: the main menu (START).
    Menu,
    /// Start Attract Mode: the screensaver.
    Screensaver,
}

impl Shortcut {
    /// Every shortcut with its setting value and its title (catalog key),
    /// in the menu's order.
    pub const ALL: [(Self, &'static str, &'static str); 10] = [
        (Self::CycleView, "view", n_("CHANGE GAMELIST VIEW STYLE")),
        (Self::RandomGame, "random", n_("RANDOM GAME")),
        (
            Self::RandomFavorite,
            "randomfavorite",
            n_("RANDOM FAVORITE"),
        ),
        (Self::Favorite, "favorite", n_("ADD/REMOVE FAVORITE")),
        (Self::GameOptions, "gameoptions", n_("GAME OPTIONS")),
        (Self::Search, "search", n_("SEARCH")),
        (Self::NextLetter, "letter", n_("NEXT LETTER")),
        (Self::Options, "options", n_("OPTIONS")),
        (Self::Menu, "menu", n_("MAIN MENU")),
        (Self::Screensaver, "screensaver", n_("START SCREENSAVER")),
    ];

    /// The shortcut of a setting value; `None` for NONE (empty) and
    /// unknown values.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, v, _)| *v == value)
            .map(|(s, _, _)| *s)
    }

    /// The setting value.
    #[must_use]
    pub fn value(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(s, _, _)| *s == self)
            .map_or("", |(_, v, _)| v)
    }
}

/// The button of `input` (a press) with the shortcut its setting assigns,
/// if any.
pub fn assigned(config: &InputConfig, input: Input) -> Option<(&'static str, Shortcut)> {
    SETTINGS.iter().find_map(|(setting, button)| {
        if !config.is_mapped_to(button, input) {
            return None;
        }
        settings::get_string_with(setting, Shortcut::parse).map(|s| (*button, s))
    })
}

/// A press held back while its button may become a hold.
#[derive(Debug, Clone, Copy)]
pub struct PendingHold {
    /// The watched button (input name).
    pub button: &'static str,
    /// The press, given to the view at a short release.
    pub press: Input,
    /// The device it came from.
    pub device: i32,
    /// The ms it has been held.
    pub held: i32,
    pub shortcut: Shortcut,
}

/// What the view controller does with an input, given the held press.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HoldStep {
    /// Not concerned: handled as usual.
    Pass,
    /// Taken (a press held back, a repeated press): nothing else to do.
    Taken,
    /// A short press ended by this release: the press, then the release,
    /// go to the view.
    ShortPress(Input),
    /// Another press of the device: the held press goes to the view
    /// first, then this input is handled as usual.
    Flush(Input),
}

/// The step for `input` with `pending`, the press held back (updated:
/// taken on a release or a flush). `available` says whether a shortcut
/// can run where the user is (asked for a new press of an assigned
/// button); a new press held back becomes `pending`.
pub fn step(
    pending: &mut Option<PendingHold>,
    config: &InputConfig,
    input: Input,
    available: impl FnOnce(Shortcut) -> bool,
) -> HoldStep {
    if let Some(p) = *pending {
        if config.get_device_id() != p.device {
            return HoldStep::Pass;
        }
        if config.is_mapped_to(p.button, input) {
            if input.value == 0 {
                *pending = None;
                return HoldStep::ShortPress(p.press);
            }
            return HoldStep::Taken;
        }
        if input.value != 0 {
            *pending = None;
            return HoldStep::Flush(p.press);
        }
        return HoldStep::Pass;
    }
    if input.value == 0 {
        return HoldStep::Pass;
    }
    let Some((button, shortcut)) = assigned(config, input) else {
        return HoldStep::Pass;
    };
    if !available(shortcut) {
        return HoldStep::Pass;
    }
    *pending = Some(PendingHold {
        button,
        press: input,
        device: config.get_device_id(),
        held: 0,
        shortcut,
    });
    HoldStep::Taken
}

/// Advances the held press by `delta_time` ms: its shortcut once the hold
/// time is over (the press is then forgotten, its release swallowed:
/// with no press held, a release is not a press of anything).
pub fn advance(pending: &mut Option<PendingHold>, delta_time: i32) -> Option<Shortcut> {
    let p = pending.as_mut()?;
    p.held += delta_time;
    if p.held < HOLD_TIME {
        return None;
    }
    let shortcut = p.shortcut;
    *pending = None;
    Some(shortcut)
}

/// The favorite games: the `favorites` collection's when it is shown,
/// else those of the game systems.
fn favorites() -> Vec<FileDataRef> {
    let systems = system_data::system_vector();
    if let Some(collection) = systems
        .iter()
        .find(|s| s.is_collection() && s.get_name() == "favorites")
    {
        return collection
            .get_root_folder()
            .get_files_recursive(FileType::Game as u32, false);
    }
    systems
        .iter()
        .filter(|s| s.is_game_system())
        .flat_map(|s| {
            s.get_root_folder()
                .get_files_recursive(FileType::Game as u32, false)
        })
        .filter(|f| f.metadata.borrow().get("favorite") == "true")
        .collect()
}

/// RANDOM FAVORITE: whether there is a favorite game (`run` false), or
/// shows one picked at random in its list (`run` true), as the
/// screensaver's "go to the game" does. Runs once the current input or
/// update is over (the view controller changes views).
#[must_use]
pub fn show_random_favorite(run: bool) -> bool {
    let favorites = favorites();
    if favorites.is_empty() {
        return false;
    }
    if run {
        let game =
            favorites[system_data::with_urng(|rng| rng.random_range(0..favorites.len()))].clone();
        window::defer(move || {
            let vc = view_controller::get();
            let system = game.get_system();
            vc.go_to_game_list(&system);
            vc.get_game_list_view(&system)
                .borrow_mut()
                .set_cursor(&game, true);
        });
    }
    true
}

/// The rows of HOLD SHORTCUTS: one list per button, NONE then every
/// shortcut, bound to its setting.
pub fn add_rows(s: &mut crate::app::guis::gui_settings::GuiSettings) {
    let mut values: Vec<(&str, &str)> = vec![(tr("NONE"), "")];
    values.extend(Shortcut::ALL.iter().map(|(_, v, title)| (tr(title), *v)));
    for (setting, button) in SETTINGS {
        let title = format!("{} {}", tr("HOLD"), button.to_uppercase());
        s.add_option_list(&title, "", &values, setting, true, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    fn pad(device: i32) -> InputConfig {
        let cfg = InputConfig::new(device, "Pad", "guid");
        for (id, name) in (0..).zip(["a", "b", "x", "y", "start"]) {
            cfg.map_input(name, Input::new(device, InputType::Button, id, 1, true));
        }
        cfg
    }

    fn button(device: i32, id: i32, value: i32) -> Input {
        Input::new(device, InputType::Button, id, value, false)
    }

    #[test]
    fn values_and_titles() {
        for (s, v, _) in Shortcut::ALL {
            assert_eq!(Shortcut::parse(v), Some(s));
            assert_eq!(s.value(), v);
        }
        assert_eq!(Shortcut::parse(""), None);
        assert_eq!(Shortcut::parse("bogus"), None);
    }

    #[test]
    fn none_leaves_every_press_to_the_view() {
        let _lock = crate::core::test_lock::lock();
        let cfg = pad(0);
        let mut pending = None;
        for id in 0..5 {
            assert_eq!(
                step(&mut pending, &cfg, button(0, id, 1), |_| true),
                HoldStep::Pass
            );
        }
        assert!(pending.is_none());
    }

    #[test]
    fn a_short_press_keeps_the_button_s_action() {
        let _lock = crate::core::test_lock::lock();
        settings::set_string("HoldShortcutX", "favorite");
        let cfg = pad(0);
        let mut pending = None;
        // held back, a repeat taken too
        assert_eq!(
            step(&mut pending, &cfg, button(0, 2, 1), |_| true),
            HoldStep::Taken
        );
        assert_eq!(
            step(&mut pending, &cfg, button(0, 2, 1), |_| true),
            HoldStep::Taken
        );
        assert_eq!(advance(&mut pending, 999), None);
        // the release: the press then the release go to the view
        assert_eq!(
            step(&mut pending, &cfg, button(0, 2, 0), |_| true),
            HoldStep::ShortPress(button(0, 2, 1))
        );
        assert!(pending.is_none());
        assert_eq!(advance(&mut pending, 5000), None);
    }

    #[test]
    fn a_hold_runs_the_shortcut_once() {
        let _lock = crate::core::test_lock::lock();
        settings::set_string("HoldShortcutB", "menu");
        let cfg = pad(0);
        let mut pending = None;
        assert_eq!(
            step(&mut pending, &cfg, button(0, 1, 1), |s| s == Shortcut::Menu),
            HoldStep::Taken
        );
        assert_eq!(advance(&mut pending, 600), None);
        assert_eq!(advance(&mut pending, 400), Some(Shortcut::Menu));
        assert_eq!(advance(&mut pending, 1000), None);
        // the release that follows is not a press of anything
        assert_eq!(
            step(&mut pending, &cfg, button(0, 1, 0), |_| true),
            HoldStep::Pass
        );
    }

    #[test]
    fn an_unavailable_shortcut_leaves_the_press_immediate() {
        let _lock = crate::core::test_lock::lock();
        settings::set_string("HoldShortcutA", "letter");
        let cfg = pad(0);
        let mut pending = None;
        assert_eq!(
            step(&mut pending, &cfg, button(0, 0, 1), |_| false),
            HoldStep::Pass
        );
        assert!(pending.is_none());
    }

    #[test]
    fn another_press_flushes_the_held_one() {
        let _lock = crate::core::test_lock::lock();
        settings::set_string("HoldShortcutY", "random");
        let cfg = pad(0);
        let other = pad(DEVICE_KEYBOARD);
        let mut pending = None;
        // (asked only for a new press of an assigned button)
        let asked = std::cell::Cell::new(0);
        let available = |_| {
            asked.set(asked.get() + 1);
            true
        };
        step(&mut pending, &cfg, button(0, 3, 1), available);
        assert_eq!(asked.get(), 1);
        // another device's inputs pass, the press stays held
        assert_eq!(
            step(
                &mut pending,
                &other,
                button(DEVICE_KEYBOARD, 0, 1),
                available
            ),
            HoldStep::Pass
        );
        // a release of another button of the device passes
        assert_eq!(
            step(&mut pending, &cfg, button(0, 4, 0), available),
            HoldStep::Pass
        );
        assert!(pending.is_some());
        // a press of another button: the held press first
        assert_eq!(
            step(&mut pending, &cfg, button(0, 4, 1), available),
            HoldStep::Flush(button(0, 3, 1))
        );
        assert_eq!(asked.get(), 1);
        assert!(pending.is_none());
    }

    #[test]
    fn the_buttons_are_named_before_the_swaps() {
        let _lock = crate::core::test_lock::lock();
        settings::set_string("HoldShortcutX", "search");
        settings::set_bool(crate::core::input_config::INVERT_XY_BUTTONS, true);
        settings::set_bool(crate::core::input_config::INVERT_BUTTONS, true);
        let cfg = pad(0);
        assert_eq!(
            assigned(&cfg, button(0, 2, 1)),
            Some(("x", Shortcut::Search))
        );
        assert_eq!(assigned(&cfg, button(0, 3, 1)), None);
    }

    /// RANDOM FAVORITE: nothing to do without a favorite game; else one of
    /// them shown in its game list, once the input is over. The favorites
    /// are the `favorites` collection's when it is shown.
    #[test]
    fn a_random_favorite_is_shown_in_its_list() {
        use std::rc::Rc;

        use crate::app::system_data::SystemData;
        use crate::app::views::view_controller::test_util::{add_system, setup};
        use crate::app::views::view_controller::{self, ViewMode};

        let env = setup();
        let nes = add_system(&env, "nes", &["a.nes", "b.nes"]);
        let snes = add_system(&env, "snes", &["c.nes", "d.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        view_controller::init();
        let vc = view_controller::get();
        vc.go_to_system_view(&nes);
        let names = |files: Vec<FileDataRef>| -> Vec<String> {
            files.iter().map(|f| f.get_name()).collect()
        };

        // no favorite: nothing
        assert!(favorites().is_empty());
        assert!(!show_random_favorite(false));
        assert!(!show_random_favorite(true));
        window::flush_deferred();
        assert_eq!(vc.get_state().viewing, ViewMode::SystemSelect);

        // the favorite games of the game systems
        let d = snes.get_root_folder().get_children()[1].clone();
        d.metadata.borrow_mut().set("favorite", "true");
        assert_eq!(names(favorites()), ["d"]);
        // asked whether it can run: nothing shown
        assert!(show_random_favorite(false));
        window::flush_deferred();
        assert_eq!(vc.get_state().viewing, ViewMode::SystemSelect);
        // run: shown in its list, after the input
        assert!(show_random_favorite(true));
        assert_eq!(vc.get_state().viewing, ViewMode::SystemSelect);
        window::flush_deferred();
        assert_eq!(vc.get_state().viewing, ViewMode::GameList);
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &snes));
        assert!(vc.get_game_list_view(&snes).borrow_mut().get_cursor() == d);

        // the favorites collection, when shown, gives them
        let env_data = Rc::new(crate::app::system_data::SystemEnvironmentData::default());
        let collection = SystemData::new(
            "favorites",
            "favorites",
            env_data.clone(),
            "favorites",
            true,
        );
        let a = crate::app::file_data::FileData::new(FileType::Game, "/a.nes", &env_data, &nes);
        collection.get_root_folder().add_child(&a);
        system_data::with_system_vector(|v| v.push(collection));
        assert_eq!(names(favorites()), ["a"]);
        view_controller::deinit();
        window::flush_deferred();
    }
}
