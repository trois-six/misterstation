//! The web API's rows of OTHER SETTINGS > TOOLS (Batocera's ENABLE PUBLIC
//! WEB API ACCESS, feature M25), added through
//! `menu_stubs::web_api_rows`. Not an ES file.
//!
//! Batocera has the public access switch only (its server always runs)
//! and asks for a reboot when it changes. Here, after the owner's
//! decisions: ENABLE WEB API (`WebApi`: on on a Batocera installation,
//! as Batocera's always runs, off elsewhere), ENABLE PUBLIC WEB API ACCESS
//! (Batocera's `PublicWebAccess`), WEB API TOKEN (`WebApiToken`, made up
//! when public access is turned on without one, or with one shorter than
//! [`MIN_TOKEN_LEN`](super::MIN_TOKEN_LEN), and shown once; a secret:
//! masked in its row and typed in a password entry), and ALLOW
//! DESTRUCTIVE WEB API REQUESTS (`WebApiDestructive`). A change applies
//! when the menu closes (the server is started, stopped or restarted):
//! no reboot. WEB PAGE ADDRESS shows where to open the page and its QR
//! code (Degauss's Open Address / QR Code). The keys are written only when not at their default, so
//! `es_settings.cfg` stays as ES writes it while the API is unused.

use std::cell::RefCell;
use std::rc::Rc;

use super::{PORT, PUBLIC_WEB_ACCESS, WEB_API, WEB_API_DESTRUCTIVE, WEB_API_TOKEN};
use crate::app::api_system;
use crate::app::guis::gui_qr_code::GuiQrCode;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::guis::menu_stubs::MenuFlagsRef;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{self, tr};
use crate::core::{settings, window};

/// `ApiSystem::getHostsName()`: this machine's name.
pub fn host_name() -> String {
    // gethostname: the node name of uname(2)
    let uname = rustix::system::uname();
    let name = uname.nodename().to_bytes();
    if name.is_empty() {
        return "localhost".to_owned();
    }
    String::from_utf8_lossy(name).to_lowercase()
}

/// A new token: 16 characters easy to type (no `l`, `o`, `0`, `1`), in
/// groups of four: 80 random bits.
pub fn new_token() -> String {
    use ring::rand::SecureRandom;

    const ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 16];
    if ring::rand::SystemRandom::new().fill(&mut bytes).is_err() {
        // no system random source: the time is still unknown to others
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (nanos >> ((i % 16) * 8)) as u8 ^ (i as u8).wrapping_mul(97);
        }
    }
    let mut token = String::with_capacity(19);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            token.push('-');
        }
        token.push(ALPHABET[usize::from(b & 31)] as char);
    }
    token
}

fn switch(state: bool) -> Rc<RefCell<SwitchComponent>> {
    let comp = gui_component::make(SwitchComponent::new(false));
    comp.borrow_mut().set_state(state);
    comp
}

/// WEB PAGE ADDRESS: where a phone or a computer opens the web page, with
/// its QR code (`ip`: this machine's address). The token is not in it: the page asks for it.
pub(super) fn show_address(ip: &str) {
    let message = |text: &str| window::push_gui(gui_component::make(GuiMsgBox::new(text)));
    if !super::is_public() {
        message(tr(
            "THE WEB PAGE IS NOT OPEN TO THE NETWORK.\nTURN ON ENABLE WEB API AND ENABLE PUBLIC WEB API ACCESS, THEN CLOSE THIS MENU TO APPLY.",
        ));
        return;
    }
    if ip == api_system::NOT_CONNECTED {
        message(tr("NOT CONNECTED"));
        return;
    }
    let url = page_url(ip);
    let text = format!(
        "{}\n{url}\n{}",
        tr("SCAN THE CODE WITH YOUR PHONE, OR OPEN"),
        tr("THE PAGE ASKS FOR THE WEB API TOKEN")
    );
    window::push_gui(gui_component::make(GuiQrCode::new(
        tr("WEB PAGE ADDRESS"),
        &text,
        &url,
    )));
}

/// The page's address on this machine's address `ip` (IPv6 in brackets).
pub(super) fn page_url(ip: &str) -> String {
    if ip.contains(':') {
        format!("http://[{ip}]:{PORT}/")
    } else {
        format!("http://{ip}:{PORT}/")
    }
}

/// Adds the rows (the `web_api_rows` hook).
pub fn add_settings_rows(s: &mut GuiSettings, _flags: &MenuFlagsRef) {
    add_rows(s);
}

/// The switches of the rows: enabled, public, destructive.
pub(crate) type Switches = [Rc<RefCell<SwitchComponent>>; 3];

pub(crate) fn add_rows(s: &mut GuiSettings) -> Switches {
    let url = format!("http://{}:{PORT}", host_name());

    let enabled = switch(settings::get_bool_or(WEB_API, false));
    s.add_with_description(
        tr("ENABLE WEB API"),
        &format!("Web services on {url} (this device only without public access)"),
        Some(enabled.clone()),
        None,
        false,
        true,
    );

    let public = switch(settings::get_bool_or(PUBLIC_WEB_ACCESS, false));
    s.add_with_description(
        tr("ENABLE PUBLIC WEB API ACCESS"),
        // Batocera's msgid
        &locale::fmt(tr("Allow public web access API using {}"), &[&url]),
        Some(public.clone()),
        None,
        false,
        true,
    );

    let token = Rc::new(RefCell::new(settings::get_string_or(WEB_API_TOKEN, "")));
    {
        let token = token.clone();
        let value = token.borrow().clone();
        s.add_input_text_row(
            tr("WEB API TOKEN"),
            &value,
            true,
            None,
            Some(Rc::new(move |v: &str| {
                *token.borrow_mut() = v.trim().to_owned()
            })),
        );
    }

    s.add_entry(
        tr("WEB PAGE ADDRESS"),
        true,
        Some(Rc::new(|| show_address(&api_system::get_ip_address()))),
        false,
        false,
    );

    let destructive = switch(settings::get_bool_or(WEB_API_DESTRUCTIVE, false));
    s.add_with_description(
        tr("ALLOW DESTRUCTIVE WEB API REQUESTS"),
        tr("Quit, reboot and game deletion requests"),
        Some(destructive.clone()),
        None,
        false,
        true,
    );

    let switches = [enabled.clone(), public.clone(), destructive.clone()];
    s.add_save_func(move || {
        let enabled = enabled.borrow().get_state();
        let public = public.borrow().get_state();
        let mut token = token.borrow().clone();
        // a token too short to resist online guessing is replaced too
        if enabled && public && !super::is_strong_token(&token) {
            token = new_token();
            let shown = token.clone();
            window::defer(move || {
                window::push_gui(gui_component::make(GuiMsgBox::new(&locale::fmt(
                    tr("WEB API TOKEN\n{}"),
                    &[&shown],
                ))));
            });
        }
        // its default is the installation's (on on a Batocera
        // installation): written only when it differs
        settings::set_bool(WEB_API, enabled);
        settings::set_bool_unless_default(PUBLIC_WEB_ACCESS, public, false);
        settings::set_string_unless_default(WEB_API_TOKEN, &token, "");
        settings::set_bool_unless_default(
            WEB_API_DESTRUCTIVE,
            destructive.borrow().get_state(),
            false,
        );
        super::apply_settings();
    });
    switches
}
