//! The RomM menus used as a user does, with a server on this machine.

use super::tests::{pair, set_up};
use super::*;
use crate::app::collection_system_manager;
use crate::app::guis::gui_settings::test_util::*;
use crate::app::romm::snapshot::{Record, SnapshotWriter};
use crate::app::romm::testing::{Answer, FakeServer, Request};
use crate::core::gui_component::GuiComponent;
use crate::core::guis::gui_text_edit_popup::set_use_keyboard;
use crate::core::settings;
use crate::test_support::pump_until;

/// Version 4.5, whose pages give pairing codes: `GOOD` is one.
fn old_server(r: &Request) -> Answer {
    match r.path.as_str() {
        "/api/heartbeat" => Answer::json(r#"{"SYSTEM":{"VERSION":"4.5.0"}}"#),
        "/api/client-tokens/exchange" if r.text().contains("GOOD") => {
            Answer::json(r#"{"raw_token":"new","scopes":["roms.read"]}"#)
        }
        "/api/platforms" => Answer::json("[]"),
        "/api/users/me" => Answer::json(r#"{"username":"bob"}"#),
        _ => Answer::status(404, r#"{"detail":"Not Found"}"#),
    }
}

/// Ends what the menus started before the home folder goes.
struct Quiet;

impl Drop for Quiet {
    fn drop(&mut self) {
        service::stop();
        queue::cancel_all();
        pump_until(|| !crate::app::content_installer::is_running());
        SystemData::delete_systems();
        set_use_keyboard(true);
        clear_stack();
        window::take_test_toasts();
    }
}

/// Waits for the end of the work of the busy window on top.
fn wait_for<T: 'static>() {
    pump_until(top_is::<T>);
}

fn type_text(text: &str) {
    assert!(top_is::<GuiTextEditPopup>());
    press_button("ok");
    window::text_input(text);
    press_button("ok");
    press_button("down");
    press_button("ok");
}

fn record(file: &str, id: u32) -> Record {
    Record {
        file: file.into(),
        rom_id: id,
        file_id: id * 10,
        size: 1024,
        name: file.into(),
        ..Record::default()
    }
}

/// The systems `snes` (a game of the user, two of the server) and the
/// server's collections, one of them smart; listed.
fn library(env: &Env, url: &str) {
    crate::test_support::set_gamelist_settings();
    settings::set_string("CollectionSystemsAuto", "");
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    let home = env.home.path();
    let roms = home.join("roms/snes");
    std::fs::create_dir_all(&roms).unwrap();
    std::fs::write(roms.join("Mine.sfc"), "mine").unwrap();
    let systems = format!(
        "<systemList><system><name>snes</name><fullname>Super Nintendo</fullname>\
         <path>{}</path><extension>.sfc</extension><command>x</command>\
         <platform>snes</platform></system></systemList>",
        roms.display()
    );
    std::fs::write(crate::core::paths::user_es() + "/es_systems.cfg", systems).unwrap();
    let mut w = SnapshotWriter::create(&sync::library_file(url, "snes")).unwrap();
    for r in [record("Zelda.sfc", 1), record("Metroid.sfc", 2)] {
        w.push(&r).unwrap();
    }
    w.finish().unwrap();
    let collection = |key: &str, name: &str, file: &str, smart| collections::Collection {
        key: key.into(),
        name: name.into(),
        mine: true,
        smart,
        games: vec![("snes".into(), file.into())],
        ..Default::default()
    };
    let all = [
        collection("c1", "Best", "Zelda.sfc", false),
        collection("s2", "Owned", "Mine.sfc", true),
    ];
    collections::write(url, &all).unwrap();
    assert!(SystemData::load_config(false));
}

fn game(name: &str) -> FileDataRef {
    listed_games()
        .find(|g| g.get_path().ends_with(name))
        .unwrap()
}

#[test]
fn a_device_is_paired_with_a_code_and_unpaired() {
    let _env = set_up(false);
    let _quiet = Quiet;
    set_use_keyboard(false);
    let server = FakeServer::start(old_server);

    // the address, then a server too old for the QR code: its own code
    open();
    choose_row("ENTER A PAIRING CODE");
    assert_eq!(box_text(), "ENTER THE SERVER ADDRESS FIRST.");
    choose_button("OK");
    choose_row("SERVER ADDRESS");
    type_text(&format!("{}/", server.url));
    assert!(top_is::<GuiSettings>());
    press_button("b");
    assert_eq!(Config::load().url, server.url);

    open();
    choose_row("PAIR THIS DEVICE");
    wait_for::<GuiTextEditPopup>();
    type_text("BAD");
    wait_for::<GuiMsgBox>();
    assert!(box_text().starts_with("PAIRING FAILED\nINVALID"));
    choose_button("OK");
    choose_row("ENTER A PAIRING CODE");
    type_text("GOOD");
    pump_until(|| Config::load().is_paired());
    wait_for::<GuiSettings>();
    let config = Config::load();
    assert_eq!(account_text(&config), "PAIRED AS bob");
    assert!(shown_labels().iter().any(|l| l == "SYNCHRONIZE NOW"));

    // unpaired: the token goes, the address stays
    choose_row("SERVER & ACCOUNT");
    choose_row("UNPAIR THIS DEVICE");
    assert!(box_text().starts_with("UNPAIR THIS DEVICE FROM ROMM?"));
    choose_button("YES");
    let config = Config::load();
    assert!(!config.is_paired());
    assert_eq!(config.url, server.url);
}

#[test]
fn a_server_that_does_not_answer_is_said() {
    let _env = set_up(false);
    let _quiet = Quiet;
    let server = FakeServer::start(|_| Answer::status(500, ""));
    system_conf::set(config::URL, &server.url);
    open();
    choose_row("PAIR THIS DEVICE");
    wait_for::<GuiMsgBox>();
    assert!(box_text().starts_with("UNABLE TO REACH THE ROMM SERVER\n"));

    // version 5: the QR code
    let server = FakeServer::start(|r| match r.path.as_str() {
        "/api/heartbeat" => Answer::json(r#"{"SYSTEM":{"VERSION":"5.0.0"}}"#),
        _ => Answer::status(503, ""),
    });
    system_conf::set(config::URL, &server.url);
    clear_stack();
    open();
    choose_row("PAIR THIS DEVICE");
    wait_for::<GuiRommPairing>();
}

#[test]
fn another_server_asks_first() {
    let _env = set_up(false);
    let _quiet = Quiet;
    set_use_keyboard(false);
    let server = FakeServer::start(old_server);
    pair("http://nas");
    open();
    choose_row("SERVER & ACCOUNT");
    choose_row("ALLOW SELF-SIGNED CERTIFICATE");
    assert!(Config::load().allow_self_signed);

    // the same address in other words: nothing to ask
    choose_row("SERVER ADDRESS");
    type_text("/");
    assert!(top_is::<GuiSettings>());
    choose_row("SERVER ADDRESS");
    let value = |v: &str| {
        with_top::<GuiTextEditPopup, _>(|p| p.text().borrow_mut().set_value(v));
        press_button("down");
        press_button("ok");
    };
    value(&server.url);
    assert!(box_text().starts_with("CHANGE THE ROMM SERVER?\n"));
    choose_button("CANCEL");
    assert!(Config::load().is_paired());

    choose_row("SERVER ADDRESS");
    value(&server.url);
    choose_button("CHANGE AND PAIR");
    // the previous library is removed, then the new server is asked
    wait_for::<GuiTextEditPopup>();
    let config = Config::load();
    assert_eq!(config.url, server.url);
    assert!(!config.is_paired());
}

#[test]
fn the_synchronization_is_followed_and_stopped() {
    let _env = set_up(false);
    let _quiet = Quiet;
    let server = FakeServer::start(|_| Answer::silence());
    pair(&server.url);
    open();
    choose_row("SYNC STATUS");
    // nothing runs: the last one is told
    choose_button("OK");
    choose_row("SYNCHRONIZE NOW");
    choose_row("SYNCHRONIZE NOW");
    pump_until(|| {
        window::take_test_toasts()
            .iter()
            .any(|t| t == "ROMM SYNCHRONIZATION ALREADY RUNNING")
    });
    choose_row("SYNC STATUS");
    choose_button("PAUSE");
    assert!(service::is_paused());
    choose_row("SYNC STATUS");
    assert_eq!(box_text(), "SYNCHRONIZATION PAUSED");
    choose_button("CONTINUE");
    assert!(!service::is_paused());

    // what would change its files waits
    clean_up();
    assert!(box_text().starts_with("A SYNCHRONIZATION IS RUNNING."));
    choose_button("OK");
    library_media_again();
    assert!(box_text().starts_with("A SYNCHRONIZATION IS RUNNING."));
    choose_button("OK");
    choose_row("SYNC STATUS");
    choose_button("STOP");
    pump_until(|| !service::is_running());
}

#[test]
fn systems_are_hidden_and_shown() {
    let env = set_up(false);
    let _quiet = Quiet;
    pair("http://nas");
    library(&env, "http://nas");
    open_systems();
    assert_eq!(shown_labels(), ["SUPER NINTENDO"]);
    choose_row("SUPER NINTENDO");
    press_button("b");
    assert!(Config::load().hidden_systems.contains("snes"));
    open_systems();
    choose_row("SUPER NINTENDO");
    press_button("b");
    assert!(Config::load().hidden_systems.is_empty());
}

#[test]
fn collections_are_chosen_and_downloaded() {
    let env = set_up(false);
    let _quiet = Quiet;
    let server = FakeServer::start(|r| {
        if r.path.contains("content") {
            Answer::ok(vec![7; 1024])
        } else {
            Answer::status(404, "")
        }
    });
    pair(&server.url);
    library(&env, &server.url);
    // (the views are told of a game downloaded)
    view_controller::init();
    open_collections();
    choose_row("DOWNLOAD SELECTED COLLECTIONS");
    assert_eq!(box_text(), "SELECT AT LEAST ONE COLLECTION.");
    choose_button("OK");

    // its game is here already
    let row = shown_labels().iter().position(|l| l.starts_with("OWNED"));
    choose_row(&shown_labels()[row.unwrap()]);
    choose_row("DOWNLOAD SELECTED COLLECTIONS");
    assert!(box_text().starts_with("ALL THE GAMES OF THESE COLLECTIONS"));
    choose_button("OK");

    let row = shown_labels().iter().position(|l| l.starts_with("BEST"));
    choose_row(&shown_labels()[row.unwrap()]);
    choose_row("DOWNLOAD SELECTED COLLECTIONS");
    assert!(
        box_text().starts_with("DOWNLOAD 1 GAMES ("),
        "{}",
        box_text()
    );
    choose_button("YES");
    let zelda = game("Zelda.sfc");
    pump_until(|| !zelda.is_remote());
    pump_until(|| !crate::app::content_installer::is_running());
    view_controller::deinit();
    assert_eq!(std::fs::read(zelda.get_path()).unwrap(), [7; 1024]);
    assert!(game("Metroid.sfc").is_remote());
    press_button("b");
    assert_eq!(Config::load().collections.len(), 2);

    // its media, asked for again
    open_media(false);
    choose_row("DOWNLOAD MEDIA AGAIN");
    assert_eq!(box_text(), "SELECT AT LEAST ONE MEDIA TYPE.");
    choose_button("OK");
    let first = tr(media::ALL.iter().find(|m| !m.image_only).unwrap().label);
    choose_row(first);
    choose_row("DOWNLOAD MEDIA AGAIN");
    assert!(box_text().contains("FOR THE 1 GAMES"), "{}", box_text());
    choose_button("YES");
    pump_until(|| {
        window::take_test_toasts()
            .iter()
            .any(|t| t == "DOWNLOADING MEDIA AGAIN IN THE BACKGROUND")
    });
}

#[test]
fn the_library_is_managed() {
    let _env = set_up(true);
    let _quiet = Quiet;
    let server = FakeServer::start(|_| Answer::status(500, ""));
    pair(&server.url);
    open();
    choose_row("LIBRARY MANAGEMENT");
    for label in ["SYNC FAVORITES", "SYNC PLAY TIME", "SYNC SAVES"] {
        choose_row(label);
    }
    choose_row("SYNC FROM LIBRARY");
    choose_row("DOWNLOAD MEDIA AGAIN");
    assert_eq!(box_text(), "SELECT AT LEAST ONE MEDIA TYPE.");
    choose_button("OK");
    let (i, first) = (media::ALL.iter().enumerate())
        .find(|(_, m)| !m.image_only)
        .unwrap();
    choose_row(tr(first.label));
    // the media kept go, and a synchronization reads them again
    let dir = config::server_cache_dir(&server.url);
    let kept = format!("{dir}/{}/1.png", first.folder);
    std::fs::create_dir_all(format!("{dir}/{}", first.folder)).unwrap();
    std::fs::write(&kept, "x").unwrap();
    choose_row("DOWNLOAD MEDIA AGAIN");
    choose_button("YES");
    assert!(!std::path::Path::new(&kept).exists());
    assert!(Config::load().sync_media[i]);
    pump_until(|| !service::is_running());
    assert!(!server.requests().is_empty());
    // (another selection: synchronized)
    press_button(crate::core::input_config::button_back());
    pump_until(|| !service::is_running());

    choose_row("DOWNLOAD ALONG WITH ROM");
    choose_row("DOWNLOAD MEDIA AGAIN");
    assert_eq!(
        box_text(),
        "NO GAME DOWNLOADED FROM ROMM ON THIS DEVICE YET."
    );
    choose_button("OK");
    press_button(crate::core::input_config::button_back());

    std::fs::create_dir_all(format!("{dir}/gone")).unwrap();
    choose_row("CLEAN UP LOCAL CACHE");
    wait_for::<GuiMsgBox>();
    assert!(box_text().starts_with("FILES REMOVED: "));
    choose_button("OK");
    choose_row("FULL RESYNC");
    pump_until(|| !service::is_running());
    press_button(crate::core::input_config::button_back());
    let follow = Config::load().follow;
    assert!(follow.favorites && follow.play_time && follow.saves);

    // no `batocera-systems` here: nothing is missing
    choose_row("DOWNLOAD MISSING BIOS");
    wait_for::<GuiMsgBox>();
    assert!(box_text().starts_with("BIOS FILES DOWNLOADED FROM ROMM: 0\n"));
}
