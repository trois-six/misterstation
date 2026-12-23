use std::cell::Cell;

use super::*;
use crate::app::guis::gui_settings::test_util::*;
use crate::app::romm::saves::tests::World;
use crate::app::romm::testing::{Answer, FakeServer};
use crate::core::components::test_util::screen;
use crate::test_support::pump_until;

/// The launch the saves hold back: how many times it went on.
fn launch() -> (Rc<Cell<u32>>, Next) {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    (count, Rc::new(move || c.set(c.get() + 1)))
}

fn world() -> World {
    let w = World::new();
    screen();
    clear_stack();
    window::take_test_toasts();
    w
}

fn toast(text: &str) {
    pump_until(|| window::take_test_toasts().iter().any(|t| t == text));
}

/// A save here and another on the server: the question about them.
fn conflict(w: &World, next: &Next) {
    w.write("Zelda.srm", "mine");
    w.store.lock().unwrap().add("Deck", Some(b"theirs"), &[]);
    sync_job(w.job(), next.clone());
    pump_until(top_is::<GuiSettings>);
}

/// The first row starting with `label`.
fn choose(label: &str) {
    let rows = shown_labels();
    let row = rows.iter().find(|l| l.starts_with(label));
    choose_row(row.unwrap_or_else(|| panic!("no {label}: {rows:?}")));
}

#[test]
fn the_launch_goes_on_once_the_save_is_here() {
    let w = world();
    let (launched, next) = launch();
    w.store.lock().unwrap().add("Deck", Some(b"theirs"), &[]);
    sync_job(w.job(), next);
    assert_eq!(launched.get(), 0);
    pump_until(|| launched.get() == 1);
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("theirs"));
    assert!(saves::is_checked(&w.job()));
    clear_stack();
}

#[test]
fn a_server_away_or_refusing_stops_no_launch() {
    let w = world();
    w.write("Zelda.srm", "mine");
    let (launched, next) = launch();
    for (status, text) in [
        (503, "ROMM NOT REACHED: LOCAL SAVE USED"),
        (401, "SAVES NOT SYNCED WITH ROMM"),
    ] {
        let server = FakeServer::start(move |_| Answer::status(status, ""));
        World::pair(&server.url);
        let before = launched.get();
        sync_job(w.job(), next.clone());
        pump_until(|| launched.get() == before + 1);
        toast(text);
    }
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("mine"));
    clear_stack();
}

#[test]
fn a_conflict_is_the_users_to_settle() {
    for (choice, kept) in [
        ("USE THE CLOUD SAVE", "theirs"),
        ("KEEP THIS DEVICE'S SAVE", "mine"),
        ("KEEP BOTH", "mine"),
    ] {
        let w = world();
        let (launched, next) = launch();
        conflict(&w, &next);
        assert_eq!(launched.get(), 0);
        choose(choice);
        pump_until(|| launched.get() == 1);
        assert_eq!(w.read("Zelda.srm").as_deref(), Some(kept), "{choice}");
        assert!(w.entry().conflict.is_none(), "{choice}");
        clear_stack();
    }
}

#[test]
fn a_choice_that_fails_is_said() {
    let w = world();
    let (launched, next) = launch();
    conflict(&w, &next);
    // the server goes away under the question
    let gone = FakeServer::start(|_| Answer::status(503, ""));
    crate::core::system_conf::set(crate::app::romm::config::URL, &gone.url);
    World::pair(&gone.url);
    choose("KEEP THIS DEVICE'S SAVE");
    pump_until(top_is::<GuiMsgBox>);
    assert!(box_text().starts_with("THE SAVE COULD NOT BE SYNCED WITH ROMM.\n"));
    assert_eq!(launched.get(), 0);
    choose_button("PLAY ANYWAY");
    assert_eq!(launched.get(), 1);
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("mine"));
    clear_stack();
}

#[test]
fn a_hardcore_save_is_not_replaced_unasked() {
    let w = world();
    let (_, next) = launch();
    let conflict = Conflict {
        hardcore: true,
        date: "2026-10-01T10:00:00Z".into(),
        ..Conflict::default()
    };
    ask(&w.job(), &conflict, "", &next);
    assert_eq!(
        shown_labels(),
        ["REPLACE THE HARDCORE SAVE", "USE THE CLOUD SAVE"]
    );
    clear_stack();
    assert!(local_date("2026-10-01T10:00:00Z").starts_with("2026-"));
    assert_eq!(local_date("?"), "");
}

#[test]
fn a_softcore_save_in_hardcore_mode() {
    let w = world();
    let (launched, next) = launch();
    for (device, where_) in [("", "on this device"), ("Deck", "on Deck")] {
        let go = next.clone();
        ask_softcore(w.job(), device, "/roms/Zelda.sfc".into(), move || go());
        assert!(box_text().contains(where_), "{}", box_text());
        choose_button(if device.is_empty() { "CANCEL" } else { "PLAY" });
    }
    assert_eq!(launched.get(), 1);
    assert!(CONFIRMED.with_borrow_mut(|c| c.remove("/roms/Zelda.sfc")));
    clear_stack();
}

#[test]
fn after_the_game() {
    let w = world();
    let (launched, next) = launch();
    w.store
        .lock()
        .unwrap()
        .add("Deck", Some(b"theirs"), &[("auto", b"auto2")]);
    sync_job(w.job(), next);
    pump_until(|| launched.get() == 1);
    let playing = |from_auto| Playing {
        job: w.job(),
        from_auto,
    };
    let sent = || w.store.lock().unwrap().manifests.len();

    // the automatic state was not read, and is replaced
    w.write("Zelda.state.auto", "session");
    playing(false).over();
    assert!(box_text().contains("Deck"));
    choose_button("THE OTHER ONE");
    pump_until(|| w.read("Zelda.state.auto").as_deref() == Some("auto2"));
    pump_until(|| !w.entry().launched);

    w.write("Zelda.state.auto", "session 2");
    let before = sent();
    playing(false).over();
    choose_button("THIS SESSION'S");
    pump_until(|| sent() == before + 1);
    assert_eq!(w.read("Zelda.state.auto").as_deref(), Some("session 2"));
    // the game started from it: nothing to ask
    pump_until(|| !w.entry().launched);
    playing(true).over();
    assert_eq!(window::get_gui_stack_size(), 0);
    clear_stack();
}
