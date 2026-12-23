use super::*;

use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::guis::menu_stubs::{self, MenuFlags};
use crate::app::guis::test_util::{self, Fixture};

fn clear_keys() {
    for key in [WEB_API, PUBLIC_WEB_ACCESS, WEB_API_DESTRUCTIVE] {
        settings::set_bool_unless_default(key, false, false);
    }
    settings::set_string_unless_default(WEB_API_TOKEN, "", "");
}

#[test]
fn configuration_from_the_settings() {
    let _fx = Fixture::new();
    clear_keys();
    assert_eq!(ApiConfig::from_settings(), None);

    settings::set_bool(WEB_API, true);
    let local = ApiConfig::from_settings().unwrap();
    assert_eq!(local, ApiConfig::default());
    assert_eq!(
        local.bind_address(PORT),
        (std::net::Ipv4Addr::LOCALHOST, PORT)
    );

    // public access needs a token
    settings::set_bool(PUBLIC_WEB_ACCESS, true);
    assert!(!ApiConfig::from_settings().unwrap().public);
    // or a token that resists guessing
    settings::set_string(WEB_API_TOKEN, " secret ");
    assert!(!ApiConfig::from_settings().unwrap().public);
    settings::set_string(WEB_API_TOKEN, " secret-token ");
    settings::set_bool(WEB_API_DESTRUCTIVE, true);
    let public = ApiConfig::from_settings().unwrap();
    assert_eq!(
        public,
        ApiConfig {
            public: true,
            token: "secret-token".to_owned(),
            destructive: true,
            local_destructive: false,
        }
    );
    assert_eq!(public.bind_address(9), (std::net::Ipv4Addr::UNSPECIFIED, 9));
    clear_keys();
}

#[test]
fn off_by_default_and_free() {
    let _fx = Fixture::new();
    clear_keys();
    start();
    assert!(!is_running());
    apply_settings();
    assert!(!is_running());
    // the running-game hooks record nothing while the API is off
    let fx = Fixture::new();
    let nes = fx.system("nes", &[], &["Zelda.nes"]);
    let zelda = test_util::child(nes.get_root_folder(), "Zelda");
    on_game_start(&zelda);
    assert!(!game_running());
    assert!(running_game().is_none());
    on_game_end();
}

/// A Batocera installation (owner's decision of 2026-11-11): on by
/// default, on 127.0.0.1, every route for this machine's clients; the
/// user can still turn it off, which is then saved.
#[test]
fn on_by_default_on_a_batocera_installation() {
    let _fx = Fixture::new();
    clear_keys();
    crate::core::installation::set_batocera_for_test(true);
    // the key left at its default
    settings::set_bool_unless_default(WEB_API, true, true);
    let config = ApiConfig::from_settings().unwrap();
    assert_eq!(
        config,
        ApiConfig {
            local_destructive: true,
            ..ApiConfig::default()
        }
    );
    assert_eq!(
        config.bind_address(PORT),
        (std::net::Ipv4Addr::LOCALHOST, PORT)
    );
    start();
    assert!(is_running());
    let addr = SERVER.with_borrow(|s| s.as_ref().unwrap().0.local_addr());
    assert!(addr.ip().is_loopback());

    // the menu shows it on; closing it unchanged keeps it running
    let mut s = GuiSettings::new("FRONTEND DEVELOPER OPTIONS");
    let sw = menu::add_rows(&mut s);
    assert!(sw[0].borrow().get_state());
    s.save();
    assert!(is_running());
    // at its default: not written
    assert!(settings::get_bool(WEB_API));
    let text = settings::test_state().unwrap().to_xml_batocera();
    assert!(!text.contains("\"WebApi\""), "{text}");

    // turned off: stopped, and kept off
    sw[0].borrow_mut().set_state(false);
    s.save();
    assert!(!is_running());
    let text = settings::test_state().unwrap().to_xml_batocera();
    assert!(
        text.contains("<bool name=\"WebApi\" value=\"false\" />"),
        "{text}"
    );
    assert_eq!(ApiConfig::from_settings(), None);

    // public access still needs the token
    settings::set_bool(WEB_API, true);
    settings::set_bool(PUBLIC_WEB_ACCESS, true);
    assert!(!ApiConfig::from_settings().unwrap().public);
    settings::set_string(WEB_API_TOKEN, "secret-token");
    let public = ApiConfig::from_settings().unwrap();
    assert!(public.public && public.local_destructive && !public.destructive);
    stop();
    settings::set_bool_unless_default(WEB_API, true, true);
    clear_keys();
}

