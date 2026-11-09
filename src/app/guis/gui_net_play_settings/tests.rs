//! NETPLAY SETTINGS.

use super::*;
use crate::app::guis::gui_settings::test_util::{labels, switch_state};
use crate::app::views::view_controller::test_util::setup;

fn batocera(on: bool) {
    crate::core::installation::set_batocera_for_test(on);
}

#[test]
fn rows_and_defaults() {
    let _env = setup();
    batocera(true);
    set_community_relay_servers(&[("paris", "1.2.3.4")]);
    system_conf::set("global.netplay.port", "");
    system_conf::set("global.netplay.relay", "");

    let s = build(0);
    // the default port
    assert_eq!(system_conf::get("global.netplay.port"), "55435");
    assert_eq!(
        labels(s.menu()),
        // (the switches with a description are multi-line entries)
        [
            "ENABLE NETPLAY",
            "NICKNAME",
            "PORT",
            "USE RELAY SERVER",
            "",
            "",
            "",
            "INDEX NEW GAMES AT STARTUP",
            "INDEX GAMES",
        ]
    );
    assert!(!switch_state(s.menu(), 0));
    drop(s);

    // a custom address that is not a community relay gets its row
    system_conf::set("global.netplay.relay", "custom");
    system_conf::set("global.netplay.customserver", "5.6.7.8");
    let s = build(1);
    assert!(labels(s.menu()).contains(&"CUSTOM RELAY SERVER".to_owned()));
    drop(s);
    // a community relay's address is shown as that relay
    system_conf::set("global.netplay.customserver", "1.2.3.4");
    let s = build(1);
    assert!(!labels(s.menu()).contains(&"CUSTOM RELAY SERVER".to_owned()));
    drop(s);

    system_conf::set("global.netplay.relay", "");
    system_conf::set("global.netplay.customserver", "");
    set_community_relay_servers(&[]);
    batocera(false);
}

#[test]
fn relay_server_keys() {
    let _env = setup();
    batocera(true);
    let community = vec![("paris".to_owned(), "1.2.3.4".to_owned())];
    let get = |k: &str| system_conf::get(k);

    // a user's own address is kept aside when a community relay is chosen
    system_conf::set("global.netplay.customserver", "5.6.7.8");
    on_relay_server_changed(&community, "paris");
    assert_eq!(get("global.netplay.relay"), "custom");
    assert_eq!(get("global.netplay.customserver"), "1.2.3.4");
    assert_eq!(get("global.netplay.customserver.backup"), "5.6.7.8");

    // CUSTOM brings it back
    on_relay_server_changed(&community, "custom");
    assert_eq!(get("global.netplay.relay"), "custom");
    assert_eq!(get("global.netplay.customserver"), "5.6.7.8");

    // an official relay
    on_relay_server_changed(&community, "nyc");
    assert_eq!(get("global.netplay.relay"), "nyc");

    // CUSTOM without a backup clears a community address
    system_conf::set("global.netplay.customserver.backup", "");
    system_conf::set("global.netplay.customserver", "1.2.3.4");
    on_relay_server_changed(&community, "custom");
    assert_eq!(get("global.netplay.customserver"), "");

    for k in [
        "global.netplay.relay",
        "global.netplay.customserver",
        "global.netplay.customserver.backup",
    ] {
        system_conf::set(k, "");
    }
    batocera(false);
}

#[test]
fn community_relay_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("community_relay_servers.xml");
    std::fs::write(
        &path,
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<community_relay_servers>\
         <server id=\"paris\" address=\"158.178.213.50\" author_email=\"x\" />\
         <server id=\"\" address=\"1.1.1.1\" /><server id=\"osaka\" />\
         <server id=\"seoul\" address=\"138.2.119.137\" /></community_relay_servers>",
    )
    .unwrap();
    let servers = load_community_relay_servers(path.to_str().unwrap());
    assert_eq!(
        servers,
        [
            ("paris".to_owned(), "158.178.213.50".to_owned()),
            ("seoul".to_owned(), "138.2.119.137".to_owned()),
        ]
    );
    assert!(load_community_relay_servers("/nonexistent/relays.xml").is_empty());
}
