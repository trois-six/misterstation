use std::cell::Cell;

use super::*;
use crate::core::backend::keycodes::{SDLK_BACKSPACE, SDLK_RETURN, SDLK_RIGHT};
use crate::core::components::test_util;
use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

/// The keep and revert counts of one preview.
#[derive(Clone, Default)]
struct Answers {
    kept: Rc<Cell<u32>>,
    reverted: Rc<Cell<u32>>,
}

impl Answers {
    fn arm(&self) {
        let (kept, reverted) = (self.kept.clone(), self.reverted.clone());
        arm(
            move || kept.set(kept.get() + 1),
            move || reverted.set(reverted.get() + 1),
        );
    }

    fn counts(&self) -> (u32, u32) {
        (self.kept.get(), self.reverted.get())
    }
}

fn clear_stack() {
    while let Some(id) = window::peek_gui_id() {
        window::remove_gui(id);
    }
    window::flush_deferred();
}

fn setup() -> crate::core::test_lock::TestLock {
    let lock = crate::core::test_lock::lock();
    test_util::screen();
    clear_stack();
    PENDING.with(|p| p.replace(None));
    lock
}

fn keyboard() -> InputConfig {
    let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
    let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
    cfg.map_input("a", key(SDLK_RETURN));
    cfg.map_input("b", key(SDLK_BACKSPACE));
    cfg.map_input("right", key(SDLK_RIGHT));
    cfg
}

fn press(cfg: &InputConfig, id: i32) {
    window::input(
        cfg,
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, false),
    );
    window::input(
        cfg,
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, 0, false),
    );
    window::flush_deferred();
}

/// The question on top of the stack.
fn question() -> crate::core::gui_component::ComponentRef {
    window::peek_gui().expect("the question")
}

fn text_of(gui: &crate::core::gui_component::ComponentRef) -> String {
    let gui = gui.borrow();
    let preview = gui.as_any().downcast_ref::<GuiRotationPreview>().unwrap();
    let msg_box = preview.msg_box().borrow();
    msg_box.msg().borrow().text().to_owned()
}

#[test]
fn the_countdown_text() {
    let _lock = setup();
    assert_eq!(seconds_left(15_000), 15);
    assert_eq!(seconds_left(14_001), 15);
    assert_eq!(seconds_left(14_000), 14);
    assert_eq!(seconds_left(1), 1);
    assert_eq!(seconds_left(0), 0);
    assert_eq!(until_next_second(15_000), 1000);
    assert_eq!(until_next_second(14_500), 500);
    assert_eq!(until_next_second(1), 1);
    assert_eq!(
        message(Subject::Rotation, 15_000),
        "KEEP THIS SCREEN ROTATION?\nTHE PREVIOUS ROTATION COMES BACK IN 15 SECONDS."
    );
    assert_eq!(
        message(Subject::Rotation, 800),
        "KEEP THIS SCREEN ROTATION?\nTHE PREVIOUS ROTATION COMES BACK IN 1 SECOND."
    );
}

#[test]
fn a_screen_that_did_not_turn_keeps_at_once() {
    let _lock = setup();
    let answers = Answers::default();
    answers.arm();
    assert!(is_pending());
    // nothing to show before the display turned
    show_ready();
    assert_eq!(window::get_gui_stack_size(), 0);
    on_turned(false);
    assert_eq!(answers.counts(), (1, 0));
    assert!(!is_pending());
    // nothing armed: nothing happens
    on_turned(true);
    show_ready();
    assert_eq!(window::get_gui_stack_size(), 0);
}

#[test]
fn a_new_preview_keeps_the_one_pending() {
    let _lock = setup();
    let first = Answers::default();
    first.arm();
    let second = Answers::default();
    second.arm();
    assert_eq!(first.counts(), (1, 0));
    assert_eq!(second.counts(), (0, 0));
    PENDING.with(|p| p.replace(None));
}

#[test]
fn keep_with_a() {
    let _lock = setup();
    let cfg = keyboard();
    let answers = Answers::default();
    answers.arm();
    on_turned(true);
    // the display turned: shown once the views are rebuilt
    assert_eq!(window::get_gui_stack_size(), 0);
    show_ready();
    assert_eq!(window::get_gui_stack_size(), 1);
    assert!(!is_pending());
    let gui = question();
    assert!(text_of(&gui).ends_with("15 SECONDS."));
    let prompts = gui.borrow_mut().get_help_prompts();
    assert!(!prompts.is_empty());
    // KEEP is focused
    press(&cfg, SDLK_RETURN);
    assert_eq!(answers.counts(), (1, 0));
    assert_eq!(window::get_gui_stack_size(), 0);
    // its time out does nothing more
    gui.borrow_mut().update(TIMEOUT_MS);
    assert_eq!(answers.counts(), (1, 0));
}

#[test]
fn revert_with_b_or_the_revert_button() {
    let _lock = setup();
    let cfg = keyboard();
    let answers = Answers::default();
    answers.arm();
    on_turned(true);
    show_ready();
    press(&cfg, SDLK_BACKSPACE);
    assert_eq!(answers.counts(), (0, 1));
    assert_eq!(window::get_gui_stack_size(), 0);

    answers.arm();
    on_turned(true);
    show_ready();
    press(&cfg, SDLK_RIGHT); // REVERT
    press(&cfg, SDLK_RETURN);
    assert_eq!(answers.counts(), (0, 2));
    assert_eq!(window::get_gui_stack_size(), 0);
}

#[test]
fn reverts_after_fifteen_seconds_with_a_countdown() {
    let _lock = setup();
    let answers = Answers::default();
    answers.arm();
    on_turned(true);
    show_ready();
    let gui = question();
    gui.borrow_mut().update(400);
    assert!(text_of(&gui).ends_with("15 SECONDS."));
    gui.borrow_mut().update(600);
    assert!(text_of(&gui).ends_with("14 SECONDS."), "{}", text_of(&gui));
    for _ in 0..13 {
        gui.borrow_mut().update(1000);
    }
    assert!(text_of(&gui).ends_with("1 SECOND."), "{}", text_of(&gui));
    {
        let g = gui.borrow();
        let preview = g.as_any().downcast_ref::<GuiRotationPreview>().unwrap();
        assert_eq!(preview.left_ms(), 1000);
    }
    assert_eq!(answers.counts(), (0, 0));
    gui.borrow_mut().update(1000);
    assert_eq!(answers.counts(), (0, 1));
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 0);
}