#[test]
fn settings_start_and_stop_the_server() {
    let _fx = Fixture::new();
    clear_keys();
    settings::set_bool(WEB_API, true);
    apply_settings();
    assert!(is_running());
    let addr = SERVER.with_borrow(|s| s.as_ref().unwrap().0.local_addr());
    assert!(addr.ip().is_loopback());

    // unchanged: the same server
    apply_settings();
    assert_eq!(
        SERVER.with_borrow(|s| s.as_ref().unwrap().0.local_addr()),
        addr
    );

    settings::set_bool(WEB_API_DESTRUCTIVE, true);
    apply_settings();
    assert!(SERVER.with_borrow(|s| s.as_ref().unwrap().1.destructive));

    settings::set_bool(WEB_API, false);
    apply_settings();
    assert!(!is_running());
    assert!(
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(200)).is_err()
    );
    clear_keys();
}

#[test]
fn menu_rows() {
    let _fx = Fixture::new();
    clear_keys();
    let mut s = GuiSettings::new("OTHER SETTINGS");
    let flags = std::rc::Rc::new(MenuFlags::default());
    menu_stubs::web_api_rows(&mut s, &flags);
    assert_eq!(gui_settings::test_util::labels(s.menu()).len(), 5);
    let mut s = GuiSettings::new("OTHER SETTINGS");
    let sw = menu::add_rows(&mut s);
    // the switch rows have a description: the helper shows them empty
    assert_eq!(
        gui_settings::test_util::labels(s.menu()),
        ["", "", "WEB API TOKEN", "WEB PAGE ADDRESS", ""]
    );
    assert!(sw.iter().all(|c| !c.borrow().get_state()));

    // closing unchanged writes nothing and starts nothing
    s.save();
    assert!(!is_running());
    // nothing changed: the key keeps its default (not saved)
    assert!(!settings::get_bool(WEB_API));

    // public access turned on without a token: one is made up, and shown
    sw[0].borrow_mut().set_state(true);
    sw[1].borrow_mut().set_state(true);
    s.save();
    let token = settings::get_string_or(WEB_API_TOKEN, "");
    assert_eq!(token.len(), 19, "{token}");
    assert!(is_running());
    let config = SERVER.with_borrow(|s| s.as_ref().unwrap().1.clone());
    assert!(config.public && config.token == token);
    crate::core::window::flush_deferred();
    assert!(crate::core::window::peek_gui().is_some());
    test_util::clear_stack();

    sw[0].borrow_mut().set_state(false);
    s.save();
    assert!(!is_running());

    // a short token typed in is replaced by a generated one, shown
    settings::set_string(WEB_API_TOKEN, "1234");
    let mut s = GuiSettings::new("OTHER SETTINGS");
    let sw = menu::add_rows(&mut s);
    sw[0].borrow_mut().set_state(true);
    sw[1].borrow_mut().set_state(true);
    s.save();
    let token = settings::get_string_or(WEB_API_TOKEN, "");
    assert_eq!(token.len(), 19, "{token}");
    assert!(SERVER.with_borrow(|s| s.as_ref().unwrap().1.public));
    crate::core::window::flush_deferred();
    test_util::clear_stack();
    sw[0].borrow_mut().set_state(false);
    s.save();
    clear_keys();
}

#[test]
fn tokens() {
    let a = menu::new_token();
    let b = menu::new_token();
    assert_ne!(a, b);
    assert_eq!(a.split('-').count(), 4);
    assert!(
        a.chars()
            .all(|c| c == '-' || (c.is_ascii_alphanumeric() && !"lo01".contains(c)))
    );
    assert!(!menu::host_name().is_empty());
}

/// WEB PAGE ADDRESS: the address and its code once the page is open to the
/// network, never the token.
#[test]
fn the_address_of_the_page() {
    use crate::app::api_system::NOT_CONNECTED;
    use crate::app::guis::gui_qr_code::GuiQrCode;

    assert_eq!(menu::page_url("192.168.1.5"), "http://192.168.1.5:1234/");
    assert_eq!(menu::page_url("fd00::1"), "http://[fd00::1]:1234/");

    let _fx = Fixture::new();
    clear_keys();
    let shown = |ip: &str| {
        menu::show_address(ip);
        let top = window::peek_gui().unwrap();
        let text = top
            .borrow()
            .as_any()
            .downcast_ref::<GuiQrCode>()
            .filter(|g| g.panel().has_code())
            .map(|g| g.panel().message());
        window::remove_gui(top.borrow().id());
        text
    };
    assert_eq!(shown("192.168.1.5"), None);
    settings::set_bool(WEB_API, true);
    settings::set_bool(PUBLIC_WEB_ACCESS, true);
    settings::set_string(WEB_API_TOKEN, "secret-token");
    apply_settings();
    assert!(is_public());
    assert_eq!(shown(NOT_CONNECTED), None);
    let text = shown("192.168.1.5").unwrap();
    assert!(text.contains("http://192.168.1.5:1234/"), "{text}");
    assert!(!text.contains("secret-token"));
    stop();
    clear_keys();
}
