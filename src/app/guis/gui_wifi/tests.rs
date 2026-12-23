//! Characterization of Batocera's Wi-Fi network picker (the scripts
//! through `api_system`'s fake: no command runs).

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::app::api_system::runner::{self as fake, take_commands};
use crate::app::guis::gui_settings::test_util::*;
use crate::core::installation;

/// A Batocera installation (south confirms: `KEY_B` here).
fn batocera() {
    installation::set_batocera_for_test(true);
    fake::reset();
}

/// Updates the window while a busy popup giving a `T` is on top.
pub(crate) fn pump_loading<T: Send + 'static>() {
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            if !top_is::<crate::app::guis::gui_loading::GuiLoading<T>>() {
                return true;
            }
            window::update(16);
            window::flush_deferred();
            false
        }),
        "loading hangs"
    );
    window::flush_deferred();
}

/// Opens the picker; the networks picked go to the returned list.
fn open(data: &str) -> Rc<RefCell<Vec<String>>> {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let p = picked.clone();
    window::push_gui(gui_component::make(GuiWifi::new(
        "WIFI SSID",
        data,
        Rc::new(move |v: &str| p.borrow_mut().push(v.to_owned())),
    )));
    window::flush_deferred();
    picked
}

fn rows() -> Vec<String> {
    with_top(|g: &GuiWifi| labels(g.menu()))
}

#[test]
fn known_networks_are_listed_and_picked() {
    let env = Env::new();
    batocera();
    fake::set_output("batocera-wifi list", &["home", "cafe"], 0);
    let picked = open("");
    assert_eq!(rows(), ["home", "cafe"]);
    // no scan when networks are known
    assert_eq!(take_commands(), ["batocera-wifi list"]);
    let prompts = top().borrow_mut().get_help_prompts();
    assert!(prompts.contains(&("a".to_owned(), "back".to_owned())));

    env.press(KEY_DOWN);
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(*picked.borrow(), ["cafe"]);
    assert!(!top_is::<GuiWifi>());
}

#[test]
fn an_empty_list_scans_at_once() {
    let _env = Env::new();
    batocera();
    fake::set_output("batocera-wifi scanlist", &["home"], 0);
    open("");
    pump_loading::<Vec<String>>();
    assert!(top_is::<GuiWifi>());
    assert_eq!(rows(), ["home"]);
    assert_eq!(
        take_commands(),
        ["batocera-wifi list", "batocera-wifi scanlist"]
    );
}

#[test]
fn nothing_found_offers_a_new_scan() {
    let env = Env::new();
    batocera();
    open("");
    pump_loading::<Vec<String>>();
    assert_eq!(rows(), ["NO WI-FI NETWORKS FOUND"]);
    take_commands();
    fake::set_output("batocera-wifi scanlist", &["later"], 0);
    env.press(KEY_B);
    window::flush_deferred();
    pump_loading::<Vec<String>>();
    assert_eq!(rows(), ["later"]);
    assert_eq!(take_commands(), ["batocera-wifi scanlist"]);
}

#[test]
fn back_closes_without_a_pick() {
    let env = Env::new();
    batocera();
    fake::set_output("batocera-wifi list", &["home"], 0);
    let picked = open("home");
    // the cancel button: east (KEY_A here)
    env.press(KEY_A);
    window::flush_deferred();
    assert!(!top_is::<GuiWifi>());
    assert!(picked.borrow().is_empty());
}

/// The script of `batocera-wifi` keeping several networks.
pub(crate) const SEVERAL_NETWORKS: &str = "\"connected\") \"configure\") \"connect\")";

pub(crate) fn run_posted() {
    while let Some(mut posted) = window::take_posted() {
        window::process_posted_functions(&mut posted);
    }
    window::flush_deferred();
}

#[test]
fn the_connected_network_is_marked_once_known() {
    let env = Env::new();
    batocera();
    fake::set_text("/usr/bin/batocera-wifi", SEVERAL_NETWORKS);
    fake::set_output("batocera-wifi list", &["cafe", "home"], 0);
    fake::set_output("batocera-wifi connected", &["home"], 0);
    let picked = open("");
    assert_eq!(rows(), ["cafe", "home"]);
    env.press(KEY_DOWN);
    run_posted();
    assert_eq!(rows(), ["cafe", "home (CONNECTED)"]);

    // the cursor stayed on it: nothing to pick
    env.press(KEY_B);
    window::flush_deferred();
    assert!(top_is::<GuiMsgBox>());
    assert!(picked.borrow().is_empty());
    env.press(KEY_B);
    window::flush_deferred();
    env.press(crate::core::backend::keycodes::SDLK_UP);
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(*picked.borrow(), ["cafe"]);
}
