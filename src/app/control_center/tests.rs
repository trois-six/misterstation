use super::*;
use crate::app::guis::gui_settings::test_util::*;
use crate::core::components::video_component::set_test_ticks;

#[test]
fn a_second_press_closes_the_card_once_it_is_not_the_same_one() {
    let env = Env::new();
    TOGGLED_AT.set(None);
    CARD.set(None);
    set_test_ticks(Some(5000));
    assert!(!toggle(None), "no description, no card");
    let xml = env.home.path().join("c.xml");
    std::fs::write(&xml, "<features/>").unwrap();
    let xml = xml.to_str();
    set_test_ticks(Some(6500));
    assert!(toggle(xml));
    assert!(top_is::<GuiControlCenter>());
    set_test_ticks(Some(7000));
    assert!(toggle(xml));
    with_top(|c: &GuiControlCenter| assert!(!c.is_closed()));
    set_test_ticks(Some(8000));
    assert!(toggle(xml));
    for _ in 0..40 {
        window::update(16);
    }
    window::flush_deferred();
    assert!(!top_is::<GuiControlCenter>());
    set_test_ticks(None);
}

#[test]
fn only_a_batocera_has_it() {
    let _env = Env::new();
    assert!(!is_in_front());
    assert!(!toggle_in_process());
}
