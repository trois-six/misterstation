//! The question before the startup game: not an ES file, re-implemented
//! from the behaviour of Degauss's "Start Last Game on Boot" prompt (its
//! README; Degauss's code is not used).
//!
//! Batocera's LAUNCH THIS GAME AT STARTUP runs the game before the
//! interface shows. With ASK BEFORE THE STARTUP GAME on
//! (`StartupGamePrompt`, off by default: Batocera's behavior), the
//! interface starts first and says which game is about to start; after
//! three seconds without an answer the game is launched as from its game
//! list, with its present options. CANCEL (A or B) leaves the interface;
//! the game is asked about again at the next start.
//!
//! The countdown runs on the question's own frame updates, the main
//! loop's wait ending at the next second (`power_saver::wake_in`): no
//! timer, no thread. Off, one settings read at startup when there is a
//! startup game, nothing without one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::app::gamelist;
use crate::app::guis::gui_rotation_preview::{seconds_left, until_next_second};
use crate::app::system_data;
use crate::app::views::view_controller;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::math::Vec3;
use crate::core::{frame_elision, power_saver, renderer, window};

/// The setting turning the question on.
pub const SETTING: &str = "StartupGamePrompt";

/// Degauss's wait before the game starts.
pub const TIMEOUT_MS: i32 = 3_000;

/// Asks before launching the startup game at `path`; false when no game
/// list holds it (nothing is launched, as Degauss reports a missing game
/// instead of starting another one).
pub(crate) fn ask(path: &str) -> bool {
    let game = system_data::system_vector()
        .iter()
        .filter(|s| !s.is_collection())
        .find_map(|s| gamelist::find_file(s, path));
    let Some(game) = game else {
        log::warn!("The startup game is in no game list, not launched: {path}");
        return false;
    };
    window::push_gui(gui_component::make(GuiStartupGame::new(game)));
    true
}

/// The question's text with `left_ms` milliseconds left.
fn message(name: &str, left_ms: i32) -> String {
    let seconds = seconds_left(left_ms);
    locale::fmt(
        locale::ngettext(
            "{} STARTS IN {} SECOND.",
            "{} STARTS IN {} SECONDS.",
            u64::from(seconds.unsigned_abs()),
        ),
        &[&name, &seconds],
    )
}

/// The question, with its countdown.
pub struct GuiStartupGame {
    base: GuiComponentBase,
    msg_box: Rc<RefCell<GuiMsgBox>>,
    game: FileDataRef,
    /// CANCEL was chosen, or the game is starting.
    answered: Rc<Cell<bool>>,
    left_ms: i32,
    shown_seconds: i32,
}

impl GuiStartupGame {
    fn new(game: FileDataRef) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let answered = Rc::new(Cell::new(false));
        let cancelled = answered.clone();
        let msg_box = gui_component::make(GuiMsgBox::new_ex(
            &message(&game.get_name(), TIMEOUT_MS),
            tr("CANCEL"),
            Some(Rc::new(move || {
                if !cancelled.replace(true) {
                    log::info!("The startup game was cancelled");
                    window::remove_gui(id);
                }
            })),
            "",
            None,
            "",
            None,
        ));
        base.add_child(msg_box.clone());
        power_saver::wake_in(until_next_second(TIMEOUT_MS));
        Self {
            base,
            msg_box,
            game,
            answered,
            left_ms: TIMEOUT_MS,
            shown_seconds: seconds_left(TIMEOUT_MS),
        }
    }
}

/// Launches `game` as its game list does.
fn launch(game: &FileDataRef) {
    log::info!("Launching the startup game: {}", game.get_path());
    #[allow(clippy::cast_precision_loss)] // (screen sizes)
    let center = Vec3::new(
        renderer::get_screen_width() as f32 / 2.0,
        renderer::get_screen_height() as f32 / 2.0,
        0.0,
    );
    view_controller::get().launch(game, center);
}

impl GuiComponent for GuiStartupGame {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.msg_box.borrow_mut().input(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.answered.get() {
            return;
        }
        self.left_ms -= delta_time.max(0);
        if self.left_ms <= 0 {
            self.answered.set(true);
            window::remove_gui(self.id());
            let game = self.game.clone();
            window::defer(move || launch(&game));
            return;
        }
        let seconds = seconds_left(self.left_ms);
        if seconds != self.shown_seconds {
            self.shown_seconds = seconds;
            self.msg_box
                .borrow()
                .set_message(&message(&self.game.get_name(), self.left_ms));
            frame_elision::request();
        }
        // the main loop's wait ends at the next second
        power_saver::wake_in(until_next_second(self.left_ms));
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.msg_box.borrow_mut().get_help_prompts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    #[test]
    fn the_startup_game_waits_three_seconds() {
        let env = setup();
        let system = add_system(&env, "nes", &["a.nes", "b.nes"]);
        view_controller::init();
        let stack = window::get_gui_stack_size();
        let path = system.get_root_folder().get_children()[1]
            .get_path()
            .to_owned();
        assert_eq!(message("B", 3000), "B STARTS IN 3 SECONDS.");
        assert_eq!(message("B", 900), "B STARTS IN 1 SECOND.");

        // in no list
        assert!(!ask("/nowhere/c.nes"));
        assert_eq!(window::get_gui_stack_size(), stack);

        // cancelled: B, and nothing more happens
        assert!(ask(&path));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        for value in [1, 0] {
            window::input(&keyboard(), key("b", value));
        }
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);
        assert!(!view_controller::get().is_input_locked());

        // left alone: launched after three seconds
        assert!(ask(&path));
        window::flush_deferred();
        let gui = window::peek_gui().unwrap();
        gui.borrow_mut().update(2999);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        assert!(!view_controller::get().is_input_locked());
        gui.borrow_mut().update(1);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);
        // (the launch transition)
        assert!(view_controller::get().is_input_locked());
        view_controller::deinit();
    }
}
