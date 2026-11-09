//! Characterization of Batocera's manual Bluetooth pairing screen (the
//! scripts through `api_system`'s fake: no command runs, the listing's
//! "thread" runs at once).

use super::*;
use crate::app::api_system::runner::{self as fake, take_commands};
use crate::app::guis::gui_settings::test_util::*;
use crate::app::guis::gui_wifi::tests::pump_loading;
use crate::core::components::i_list::IListComponent;
use crate::core::installation;

const LIVE: &str = "exec batocera-bluetooth live_devices";
const STOP: &str = "batocera-bluetooth stop_live_devices";

/// The label and description of each row (icon rows: the entry after
/// the icon).
pub(crate) fn entries(menu: &Rc<RefCell<MenuComponent>>) -> Vec<(String, String)> {
    let m = menu.borrow();
    let list = m.list().borrow();
    (0..list.size() as usize)
        .map(|i| {
            let row = &list.ilist().entries[i].data;
            row.elements
                .iter()
                .find_map(|e| {
                    let c = e.component.borrow();
                    if let Some(entry) = c.as_any().downcast_ref::<MultiLineMenuEntry>() {
                        return Some((
                            entry.get_text().to_owned(),
                            entry.get_description().to_owned(),
                        ));
                    }
                    let t = c.as_any().downcast_ref::<TextComponent>()?;
                    // the glyph of a device type
                    (!t.text()
                        .starts_with(|ch: char| ('\u{f000}'..='\u{f2ff}').contains(&ch)))
                    .then(|| (t.text().to_owned(), String::new()))
                })
                .unwrap_or_default()
        })
        .collect()
}

fn open() {
    window::push_gui(gui_component::make(GuiBluetoothPair::new()));
    window::flush_deferred();
    // the device lines posted to the UI thread
    window::update(16);
    window::flush_deferred();
}

fn rows() -> Vec<(String, String)> {
    with_top(|g: &GuiBluetoothPair| entries(g.menu()))
}

fn device(id: &str, name: &str, type_: &str, status: &str) -> String {
    format!(r#"<device id="{id}" name="{name}" type="{type_}" status="{status}" />"#)
}

#[test]
fn discovered_devices_are_listed_and_paired() {
    let env = Env::new();
    installation::set_batocera_for_test(true);
    fake::reset();
    let pad = device("00:11:22:33:44:55", "8BitDo Pro 2", "joystick", "added");
    let speaker = device("AA:BB:CC:DD:EE:FF", "Speaker", "audio", "added");
    let gone = device("AA:BB:CC:DD:EE:FF", "Speaker", "audio", "removed");
    let renamed = device("00:11:22:33:44:55", "8BitDo Pro 2 (B)", "joystick", "added");
    let other = device("11:22:33:44:55:66", "Unknown thing", "", "added");
    fake::set_output(
        LIVE,
        &["Discovery started", &pad, &speaker, &gone, &renamed, &other],
        0,
    );
    open();
    assert_eq!(
        rows(),
        [
            (
                "8BITDO PRO 2 (B)".to_owned(),
                "00:11:22:33:44:55".to_owned()
            ),
            ("UNKNOWN THING".to_owned(), "11:22:33:44:55:66".to_owned()),
        ]
    );
    assert_eq!(take_commands(), [LIVE]);
    let prompts = top().borrow_mut().get_help_prompts();
    assert!(prompts.contains(&("a".to_owned(), "cancel".to_owned())));
    assert!(prompts.contains(&("b".to_owned(), "pair".to_owned())));

    // pairing (south confirms on a Batocera installation): the busy popup,
    // then the screen closes and the listing stops
    env.press(KEY_B);
    assert!(top_is::<GuiLoading<bool>>());
    pump_loading::<bool>();
    assert!(!top_is::<GuiBluetoothPair>());
    assert_eq!(
        take_commands(),
        ["batocera-bluetooth trust '00:11:22:33:44:55'", STOP]
    );
}

#[test]
fn a_failed_pairing_keeps_the_screen() {
    let env = Env::new();
    installation::set_batocera_for_test(true);
    fake::reset();
    let pad = device("00:11:22:33:44:55", "Pad", "joystick", "added");
    fake::set_output(LIVE, &[&pad], 0);
    fake::set_code("batocera-bluetooth trust '00:11:22:33:44:55'", 1);
    open();
    env.press(KEY_B);
    pump_loading::<bool>();
    assert!(top_is::<GuiBluetoothPair>());
    assert_eq!(rows().len(), 1);
    take_commands();
    // B (east here) cancels: the listing stops at once
    env.press(KEY_A);
    window::flush_deferred();
    assert!(!top_is::<GuiBluetoothPair>());
    assert_eq!(take_commands(), [STOP]);
}

#[test]
fn closing_stops_the_listing_once() {
    let _env = Env::new();
    installation::set_batocera_for_test(true);
    fake::reset();
    open();
    assert!(rows().is_empty());
    clear_stack();
    assert_eq!(take_commands(), [LIVE, STOP]);
    // a line arriving after the screen closed is dropped
    on_device("00:11:22:33:44:55", "Pad", "added", "joystick");
}
